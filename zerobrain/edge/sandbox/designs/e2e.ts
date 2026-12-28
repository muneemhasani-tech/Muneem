// SANDBOX end-to-end check of the design hand-over (28 Dec 2026): the whole cloud Worker runs in Node with a SQLite
// stand-in for D1, an in-memory media store, and stand-ins for Telegram and Instagram. It takes the JPEGs the
// laptop drew (ZB_DESIGNS folder), sends them the way the laptop does, taps through the post buttons as he would,
// and proves: nothing is sent to Instagram before ✅ Approve, and after it the carousel goes out in slide order.
// Run: ZB_DESIGNS=/path/to/jpgs node sandbox/designs/run.mjs
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "../../test/d1";

export async function e2e() {
  const worker = (await import("../../src/index")).default as any;
  const DB = d1();
  DB.raw.exec(readFileSync(join(process.env.ZB_EDGE ?? ".", "schema.sql"), "utf8"));
  const store = new Map<string, ArrayBuffer>();
  const MEDIA_KV = {
    put: async (k: string, v: ArrayBuffer) => void store.set(k, v),
    getWithMetadata: async (k: string) => ({ value: store.get(k) ?? null, metadata: { ct: "image/jpeg" } }),
    delete: async (k: string) => void store.delete(k),
  };
  const tg: Array<{ method: string; body: any }> = [];
  const ig: Array<{ url: string; body: string }> = [];
  (globalThis as any).fetch = async (url: string, init: any = {}) => {
    const u = String(url);
    if (u.startsWith("http://tg.test/")) {
      const method = u.split("/").pop()!;
      tg.push({ method, body: init.body ? JSON.parse(init.body) : {} });
      return new Response(JSON.stringify({ ok: true, result: { message_id: tg.length } }), { status: 200 });
    }
    if (u.startsWith("https://graph.")) {
      ig.push({ url: u, body: String(init.body ?? "") });
      if (u.includes("content_publishing_limit")) return new Response(JSON.stringify({ data: [{ quota_usage: 0, config: { quota_total: 100 } }] }), { status: 200 });
      return new Response(JSON.stringify({ id: `C${ig.length}`, status_code: "IN_PROGRESS" }), { status: 200 });
    }
    return new Response("{}", { status: 200 });
  };
  const env: any = {
    DB, MEDIA_KV, TELEGRAM_API_BASE: "http://tg.test", TELEGRAM_BOT_TOKEN: "1:T", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s",
    EDGE_KEY: "k".repeat(20), PUBLIC_URL: "https://zb.example.workers.dev", IG_ACCESS_TOKEN: "IGTOKEN_x", IG_USER_ID: "1789",
    LLM_BASE_URL: "http://llm.test", LLM_API_KEY: "x", LLM_MODEL: "m", BRIEF_HOUR: "99", LEARN_HOUR: "99", TZ_OFFSET: "+06:00",
  };
  const ctx = () => { const w: Promise<unknown>[] = []; return { w, c: { waitUntil: (p: Promise<unknown>) => w.push(p), passThroughOnException() {} } }; };
  const call = async (path: string, init: RequestInit) => { const { w, c } = ctx(); const r = await worker.fetch(new Request(`https://zb.example.workers.dev${path}`, init), env, c); await Promise.all(w); return r; };
  const edge = (path: string, body: BodyInit, type: string, key = env.EDGE_KEY) => call(path, { method: "POST", headers: { "x-edge-key": key, "content-type": type }, body });
  let uid = 100;
  const tap = (data: string) => call("/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify({ update_id: uid++, callback_query: { id: `q${uid}`, from: { id: 42 }, message: { message_id: 5, chat: { id: 42, type: "private" } }, data } }) });
  const cron = async () => { const { w, c } = ctx(); await worker.scheduled({ cron: "* * * * *", scheduledTime: Date.now() }, env, c); await Promise.all(w); };
  const out: string[] = [];
  const check = (ok: boolean, what: string) => { out.push(`${ok ? "PASS" : "FAIL"}  ${what}`); if (!ok) process.exitCode = 1; };

  // 0. the Worker refuses a caller without the laptop's key
  check((await edge("/edge/post/media", new Uint8Array([0xff, 0xd8]), "image/jpeg", "wrong-key-wrong-key")).status === 401, "a wrong key is refused");
  // 1. the laptop sends each design, then opens the post buttons
  const dir = process.env.ZB_DESIGNS!;
  const files = readdirSync(dir).filter((f) => /^\d\d\.jpg$/.test(f)).sort();
  const keys: string[] = [];
  for (const f of files) {
    const r = (await (await edge("/edge/post/media", readFileSync(join(dir, f)), "image/jpeg")).json()) as any;
    keys.push(r.key);
  }
  check(keys.length === files.length && keys.every((k) => /^[A-Za-z0-9_-]{32}$/.test(k)), `${files.length} designs kept, each with a random key`);
  const png = (await (await edge("/edge/post/media", new Uint8Array([0x89, 0x50, 0x4e, 0x47]), "image/png")).json()) as any;
  check(png.ok === false, "a PNG is refused (Instagram takes JPEG only)");
  const caption = "Five papers protect your money when you buy a flat in Dhaka.\nQuestions? Message MRA or visit mrarealestatebd.com";
  const st = (await (await edge("/edge/post/start", JSON.stringify({ keys, text: caption }), "application/json")).json()) as any;
  const screen = tg.at(-1)!;
  check(st.ok === true && screen.body.text.includes(`these ${keys.length} slides (one carousel post)`), "the post buttons open for the carousel");
  check(!/YouTube|TikTok/.test(JSON.stringify(screen.body.reply_markup)), "video-only platforms get no button");
  // 2. he taps Instagram, Next, "Use my text as it is", "Today 8 PM"
  await tap("t:w:p:2");
  await tap("t:w:c:2");
  await tap("t:w:n:2:m");
  const before = tg.length;
  await tap("t:w:g:2:m:0"); // "Now": the card still waits for Approve
  const card = tg.slice(before).find((m) => m.method === "sendMessage" && /#\d+ .* on Instagram/.test(m.body.text ?? ""));
  check(!!card && card.body.text.includes(`${keys.length} items`) && card.body.text.includes("Nothing goes out until you tap ✅ Approve."), "a post card is made, waiting for ✅ Approve");
  // 3. not approved: a minute passes, nothing goes to Instagram
  await cron();
  check(ig.filter((c) => !c.url.includes("content_publishing_limit")).length === 0, "before ✅ Approve, nothing is sent to Instagram");
  // 4. he taps ✅ Approve, the next minute the carousel goes out in slide order with the Worker's own media links
  const id = card!.body.text.match(/#(\d+) /)![1];
  await tap(`c:/queue ok ${id}`);
  await cron();
  const items = ig.filter((c) => c.url.endsWith("/1789/media") && c.body.includes("is_carousel_item")).map((c) => JSON.parse(c.body).image_url);
  check(JSON.stringify(items) === JSON.stringify(keys.map((k) => `https://zb.example.workers.dev/m/${k}`)), `after ✅ Approve, ${items.length} slides go to Instagram in order`);
  const parent = ig.find((c) => c.body.includes("CAROUSEL"));
  check(!!parent && JSON.parse(parent.body).caption === caption, "the carousel carries his post text as it is");
  // 5. Instagram can fetch each slide from the Worker; the bot's token never appears in anything sent to Instagram
  const first = await call(`/m/${keys[0]}`, { method: "GET" });
  check(first.status === 200 && first.headers.get("content-type") === "image/jpeg", "the media link serves the JPEG");
  check(!ig.some((c) => (c.url + c.body).includes("1:T")), "the Telegram bot token is never sent to Instagram");
  return out;
}
