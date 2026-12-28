// SANDBOX speed check: runs the whole cloud Worker in Node on a realistic message mix (the stress test's mix plus
// menu taps, a loan sum, a cost question, a photo and the minute-by-minute cron) with stand-ins for Telegram and
// the AI models, and reports for each kind of message: time per message, database queries and outside calls.
// Real D1 is a network call (a few ms each) and the free plan allows 50 queries per request, so the query count
// matters as much as CPU time. Run: node sandbox/speed/run.mjs [rounds]
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "../../test/d1";

export async function bench(rounds: number) {
  const worker = (await import("../../src/index")).default as any;
  const DB = d1();
  DB.raw.exec(readFileSync(join(process.env.ZB_EDGE ?? ".", "schema.sql"), "utf8"));
  // count every query, through prepare() and batch()
  let queries = 0;
  const sqlLog: string[] = [];
  const prep = DB.prepare.bind(DB);
  DB.prepare = (sql: string) => {
    const s = prep(sql);
    const wrap = (st: any): any => ({
      bind: (...a: unknown[]) => wrap(st.bind(...a)),
      first: (...a: unknown[]) => { queries++; sqlLog.push(sql.includes('FROM kv WHERE k = ?') ? `${sql} [${String((st as any).args?.[0] ?? '')}]` : sql); return st.first(...a); },
      all: (...a: unknown[]) => { queries++; sqlLog.push(sql); return st.all(...a); },
      run: (...a: unknown[]) => { queries++; sqlLog.push(sql); return st.run(...a); },
      raw: (...a: unknown[]) => { queries++; sqlLog.push(sql); return st.raw?.(...a); },
      _inner: st,
    });
    return wrap(s);
  };
  if (DB.batch) {
    const b = DB.batch.bind(DB);
    DB.batch = (list: any[]) => { queries += list.length; sqlLog.push(`BATCH x${list.length}`); return b(list.map((x) => x._inner ?? x)); };
  }
  let calls = 0;
  const llm = (u: string) => u.includes("/llm/") || u.includes("/zai/");
  (globalThis as any).fetch = async (url: string, init: any) => {
    calls++;
    const u = String(url);
    if (llm(u)) {
      const j = init?.body ? JSON.parse(init.body) : {};
      const c = j.messages?.at(-1)?.content;
      return new Response(JSON.stringify({ choices: [{ message: { content: `An answer to: ${typeof c === "string" ? c.slice(0, 80) : "?"}` } }], usage: { prompt_tokens: 900, completion_tokens: 120 } }), { status: 200 });
    }
    if (u.includes("/getFile")) return new Response(JSON.stringify({ ok: true, result: { file_path: "files/p.jpg" } }), { status: 200 });
    if (u.includes("/file/bot")) return new Response(new Uint8Array([0xff, 0xd8, 0xff, 1, 2, 3]), { status: 200 });
    return new Response(JSON.stringify({ ok: true, result: { message_id: 77 } }), { status: 200 });
  };
  const env: any = {
    DB, TELEGRAM_API_BASE: "http://127.0.0.1:8799", LLM_BASE_URL: "http://127.0.0.1:8799/llm", LLM_MODEL: "mock", LLM_API_KEY: "k",
    BACKUP_LLM_BASE_URL: "http://127.0.0.1:8799/zai", BACKUP_LLM_API_KEY: "z", TELEGRAM_BOT_TOKEN: "1:T", TELEGRAM_USER_ID: "42",
    WEBHOOK_SECRET: "s", EDGE_KEY: "k", BRIEF_HOUR: "99", LEARN_HOUR: "99", LAPTOP_TIMEOUT_S: "5",
  };
  const ctx = () => { const waits: Promise<unknown>[] = []; return { waits, c: { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } }; };
  let id = 1;
  const chat = { id: 42, type: "private" };
  const hook = async (body: object) => {
    const { waits, c } = ctx();
    await worker.fetch(new Request("https://zb.example.workers.dev/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify(body) }), env, c);
    await Promise.all(waits);
  };
  const say = (text: string) => hook({ update_id: id++, message: { message_id: id, from: { id: 42 }, chat, date: Math.floor(Date.now() / 1000), text } });
  const tap = (data: string) => hook({ update_id: id++, callback_query: { id: `cq${id}`, from: { id: 42 }, message: { message_id: 5, chat }, data } });
  const photo = () => hook({ update_id: id++, message: { message_id: id, from: { id: 42 }, chat, date: 1, photo: [{ file_id: "p", width: 90, height: 90 }] } });
  const cron = async () => { const { waits, c } = ctx(); await worker.scheduled({ cron: "* * * * *", scheduledTime: Date.now() } as any, env, c); await Promise.all(waits); };
  const KINDS: Array<[string, (i: number) => Promise<void>]> = [
    ["question", (i) => say(`question ${i}: what is a khatian?`)],
    ["question (stamp duty)", (i) => say(`question ${i}: how is stamp duty worked out?`)],
    ["/reminders", () => say("/reminders")],
    ["/engines", () => say("/engines")],
    ["/pins", () => say("/pins")],
    ["/tour", () => say("/tour")],
    ["menu: Property", () => say("🏠 Property")],
    ["tap: loan job", () => tap("t:j:emi")],
    ["tap: /engines", () => tap("c:/engines")],
    ["cost question", () => say("cost of a 1500 sqft flat at 1.2 crore")],
    ["loan sum", () => say("/emi 9500000 11 20")],
    ["photo, no caption", () => photo()],
    ["cron tick", () => cron()],
  ];
  const stats = new Map<string, { n: number; ms: number[]; q: number; f: number }>();
  // warm up once so the first-load cost doesn't count
  for (const [, run] of KINDS) await run(0);
  for (let r = 0; r < rounds; r++) {
    for (const [name, run] of KINDS) {
      const q0 = queries, f0 = calls, t0 = performance.now();
      await run(r);
      const ms = performance.now() - t0;
      const s = stats.get(name) ?? { n: 0, ms: [], q: 0, f: 0 };
      s.n++; s.ms.push(ms); s.q += queries - q0; s.f += calls - f0;
      stats.set(name, s);
    }
  }
  const med = (a: number[]) => { const b = [...a].sort((x, y) => x - y); return b[Math.floor(b.length / 2)]; };
  const rows = [...stats].map(([k, s]) => ({ kind: k, ms_median: +med(s.ms).toFixed(2), ms_max: +Math.max(...s.ms).toFixed(2), queries: +(s.q / s.n).toFixed(1), outside_calls: +(s.f / s.n).toFixed(1) }));
  const kv = (DB.raw.prepare("SELECT COUNT(*) n FROM kv").get() as any).n;
  // which statements one message of each kind runs (for finding the repeats)
  const sqlOf: Record<string, string[]> = {};
  if (process.env.ZB_SQL) for (const [name, run] of KINDS) { sqlLog.length = 0; await run(999); sqlOf[name] = [...sqlLog]; }
  return { rows, kv_rows: kv, total_ms: rows.reduce((a, r) => a + r.ms_median, 0), sqlOf };
}
