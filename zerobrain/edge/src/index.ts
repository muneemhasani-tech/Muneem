// zerobrain-edge: the always-on Telegram front door for zerobrain.
// - Telegram delivers every update here (webhook). This is the ONLY receiver of the bot token's updates.
// - The laptop's zerobrain polls POST /edge/getUpdates (Telegram's getUpdates shape) with the EDGE_KEY in the
//   x-edge-key header (never in the URL, so it cannot end up in request logs). Replies still go straight
//   from the laptop to Telegram.
// - The laptop's brain also posts /edge/heartbeat every 30 s; the answer carries the cloud's own replies so
//   the laptop's memory has the whole conversation.
// - When the laptop has not polled (or its brain has not beaten) for LAPTOP_TIMEOUT_S, the edge answers plain
//   questions itself (Gemini, then Workers AI as fallback) and holds commands, media and buttons for the laptop.

import {
  ALLOWED_UPDATES,
  FORWARD_REFUSAL,
  Fact,
  HELP_TEXT,
  Incoming,
  MEM,
  MemCmd,
  Turn,
  VENTURES,
  buildMessages,
  cleanText,
  edgeSystem,
  fullProfile,
  pickFacts,
  redactSecrets,
  slugify,
  validSlug,
  extractOwner,
  heldText,
  isHoldReply,
  laptopOnline,
  remaining,
  route,
  safeEqual,
  shouldRetry,
  splitMessage,
  statusText,
} from "./logic";
import {
  ALERT_AFTER_MS,
  BRIEF_HOUR_DEFAULT,
  CALENDAR_SETUP,
  CLOUD_HELP,
  CloudCmd,
  DOC_DEFAULT_Q,
  FILE_SYSTEM,
  FIND_USAGE,
  FileRef,
  MAX_DOC_BYTES,
  MAX_PHOTO_BYTES,
  MAX_VOICE_BYTES,
  PHOTO_DEFAULT_Q,
  REMIND_USAGE,
  agendaText,
  alertStep,
  briefDue,
  briefText,
  clipDoc,
  cloudRoute,
  eventsBetween,
  fileOf,
  findTerms,
  fmtDay,
  fmtWhen,
  isPlainTextFile,
  isSpeech,
  localDateKey,
  localMidnight,
  nextRepeat,
  onOff,
  parseIcs,
  parseWhen,
  snippet,
  toBase64,
  tzOffsetMinutes,
  withTranscript,
} from "./extras";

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
  MEM_TURN_DAYS?: string;
  /** Owner's clock for reminders, the brief and the calendar: "+06:00" (default, Dhaka) or minutes. */
  TZ_OFFSET?: string;
  /** Local hour of the morning brief (default 9). */
  BRIEF_HOUR?: string;
  /** Secret: the private iCal address of the owner's calendar (read-only). */
  CALENDAR_ICS_URL?: string;
  WHISPER_MODEL?: string;
}

const now = () => Date.now();
/** waitUntil keeps a Worker alive about 30 s after the response: the whole cloud answer must fit well inside. */
const ANSWER_BUDGET_MS = 25_000;
/** Time kept back for the Workers AI fallback when the primary model is slow. */
const FALLBACK_RESERVE_MS = 8_000;

// Secrets set from Windows PowerShell arrive with a trailing CR/LF; none of them may contain whitespace.
const SECRET_KEYS = ["TELEGRAM_BOT_TOKEN", "TELEGRAM_USER_ID", "WEBHOOK_SECRET", "EDGE_KEY", "LLM_API_KEY", "CALENDAR_ICS_URL"] as const;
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
const unauthorized = () => json({ ok: false, error_code: 401, description: "Unauthorized" }, 401);

/** The laptop's key, from the x-edge-key header (or Authorization: Bearer). Never from the URL. */
function keyOk(req: Request, env: Env): boolean {
  const h = req.headers.get("x-edge-key") || (req.headers.get("authorization") || "").replace(/^Bearer\s+/i, "");
  return !!env.EDGE_KEY && safeEqual(h, env.EDGE_KEY);
}

async function kvGet(env: Env, k: string): Promise<string | null> {
  const r = await env.DB.prepare("SELECT v FROM kv WHERE k = ?").bind(k).first<{ v: string }>();
  return r?.v ?? null;
}
async function kvSet(env: Env, k: string, v: string) {
  await env.DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(k, v).run();
}
async function kvNum(env: Env, k: string): Promise<number | null> {
  const v = await kvGet(env, k);
  return v ? Number(v) : null;
}
const lastSeen = (env: Env) => kvNum(env, "laptop_seen");
/** undefined = this laptop has never sent a heartbeat (older zerobrain): judge it by polling alone. */
async function brainSeen(env: Env): Promise<number | null | undefined> {
  const v = await kvGet(env, "brain_seen");
  return v === null ? undefined : Number(v);
}
async function isOnline(env: Env): Promise<boolean> {
  return laptopOnline(await lastSeen(env), now(), timeoutMs(env), await brainSeen(env));
}
async function heldCount(env: Env): Promise<number> {
  const r = await env.DB.prepare("SELECT COUNT(*) AS n FROM updates WHERE state IN ('queued','held','handed')").first<{ n: number }>();
  return r?.n ?? 0;
}

function tgUrl(env: Env, method: string) {
  return `${env.TELEGRAM_API_BASE || "https://api.telegram.org"}/bot${env.TELEGRAM_BOT_TOKEN}/${method}`;
}
async function tgCall(env: Env, method: string, body: unknown): Promise<Response> {
  return fetch(tgUrl(env, method), { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
}

/** Long replies go out as several messages (Telegram's limit is 4096 characters); nothing is cut off. */
async function tgSend(env: Env, text: string): Promise<boolean> {
  for (const part of splitMessage(text, 4000)) {
    const r = await tgCall(env, "sendMessage", { chat_id: Number(env.TELEGRAM_USER_ID), text: part, disable_web_page_preview: true });
    if (!r.ok) {
      console.log("telegram send failed", r.status);
      return false;
    }
  }
  return true;
}

/** Stops the button's loading spinner in the owner's Telegram (best effort). */
async function tgAnswerCallback(env: Env, id: string, text: string) {
  try {
    await tgCall(env, "answerCallbackQuery", { callback_query_id: id, text: text.slice(0, 190) });
  } catch {
    /* the spinner times out by itself */
  }
}

const sleep = (ms: number) => new Promise((res) => setTimeout(res, ms));
function withTimeout<T>(p: Promise<T>, ms: number): Promise<T> {
  return Promise.race([p, new Promise<T>((_, rej) => setTimeout(() => rej(new Error(`timed out after ${ms} ms`)), ms))]);
}

/** Primary model with one retry on 429/5xx/network errors, then Workers AI, all inside the answer budget. */
async function askLLM(env: Env, messages: Array<{ role: string; content: string }>, start: number): Promise<string> {
  const left = () => remaining(start, ANSWER_BUDGET_MS, now());
  if (env.LLM_BASE_URL && env.LLM_API_KEY && env.LLM_MODEL) {
    for (let attempt = 0; ; attempt++) {
      const callMs = Math.min(12_000, left() - (env.AI ? FALLBACK_RESERVE_MS : 1_000));
      if (callMs < 3_000) break;
      let status: number | null = null;
      let retryAfterS = 1;
      try {
        const r = await fetch(`${env.LLM_BASE_URL.replace(/\/$/, "")}/chat/completions`, {
          method: "POST",
          headers: { "content-type": "application/json", authorization: `Bearer ${env.LLM_API_KEY}` },
          body: JSON.stringify({ model: env.LLM_MODEL, messages }),
          signal: AbortSignal.timeout(callMs),
        });
        status = r.status;
        if (r.ok) {
          const j: any = await r.json();
          const c = j?.choices?.[0]?.message?.content;
          if (typeof c === "string" && c.trim()) return c.trim();
          status = 502; // empty answer: worth one more try
        } else {
          retryAfterS = Number(r.headers.get("retry-after")) || 1;
          console.log("primary LLM HTTP", r.status, (await r.text()).slice(0, 200));
        }
      } catch (e) {
        console.log("primary LLM error", String(e));
      }
      const waitMs = Math.min(retryAfterS, 2) * 1000;
      if (!shouldRetry(status, attempt, left() - waitMs, 3_000 + (env.AI ? FALLBACK_RESERVE_MS : 1_000))) break;
      await sleep(waitMs);
    }
  }
  if (env.AI && left() > 2_000) {
    try {
      const run = env.AI.run((env.WORKERS_AI_MODEL || "@cf/meta/llama-3.3-70b-instruct-fp8-fast") as any, { messages } as any);
      const out: any = await withTimeout(run as Promise<unknown>, left() - 1_000);
      // older models answer { response }, newer ones the OpenAI shape
      const c = typeof out?.response === "string" ? out.response : out?.choices?.[0]?.message?.content;
      if (typeof c === "string" && c.trim()) return c.trim();
      console.log("workers AI: empty response", JSON.stringify(out).slice(0, 200));
    } catch (e) {
      console.log("workers AI error", String(e).slice(0, 300));
    }
  }
  throw new Error("no model answered in time");
}

// ---------- shared memory: one D1 memory read and written by the cloud and the laptop ----------

let schemaReady = false;
/** Idempotent, so a deploy never needs a separate migration step. */
async function ensureSchema(env: Env) {
  if (schemaReady) return;
  await env.DB.batch([
    env.DB.prepare("CREATE TABLE IF NOT EXISTS mem_facts (slug TEXT PRIMARY KEY, text TEXT NOT NULL, tags TEXT NOT NULL DEFAULT '', rev INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0, origin TEXT NOT NULL, at INTEGER NOT NULL)"),
    env.DB.prepare("CREATE INDEX IF NOT EXISTS mem_facts_rev ON mem_facts(rev)"),
    env.DB.prepare("CREATE TABLE IF NOT EXISTS mem_turns (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, source TEXT NOT NULL, role TEXT NOT NULL, text TEXT NOT NULL)"),
    env.DB.prepare("CREATE TABLE IF NOT EXISTS reminders (id INTEGER PRIMARY KEY AUTOINCREMENT, due INTEGER NOT NULL, text TEXT NOT NULL, repeat TEXT, created INTEGER NOT NULL, done INTEGER NOT NULL DEFAULT 0)"),
    env.DB.prepare("CREATE INDEX IF NOT EXISTS reminders_due ON reminders(done, due)"),
  ]);
  schemaReady = true;
}

const secretsOf = (env: Env) => [env.TELEGRAM_BOT_TOKEN, env.LLM_API_KEY, env.EDGE_KEY, env.WEBHOOK_SECRET, env.CALENDAR_ICS_URL ?? ""];

async function nextRev(env: Env): Promise<number> {
  const r = await env.DB.prepare("INSERT INTO kv (k, v) VALUES ('mem_rev', '1') ON CONFLICT(k) DO UPDATE SET v = CAST(v AS INTEGER) + 1 RETURNING v").first<{ v: string }>();
  return Number(r?.v ?? 1);
}
async function currentRev(env: Env): Promise<number> {
  return (await kvNum(env, "mem_rev")) ?? 0;
}

/** Add, change or delete (tombstone) one fact. Returns an error text when it is refused. Unchanged facts do not bump
 *  the revision, so a laptop re-sending everything costs nothing. */
async function putFact(env: Env, f: { slug: unknown; text?: unknown; tags?: unknown; deleted?: unknown }, origin: string): Promise<string | null> {
  if (!validSlug(f.slug)) return "invalid name";
  const slug = f.slug;
  const old = await env.DB.prepare("SELECT text, tags, deleted FROM mem_facts WHERE slug = ?").bind(slug).first<{ text: string; tags: string; deleted: number }>();
  if (f.deleted) {
    if (!old || old.deleted) return null;
    await env.DB.prepare("UPDATE mem_facts SET deleted = 1, text = '', rev = ?, origin = ?, at = ? WHERE slug = ?").bind(await nextRev(env), origin, now(), slug).run();
    return null;
  }
  const text = redactSecrets(cleanText(String(f.text ?? ""), MEM.maxFact + 1), secretsOf(env));
  if (!text) return "nothing to remember";
  if ([...text].length > MEM.maxFact) return `too long: facts are at most ${MEM.maxFact} chars`;
  const tags = (Array.isArray(f.tags) ? f.tags : String(f.tags ?? "").split(","))
    .map((t) => cleanText(String(t), 24).toLowerCase())
    .filter(Boolean)
    .slice(0, 8)
    .join(",");
  if (old && !old.deleted && old.text === text && old.tags === tags) return null;
  if (!old || old.deleted) {
    const n = await env.DB.prepare("SELECT COUNT(*) AS n FROM mem_facts WHERE deleted = 0").first<{ n: number }>();
    if ((n?.n ?? 0) >= MEM.maxFacts) return `memory is full (${MEM.maxFacts} facts)`;
  }
  await env.DB.prepare(
    "INSERT INTO mem_facts (slug, text, tags, rev, deleted, origin, at) VALUES (?, ?, ?, ?, 0, ?, ?) ON CONFLICT(slug) DO UPDATE SET text = excluded.text, tags = excluded.tags, rev = excluded.rev, deleted = 0, origin = excluded.origin, at = excluded.at",
  )
    .bind(slug, text, tags, await nextRev(env), origin, now())
    .run();
  return null;
}

async function addTurn(env: Env, source: string, role: string, text: string) {
  const t = redactSecrets(String(text ?? ""), secretsOf(env)).trim().slice(0, MEM.maxTurn);
  if (!t || (role !== "user" && role !== "assistant")) return;
  await env.DB.prepare("INSERT INTO mem_turns (at, source, role, text) VALUES (?, ?, ?, ?)").bind(now(), source, role, t).run();
}

/** What the cloud model sees of the shared memory: the facts that matter for this message and the last turns. */
async function memoryContext(env: Env, query: string): Promise<{ facts: Fact[]; turns: Turn[] }> {
  try {
    await ensureSchema(env);
    const facts = await env.DB.prepare("SELECT slug, text, tags, deleted FROM mem_facts WHERE deleted = 0 ORDER BY rev DESC LIMIT ?").bind(MEM.maxFacts).all<Fact>();
    const turns = await env.DB.prepare("SELECT role, text FROM mem_turns ORDER BY id DESC LIMIT 12").all<Turn>();
    return { facts: pickFacts(facts.results, query), turns: turns.results.reverse() };
  } catch (e) {
    console.log("memory unavailable", String(e)); // chat still works without it
    return { facts: [], turns: [] };
  }
}

/** /remember, /forget, /memory, /ventures answered in the cloud (the laptop sees the same facts). */
async function memoryCommand(env: Env, cmd: MemCmd): Promise<string> {
  await ensureSchema(env);
  switch (cmd.op) {
    case "usage":
      return cmd.msg;
    case "remember": {
      const slug = slugify(cmd.name || cmd.text.split(/\s+/).slice(0, 6).join(" "));
      if (!slug) return "❌ could not derive a name; pass one";
      const err = await putFact(env, { slug, text: cmd.text, tags: cmd.tags }, "cloud");
      return err ? `❌ ${err}` : `🧠 remembered as '${slug}' (shared with the laptop)`;
    }
    case "forget": {
      const slug = cmd.name.trim();
      if (!validSlug(slug)) return "❌ invalid fact name";
      const had = await env.DB.prepare("SELECT 1 AS x FROM mem_facts WHERE slug = ? AND deleted = 0").bind(slug).first();
      if (!had) return `no fact named '${slug}' (see /memory)`;
      await putFact(env, { slug, deleted: true }, "cloud");
      return `🗑 forgot '${slug}'`;
    }
    case "list": {
      const rows = await env.DB.prepare("SELECT slug, text FROM mem_facts WHERE deleted = 0 ORDER BY slug LIMIT 25").all<{ slug: string; text: string }>();
      return rows.results.length ? rows.results.map((r) => `${r.slug}: ${r.text.slice(0, 80)}`).join("\n") : "no remembered facts yet. /remember [name:] <fact>";
    }
    case "ventures": {
      const lines = [fullProfile()];
      for (const v of VENTURES) {
        const n = await env.DB.prepare("SELECT COUNT(*) AS n FROM mem_facts WHERE deleted = 0 AND (',' || tags || ',') LIKE ?").bind(`%,${v.key},%`).first<{ n: number }>();
        lines.push(`${v.name}: ${n?.n ?? 0} note(s). Add one: /venture ${v.key} <note>`);
      }
      return lines.join("\n");
    }
  }
}

/** The laptop's sync: it pushes the facts and turns it changed, and pulls everything new from the cloud and from
 *  other devices. One request, key-protected. Cursors are server revisions, so there is no clock skew to worry about. */
async function onMemSync(req: Request, env: Env): Promise<Response> {
  await ensureSchema(env);
  const raw = await req.text();
  if (raw.length > 400_000) return json({ ok: false, description: "too large" }, 413);
  let p: any = {};
  try {
    p = JSON.parse(raw || "{}");
  } catch {
    return json({ ok: false, description: "bad json" }, 400);
  }
  const device = typeof p.device === "string" && /^[a-z0-9-]{1,20}$/.test(p.device) && p.device !== "cloud" ? p.device : "laptop";
  const rejected: Array<{ slug: string; why: string }> = [];
  for (const f of (Array.isArray(p.facts) ? p.facts : []).slice(0, MEM.pushFacts)) {
    const err = await putFact(env, f ?? {}, device);
    if (err) rejected.push({ slug: String(f?.slug ?? ""), why: err });
  }
  for (const t of (Array.isArray(p.turns) ? p.turns : []).slice(0, MEM.pushTurns)) await addTurn(env, device, String(t?.role), String(t?.text ?? ""));
  const sinceRev = Math.max(0, Number(p.rev) || 0);
  const factRows = await env.DB.prepare("SELECT slug, text, tags, deleted, rev FROM mem_facts WHERE rev > ? ORDER BY rev LIMIT ?").bind(sinceRev, MEM.pullMax).all<{ rev: number }>();
  const rev = factRows.results.length >= MEM.pullMax ? factRows.results[factRows.results.length - 1].rev : await currentRev(env);
  const sinceTurn = Math.max(0, Number(p.turn) || 0);
  const maxTurn = (await env.DB.prepare("SELECT COALESCE(MAX(id), 0) AS m FROM mem_turns").first<{ m: number }>())?.m ?? 0;
  let turnRows: Array<{ id: number; at: number; source: string; role: string; text: string }>;
  if (sinceTurn === 0) {
    // a fresh device gets the latest few turns, not a month of history
    turnRows = (await env.DB.prepare("SELECT id, at, source, role, text FROM mem_turns WHERE source != ? ORDER BY id DESC LIMIT ?").bind(device, MEM.firstPullTurns).all<any>()).results.reverse();
  } else {
    turnRows = (await env.DB.prepare("SELECT id, at, source, role, text FROM mem_turns WHERE id > ? AND source != ? ORDER BY id LIMIT ?").bind(sinceTurn, device, MEM.pullMax).all<any>()).results;
  }
  const full = turnRows.length >= MEM.pullMax;
  const turn = full ? turnRows[turnRows.length - 1].id : Math.max(sinceTurn, maxTurn);
  const more = factRows.results.length >= MEM.pullMax || full;
  return json({ ok: true, rev, turn, more, facts: factRows.results, turns: turnRows, rejected });
}

async function memoryHousekeeping(env: Env) {
  await ensureSchema(env);
  await env.DB.prepare("DELETE FROM mem_turns WHERE at < ?").bind(now() - Number(env.MEM_TURN_DAYS || MEM.turnDays) * 86400_000).run();
  await env.DB.prepare("DELETE FROM mem_turns WHERE id <= (SELECT COALESCE(MAX(id), 0) FROM mem_turns) - ?").bind(MEM.rowCap).run();
  await env.DB.prepare("DELETE FROM mem_facts WHERE deleted = 1 AND at < ?").bind(now() - 90 * 86400_000).run();
}

/** The cloud's own replies, kept for the laptop (delivered with its heartbeat) so its memory has no gaps. */
async function logCloudReply(env: Env, updateId: number, question: string, reply: string) {
  await env.DB.prepare("INSERT INTO edge_log (update_id, at, question, reply) VALUES (?, ?, ?, ?)").bind(updateId, now(), question.slice(0, 4000), reply.slice(0, 8000)).run();
}

/** Claim one queued update for the edge (atomic), answer or hold it, and mark it done only once the reply
 *  went out. A failed send puts it back in the queue; a handler killed mid-way is re-queued by the sweep. */
async function edgeHandle(env: Env, updateId: number, body: any) {
  const start = now();
  const claimed = await env.DB.prepare("UPDATE updates SET state = 'edge_working', received_at = ? WHERE update_id = ? AND state IN ('queued','cloud') RETURNING update_id").bind(start, updateId).first();
  if (!claimed) return; // the laptop took it, or another sweep did
  const inc = extractOwner(body, Number(env.TELEGRAM_USER_ID));
  if (!inc) return env.DB.prepare("UPDATE updates SET state = 'ignored' WHERE update_id = ?").bind(updateId).run();
  let sent = false;
  try {
    sent = await answer(env, updateId, inc, start, body);
  } finally {
    // cloud-only work (reminders, photos, PDFs...) is retried by the cloud, never handed to the laptop
    const next = sent ? "edge_done" : cloudRoute(inc) ? "cloud" : "queued";
    await env.DB.prepare("UPDATE updates SET state = ? WHERE update_id = ? AND state = 'edge_working'").bind(next, updateId).run();
  }
}

/** true once a reply reached Telegram (a held message counts: its notice went out and it waits for the laptop). */
async function answer(env: Env, updateId: number, inc: Incoming, start: number, body?: any): Promise<boolean> {
  const cr = cloudRoute(inc);
  if (cr) {
    const ok = async (question: string, text: string) => {
      const sent = await tgSend(env, text);
      if (sent) await logCloudReply(env, updateId, question, text.slice(0, 1500));
      return sent;
    };
    if (cr.kind === "cloud") return ok(inc.text, await cloudCommand(env, cr.cmd, inc));
    const f = fileOf(body);
    const what = cr.kind === "photo" ? "a photo" : `a file (${f?.name ?? "document"})`;
    const text = await fileAnswer(env, cr.kind, f, inc.text, start);
    // the file's words stay in the cloud: the laptop only learns that a file was asked about
    return ok(`(sent ${what}) ${inc.text}`.trim(), text);
  }
  const r = route(inc);
  const hold = async () => {
    await env.DB.prepare("UPDATE updates SET state = 'held' WHERE update_id = ?").bind(updateId).run();
    const notice = heldText(await heldCount(env), inc);
    if (inc.callback) await tgAnswerCallback(env, inc.callback, "Queued for the laptop");
    await tgSend(env, notice);
    return false; // stays 'held' (the final update only touches 'edge_working'); the laptop gets the message itself
  };
  const reply = async (question: string, text: string) => {
    const ok = await tgSend(env, text);
    if (ok) await logCloudReply(env, updateId, question, text);
    return ok;
  };
  switch (r.kind) {
    case "ignore_forward":
      // the forwarded words are someone else's: not logged, not passed on
      return reply("(a forwarded message)", FORWARD_REFUSAL);
    case "status":
      return reply(inc.text, statusText(await lastSeen(env), now(), timeoutMs(env), await heldCount(env), await brainSeen(env)));
    case "help":
      return reply(inc.text, HELP_TEXT + CLOUD_HELP);
    case "hold":
      return hold();
    case "mem":
      return reply(inc.text, await memoryCommand(env, r.cmd));
    case "chat":
      try {
        const ctx = await memoryContext(env, inc.text);
        const out = await askLLM(env, buildMessages(edgeSystem(inc.text, ctx.facts), ctx.turns, inc.text), start);
        if (isHoldReply(out)) {
          console.log("model chose HOLD");
          return hold();
        }
        const sent = await reply(inc.edited ? `(edited) ${inc.text}` : inc.text, `☁️ ${out}`);
        if (sent) {
          // both sides remember this exchange: the laptop pulls it with its next sync
          await addTurn(env, "cloud", "user", inc.text);
          await addTurn(env, "cloud", "assistant", out);
        }
        return sent;
      } catch (e) {
        console.log("no cloud answer:", String(e));
        return hold(); // nothing could answer in time: keep it for the laptop instead of losing it
      }
  }
}

// ---------- cloud-only features: reminders, calendar, brief, alerts, /find, voice, photos, documents ----------

const tzOff = (env: Env) => tzOffsetMinutes(env.TZ_OFFSET);
const flag = async (env: Env, k: string, dflt: boolean) => {
  const v = await kvGet(env, k);
  return v === null ? dflt : v === "1";
};

/** A file the owner sent, from Telegram (getFile then download). Refuses files over `max` bytes. */
async function tgFile(env: Env, f: FileRef, max: number): Promise<Uint8Array> {
  if (f.size && f.size > max) throw new Error(`the file is too big (${Math.round(f.size / 1e6)} MB; the limit is ${Math.round(max / 1e6)} MB)`);
  const meta: any = await (await tgCall(env, "getFile", { file_id: f.id })).json();
  const path = meta?.result?.file_path;
  if (typeof path !== "string" || path.includes("..")) throw new Error("Telegram did not give the file");
  const r = await fetch(`${env.TELEGRAM_API_BASE || "https://api.telegram.org"}/file/bot${env.TELEGRAM_BOT_TOKEN}/${path}`);
  if (!r.ok) throw new Error(`download failed (HTTP ${r.status})`);
  const bytes = new Uint8Array(await r.arrayBuffer());
  if (bytes.length > max) throw new Error("the file is too big");
  return bytes;
}

/** Voice note -> text with Workers AI Whisper. */
async function transcribe(env: Env, bytes: Uint8Array): Promise<string> {
  const out: any = await withTimeout(
    env.AI!.run((env.WHISPER_MODEL || "@cf/openai/whisper-large-v3-turbo") as any, { audio: toBase64(bytes) } as any) as Promise<unknown>,
    20_000,
  );
  const t = typeof out?.text === "string" ? out.text : "";
  return t.replace(/\s+/g, " ").trim();
}

/** Type out a voice note, then treat it exactly like a typed message (laptop first, the cloud when it is off).
 *  The owner sees what was heard, so a mishearing is caught before anything acts on it. */
async function enrichSpeech(env: Env, updateId: number, body: any) {
  let next = body;
  try {
    const f = fileOf(body);
    if (!f) throw new Error("no file");
    const text = await transcribe(env, await tgFile(env, f, MAX_VOICE_BYTES));
    if (!text) throw new Error("nothing heard");
    next = withTranscript(body, text);
    await tgSend(env, `🎤 I heard: "${text.slice(0, 600)}${text.length > 600 ? "…" : ""}"`);
  } catch (e) {
    console.log("transcription failed", String(e));
  }
  const done = await env.DB.prepare("UPDATE updates SET body = ?, state = 'queued', received_at = ? WHERE update_id = ? AND state = 'enriching' RETURNING update_id")
    .bind(JSON.stringify(next), now(), updateId)
    .first();
  if (done && !(await isOnline(env))) await edgeHandle(env, updateId, next);
}

/** Workers AI document/image reader (PDF, Office, images...) -> plain text. */
async function toText(env: Env, name: string, mime: string, bytes: Uint8Array): Promise<string> {
  const ai: any = env.AI;
  if (!ai?.toMarkdown) throw new Error("document reading is not available here");
  const res: any = await withTimeout(ai.toMarkdown({ name, blob: new Blob([bytes], { type: mime }) }) as Promise<unknown>, 20_000);
  const one = Array.isArray(res) ? res[0] : res;
  if (!one || one.format === "error") throw new Error(one?.error || "could not read the file");
  return String(one.data ?? "");
}

/** The primary model (Gemini) looks at the picture itself; without it, Workers AI describes it in words first. */
async function askAboutPhoto(env: Env, question: string, bytes: Uint8Array, start: number): Promise<string> {
  if (env.LLM_BASE_URL && env.LLM_API_KEY && env.LLM_MODEL) {
    try {
      const r = await fetch(`${env.LLM_BASE_URL.replace(/\/$/, "")}/chat/completions`, {
        method: "POST",
        headers: { "content-type": "application/json", authorization: `Bearer ${env.LLM_API_KEY}` },
        body: JSON.stringify({
          model: env.LLM_MODEL,
          messages: [
            { role: "system", content: FILE_SYSTEM },
            { role: "user", content: [{ type: "text", text: question }, { type: "image_url", image_url: { url: `data:image/jpeg;base64,${toBase64(bytes)}` } }] },
          ],
        }),
        signal: AbortSignal.timeout(Math.max(3_000, remaining(start, ANSWER_BUDGET_MS, now()) - FALLBACK_RESERVE_MS)),
      });
      if (r.ok) {
        const j: any = await r.json();
        const c = j?.choices?.[0]?.message?.content;
        if (typeof c === "string" && c.trim()) return c.trim();
      } else console.log("vision HTTP", r.status, (await r.text()).slice(0, 200));
    } catch (e) {
      console.log("vision error", String(e));
    }
  }
  const described = clipDoc(await toText(env, "photo.jpg", "image/jpeg", bytes)).text;
  return askLLM(env, [{ role: "system", content: FILE_SYSTEM }, { role: "user", content: `Description of the picture (made by a vision model):\n<<<\n${described}\n>>>\n\nQuestion: ${question}` }], start);
}

/** Answer the owner's question about a photo or document he sent. Errors become a plain sentence. */
async function fileAnswer(env: Env, kind: "photo" | "doc", f: FileRef | null, caption: string, start: number): Promise<string> {
  try {
    if (!f) throw new Error("no file in the message");
    if (kind === "photo") {
      const bytes = await tgFile(env, f, MAX_PHOTO_BYTES);
      return `🖼 ${await askAboutPhoto(env, caption.trim() || PHOTO_DEFAULT_Q, bytes, start)}`;
    }
    const bytes = await tgFile(env, f, MAX_DOC_BYTES);
    const raw = isPlainTextFile(f) ? new TextDecoder().decode(bytes) : await toText(env, f.name, f.mime, bytes);
    const doc = clipDoc(redactSecrets(raw, secretsOf(env)));
    if (!doc.text) throw new Error("the file has no readable text (a scanned PDF? send it as a photo instead)");
    const q = caption.trim() || DOC_DEFAULT_Q;
    const out = await askLLM(env, [{ role: "system", content: FILE_SYSTEM }, { role: "user", content: `File: ${f.name}\n<<<\n${doc.text}\n>>>\n\nQuestion: ${q}` }], start);
    return `📄 ${out}${doc.clipped ? "\n\n(It is a long file: I read the first part only.)" : ""}`;
  } catch (e) {
    return `I couldn't read that ${kind === "photo" ? "photo" : "file"}: ${String((e as Error)?.message ?? e).slice(0, 200)}.`;
  }
}

async function calendarEvents(env: Env) {
  const url = env.CALENDAR_ICS_URL;
  if (!url || !/^https:\/\//i.test(url)) return null;
  const r = await fetch(url, { cf: { cacheTtl: 300 } } as any);
  if (!r.ok) throw new Error(`the calendar link answered HTTP ${r.status}`);
  const text = await r.text();
  return parseIcs(text.slice(0, 5_000_000), tzOff(env));
}

async function agenda(env: Env, from: number, days: number): Promise<string | null> {
  const ev = await calendarEvents(env);
  if (!ev) return null;
  return agendaText(eventsBetween(ev, from, from + days * 86_400_000, tzOff(env)), from, days, tzOff(env));
}

async function remindersList(env: Env): Promise<string> {
  const rows = await env.DB.prepare("SELECT id, due, text, repeat FROM reminders WHERE done = 0 ORDER BY due LIMIT 30").all<{ id: number; due: number; text: string; repeat: string | null }>();
  if (!rows.results.length) return "No reminders set. " + REMIND_USAGE.split("\n")[0];
  const off = tzOff(env);
  return ["⏰ Your reminders:", ...rows.results.map((r) => `#${r.id} ${fmtWhen(r.due, now(), off)} ${r.text}${r.repeat ? ` (every ${r.repeat})` : ""}`), "", "/unremind <number> removes one."].join("\n");
}

async function findText(env: Env, q: string): Promise<string> {
  const terms = findTerms(q);
  if (!terms.length) return FIND_USAGE;
  const where = (col: string) => terms.map(() => `LOWER(${col}) LIKE ? ESCAPE '\\'`).join(" AND ");
  const binds = terms.map((t) => `%${t}%`);
  const hits: Array<{ at: number; label: string; text: string }> = [];
  const facts = await env.DB.prepare(`SELECT slug, text, at FROM mem_facts WHERE deleted = 0 AND ${where("slug || ' ' || text")} ORDER BY at DESC LIMIT 5`).bind(...binds).all<{ slug: string; text: string; at: number }>();
  for (const f of facts.results) hits.push({ at: f.at, label: `🧠 ${f.slug}`, text: f.text });
  const turns = await env.DB.prepare(`SELECT role, text, at FROM mem_turns WHERE ${where("text")} ORDER BY id DESC LIMIT 6`).bind(...binds).all<{ role: string; text: string; at: number }>();
  for (const t of turns.results) hits.push({ at: t.at, label: t.role === "user" ? "💬 you" : "💬 me", text: t.text });
  const log = await env.DB.prepare(`SELECT question, reply, at FROM edge_log WHERE ${where("question || ' ' || reply")} ORDER BY id DESC LIMIT 4`).bind(...binds).all<{ question: string; reply: string; at: number }>();
  for (const l of log.results) hits.push({ at: l.at, label: "☁️ cloud chat", text: `${l.question} → ${l.reply}` });
  if (!hits.length) return `Nothing found for "${q.trim()}" in your notes or past chats.`;
  const seen = new Set<string>();
  const off = tzOff(env);
  const lines = hits
    .sort((a, b) => b.at - a.at)
    .filter((h) => !seen.has(h.text) && seen.add(h.text))
    .slice(0, 8)
    .map((h) => `${h.label}, ${fmtDay(h.at, off)}: ${snippet(h.text, terms)}`);
  return [`🔎 "${q.trim()}":`, ...lines].join("\n");
}

async function sendBrief(env: Env): Promise<boolean> {
  const off = tzOff(env);
  const t = now();
  const from = localMidnight(t, off);
  let cal: string | null;
  try {
    cal = await agenda(env, from, 1);
  } catch (e) {
    cal = `Could not read the calendar: ${String((e as Error)?.message ?? e).slice(0, 120)}`;
  }
  const rem = await env.DB.prepare("SELECT due, text FROM reminders WHERE done = 0 AND due >= ? AND due < ? ORDER BY due LIMIT 10").bind(from, from + 86_400_000).all<{ due: number; text: string }>();
  const status = statusText(await lastSeen(env), t, timeoutMs(env), 0, await brainSeen(env)).split("\n")[0];
  return tgSend(env, briefText({ now: t, off, agenda: cal, reminders: rem.results, laptopLine: status.replace(/^\S+\s/, ""), waiting: await heldCount(env) }));
}

/** /remind, /reminders, /unremind, /today, /tomorrow, /week, /brief, /alerts, /find. */
async function cloudCommand(env: Env, cmd: CloudCmd, inc: Incoming): Promise<string> {
  await ensureSchema(env);
  const off = tzOff(env);
  switch (cmd.op) {
    case "remind": {
      if (inc.edited) return "Edits don't change reminders. Use /reminders and /unremind, then /remind again.";
      if (!cmd.arg) return REMIND_USAGE;
      const w = parseWhen(cmd.arg, now(), off);
      if ("error" in w) return w.error;
      const text = redactSecrets(cleanText(w.rest, 500), secretsOf(env));
      const n = await env.DB.prepare("SELECT COUNT(*) AS n FROM reminders WHERE done = 0").first<{ n: number }>();
      if ((n?.n ?? 0) >= 100) return "You have 100 reminders waiting; remove some with /unremind first.";
      const row = await env.DB.prepare("INSERT INTO reminders (due, text, repeat, created) VALUES (?, ?, ?, ?) RETURNING id").bind(w.due, text, w.repeat, now()).first<{ id: number }>();
      return `⏰ Got it (#${row?.id}): ${fmtWhen(w.due, now(), off)}${w.repeat ? `, then every ${w.repeat}` : ""}, "${text}". It goes off even when the laptop is off.`;
    }
    case "reminders":
      return remindersList(env);
    case "unremind": {
      if (cmd.id === null) return "Which one? /reminders shows the numbers, then /unremind <number>.";
      const r = await env.DB.prepare("UPDATE reminders SET done = 1 WHERE id = ? AND done = 0 RETURNING text").bind(cmd.id).first<{ text: string }>();
      return r ? `🗑 Removed #${cmd.id}: "${r.text}"` : `No reminder #${cmd.id} waiting (see /reminders).`;
    }
    case "agenda": {
      const start = localMidnight(now(), off) + (cmd.from === "tomorrow" ? 86_400_000 : 0);
      try {
        const a = await agenda(env, start, cmd.days);
        if (a === null) return CALENDAR_SETUP;
        const head = cmd.days > 1 ? "📅 The next 7 days" : `📅 ${cmd.from === "tomorrow" ? "Tomorrow" : "Today"}, ${fmtDay(start, off)}`;
        return `${head}\n${a}`;
      } catch (e) {
        return `Could not read your calendar: ${String((e as Error)?.message ?? e).slice(0, 160)}.`;
      }
    }
    case "brief": {
      if (cmd.arg === "now") {
        await sendBrief(env);
        return "That was today's brief. It also comes by itself every morning.";
      }
      const want = onOff(cmd.arg, true);
      const hour = Number(env.BRIEF_HOUR || BRIEF_HOUR_DEFAULT);
      if (want === "show") return `Morning brief is ${(await flag(env, "brief_on", true)) ? "on" : "off"}: calendar, reminders and laptop status at ${hour}:00 each day. /brief on, /brief off or /brief now.`;
      await kvSet(env, "brief_on", want ? "1" : "0");
      return want ? `☀️ Morning brief on: every day at ${hour}:00.` : "Morning brief off. /brief now still shows it.";
    }
    case "alerts": {
      const want = onOff(cmd.arg, true);
      if (want === "show") return `Laptop alerts are ${(await flag(env, "alerts_on", true)) ? "on" : "off"}: a message after ${ALERT_AFTER_MS / 60000} min offline and when it is back (quiet 23:00 to 08:00). /alerts on or /alerts off.`;
      await kvSet(env, "alerts_on", want ? "1" : "0");
      return want ? "🔔 Laptop alerts on." : "🔕 Laptop alerts off.";
    }
    case "find":
      return findText(env, cmd.q);
  }
}

/** Every minute: send reminders that are due (laptop on or off). Each is claimed before it is sent, so two
 *  overlapping sweeps never send it twice. */
async function fireReminders(env: Env) {
  await ensureSchema(env);
  const due = await env.DB.prepare("SELECT id, due, text, repeat FROM reminders WHERE done = 0 AND due <= ? ORDER BY due LIMIT 20").bind(now()).all<{ id: number; due: number; text: string; repeat: string | null }>();
  for (const r of due.results) {
    const next = nextRepeat(r.due, (r.repeat as any) ?? null, now());
    const claim = next
      ? await env.DB.prepare("UPDATE reminders SET due = ? WHERE id = ? AND due = ? AND done = 0 RETURNING id").bind(next, r.id, r.due).first()
      : await env.DB.prepare("UPDATE reminders SET done = 1 WHERE id = ? AND done = 0 RETURNING id").bind(r.id).first();
    if (!claim) continue;
    const late = now() - r.due > 10 * 60_000 ? ` (due ${fmtWhen(r.due, now(), tzOff(env))})` : "";
    await tgSend(env, `⏰ Reminder: ${r.text}${late}`);
  }
  await env.DB.prepare("DELETE FROM reminders WHERE done = 1 AND due < ?").bind(now() - 30 * 86_400_000).run();
}

async function morningBrief(env: Env) {
  const off = tzOff(env);
  const hour = Number(env.BRIEF_HOUR || BRIEF_HOUR_DEFAULT);
  if (!briefDue(now(), off, hour, await kvGet(env, "brief_date"), await flag(env, "brief_on", true))) return;
  await kvSet(env, "brief_date", localDateKey(now(), off)); // claimed first: never twice in a day
  await sendBrief(env);
}

async function laptopAlerts(env: Env) {
  const alerted = (await kvGet(env, "down_alerted")) === "1";
  const step = alertStep({ on: await flag(env, "alerts_on", true), online: await isOnline(env), lastSeen: await lastSeen(env), alerted, now: now(), off: tzOff(env) });
  if (step.alerted !== alerted) await kvSet(env, "down_alerted", step.alerted ? "1" : "0");
  if (step.send) await tgSend(env, step.send);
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
  const inc = extractOwner(u, Number(env.TELEGRAM_USER_ID));
  // voice notes are typed out first ('enriching' is invisible to the laptop); cloud-only commands, photos and
  // documents are answered here whether or not the laptop is on ('cloud' is invisible to the laptop too)
  const speech = isSpeech(inc) && !!env.AI;
  const cloud = !!inc && !speech && !!cloudRoute(inc);
  const state = !inc ? "ignored" : speech ? "enriching" : cloud ? "cloud" : "queued";
  const ins = await env.DB.prepare("INSERT OR IGNORE INTO updates (update_id, body, state, received_at) VALUES (?, ?, ?, ?)")
    .bind(u.update_id, JSON.stringify(u), state, now())
    .run();
  if (!ins.meta?.changes && (speech || cloud)) return new Response("ok"); // Telegram redelivered it
  if (speech) {
    ctx.waitUntil(enrichSpeech(env, u.update_id, u));
  } else if (cloud) {
    ctx.waitUntil(edgeHandle(env, u.update_id, u));
  } else if (inc && (inc.forwarded || !(await isOnline(env)))) {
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
  // once per poll (not every loop turn): ~1 write per 25 s instead of one every 2.5 s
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
    await sleep(2500);
  }
}

/** The brain's heartbeat (sent by zerobrain itself, not its poller). Answers with the cloud replies after `after`. */
async function onHeartbeat(req: Request, env: Env): Promise<Response> {
  let p: any = {};
  try {
    p = await req.json();
  } catch {
    p = {};
  }
  await kvSet(env, "brain_seen", String(now()));
  const after = Number(p.after ?? 0) || 0;
  const rows = await env.DB.prepare("SELECT id, update_id, at, question, reply FROM edge_log WHERE id > ? ORDER BY id LIMIT 50").bind(after).all();
  return json({ ok: true, log: rows.results });
}

/** Make sure Telegram sends every update type the edge handles (edits and button presses too). Runs from the
 *  sweep, so the webhook secret never leaves the Worker; a no-op once the stored setting matches. */
async function ensureWebhookUpdates(env: Env) {
  const want = ALLOWED_UPDATES.join(",");
  if ((await kvGet(env, "webhook_updates")) === want) return;
  const info: any = await (await fetch(tgUrl(env, "getWebhookInfo"))).json();
  const url = info?.result?.url;
  if (typeof url !== "string" || !url.endsWith("/tg/webhook")) return; // not our webhook: leave it alone
  const have = (info.result.allowed_updates || ["message"]).join(",");
  if (have !== want) {
    const r: any = await (await tgCall(env, "setWebhook", { url, secret_token: env.WEBHOOK_SECRET, allowed_updates: ALLOWED_UPDATES })).json();
    if (!r?.ok) return console.log("setWebhook failed", JSON.stringify(r).slice(0, 200));
    console.log("webhook now delivers", want);
  }
  await kvSet(env, "webhook_updates", want);
}

/** Every minute: messages the laptop stopped collecting (it went off mid-way) are handled in the cloud. */
async function sweep(env: Env) {
  await kvSet(env, "sweep_at", String(now()));
  // housekeeping runs whether or not the laptop is online
  // a background answer that was cut off (Worker stopped) goes back to the queue (the laptop or the cloud takes it)
  const stale = await env.DB.prepare("SELECT update_id, body FROM updates WHERE state = 'edge_working' AND received_at < ? LIMIT 50").bind(now() - 120_000).all<{ update_id: number; body: string }>();
  for (const r of stale.results) {
    const inc = extractOwner(JSON.parse(r.body), Number(env.TELEGRAM_USER_ID));
    await env.DB.prepare("UPDATE updates SET state = ? WHERE update_id = ? AND state = 'edge_working'").bind(inc && cloudRoute(inc) ? "cloud" : "queued", r.update_id).run();
  }
  // a voice note whose transcription was cut off goes on as it came (the laptop or the cloud says it can't hear it)
  await env.DB.prepare("UPDATE updates SET state = 'queued' WHERE state = 'enriching' AND received_at < ?").bind(now() - 120_000).run();
  // cloud-only work that failed: retried for 10 minutes, then dropped
  await env.DB.prepare("UPDATE updates SET state = 'ignored' WHERE state = 'cloud' AND received_at < ?").bind(now() - 600_000).run();
  const retry = await env.DB.prepare("SELECT update_id, body FROM updates WHERE state = 'cloud' AND received_at < ? ORDER BY update_id LIMIT 3").bind(now() - 60_000).all<{ update_id: number; body: string }>();
  for (const r of retry.results) await edgeHandle(env, r.update_id, JSON.parse(r.body));
  for (const [name, job] of [["reminders", fireReminders], ["brief", morningBrief], ["alerts", laptopAlerts]] as const) {
    try {
      await job(env);
    } catch (e) {
      console.log(`${name} failed`, String(e));
    }
  }
  await env.DB.prepare("DELETE FROM updates WHERE state IN ('delivered','edge_done','ignored') AND received_at < ?").bind(now() - 7 * 86400_000).run();
  await env.DB.prepare("DELETE FROM edge_log WHERE at < ?").bind(now() - 30 * 86400_000).run();
  try {
    await memoryHousekeeping(env);
  } catch (e) {
    console.log("memory housekeeping failed", String(e));
  }
  try {
    await ensureWebhookUpdates(env);
  } catch (e) {
    console.log("webhook check failed", String(e));
  }
  if (await isOnline(env)) return;
  // Handed out to a laptop that then went quiet without confirming: the cloud answers it instead. A brain that is
  // still beating is merely busy with it (e.g. a local model loading): it gets the 10-minute grace. A brain that
  // stopped beating gets none beyond the normal sweep delay.
  const brain = await brainSeen(env);
  const beating = brain !== undefined && brain !== null && now() - brain < timeoutMs(env);
  const graceS = brain === undefined || beating ? Number(env.HANDED_GRACE_S || 600) : Number(env.SWEEP_AFTER_S || 60);
  await env.DB.prepare("UPDATE updates SET state = 'queued' WHERE state = 'handed' AND received_at < ?").bind(now() - graceS * 1000).run();
  const cutoff = now() - Number(env.SWEEP_AFTER_S || 60) * 1000;
  const rows = await env.DB.prepare("SELECT update_id, body FROM updates WHERE state = 'queued' AND received_at < ? ORDER BY update_id LIMIT 5").bind(cutoff).all<{ update_id: number; body: string }>();
  for (const r of rows.results) await edgeHandle(env, r.update_id, JSON.parse(r.body));
}

export default {
  async fetch(req: Request, rawEnv: Env, ctx: ExecutionContext): Promise<Response> {
    const env = cleanEnv(rawEnv);
    const url = new URL(req.url);
    if (url.pathname === "/tg/webhook" && req.method === "POST") return onWebhook(req, env, ctx);
    if (url.pathname === "/edge/getUpdates") return keyOk(req, env) ? onGetUpdates(req, env, url) : unauthorized();
    if (url.pathname === "/edge/mem/sync" && req.method === "POST") return keyOk(req, env) ? onMemSync(req, env) : unauthorized();
    if (url.pathname === "/edge/heartbeat" && req.method === "POST") return keyOk(req, env) ? onHeartbeat(req, env) : unauthorized();
    if (url.pathname === "/health") {
      if (!keyOk(req, env)) return unauthorized();
      const seen = await lastSeen(env);
      const brain = await brainSeen(env);
      return json({
        ok: true,
        laptop_online: laptopOnline(seen, now(), timeoutMs(env), brain),
        laptop_seen_ms: seen,
        brain_seen_ms: brain ?? null,
        sweep_at_ms: await kvNum(env, "sweep_at"),
        waiting: await heldCount(env),
      });
    }
    return new Response("not found", { status: 404 });
  },
  async scheduled(_e: ScheduledController, env: Env, ctx: ExecutionContext) {
    ctx.waitUntil(sweep(cleanEnv(env)));
  },
} satisfies ExportedHandler<Env>;
