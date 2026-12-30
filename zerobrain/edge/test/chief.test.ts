// Department chiefs (chief.ts) against the SQLite stand-in for D1 and a mocked fetch. No network, no tokens.
// Every number and name here is made up.
import { afterEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { mockFetch, res } from "./fetchmock";
import {
  CHIEF_MAX_LINES,
  DEPT_KEYS,
  FEEDS,
  METRICS,
  RADAR_EVERY_MS,
  chiefCard,
  chiefCommand,
  chiefWeeklyLines,
  cleanTitle,
  deptOf,
  onRadarGet,
  onRnd,
  parseFeed,
  parseNote,
  radarTick,
  type ChiefDeps,
} from "../src/chief";
import { cloudRoute, parseCloudCommand } from "../src/extras";
import { buttonLabel } from "../src/style";

const DAY = 86_400_000;
const T0 = Date.UTC(2026, 11, 30, 6, 0); // 12:00 in Dhaka
let clock = T0;

function deps(extra: Partial<ChiefDeps> = {}): ChiefDeps & { DB: any } {
  return { DB: d1(), now: () => clock, off: 360, ...extra };
}
const q = (d: ChiefDeps, sql: string, ...a: unknown[]) => (d.DB as any).prepare(sql).bind(...a).all().then((r: any) => r.results);

function note(over: Record<string, unknown> = {}) {
  return {
    dept: "content",
    date: "2026-12-29",
    new: [
      { text: "Instagram now ranks original reels above reposts", strength: "official" },
      { text: "Reels with a hook in 2 seconds kept 30% more viewers", strength: "opinion" },
    ],
    try: "Post 3 original reels a week, each with a 2-second hook on the price",
    stop: "Stop reposting other pages' clips",
    evidence: "official",
    test: { metric: "posts_published", baseline: 4, bar: 2, direction: "up", days: 14 },
    sources: [
      { title: "Instagram ranking update", url: "https://about.fb.com/news/2026/12/example/", date: "2026-12-10", strength: "official" },
      { title: "Shorts retention study", url: "https://example.org/study", date: "2026-11-02", strength: "large_study" },
    ],
    ...over,
  };
}
const post = (d: ChiefDeps, body: unknown) => onRnd(new Request("https://w/edge/rnd", { method: "POST", body: typeof body === "string" ? body : JSON.stringify(body) }), d);

afterEach(() => {
  clock = T0;
  vi.unstubAllGlobals();
});

describe("the R&D note contract", () => {
  it("accepts a clean note and makes exactly one proposal, never a running test", async () => {
    const d = deps();
    const r = await post(d, note());
    expect(r.status).toBe(200);
    const j: any = await r.json();
    expect(j.ok).toBe(true);
    await post(d, note({ try: "Post 4 original reels a week" })); // a repeat of the same night
    const rows = await q(d, "SELECT * FROM chief_exp");
    expect(rows).toHaveLength(1);
    expect(rows[0].state).toBe("proposed");
    expect(rows[0].idea).toBe("Post 4 original reels a week");
    expect(rows[0].id).toBe(j.id);
  });

  it("refuses phone numbers, emails, unknown metrics, bad links and oversize notes", () => {
    expect(parseNote(note({ try: "Call 01700-000000 for the list" }))).toMatch(/phone/);
    expect(parseNote(note({ try: "Call ০১৭০০০০০০০০ now" }))).toMatch(/phone/);
    expect(parseNote(note({ new: [{ text: "write to someone@example.com", strength: "opinion" }] }))).toMatch(/phone|email/);
    expect(parseNote(note({ try: "Ask on +44 20 7946 0000" }))).toMatch(/phone/);
    expect(parseNote(note({ new: [{ text: "no strength given" }] }))).toMatch(/own strength/);
    expect(parseNote(note({ sources: [{ title: "x", url: "https://example.org/u/someone@example.com", date: null, strength: "opinion" }] }))).toMatch(/https/);
    expect(parseNote(note({ test: { metric: "vibes", baseline: 1, bar: 2, direction: "up", days: 14 } }))).toBe("unknown metric");
    expect(parseNote(note({ test: { metric: "gsc_clicks", baseline: 1, bar: 2, direction: "up", days: 90 } }))).toMatch(/days/);
    expect(parseNote(note({ sources: [{ title: "x", url: "http://insecure.example", date: null, strength: "official" }] }))).toMatch(/https/);
    expect(parseNote(note({ evidence: "trust me" }))).toMatch(/evidence/);
    expect(parseNote(note({ dept: "finance" }))).toBe("unknown dept");
    expect(parseNote(note({ new: ["a", "b", "c", "d"].map((text) => ({ text, strength: "opinion" })) }))).toMatch(/at most 3/);
    expect(parseNote(note({ try: "x".repeat(201) }))).toMatch(/too long/);
    expect(typeof parseNote(note())).toBe("object");
  });

  it("dates, year ranges, decimals and long ids in links are not phone numbers", () => {
    const ok = parseNote(
      note({
        new: [
          { text: "Google's core update of 2026-12-10 finished on 2026-12-24", strength: "official" },
          { text: "Reach per post fell 3.5 - 4.2% across 2025-2026 in a 1,200,000-post study", strength: "large_study" },
        ],
        try: "Test 120000000 BDT listings? No: test 2 carousels a week from 2027-01-04",
        sources: [{ title: "Meta help 2026-12-01", url: "https://www.facebook.com/business/help/1234567890123456?id=987654321012", date: "2026-12-01", strength: "official" }],
      }),
    );
    expect(typeof ok).toBe("object");
  });

  it("answers 400 for a bad note and 413 for a huge body, and stores nothing", async () => {
    const d = deps();
    expect((await post(d, note({ try: "ring 01700000000" }))).status).toBe(400);
    expect((await post(d, "{not json")).status).toBe(400);
    expect((await post(d, "x".repeat(13_000))).status).toBe(413);
    expect(await q(d, "SELECT name FROM sqlite_master WHERE name = 'chief_exp'")).toHaveLength(0);
  });
});

describe("experiments only move on his taps", () => {
  it("Try it starts a test with a measured baseline; the end result comes from the data", async () => {
    const d = deps();
    const DB = d.DB.raw;
    // our own data: 3 published posts in the 14 days before today
    DB.exec("CREATE TABLE sched_results (post_id INTEGER, platform TEXT, step TEXT, done_at INTEGER, PRIMARY KEY (post_id, platform))");
    for (let i = 1; i <= 3; i++) DB.prepare("INSERT INTO sched_results VALUES (?, 'ig', 'done', ?)").run(i, T0 - i * DAY);
    const { id } = (await (await post(d, note({ test: { metric: "posts_published", baseline: 99, bar: 6, direction: "up", days: 14 } }))).json()) as any;
    const card = await chiefCard(d, "content");
    const btns = (card.markup as any).inline_keyboard.flat().map((b: any) => b.callback_data);
    expect(btns).toContain(`c:/chief try ${id}`);
    expect(btns).toContain(`c:/chief no ${id}`);
    const started = await chiefCommand(d, `try ${id}`);
    expect(started.text).toContain("Before: 3 (our data)");
    expect((await q(d, "SELECT state, baseline FROM chief_exp"))[0]).toMatchObject({ state: "running", baseline: 3 });
    expect((await chiefCommand(d, `try ${id}`)).text).toContain("already running");
    // during the test: 7 posts go out
    for (let i = 1; i <= 7; i++) DB.prepare("INSERT INTO sched_results VALUES (?, 'fb', 'done', ?)").run(100 + i, T0 + i * DAY);
    clock = T0 + 15 * DAY;
    const after = await chiefCard(d, "content");
    expect(after.text).toContain(`Test ${id} passed`);
    expect(after.text).toContain("I'd keep it");
    expect((await q(d, "SELECT state FROM chief_exp"))[0].state).toBe("pass"); // a result, not adopted
    expect((await chiefCommand(d, `keep ${id}`)).text).toContain("kept");
    expect((await q(d, "SELECT state FROM chief_exp"))[0].state).toBe("kept");
  });

  it("refuses a test our data already passes", async () => {
    const d = deps();
    d.DB.raw.exec("CREATE TABLE sched_results (post_id INTEGER, platform TEXT, step TEXT, done_at INTEGER, PRIMARY KEY (post_id, platform))");
    for (let i = 1; i <= 5; i++) d.DB.raw.prepare("INSERT INTO sched_results VALUES (?, 'ig', 'done', ?)").run(i, T0 - i * DAY);
    const { id } = (await (await post(d, note({ test: { metric: "posts_published", baseline: 1, bar: 3, direction: "up", days: 14 } }))).json()) as any;
    expect((await chiefCommand(d, `try ${id}`)).text).toContain("proves nothing");
    expect((await q(d, "SELECT state FROM chief_exp"))[0].state).toBe("notnow");
  });

  it("a failed test recommends dropping; Not now sets an idea aside", async () => {
    const d = deps();
    d.DB.raw.exec("CREATE TABLE sched_results (post_id INTEGER, platform TEXT, step TEXT, done_at INTEGER, PRIMARY KEY (post_id, platform))");
    const { id } = (await (await post(d, note())).json()) as any;
    await chiefCommand(d, `try ${id}`);
    clock = T0 + 15 * DAY;
    const t = (await chiefCard(d, "content")).text;
    expect(t).toContain(`Test ${id} failed`);
    expect(t).toContain("I'd drop it");
    const { id: id2 } = (await (await post(d, note({ date: "2027-01-05" }))).json()) as any;
    expect((await chiefCommand(d, `no ${id2}`)).text).toContain("set aside");
    expect((await q(d, "SELECT state FROM chief_exp WHERE id = ?", id2))[0].state).toBe("notnow");
  });

  it("no data is never a pass: it asks for his number", async () => {
    const d = deps();
    const { id } = (await (await post(d, note({ dept: "seo", test: { metric: "gsc_clicks", baseline: 120, bar: 150, direction: "up", days: 21 } }))).json()) as any;
    expect((await chiefCommand(d, `try ${id}`)).text).toContain("from the research note, not our data");
    clock = T0 + 22 * DAY;
    const t = (await chiefCard(d, "seo")).text;
    expect(t).toContain("can't tell");
    expect((await q(d, "SELECT state FROM chief_exp"))[0].state).toBe("unclear");
    const r = await chiefCommand(d, `result ${id} 170`);
    expect(r.text).toContain("passed");
    expect((await q(d, "SELECT state, result FROM chief_exp"))[0]).toMatchObject({ state: "pass", result: 170 });
  });

  it("a GSC reader plugged in later is used for the result", async () => {
    const d = deps({ extraMetric: async (k) => (k === "gsc_clicks" ? 90 : null) });
    const { id } = (await (await post(d, note({ dept: "seo", test: { metric: "gsc_clicks", baseline: null, bar: 150, direction: "up", days: 7 } }))).json()) as any;
    await chiefCommand(d, `try ${id}`);
    clock = T0 + 8 * DAY;
    expect((await chiefCard(d, "seo")).text).toContain(`Test ${id} failed`);
  });
});

describe("the scorecard", () => {
  it("is candid about failures and goals, has at most 12 lines and labels evidence", async () => {
    const d = deps();
    const DB = d.DB.raw;
    DB.exec("CREATE TABLE manager_runs (day TEXT, job TEXT, place TEXT, started INTEGER, ended INTEGER, ok INTEGER, checks_passed INTEGER, checks_total INTEGER, failed_check TEXT, calls INTEGER)");
    DB.exec("CREATE TABLE sched_results (post_id INTEGER, platform TEXT, step TEXT, done_at INTEGER, PRIMARY KEY (post_id, platform))");
    for (let i = 0; i < 7; i++) {
      const day = new Date(T0 - i * DAY + 6 * 3600_000).toISOString().slice(0, 10);
      DB.prepare("INSERT INTO manager_runs VALUES (?, 'posts', 'cloud', ?, ?, ?, 0, 1, ?, 0)").run(day, T0 - i * DAY, T0 - i * DAY, i < 2 ? 0 : 1, i < 2 ? "send" : null);
      DB.prepare("INSERT INTO manager_runs VALUES (?, 'picture', 'laptop', ?, ?, 1, 1, 1, NULL, 0)").run(day, T0 - i * DAY, T0 - i * DAY);
    }
    DB.prepare("INSERT INTO kv VALUES ('mgr_goals', ?)").run(JSON.stringify({ posts: 5 }));
    DB.prepare("INSERT INTO sched_results VALUES (1, 'ig', 'done', ?)").run(T0 - DAY);
    await post(d, note());
    const c = await chiefCard(d, "content");
    const lines = c.text.split("\n");
    expect(lines.length).toBeLessThanOrEqual(CHIEF_MAX_LINES);
    expect(c.text).toContain("Jobs done right: 12 of 14");
    expect(c.text).toContain("🔴 Posts published: 1 (goal 5)");
    expect(c.text).toContain("written posts failed 2 of 7 days (check that failed: send)");
    expect(c.text).toContain("2. Instagram now ranks original reels above reposts (official)");
    expect(c.text).toContain("3. Reels with a hook in 2 seconds kept 30% more viewers (opinion)");
    expect(c.text).toContain("Stop: Stop reposting");
    expect(c.text).not.toMatch(/great|amazing|awesome/i); // no flattery
  });

  it("a daily job that did not run is a miss, not a pass", async () => {
    const d = deps();
    const DB = d.DB.raw;
    DB.exec("CREATE TABLE manager_runs (day TEXT, job TEXT, place TEXT, started INTEGER, ended INTEGER, ok INTEGER, checks_passed INTEGER, checks_total INTEGER, failed_check TEXT, calls INTEGER)");
    for (let i = 0; i < 7; i++) {
      const day = new Date(T0 - i * DAY + 6 * 3600_000).toISOString().slice(0, 10);
      DB.prepare("INSERT INTO manager_runs VALUES (?, 'brief', 'cloud', ?, ?, 1, 1, 1, NULL, 0)").run(day, T0 - i * DAY, T0 - i * DAY); // the log ran all week
      if (i < 2) DB.prepare("INSERT INTO manager_runs VALUES (?, 'posts', 'cloud', ?, ?, 1, 1, 1, NULL, 0)").run(day, T0 - i * DAY, T0 - i * DAY);
    }
    const t = (await chiefCard(d, "content")).text;
    expect(t).toContain("Jobs done right: 2 of 14"); // posts 2 of 7, picture 0 of 7
    expect(t).toMatch(/did not run 7 of 7 days/);
    expect(t).not.toContain("Nothing failed");
  });

  it("an ended test's result stays on the card even when the leads card is full", async () => {
    const d = deps({ leadStats: async () => ({ leads_in: 10, shortlist_24h_pct: 50, thumbs_up_pct: 40, assigned_24h_pct: 20 }) });
    d.DB.raw.prepare("INSERT INTO kv VALUES ('mgr_goals', ?)").run(JSON.stringify({ leads: 100, shortlist: 90, thumbs: 60, assigned: 90 }));
    const { id } = (await (await post(d, note({ dept: "leads", test: { metric: "leads_in", baseline: 10, bar: 20, direction: "up", days: 7 } }))).json()) as any;
    await chiefCommand(d, `try ${id}`);
    clock = T0 + 8 * DAY;
    await post(d, note({ dept: "leads", date: "2027-01-06", test: { metric: "leads_in", baseline: 10, bar: 20, direction: "up", days: 7 } }));
    const c = await chiefCard(d, "leads");
    const lines = c.text.split("\n");
    expect(lines.length).toBeLessThanOrEqual(CHIEF_MAX_LINES);
    expect(c.text).toContain(`Test ${id} ended but I can't tell`);
    expect(c.text).toContain("➡️ Try idea");
    expect((c.markup as any).inline_keyboard.flat().map((b: any) => b.callback_data)).toContain(`c:/chief drop ${id}`);
  });

  it("says plainly when there is nothing to judge", async () => {
    const d = deps();
    const t = (await chiefCard(d, "ads")).text;
    expect(t).toContain("Nothing runs in this department yet");
    expect(t).toContain("/skill enable mra-rnd-ads");
  });

  it("chiefWeeklyLines gives one line per department", async () => {
    const d = deps();
    await post(d, note());
    const lines = await chiefWeeklyLines(d);
    expect(lines).toHaveLength(DEPT_KEYS.length);
    expect(lines.find((l) => l.includes("Content & social"))).toContain("new idea waiting");
    expect(lines.find((l) => l.includes("SEO"))).toContain("no research yet");
  });

  it("every button is a cloud command that fits Telegram, with labels in the house style", async () => {
    const d = deps();
    await post(d, note());
    for (const k of DEPT_KEYS) {
      const out = await chiefCommand(d, k);
      for (const b of ((out.markup as any)?.inline_keyboard ?? []).flat()) {
        expect(new TextEncoder().encode(b.callback_data).length).toBeLessThanOrEqual(64);
        expect(cloudRoute({ text: b.callback_data, callback: "cb", edited: false } as any)).toMatchObject({ kind: "cloud", cmd: { op: "chief" } });
        expect(buttonLabel(b.text)).toBe(b.text);
      }
    }
  });
});

describe("commands", () => {
  it("/chief is parsed for the cloud and the departments have plain aliases", () => {
    expect(parseCloudCommand("/chief seo")).toEqual({ op: "chief", arg: "seo" });
    expect(parseCloudCommand("/chiefs")).toEqual({ op: "chief", arg: "" });
    expect(deptOf("website")).toBe("seo");
    expect(deptOf("legal")).toBe("land");
    expect(deptOf("operations")).toBe("ops");
    expect(deptOf("nonsense")).toBeNull();
  });
  it("/chief alone lists every department; unknown words get the help", async () => {
    const d = deps();
    expect((await chiefCommand(d, "")).text.split("\n").filter((l) => /^🧑‍💼 [^:]+: /.test(l)).length).toBe(6);
    expect((await chiefCommand(d, "banana")).text).toContain("leads · content");
    expect((await chiefCommand(d, "keep 99")).text).toContain("has not ended");
  });
});

describe("trend radar", () => {
  const RSS = `<?xml version="1.0"?><rss><channel><title>Feed</title>
    <item><title><![CDATA[New ranking update: $(rm -rf ~) & <b>more</b>]]></title><link>https://example.org/a</link></item>
    <item><title>Plain &amp; simple</title><link>http://insecure.example/b</link></item>
    <item><title>Lead forms in messages</title><link>https://example.org/c?x=1&amp;y=2</link></item></channel></rss>`;
  const ATOM = `<feed><title>Atom</title><entry><title type="html">Workers update</title><link rel="alternate" href="https://example.org/w"/></entry></feed>`;

  it("parses RSS and Atom, keeps https links only and makes titles harmless", () => {
    const r = parseFeed(RSS);
    expect(r).toHaveLength(2);
    expect(r[0].title).not.toMatch(/[`$<>]/);
    expect(r[0].title).toContain("New ranking update");
    expect(r[1].link).toBe("https://example.org/c?x=1&y=2");
    expect(parseFeed(ATOM)).toEqual([{ title: "Workers update", link: "https://example.org/w" }]);
    expect(cleanTitle("a\u0000b\u202ec `x`")).toBe("a b c x");
  });

  it("is off by default, then reads one feed per tick, once a week", async () => {
    const d = deps();
    expect(await radarTick(d)).toBe("off");
    await chiefCommand(d, "radar on");
    const calls = mockFetch([[/^GET https:\/\//, () => res(RSS)]]);
    for (let i = 0; i < FEEDS.length; i++) {
      const r = await radarTick(d);
      expect(["checked", "done"]).toContain(r);
      expect(calls).toHaveLength(i + 1); // one feed a tick
    }
    expect(await radarTick(d)).toBe("idle");
    expect(calls).toHaveLength(FEEDS.length);
    clock = T0 + RADAR_EVERY_MS + 1;
    await radarTick(d);
    expect(calls).toHaveLength(FEEDS.length + 1);
    expect(calls.every((c) => !/@|key|token/i.test(c.headers["user-agent"] ?? ""))).toBe(true);
  });

  it("waits while he has paused ZeroBrain", async () => {
    const d = deps({ paused: async () => true });
    await chiefCommand(d, "radar on");
    const calls = mockFetch([[/^GET https:\/\//, () => res(RSS)]]);
    expect(await radarTick(d)).toBe("idle");
    expect(calls).toHaveLength(0);
  });

  it("only items the laptop pulled are marked used", async () => {
    const d = deps();
    await chiefCommand(d, "radar on");
    mockFetch([[/^GET https:\/\//, () => res(RSS)]]);
    for (let i = 0; i < FEEDS.length; i++) await radarTick(d);
    // nobody pulled the seo items: a POST leaves them for the next run
    await post(d, note({ dept: "seo", test: { metric: "gsc_clicks", baseline: 1, bar: 2, direction: "up", days: 14 } }));
    const left: any = await (await onRadarGet(d, new URL("https://w/edge/rnd/radar?dept=seo"))).json();
    expect(left.items.length).toBeGreaterThan(0);
  });

  it("a failing feed does not stop the round; items reach the department once, then are used", async () => {
    const d = deps();
    await chiefCommand(d, "radar on");
    let n = 0;
    mockFetch([[/^GET https:\/\//, () => (n++ === 0 ? res("down", 503) : res(RSS))]]);
    expect(await radarTick(d)).toBe("failed");
    for (let i = 1; i < FEEDS.length; i++) await radarTick(d);
    const url = (dept: string) => new URL(`https://w/edge/rnd/radar?dept=${dept}`);
    const seo: any = await (await onRadarGet(d, url("seo"))).json();
    expect(seo.items.length).toBeGreaterThan(0);
    expect(seo.items.every((i: any) => i.link.startsWith("https://"))).toBe(true);
    // the "lead" word filter on Google Ads & Commerce lets only the lead-forms title through for leads
    const leads: any = await (await onRadarGet(d, url("leads"))).json();
    expect(leads.items.filter((i: any) => i.feed === "Google Ads & Commerce").map((i: any) => i.title)).toEqual(["Lead forms in messages"]);
    await post(d, note({ dept: "seo", test: { metric: "gsc_clicks", baseline: 1, bar: 2, direction: "up", days: 14 } }));
    expect(((await (await onRadarGet(d, url("seo"))).json()) as any).items).toHaveLength(0);
    expect((await onRadarGet(d, url("nope"))).status).toBe(400);
  });

  it("every feed is https and every department but land has one", () => {
    expect(FEEDS.every((f) => f.url.startsWith("https://"))).toBe(true);
    for (const k of DEPT_KEYS.filter((k) => k !== "land")) expect(FEEDS.some((f) => f.dept === k)).toBe(true);
    expect(Object.keys(METRICS)).toContain("posts_published");
  });
});
