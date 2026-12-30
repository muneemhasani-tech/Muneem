// The cloud's safety layer (safety.ts): the one global /stop, the per-job switches and the message limiter, first
// as units, then through the whole Worker (webhook, cron, the laptop's /edge/ctl). No network: every outside call
// is stubbed and counted.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";
import { LIMITS, flushHeld, governedSend, isQuiet, isStopped, jobCommand, jobOn, jobsText, setJob, setStop, stopCommandOf, stopState, type GovDeps } from "../src/safety";
import { outboundPaused, setPaused } from "../src/instagram";
import { HIRING_OFF } from "../src/hiring";

const OFF = 360; // Dhaka
/** 30 Dec 2026 at hh:mm in Dhaka. */
const at = (hh: number, mm = 0, day = 30) => Date.UTC(2026, 11, day, hh, mm) - OFF * 60_000;

function gov(t0: number, raw?: (t: string) => boolean) {
  const DB = d1();
  const sent: string[] = [];
  let t = t0;
  const g: GovDeps & { set(ms: number): void } = {
    DB,
    now: () => t,
    off: OFF,
    raw: async (text) => {
      const ok = raw ? raw(text) : true;
      if (ok) sent.push(text);
      return ok;
    },
    set: (ms) => (t = ms),
  };
  return { g, sent, DB };
}

describe("the global stop", () => {
  it("knows /stop and /resume, typed or with the bot's name", () => {
    expect(stopCommandOf("/stop")).toBe("stop");
    expect(stopCommandOf(" /RESUME@zb_bot ")).toBe("resume");
    expect(stopCommandOf("/stop the car")).toBeNull();
    expect(stopCommandOf("stop")).toBeNull();
  });
  it("the newest command wins: a late relay of an older /stop never undoes a newer /resume", async () => {
    const DB = d1();
    expect((await setStop(DB, true, 1000, "telegram", 1000)).changed).toBe(true);
    expect(await isStopped(DB)).toBe(true);
    expect((await setStop(DB, false, 2000, "telegram", 2000)).changed).toBe(true);
    const late = await setStop(DB, true, 1000, "laptop", 3000);
    expect(late).toMatchObject({ stale: true, changed: false });
    expect(await stopState(DB)).toEqual({ stopped: false, at: 2000, by: "telegram" });
    // the same command twice (the webhook, then the laptop's relay) changes nothing the second time
    await setStop(DB, true, 4000, "telegram", 4000);
    expect(await setStop(DB, true, 4000, "laptop", 4100)).toMatchObject({ changed: false, stale: false });
    expect(await isStopped(DB)).toBe(true);
  });
  it("covers the publishing pause: posts and replies hold while stopped; /queue pause still works by itself", async () => {
    const DB = d1();
    expect(await outboundPaused(DB)).toBe(false);
    await setStop(DB, true, 1, "telegram", 1);
    expect(await outboundPaused(DB)).toBe(true);
    await setPaused(DB, false); // /queue resume can't undo a /stop
    expect(await outboundPaused(DB)).toBe(true);
    await setStop(DB, false, 2, "telegram", 2);
    expect(await outboundPaused(DB)).toBe(false);
    await setPaused(DB, true); // the old command on its own
    expect(await outboundPaused(DB)).toBe(true);
  });
});

describe("per-job switches", () => {
  it("every job is on until switched off; /job off and /job on, by name or a plain word", async () => {
    const { g, DB } = gov(at(10));
    expect(await jobOn(DB, "brief")).toBe(true);
    expect(await jobCommand(g, "off brief")).toBe("⏸ Morning brief is off. It stays off until you send /job on brief.");
    expect(await jobOn(DB, "brief")).toBe(false);
    expect(await jobCommand(g, "instagram off")).toContain("replies is off");
    expect(await jobOn(DB, "replies")).toBe(false);
    expect(await jobCommand(g, "on brief")).toBe("▶️ Morning brief is on again.");
    expect(await jobOn(DB, "brief")).toBe(true);
    expect(await jobCommand(g, "off kettle")).toMatch(/^I don't know a cloud job called "kettle"/);
  });
  it("hiring is off until he switches it on (30 Dec), and it stays as he set it", async () => {
    const { g, DB, sent } = gov(at(10));
    expect(await jobOn(DB, "hiring")).toBe(false);
    expect(await jobsText(g)).toContain("⏸ Hiring scoring and digest (hiring)");
    expect(await governedSend(g, "digest", "hiring", "Hiring: 2 new")).toBe(true); // handled: dropped, not sent
    expect(sent).toEqual([]);
    expect(await jobCommand(g, "on hiring")).toBe("▶️ Hiring scoring and digest is on again.");
    expect(await jobOn(DB, "hiring")).toBe(true);
    expect(await jobCommand(g, "off hire")).toContain("is off");
    expect(await jobOn(DB, "hiring")).toBe(false);
    // the other jobs keep their own default
    expect(await jobOn(DB, "brief")).toBe(true);
  });
  it("/cloudjobs lists each with its state, the stop and today's message counts", async () => {
    const { g, DB } = gov(at(10));
    await setJob(DB, "learning", false);
    const t = await jobsText(g);
    expect(t).toContain("✅ Morning brief (brief)");
    expect(t).toContain("⏸ Nightly learning (learning)");
    expect(t).toContain(`0 of ${LIMITS.digests} planned, 0 of ${LIMITS.alerts} alerts`);
    expect(t).not.toMatch(/\/[a-z]+ </); // no typed syntax to copy
    await setStop(DB, true, 1, "telegram", 1);
    expect(await jobsText(g)).toMatch(/^⏹ Everything is stopped/);
  });
});

describe("the message limiter", () => {
  it("at most 3 planned digests a day; a 4th is folded into the next day's first digest", async () => {
    const { g, sent, DB } = gov(at(9));
    await setJob(DB, "hiring", true); // hiring is off by default (30 Dec); these tests are about the limits
    for (const j of ["brief", "hiring", "learning"] as const) expect(await governedSend(g, "digest", j, `${j} digest`)).toBe(true);
    expect(await governedSend(g, "digest", "rajuk", "RAJUK list ready")).toBe(true); // handled: held back, not lost
    expect(sent).toEqual(["brief digest", "hiring digest", "learning digest"]);
    g.set(at(9, 0, 31));
    await governedSend(g, "digest", "brief", "next brief");
    expect(sent[3]).toBe("next brief\n\nAlso, held back earlier:\n• RAJUK list ready");
  });
  it("one digest may be several messages: the hiring header and its cards count once", async () => {
    const { g, sent, DB } = gov(at(9));
    await setJob(DB, "hiring", true); // hiring is off by default (30 Dec); these tests are about the limits
    await governedSend(g, "digest", "hiring", "Hiring: 3 new");
    for (const c of ["card 1", "card 2", "card 3"]) await governedSend(g, "digest", "hiring", c);
    await governedSend(g, "digest", "brief", "brief");
    await governedSend(g, "digest", "learning", "learning");
    expect(sent).toEqual(["Hiring: 3 new", "card 1", "card 2", "card 3", "brief", "learning"]);
  });
  it("1 alert per job a day and 4 alerts a day in all", async () => {
    const { g, sent, DB } = gov(at(12));
    await setJob(DB, "hiring", true); // hiring is off by default (30 Dec); these tests are about the limits
    await governedSend(g, "alert", "alerts", "laptop off 1");
    await governedSend(g, "alert", "alerts", "laptop off 2"); // same job, same day
    for (const j of ["rajuk", "learning", "hiring", "replies"] as const) await governedSend(g, "alert", j, `${j} alert`);
    expect(sent).toEqual(["laptop off 1", "rajuk alert", "learning alert", "hiring alert"]);
  });
  it("nothing 23:00-08:00: held, then sent from 08:00 through the same limits", async () => {
    expect(isQuiet(at(23), OFF)).toBe(true);
    expect(isQuiet(at(7, 59), OFF)).toBe(true);
    expect(isQuiet(at(8), OFF)).toBe(false);
    const { g, sent } = gov(at(23, 30));
    await governedSend(g, "alert", "alerts", "laptop off");
    await governedSend(g, "inbox", "replies", "new comment to answer", { inline_keyboard: [[{ text: "Send", callback_data: "x" }]] });
    expect(sent).toEqual([]);
    g.set(at(3, 0, 31));
    expect(await flushHeld(g)).toBe(0);
    g.set(at(8, 0, 31));
    expect(await flushHeld(g)).toBe(2);
    expect(sent).toEqual(["laptop off", "new comment to answer"]);
    expect(await flushHeld(g)).toBe(0); // once
  });
  it("Telegram refusing a message gives its slot back, so the job's retry can still go out", async () => {
    let up = false;
    const { g, sent } = gov(at(12), () => up);
    expect(await governedSend(g, "alert", "rajuk", "x")).toBe(false);
    up = true;
    expect(await governedSend(g, "alert", "rajuk", "x")).toBe(true);
    expect(sent).toEqual(["x"]);
  });
  it("an inbound message's card arriving while stopped is kept and sent after /resume; inbox cards have no daily cap", async () => {
    const { g, sent, DB } = gov(at(12));
    await setStop(DB, true, 1, "telegram", 1);
    await governedSend(g, "inbox", "replies", "WhatsApp did not deliver your reply");
    expect(sent).toEqual([]);
    expect(await flushHeld(g)).toBe(0); // still stopped
    await setStop(DB, false, 2, "telegram", 2);
    expect(await flushHeld(g)).toBe(1);
    for (let i = 0; i < 8; i++) await governedSend(g, "inbox", "replies", `card ${i}`);
    expect(sent).toHaveLength(9);
  });
  it("nothing goes out while stopped, or from a job that is switched off", async () => {
    const { g, sent, DB } = gov(at(12));
    await setJob(DB, "brief", false);
    await governedSend(g, "digest", "brief", "brief");
    await setStop(DB, true, 1, "telegram", 1);
    await governedSend(g, "alert", "alerts", "laptop off");
    expect(sent).toEqual([]);
  });
  it("GOVERNOR=pass sends as before (the stop still holds)", async () => {
    const { g, sent, DB } = gov(at(23, 30));
    g.pass = true;
    await governedSend(g, "alert", "alerts", "a");
    await governedSend(g, "alert", "alerts", "b");
    expect(sent).toEqual(["a", "b"]);
    await setStop(DB, true, 1, "telegram", 1);
    await governedSend(g, "alert", "alerts", "c");
    expect(sent).toEqual(["a", "b"]);
  });
});

// ---------- through the whole Worker ----------

describe("/stop through the Worker", () => {
  let calls: Array<{ url: string; body: any }>;
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(at(9, 30));
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  /** The secret names set on the live Worker (dummy values), so publishing and replies have keys to run with. */
  const LIVE = Object.fromEntries(["FB_PAGE_ID", "FB_PAGE_TOKEN", "IG_USER_ID", "THREADS_TOKEN", "THREADS_USER_ID", "WA_APP_SECRET", "WA_PHONE_NUMBER_ID", "WA_TOKEN", "WA_VERIFY_TOKEN"].map((k) => [k, `dummy-${k.toLowerCase()}`]));
  async function worker() {
    vi.resetModules();
    const w = (await import("../src/index")).default;
    const DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    calls = [];
    vi.stubGlobal("fetch", async (url: string, init: any) => {
      const u = String(url);
      calls.push({ url: u, body: typeof init?.body === "string" ? init.body : "" });
      if (u.startsWith("https://tg.example/")) return new Response(JSON.stringify({ ok: true, result: { message_id: 7, url: "" } }), { status: 200 });
      return new Response(JSON.stringify({ choices: [{ message: { content: "an answer" } }] }), { status: 200 });
    });
    const env: any = { DB, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example", LLM_API_KEY: "g", BRIEF_HOUR: "9", LEARN_HOUR: "9", TZ_OFFSET: "+06:00", ...LIVE };
    const ctx = () => {
      const waits: Promise<unknown>[] = [];
      return { c: { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any, done: () => Promise.all(waits) };
    };
    let id = 1;
    const say = async (text: string) => {
      const x = ctx();
      await w.fetch(new Request("https://zb.example/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s" }, body: JSON.stringify({ update_id: id++, message: { message_id: id, from: { id: 42 }, chat: { id: 42, type: "private" }, date: Math.floor(Date.now() / 1000), text } }) }) as any, env, x.c);
      await x.done();
    };
    const cron = async () => {
      const x = ctx();
      await w.scheduled({} as any, env, x.c);
      await x.done();
    };
    const ctl = async (method: string, body?: object) => {
      const r = await w.fetch(new Request("https://zb.example/edge/ctl", { method, headers: { authorization: "Bearer k" }, ...(body ? { body: JSON.stringify(body) } : {}) }) as any, env, ctx().c);
      return { status: r.status, j: (await r.json()) as any };
    };
    const laptopOn = () => DB.prepare("INSERT INTO kv (k, v) VALUES ('laptop_seen', ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(String(Date.now())).run();
    /** Everything that would make the cron send: a due reminder, the 9 AM brief, a waiting cloud job, an old laptop. */
    const allDue = async () => {
      await cron(); // makes the tables
      await DB.prepare("INSERT INTO reminders (due, text, repeat, created) VALUES (?, 'call the bank', NULL, ?)").bind(Date.now() - 60_000, Date.now() - 3_600_000).run();
      await DB.prepare("DELETE FROM kv WHERE k = 'brief_date'").run();
      await DB.prepare("INSERT INTO work_jobs (at, update_id, ask, kind, state) VALUES (?, 0, 'plan the week', 'plan', 'queued')").bind(Date.now()).run();
      // an approved Facebook post that is due, and Facebook replies switched on
      await DB.prepare("INSERT INTO sched_posts (due_at, platforms, caption, created_at, state, approved_at) VALUES (?, 'facebook', 'New flat in Uttara', ?, 'queued', ?)").bind(Date.now() - 60_000, Date.now() - 3_600_000, Date.now() - 1_800_000).run();
      await DB.prepare("INSERT INTO kv (k, v) VALUES ('inbox_facebook', 'ask') ON CONFLICT(k) DO UPDATE SET v = excluded.v").run();
    };
    // the one-time "your buttons are new" note is the menu's, not a send this test is about
    const sends = () => calls.filter((c) => /sendMessage|sendPhoto|editMessage/.test(c.url) && !c.body.includes("Your buttons are new"));
    const outside = () => calls.filter((c) => !c.url.startsWith("https://tg.example/"));
    const fetchPage = (method: string, path: string, body?: string) =>
      w.fetch(new Request(`https://zb.example${path}`, { method, headers: { "content-type": "application/x-www-form-urlencoded", "cf-connecting-ip": "198.51.100.7" }, ...(body ? { body } : {}) }) as any, env, ctx().c);
    return { DB, env, say, cron, ctl, laptopOn, allDue, sends, outside, fetch: fetchPage };
  }

  it("A5: /stop with the laptop on stops the cloud at once; the laptop still gets the message", async () => {
    const h = await worker();
    await h.laptopOn();
    await h.allDue();
    calls.length = 0;
    await h.say("/stop");
    expect(await isStopped(h.DB)).toBe(true);
    expect((await h.DB.prepare("SELECT state FROM updates").first()).state).toBe("queued"); // the laptop answers it
    expect(h.sends()).toEqual([]); // the cloud says nothing: the laptop replies
    calls.length = 0;
    vi.setSystemTime(at(9, 31));
    await h.cron();
    expect(h.sends()).toEqual([]);
    expect(h.outside()).toEqual([]); // no engine, no Graph, no RAJUK call
    expect((await h.DB.prepare("SELECT state, phase FROM work_jobs").first())).toEqual({ state: "stopped", phase: "plan" }); // ended by /stop, never ran
    expect((await h.DB.prepare("SELECT done FROM reminders").first()).done).toBe(0); // it waits
  });

  it("the same fixture without a stop does call out (so the empty lists above prove something)", async () => {
    const h = await worker();
    await h.laptopOn();
    await h.allDue();
    calls.length = 0;
    vi.setSystemTime(at(9, 31));
    await h.cron();
    const hosts = new Set(h.outside().map((c) => new URL(c.url).hostname));
    expect(hosts.has("graph.facebook.com")).toBe(true); // the post queue and Facebook replies ran
    expect(h.sends().some((c) => c.body.includes("Reminder: call the bank"))).toBe(true);
    expect((await h.DB.prepare("SELECT state FROM work_jobs").first()).state).not.toBe("queued");
  });

  it("A6: /stop with the laptop off: the cloud says so, then nothing goes out; /resume brings the reminder once", async () => {
    const h = await worker();
    await h.allDue();
    await h.say("/stop");
    expect(await isStopped(h.DB)).toBe(true);
    const reply = h.sends().map((c) => JSON.parse(c.body).text).join(" ");
    expect(reply).toContain("Stopped.");
    calls.length = 0;
    vi.setSystemTime(at(9, 32));
    await h.cron();
    expect(h.sends()).toEqual([]);
    expect(h.outside()).toEqual([]);
    vi.setSystemTime(at(9, 33));
    await h.say("/resume");
    expect(await isStopped(h.DB)).toBe(false);
    calls.length = 0;
    await h.cron();
    const texts = h.sends().map((c) => JSON.parse(c.body).text as string);
    expect(texts.filter((t) => t.includes("Reminder: call the bank"))).toHaveLength(1);
    calls.length = 0;
    await h.cron();
    expect(h.sends().map((c) => JSON.parse(c.body).text as string).filter((t) => t.includes("Reminder: call the bank"))).toHaveLength(0);
  });

  it("the laptop's /edge/ctl: needs the key, stops and resumes silently, newest wins, and the heartbeat says so", async () => {
    const h = await worker();
    await setJob(h.DB, "hiring", true); // hiring is off by default (30 Dec); this test is about the brief's switch
    const w = (await import("../src/index")).default;
    const bad = await w.fetch(new Request("https://zb.example/edge/ctl", { method: "GET" }) as any, h.env, { waitUntil() {}, passThroughOnException() {} } as any);
    expect(bad.status).toBe(401);
    const t1 = Date.now();
    expect((await h.ctl("POST", { op: "stop", at: t1 })).j).toMatchObject({ ok: true, stopped: true, by: "laptop", changed: true });
    expect(h.sends()).toEqual([]);
    const hb = await w.fetch(new Request("https://zb.example/edge/heartbeat", { method: "POST", headers: { authorization: "Bearer k" }, body: "{}" }) as any, h.env, { waitUntil() {}, passThroughOnException() {} } as any);
    expect(await hb.json()).toMatchObject({ ok: true, stopped: true, stop_at: t1 });
    vi.setSystemTime(t1 + 60_000);
    await h.say("/resume"); // he taps Start again on his phone
    expect(await isStopped(h.DB)).toBe(false);
    // the laptop relays its older /stop late: it changes nothing
    expect((await h.ctl("POST", { op: "stop", at: t1 })).j).toMatchObject({ stopped: false, stale: true });
    expect((await h.ctl("POST", { op: "job", name: "brief", on: false })).j).toMatchObject({ ok: true, jobs_off: ["brief"] });
    expect((await h.ctl("GET")).j).toMatchObject({ ok: true, stopped: false, jobs_off: ["brief"] });
    expect((await h.ctl("POST", { op: "dance" })).status).toBe(400);
  });

  it("the laptop's own calls (x-edge-key): a /stop sent from the phone while the laptop was off is in GET /edge/ctl and the heartbeat, with its time", async () => {
    const h = await worker();
    const w = (await import("../src/index")).default;
    const c = { waitUntil() {}, passThroughOnException() {} } as any;
    const t1 = Date.now();
    await h.say("/stop"); // the laptop is off: only the cloud hears it
    expect(await isStopped(h.DB)).toBe(true);
    const laptop = (path: string, method: string, body?: object) =>
      w.fetch(new Request(`https://zb.example${path}`, { method, headers: { "x-edge-key": "k" }, ...(body ? { body: JSON.stringify(body) } : {}) }) as any, h.env, c);
    // what the laptop reads at start-up: stopped and when (ms), so an older local /resume can't undo it
    const g = (await (await laptop("/edge/ctl", "GET")).json()) as any;
    expect(g).toMatchObject({ ok: true, stopped: true, by: "telegram" });
    expect(g.at).toBeGreaterThanOrEqual(Math.floor(t1 / 1000) * 1000);
    const hb = (await (await laptop("/edge/heartbeat", "POST", { after: 0 })).json()) as any;
    expect(hb).toMatchObject({ ok: true, stopped: true, stop_at: g.at });
    // the laptop's retried /resume (newer) gets through with the same header
    expect((await (await laptop("/edge/ctl", "POST", { op: "resume", at: g.at + 1000 })).json()) as any).toMatchObject({ ok: true, stopped: false, changed: true });
    // a wrong key is refused
    const bad = await w.fetch(new Request("https://zb.example/edge/ctl", { method: "GET", headers: { "x-edge-key": "nope" } }) as any, h.env, c);
    expect(bad.status).toBe(401);
  });

  it("A17: a job switched off never runs; the others carry on", async () => {
    const h = await worker();
    await h.allDue();
    await h.say("/job off reminders");
    calls.length = 0;
    await h.cron();
    const texts = h.sends().map((c) => JSON.parse(c.body).text as string);
    expect(texts.some((t) => t.includes("Reminder: call the bank"))).toBe(false);
    expect(texts.some((t) => /Good morning|brief|today/i.test(t))).toBe(true); // the brief still went out
    expect((await h.DB.prepare("SELECT done FROM reminders").first()).done).toBe(0);
  });

  it("hiring is off by default: /hire says so in plain words, apply pages take nothing, deleting still works", async () => {
    const h = await worker();
    await h.cron(); // makes the tables
    await h.say("/hire");
    await h.say("/hire new Sales agent");
    const texts = h.sends().map((c) => JSON.parse(c.body).text as string);
    expect(texts.filter((t) => t === HIRING_OFF)).toHaveLength(2);
    expect((await h.DB.prepare("SELECT COUNT(*) AS n FROM hr_roles").first()).n).toBe(0);
    // a role opened before hiring was switched off: its page is closed and a send stores nothing
    await h.DB.prepare("INSERT INTO hr_roles (slug, title, card, status, created) VALUES ('sales-agent', 'Sales agent', ?, 'open', ?)").bind(JSON.stringify({ must: ["has sold property"], nice: [], questions: ["When can you start?"] }), Date.now()).run();
    const page = await h.fetch("GET", "/apply/sales-agent");
    expect(page.status).toBe(200);
    expect(await page.text()).toContain("Applications are closed");
    const sent = await h.fetch("POST", "/apply/sales-agent", "name=Alex+Sample&contact=alex%40example.com&q0=Next+month&consent=yes&adult=yes");
    expect(sent.status).toBe(503);
    expect((await h.DB.prepare("SELECT COUNT(*) AS n FROM hr_apps").first()).n).toBe(0);
    expect(await (await h.fetch("GET", "/apply/sales-agent/delete")).text()).toContain("Delete my application");
    // switched on again, /hire answers as before
    await h.say("/job on hiring");
    calls.length = 0;
    await h.say("/hire");
    expect(h.sends().map((c) => JSON.parse(c.body).text as string)).not.toContain(HIRING_OFF);
    expect(await (await h.fetch("GET", "/apply/sales-agent")).text()).not.toContain("Applications are closed");
  });

  it("/cloudjobs answers in the cloud even with the laptop on", async () => {
    const h = await worker();
    await h.laptopOn();
    await h.say("/cloudjobs");
    const texts = h.sends().map((c) => JSON.parse(c.body).text as string);
    expect(texts.join("\n")).toContain("Cloud jobs");
  });
});
