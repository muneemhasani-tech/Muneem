// The cron's fetch budget for Instagram, Facebook and WhatsApp (instagram.ts SOCIAL_TICK_CALLS, index.ts pollMode):
// one shared allowance a minute for the three channels, counting Graph calls, Telegram cards and HTTPS drafts; what
// does not fit waits for the next minute and nothing is dropped; the daily jobs never share a minute with a full
// round. The whole-minute numbers are in cronbudget.test.ts; this file checks the parts.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";
import { mockFetch, res, type Call } from "./fetchmock";
import { tzOffsetMinutes } from "../src/extras";
import { Budget, EVENT_CALLS, SOCIAL_TICK_CALLS, SOCIAL_TICK_CALLS_REDUCED, igSchema, igTick, type IgDeps, type IgEnv } from "../src/instagram";
import { pollMode } from "../src/index";

const MIN = 60_000;
const OFF = tzOffsetMinutes("+06:00");
const FB = "https://graph.facebook.com/v25.0";
const iso = (ms: number) => new Date(ms).toISOString().replace(/\.\d{3}Z$/, "+0000");
/** h:mm on 31 Dec 2026 in Dhaka. */
const at = (h: number, m = 0) => Date.UTC(2026, 11, 31, h - 6, m, 10);

describe("one shared allowance for the three channels", () => {
  const ENV: IgEnv & Record<string, string> = {
    FB_PAGE_ID: "PAGE1",
    FB_PAGE_TOKEN: "dummy-fb-token",
    WEBHOOK_SECRET: "dummy-webhook",
    WA_TOKEN: "dummy-wa-token",
    WA_PHONE_NUMBER_ID: "PHONE1",
    WA_APP_SECRET: "dummy-wa-secret",
    WA_VERIFY_TOKEN: "dummy-wa-verify",
  };
  let DB: any;
  let T: number;
  let sent: string[];
  let calls: Call[];
  const T0 = at(12);

  beforeEach(async () => {
    DB = d1();
    T = T0;
    sent = [];
    vi.spyOn(console, "log").mockImplementation(() => {});
    await igSchema(DB);
    const kv = (k: string, v: string) => DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(k, v).run();
    await DB.prepare("INSERT INTO ig_rules (keyword, reply, active, at) VALUES ('PRICE', 'Here is the price list', 1, 0)").run();
    for (const ch of ["facebook", "whatsapp"]) await kv(`inbox_${ch}`, "ask");
    for (const p of ["fb", "wa"]) await kv(`${p}_baseline`, String(T0 - 3600_000));
    // six WhatsApp messages the webhook stored (dummy numbers), and six Facebook comments waiting on one post
    for (let i = 0; i < 6; i++)
      await DB.prepare("INSERT INTO ig_events (ext_id, kind, user_id, username, text, at, state, seen, channel) VALUES (?, 'dm', ?, ?, 'PRICE for the Uttara flat?', ?, 'new', ?, 'whatsapp')")
        .bind(`wamid.t.${i}`, `88017000000${i}`, `Buyer ${i}`, T0 - 40_000, T0 - 40_000)
        .run();
    calls = mockFetch([
      [`GET ${FB}/PAGE1/posts?`, () => res({ data: [{ id: "PAGE1_P1", created_time: iso(T0 - 86_400_000) }] })],
      [`GET ${FB}/PAGE1_P1/comments?`, () => res({ data: [0, 1, 2, 3, 4, 5].map((i) => ({ id: `fbc${i}`, message: "PRICE please?", created_time: iso(T0 - 30_000 + i), from: { id: `fu${i}`, name: `Fb ${i}` }, can_reply_privately: true })) })],
      [`GET ${FB}/PAGE1/conversations?`, () => res({ data: [] })],
    ]);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  const deps = (): IgDeps => ({
    DB,
    env: ENV,
    now: () => T,
    off: OFF,
    send: async (text) => (sent.push(text), true),
    ask: async () => {
      throw new Error("no draft needed: every message here matches the keyword");
    },
    context: async () => "",
  });
  const open = async () => (await DB.prepare("SELECT COUNT(*) AS n FROM ig_events WHERE state IN ('new','working','sending')").first()).n as number;

  it("a minute never makes more calls (Graph and Telegram cards together) than its allowance; the rest waits and nothing is dropped", async () => {
    const allowance = 8;
    let minutes = 0;
    for (; minutes < 10 && (minutes === 0 || (await open()) > 0); minutes++) {
      const before = calls.length + sent.length;
      await igTick(deps(), allowance);
      expect(calls.length + sent.length - before).toBeLessThanOrEqual(allowance);
      T += MIN;
    }
    expect(minutes).toBeGreaterThan(1); // twelve messages do not fit in one small minute
    expect(await open()).toBe(0);
    const events = (await DB.prepare("SELECT channel, state FROM ig_events ORDER BY id").all()).results as Array<{ channel: string; state: string }>;
    expect(events.filter((e) => e.channel === "whatsapp")).toHaveLength(6);
    expect(events.filter((e) => e.channel === "facebook")).toHaveLength(6);
    expect(events.every((e) => e.state === "draft")).toBe(true);
    // every draft got its card
    const drafts = (await DB.prepare("SELECT COUNT(*) AS n FROM ig_drafts").first()).n;
    expect(drafts).toBe(12);
    expect(sent.filter((t) => t.includes("Nothing is sent until you tap Send."))).toHaveLength(12);
  });

  it("an event is claimed only with room for its reply, card and draft (a refused card would lose it)", async () => {
    await igTick(deps(), EVENT_CALLS - 1);
    // whatever was read waits, unclaimed, with no card and no draft
    const states = (await DB.prepare("SELECT DISTINCT state FROM ig_events").all()).results.map((r: any) => r.state);
    expect(states).toEqual(["new"]);
    expect(await open()).toBeGreaterThanOrEqual(6);
    expect(sent).toEqual([]);
    expect((await DB.prepare("SELECT COUNT(*) AS n FROM ig_drafts").first()).n).toBe(0);
  });

  it("the first channel turns every minute, so none waits behind the others for long", async () => {
    // minute % 3: 0 Instagram (not connected here, so Facebook), 1 Facebook, 2 WhatsApp
    const minute = (k: number) => (Math.floor(T0 / MIN) - (Math.floor(T0 / MIN) % 3) + k + 3) * MIN + 10_000;
    const drafts = async (ch: string) => (await DB.prepare("SELECT COUNT(*) AS n FROM ig_events WHERE channel = ? AND state = 'draft'").bind(ch).first()).n;
    T = minute(2); // WhatsApp first: its cards use the minute, Facebook only reads what waits
    await igTick(deps(), 4);
    expect(await drafts("whatsapp")).toBe(2);
    expect(await drafts("facebook")).toBe(0);
    expect(sent.every((t) => t.includes("WhatsApp"))).toBe(true);
    sent = [];
    T = minute(4); // Facebook first: its reads use the minute, WhatsApp waits
    await igTick(deps(), 4);
    expect(calls[0].url).toContain("graph.facebook.com");
    expect(sent.some((t) => t.includes("WhatsApp"))).toBe(false);
    expect(await drafts("whatsapp")).toBe(2);
  });

  it("no allowance: no round at all (the messages wait)", async () => {
    await igTick(deps(), 0);
    expect(calls).toHaveLength(0);
    expect(await open()).toBe(6);
  });

  it("a channel budget inside the shared one needs room in both", () => {
    const shared = new Budget(3);
    const a = new Budget(2, shared);
    const b = new Budget(5, shared);
    expect([a.take(), a.take(), a.take()]).toEqual([true, true, false]); // a's own cap
    expect([b.take(), b.take()]).toEqual([true, false]); // the shared 3 are used up
    shared.charge(); // a card for an event already handled goes anyway, and is counted
    expect(shared.left).toBe(-1);
  });
});

describe("pollMode: the daily jobs never share a minute with a full round", () => {
  let DB: any;
  const env = (over: Record<string, string> = {}): any => ({
    DB,
    TELEGRAM_BOT_TOKEN: "t",
    TELEGRAM_USER_ID: "42",
    WEBHOOK_SECRET: "s",
    EDGE_KEY: "k",
    TZ_OFFSET: "+06:00",
    BRIEF_HOUR: "9",
    LEARN_HOUR: "3",
    IG_DIGEST_HOUR: "20",
    ...over,
  });
  const kv = (k: string, v: string) => DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(k, v).run();
  /** Every daily job already ran today: nothing is due. */
  const allDone = async () => {
    for (const k of ["brief_date", "hire_digest_date", "ig_digest_date", "learn_date"]) await kv(k, "2026-12-31");
  };
  const mode = async (t: number, over: Record<string, string> = {}) => (vi.setSystemTime(t), pollMode(env(over)));

  beforeEach(() => {
    DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    vi.useFakeTimers({ toFake: ["Date"] });
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("a minute with nothing due gets the full round", async () => {
    await allDone();
    expect(await mode(at(12))).toBe(SOCIAL_TICK_CALLS);
  });

  it("the brief's minute has no round; never two minutes in a row (the second gets a small one)", async () => {
    await allDone();
    await kv("brief_date", "2026-12-30");
    expect(await mode(at(9))).toBe(0);
    expect(await mode(at(9, 1))).toBe(SOCIAL_TICK_CALLS_REDUCED); // still not claimed: a small round, not none
    await kv("brief_date", "2026-12-31"); // the brief went out
    expect(await mode(at(9, 2))).toBe(SOCIAL_TICK_CALLS);
  });

  it("a daily job that is switched off never holds the round back", async () => {
    await allDone();
    await kv("brief_date", "2026-12-30");
    await kv("job_off:brief", "1");
    expect(await mode(at(9))).toBe(SOCIAL_TICK_CALLS);
  });

  it("the hiring digest counts only with hiring switched on (off by default)", async () => {
    await allDone();
    await DB.prepare("DELETE FROM kv WHERE k = 'hire_digest_date'").run();
    expect(await mode(at(9, 30))).toBe(SOCIAL_TICK_CALLS);
    await kv("job_off:hiring", "0");
    expect(await mode(at(9, 31))).toBe(0);
  });

  it("the lead digest at 20:00 and the start of the learning at 03:00 each have a minute with no round", async () => {
    await allDone();
    await kv("ig_digest_date", "2026-12-30");
    expect(await mode(at(20))).toBe(0);
    await allDone();
    await kv("learn_date", "2026-12-30");
    expect(await mode(at(3, 5))).toBe(0);
  });

  it("while the nightly learning runs, the round is small", async () => {
    await allDone();
    await kv("learn_job", JSON.stringify({ run: "2026-12-31", phase: "base" }));
    expect(await mode(at(3, 20))).toBe(SOCIAL_TICK_CALLS_REDUCED);
    await kv("learn_job", JSON.stringify({ run: "2026-12-31", phase: "done" }));
    expect(await mode(at(3, 21))).toBe(SOCIAL_TICK_CALLS);
  });

  it("from 08:00 the night's held messages go out in a minute with no round; in the quiet hours they wait", async () => {
    await allDone();
    await DB.prepare("CREATE TABLE IF NOT EXISTS gov_outbox (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, cls TEXT NOT NULL, job TEXT NOT NULL, text TEXT NOT NULL, markup TEXT, state TEXT NOT NULL)").run();
    await DB.prepare("INSERT INTO gov_outbox (at, cls, job, text, markup, state) VALUES (?, 'inbox', 'replies', 'held card', NULL, 'held')").bind(at(2)).run();
    expect(await mode(at(4))).toBe(SOCIAL_TICK_CALLS); // quiet hours: nothing is sent, so the round is full
    expect(await mode(at(8))).toBe(0);
  });
});
