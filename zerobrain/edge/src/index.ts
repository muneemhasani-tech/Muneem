// zerobrain-edge: the always-on Telegram front door for zerobrain.
// - Telegram delivers every update here (webhook). This is the ONLY receiver of the bot token's updates.
// - The laptop's zerobrain polls GET/POST /bot<EDGE_KEY>/getUpdates, which mimics Telegram's API, so the
//   daemon needs only a different updates URL. Replies still go straight from the laptop to Telegram.
// - When the laptop has not polled for LAPTOP_TIMEOUT_S, the edge answers plain questions itself
//   (Gemini, then Workers AI as fallback) and holds commands/heavy jobs until the laptop is back.

import { EDGE_SYSTEM, HELP_TEXT, extractOwner, heldText, isHoldReply, laptopOnline, route, safeEqual, statusText } from "./logic";

export interface Env {
  DB: D1Database;
  AI?: Ai;
  TELEGRAM_BOT_TOKEN: string;
  TELEGRAM_USER_ID: string;
  WEBHOOK_SECRET: string;
  EDGE_KEY: string;
  LLM_BASE_URL?: string;
  LLM_API_KEY?: string;
  LLM_MODEL?: string;
  WORKERS_AI_MODEL?: string;
  TELEGRAM_API_BASE?: string; // tests point this at a mock
  LAPTOP_TIMEOUT_S?: string;
  SWEEP_AFTER_S?: string;
  HANDED_GRACE_S?: string;
}

const now = () => Date.now();

// Secrets set from Windows PowerShell arrive with a trailing CR/LF; none of them may contain whitespace.
const SECRET_KEYS = ["TELEGRAM_BOT_TOKEN", "TELEGRAM_USER_ID", "WEBHOOK_SECRET", "EDGE_KEY", "LLM_API_KEY"] as const;
export function cleanEnv(env: Env): Env {
  const out: Env = { ...env };
  for (const k of SECRET_KEYS) {
    const v = out[k];
    if (typeof v === "string") (out as unknown as Record<string, string>)[k] = v.trim();
  }
  return out;
}
const timeoutMs = (env: Env) => Number(env.LAPTOP_TIMEOUT_S || 90) * 1000;
const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status, headers: { "content-type": "application/json" } });

async function kvGet(env: Env, k: string): Promise<string | null> {
  const r = await env.DB.prepare("SELECT v FROM kv WHERE k = ?").bind(k).first<{ v: string }>();
  return r?.v ?? null;
}
async function kvSet(env: Env, k: string, v: string) {
  await env.DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(k, v).run();
}
async function lastSeen(env: Env): Promise<number | null> {
  const v = await kvGet(env, "laptop_seen");
  return v ? Number(v) : null;
}
async function heldCount(env: Env): Promise<number> {
  const r = await env.DB.prepare("SELECT COUNT(*) AS n FROM updates WHERE state IN ('queued','held','handed')").first<{ n: number }>();
  return r?.n ?? 0;
}

async function tgSend(env: Env, text: string) {
  const base = env.TELEGRAM_API_BASE || "https://api.telegram.org";
  const r = await fetch(`${base}/bot${env.TELEGRAM_BOT_TOKEN}/sendMessage`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ chat_id: Number(env.TELEGRAM_USER_ID), text: text.slice(0, 4000), disable_web_page_preview: true }),
  });
  if (!r.ok) console.log("telegram send failed", r.status);
  return r.ok;
}

async function askLLM(env: Env, text: string): Promise<string> {
  const messages = [
    { role: "system", content: EDGE_SYSTEM },
    { role: "user", content: text.slice(0, 4000) },
  ];
  if (env.LLM_BASE_URL && env.LLM_API_KEY && env.LLM_MODEL) {
    // one try: the whole answer must fit in waitUntil's ~30 s after the webhook has returned
    for (let attempt = 0; attempt < 1; attempt++) {
      try {
        const r = await fetch(`${env.LLM_BASE_URL.replace(/\/$/, "")}/chat/completions`, {
          method: "POST",
          headers: { "content-type": "application/json", authorization: `Bearer ${env.LLM_API_KEY}` },
          body: JSON.stringify({ model: env.LLM_MODEL, messages }),
          signal: AbortSignal.timeout(18_000),
        });
        if (r.ok) {
          const j: any = await r.json();
          const c = j?.choices?.[0]?.message?.content;
          if (typeof c === "string" && c.trim()) return c.trim();
        } else {
          console.log("primary LLM HTTP", r.status, (await r.text()).slice(0, 200));
          if (r.status !== 429 && r.status < 500) break; // a 4xx other than rate limit will not get better on retry
        }
      } catch (e) {
        console.log("primary LLM error", String(e));
      }
    }
  }
  if (env.AI) {
    try {
      const out: any = await env.AI.run((env.WORKERS_AI_MODEL || "@cf/meta/llama-3.3-70b-instruct-fp8-fast") as any, { messages } as any);
      // older models answer { response }, newer ones the OpenAI shape
      const c = typeof out?.response === "string" ? out.response : out?.choices?.[0]?.message?.content;
      if (typeof c === "string" && c.trim()) return c.trim();
      console.log("workers AI: empty response", JSON.stringify(out).slice(0, 200));
    } catch (e) {
      console.log("workers AI error", String(e).slice(0, 300));
    }
  }
  throw new Error("no model available");
}

/** Claim one queued update for the edge (atomic), answer or hold it, and mark it done only once the reply
 *  went out. A failed send puts it back in the queue; a handler killed mid-way is re-queued by the sweep. */
async function edgeHandle(env: Env, updateId: number, body: any) {
  const claimed = await env.DB.prepare("UPDATE updates SET state = 'edge_working', received_at = ? WHERE update_id = ? AND state = 'queued' RETURNING update_id").bind(now(), updateId).first();
  if (!claimed) return; // the laptop took it, or another sweep did
  const inc = extractOwner(body, Number(env.TELEGRAM_USER_ID));
  if (!inc) return env.DB.prepare("UPDATE updates SET state = 'ignored' WHERE update_id = ?").bind(updateId).run();
  let sent = false;
  try {
    sent = await answer(env, updateId, inc);
  } finally {
    const next = sent ? "edge_done" : "queued";
    await env.DB.prepare("UPDATE updates SET state = ? WHERE update_id = ? AND state = 'edge_working'").bind(next, updateId).run();
  }
}

/** true once a reply reached Telegram (a held message counts: its notice went out and it waits for the laptop). */
async function answer(env: Env, updateId: number, inc: NonNullable<ReturnType<typeof extractOwner>>): Promise<boolean> {
  const r = route(inc);
  const hold = async () => {
    await env.DB.prepare("UPDATE updates SET state = 'held' WHERE update_id = ?").bind(updateId).run();
    await tgSend(env, heldText(await heldCount(env)));
    return false; // stays 'held' (the final update only touches 'edge_working')
  };
  switch (r.kind) {
    case "ignore_forward":
      return tgSend(env, "Forwarded messages are not acted on.");
    case "status":
      return tgSend(env, statusText(await lastSeen(env), now(), timeoutMs(env), await heldCount(env)));
    case "help":
      return tgSend(env, HELP_TEXT);
    case "hold":
      return hold();
    case "chat":
      try {
        const reply = await askLLM(env, inc.text);
        if (isHoldReply(reply)) {
          console.log("model chose HOLD");
          return hold();
        }
        return tgSend(env, `☁️ ${reply}`);
      } catch {
        return hold(); // nothing could answer: keep it for the laptop instead of losing it
      }
  }
}

async function onWebhook(req: Request, env: Env, ctx: ExecutionContext): Promise<Response> {
  if (!safeEqual(req.headers.get("x-telegram-bot-api-secret-token") || "", env.WEBHOOK_SECRET)) return new Response("forbidden", { status: 403 });
  let u: any;
  try {
    u = await req.json();
  } catch {
    return new Response("bad json", { status: 400 });
  }
  if (typeof u?.update_id !== "number") return new Response("ok");
  const owner = extractOwner(u, Number(env.TELEGRAM_USER_ID)) !== null;
  await env.DB.prepare("INSERT OR IGNORE INTO updates (update_id, body, state, received_at) VALUES (?, ?, ?, ?)")
    .bind(u.update_id, JSON.stringify(u), owner ? "queued" : "ignored", now())
    .run();
  if (owner && !laptopOnline(await lastSeen(env), now(), timeoutMs(env))) {
    // Answer Telegram at once (it gives up after a while and redelivers); the reply is sent in the background.
    ctx.waitUntil(edgeHandle(env, u.update_id, u));
  }
  return new Response("ok");
}

async function onGetUpdates(req: Request, env: Env, url: URL): Promise<Response> {
  let p: any = {};
  if (req.method === "POST") {
    try {
      p = await req.json();
    } catch {
      p = {};
    }
  }
  const offset = Number(p.offset ?? url.searchParams.get("offset") ?? 0);
  const waitS = Math.min(Number(p.timeout ?? url.searchParams.get("timeout") ?? 0), 25);
  await kvSet(env, "laptop_seen", String(now()));
  // Like Telegram: an offset confirms only what was handed out before. A row that went back to the queue
  // (failed cloud reply, cut-off handler) is returned even below the offset, so it is never acked unseen.
  if (offset > 0) await env.DB.prepare("UPDATE updates SET state = 'delivered' WHERE update_id < ? AND state = 'handed'").bind(offset).run();
  const deadline = now() + waitS * 1000;
  for (;;) {
    const rows = await env.DB.prepare(
      "SELECT update_id, body FROM updates WHERE state IN ('queued','held') OR (state = 'handed' AND update_id >= ?) ORDER BY update_id LIMIT 100",
    ).bind(offset).all<{ update_id: number; body: string }>();
    if (rows.results.length || now() >= deadline) {
      if (rows.results.length) {
        const ids = rows.results.map((r) => r.update_id);
        await env.DB.prepare(`UPDATE updates SET state = 'handed', received_at = ? WHERE state IN ('queued','held') AND update_id IN (${ids.map(() => "?").join(",")})`).bind(now(), ...ids).run();
      }
      return json({ ok: true, result: rows.results.map((r) => JSON.parse(r.body)) });
    }
    await new Promise((res) => setTimeout(res, 2500));
    await kvSet(env, "laptop_seen", String(now()));
  }
}

/** Every minute: messages the laptop stopped collecting (it went off mid-way) are handled in the cloud. */
async function sweep(env: Env) {
  // housekeeping runs whether or not the laptop is online
  // a background answer that was cut off (Worker stopped) goes back to the queue (the laptop or the cloud takes it)
  await env.DB.prepare("UPDATE updates SET state = 'queued' WHERE state = 'edge_working' AND received_at < ?").bind(now() - 120_000).run();
  await env.DB.prepare("DELETE FROM updates WHERE state IN ('delivered','edge_done','ignored') AND received_at < ?").bind(now() - 7 * 86400_000).run();
  const seen = await lastSeen(env);
  if (laptopOnline(seen, now(), timeoutMs(env))) return;
  // handed out to a laptop that then went off without confirming: the cloud answers it instead. The 10-minute
  // grace (HANDED_GRACE_S) covers a laptop that is merely busy with that message (e.g. waiting for a local model to load).
  await env.DB.prepare("UPDATE updates SET state = 'queued' WHERE state = 'handed' AND received_at < ?").bind(now() - Number(env.HANDED_GRACE_S || 600) * 1000).run();
  const cutoff = now() - Number(env.SWEEP_AFTER_S || 60) * 1000;
  const rows = await env.DB.prepare("SELECT update_id, body FROM updates WHERE state = 'queued' AND received_at < ? ORDER BY update_id LIMIT 5").bind(cutoff).all<{ update_id: number; body: string }>();
  for (const r of rows.results) await edgeHandle(env, r.update_id, JSON.parse(r.body));
}

export default {
  async fetch(req: Request, rawEnv: Env, ctx: ExecutionContext): Promise<Response> {
    const env = cleanEnv(rawEnv);
    const url = new URL(req.url);
    if (url.pathname === "/tg/webhook" && req.method === "POST") return onWebhook(req, env, ctx);
    const m = url.pathname.match(/^\/bot([^/]+)\/getUpdates$/);
    if (m) {
      if (!safeEqual(decodeURIComponent(m[1]), env.EDGE_KEY)) return json({ ok: false, error_code: 401, description: "Unauthorized" }, 401);
      return onGetUpdates(req, env, url);
    }
    if (url.pathname === "/health") {
      const seen = await lastSeen(env);
      return json({ ok: true, laptop_online: laptopOnline(seen, now(), timeoutMs(env)), laptop_seen_ms: seen, waiting: await heldCount(env) });
    }
    return new Response("not found", { status: 404 });
  },
  async scheduled(_e: ScheduledController, env: Env, ctx: ExecutionContext) {
    ctx.waitUntil(sweep(cleanEnv(env)));
  },
} satisfies ExportedHandler<Env>;
