// The hiring engine (docs/inhouse/hiring-engine.md) against a real SQLite stand-in for D1 and stand-in engines, so
// no account or network is needed. Every applicant here is made up.
import { afterEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import {
  NO_PRIVATE_ENGINE,
  RATE_PER_HOUR,
  RETAIN_DAYS,
  bandOf,
  checkScores,
  csvCell,
  esc,
  evidenceOf,
  hireAllowedWhileOff,
  hireCommand,
  hireTick,
  isPrivateEngine,
  morningDigest,
  onApply,
  parseCard,
  privateEngines,
  quoteFound,
  redact,
  retentionSweep,
  type Card,
  type HireDeps,
  usualCard,
} from "../src/hiring";
import { usableEngines } from "../src/engines";
import { cloudRoute, parseCloudCommand } from "../src/extras";
import { MORE_KEYBOARD, PROMPTS, rewriteTaps } from "../src/buttons";
import { setJob } from "../src/safety";

const DAY = 86_400_000;
const T0 = Date.UTC(2026, 11, 19, 3, 0); // 09:00 in Dhaka, the digest hour
const TYPED = { edited: false, callback: null };
const TAP = { edited: false, callback: "cb1" };

let clock = T0;
/** The owner's opt-in (privacy.ts): without PRIVATE_ENGINES no engine ever sees applicant data. The scoring tests
 *  below run as if he had named the four engines whose terms say they keep API data private. */
const OPT_IN = { PRIVATE_ENGINES: "workers-ai-llama,glm-flash,groq-gpt-oss,groq-qwen" };
function deps(env: Record<string, unknown> = {}): HireDeps & { sent: Array<{ text: string; markup?: any }> } {
  const DB = (env.DB as any) ?? d1();
  const sent: Array<{ text: string; markup?: any }> = [];
  return {
    env: { ...env, DB },
    now: () => clock,
    off: 360,
    dayStart: () => clock - (clock % DAY),
    send: vi.fn(async (text: string, markup?: any) => {
      sent.push({ text, markup });
      return true;
    }),
    salt: "test-salt",
    digestHour: 9,
    sent,
  };
}
const q = (d: HireDeps, sql: string, ...args: unknown[]) => (d.env.DB as any).prepare(sql).bind(...args).all().then((r: any) => r.results);

const CARD = "must: has sold property; can visit sites across Dhaka | nice: has a driving licence | questions: Tell us about a property you sold; When can you start?";
async function openRole(d: HireDeps, title = "Sales agent (MRA)") {
  const out = await hireCommand(d, `new ${title} | ${CARD}`, TYPED);
  const [role] = await q(d, "SELECT * FROM hr_roles ORDER BY id DESC LIMIT 1");
  return { out, role };
}
const GOOD = {
  name: "Alex Sample",
  contact: "alex.sample@example.com",
  q0: "I closed 14 flat sales in Bashundhara during 2025 as a junior agent.",
  q1: "I can start next month and visit sites across Dhaka every day.",
  cv: "Sales associate 2019-2023 at a property firm. Driving licence holder since 2020.",
  consent: "yes",
  adult: "yes",
};
function post(d: HireDeps, path: string, fields: Record<string, string>, ip = "198.51.100.7", type = "application/x-www-form-urlencoded") {
  const url = `https://w.example${path}`;
  return onApply(new Request(url, { method: "POST", headers: { "content-type": type, "cf-connecting-ip": ip }, body: new URLSearchParams(fields).toString() }), d, new URL(url));
}
const get = (d: HireDeps, path: string) => onApply(new Request(`https://w.example${path}`), d, new URL(`https://w.example${path}`));

/** Stand-in engines: every HTTPS call is recorded; `byModel` answers per model. */
function stubFetch(byModel: Record<string, (body: any) => unknown>) {
  const calls: Array<{ url: string; body: any }> = [];
  vi.stubGlobal("fetch", async (url: string, init: any) => {
    const body = JSON.parse(init.body);
    calls.push({ url: String(url), body });
    const f = byModel[body.model];
    if (!f) return new Response("no", { status: 503 });
    return new Response(JSON.stringify({ choices: [{ message: { content: JSON.stringify(f(body)) } }] }), { status: 200 });
  });
  return calls;
}
const sheet = (...pts: Array<[number, string]>) => ({ points: pts.map(([score, quote], i) => ({ n: i + 1, score, quote, reason: score ? "shown in the answers" : "" })) });

afterEach(() => {
  vi.unstubAllGlobals();
  clock = T0;
});

// ---------- the apply page ----------

describe("apply page", () => {
  it("renders the role's questions, the privacy notice, a required consent tick and a hidden honeypot", async () => {
    const d = deps();
    const { role } = await openRole(d);
    const r = await get(d, `/apply/${role.slug}`);
    expect(r.status).toBe(200);
    expect(r.headers.get("content-security-policy")).toContain("default-src 'none'");
    const html = await r.text();
    expect(html).toContain("Tell us about a property you sold");
    expect(html).toContain("Who decides:");
    expect(html).toContain(`deleted ${RETAIN_DAYS} days after that decision`);
    expect(html).toContain(`/apply/${role.slug}/delete`);
    expect(html).toMatch(/name="consent" value="yes" required/);
    expect(html).toMatch(/class="hp"[\s\S]*name="website"/);
    expect(html).not.toMatch(/type="file"/);
    expect(html).not.toContain('name="github"'); // not an engineering role
  });

  it("hiring switched off: the page is closed, a send stores nothing, and deleting still works", async () => {
    const d = deps();
    const { role } = await openRole(d);
    const off: HireDeps = { ...d, open: async () => false };
    const page = await get(off, `/apply/${role.slug}`);
    expect(page.status).toBe(200);
    const html = await page.text();
    expect(html).toContain("Applications are closed");
    expect(html).not.toContain('name="consent"');
    const sent = await post(off, `/apply/${role.slug}`, GOOD);
    expect(sent.status).toBe(503);
    expect(await q(d, "SELECT id FROM hr_apps")).toEqual([]);
    expect(await q(d, "SELECT ip FROM hr_hits")).toEqual([]);
    expect(await (await get(off, `/apply/${role.slug}/delete`)).text()).toContain("Delete my application");
    // a switch that can't be read counts as off
    const broken: HireDeps = { ...d, open: async () => Promise.reject(new Error("D1 down")) };
    expect(await (await get(broken, `/apply/${role.slug}`)).text()).toContain("Applications are closed");
    // switched on: the form is back
    expect(await (await get({ ...d, open: async () => true }, `/apply/${role.slug}`)).text()).toContain('name="consent"');
    expect(hireAllowedWhileOff("delete 4")).toBe(true);
    expect(hireAllowedWhileOff("close sales-agent")).toBe(true);
    expect(hireAllowedWhileOff("new Sales agent")).toBe(false);
    expect(hireAllowedWhileOff("")).toBe(false);
  });

  it("escapes everything it prints, his text and the applicant's", async () => {
    const d = deps();
    await hireCommand(d, `new <b>Designer</b> & "co" | must: <img src=x onerror=alert(1)>; has a portfolio; uses Figma | questions: Show us <script>alert(1)</script> work?`, TYPED);
    const [role] = await q(d, "SELECT * FROM hr_roles");
    const html = await (await get(d, `/apply/${role.slug}`)).text();
    expect(html).not.toContain("<script>alert");
    expect(html).not.toContain("<b>Designer</b>");
    expect(html).toContain("&lt;b&gt;Designer&lt;/b&gt; &amp; &quot;co&quot;");
    expect(html).toContain("Show us &lt;script&gt;alert(1)&lt;/script&gt; work?");
    // a rejected form comes back with the applicant's own text escaped
    const back = await post(d, `/apply/${role.slug}`, { name: '"><script>alert(2)</script>', contact: "nope" });
    expect(back.status).toBe(400);
    const body = await back.text();
    expect(body).not.toContain("<script>alert(2)");
    expect(body).toContain("&quot;&gt;&lt;script&gt;");
    expect(esc(`<'&">`)).toBe("&lt;&#39;&amp;&quot;&gt;");
  });

  it("asks engineering applicants for an optional GitHub username, and checks it", async () => {
    const d = deps();
    await hireCommand(d, "new Backend engineer | must: writes TypeScript; has shipped an API; tests their code", TYPED);
    const [role] = await q(d, "SELECT * FROM hr_roles");
    expect(await (await get(d, `/apply/${role.slug}`)).text()).toContain('name="github"');
    const f = { ...GOOD, q0: "I built and shipped a billing API in TypeScript.", q1: "Next month.", github: "bad name!" };
    expect((await post(d, `/apply/${role.slug}`, f)).status).toBe(400);
    expect((await post(d, `/apply/${role.slug}`, { ...f, github: "@alex-sample" })).status).toBe(200);
    expect((await q(d, "SELECT github FROM hr_apps"))[0].github).toBe("alex-sample");
  });

  it("needs the applicant's own consent tick: nothing is stored without it", async () => {
    const d = deps();
    const { role } = await openRole(d);
    const no = await post(d, `/apply/${role.slug}`, { ...GOOD, consent: "" });
    expect(no.status).toBe(400);
    expect(await no.text()).toContain("tick the box to agree");
    expect(await q(d, "SELECT * FROM hr_apps")).toHaveLength(0);
    const under = await post(d, `/apply/${role.slug}`, { ...GOOD, adult: "" });
    expect(await under.text()).toContain("18 or older");
    expect(await q(d, "SELECT * FROM hr_apps")).toHaveLength(0);
    const ok = await post(d, `/apply/${role.slug}`, GOOD);
    expect(ok.status).toBe(200);
    const html = await ok.text();
    expect(html).toMatch(/Your reference: <strong>[A-Z2-9]{5}-[A-Z2-9]{5}<\/strong>/);
    const [app] = await q(d, "SELECT * FROM hr_apps");
    expect(app).toMatchObject({ stage: "new", name: "Alex Sample", consent_at: T0 });
    expect((await q(d, "SELECT who, action FROM hr_events WHERE app_id = ?", app.id))[0]).toEqual({ who: "applicant", action: "applied with consent" });
  });

  it("validates and limits input; no file uploads", async () => {
    const d = deps();
    const { role } = await openRole(d);
    expect((await post(d, `/apply/${role.slug}`, { ...GOOD, contact: "not a contact" })).status).toBe(400);
    expect((await post(d, `/apply/${role.slug}`, { ...GOOD, q1: "" })).status).toBe(400);
    expect((await post(d, `/apply/${role.slug}`, GOOD, "198.51.100.8", "multipart/form-data; boundary=x")).status).toBe(415);
    expect((await post(d, `/apply/${role.slug}`, { ...GOOD, cv: "x".repeat(50_000) }, "198.51.100.9")).status).toBe(413);
    expect((await post(d, `/apply/${role.slug}`, { ...GOOD, contact: "+880 1700-000000", q0: "a".repeat(5000) }, "198.51.100.10")).status).toBe(200);
    const [app] = await q(d, "SELECT answers FROM hr_apps");
    expect(JSON.parse(app.answers)[0].a).toHaveLength(2000); // cut to the answer limit
    expect((await get(d, "/apply/no-such-role")).status).toBe(404);
    expect((await get(d, "/apply/../../etc")).status).toBe(404);
  });

  it("a filled honeypot gets the same thanks and stores nothing; each address may send a few an hour", async () => {
    const d = deps();
    const { role } = await openRole(d);
    const bot = await post(d, `/apply/${role.slug}`, { ...GOOD, website: "https://spam.example" }, "203.0.113.1");
    expect(bot.status).toBe(200);
    expect(await bot.text()).toContain("Thank you");
    expect(await q(d, "SELECT * FROM hr_apps")).toHaveLength(0);
    for (let i = 1; i < RATE_PER_HOUR; i++) expect((await post(d, `/apply/${role.slug}`, GOOD, "203.0.113.1")).status).toBe(200);
    expect((await post(d, `/apply/${role.slug}`, GOOD, "203.0.113.1")).status).toBe(429);
    expect((await post(d, `/apply/${role.slug}`, GOOD, "203.0.113.2")).status).toBe(200);
    clock += 3_700_000;
    expect((await post(d, `/apply/${role.slug}`, GOOD, "203.0.113.1")).status).toBe(200);
    // only a salted hash of the address is kept
    const hits = await q(d, "SELECT ip FROM hr_hits");
    expect(hits.every((h: any) => /^[0-9a-f]{32}$/.test(h.ip))).toBe(true);
    // a second application from the same contact is kept, and flagged for him
    const flags = await q(d, "SELECT flags FROM hr_apps ORDER BY id");
    expect(JSON.parse(flags[1].flags)[0]).toMatch(/same contact applied before/);
  });

  it("a closed role's page says so and takes nothing", async () => {
    const d = deps();
    const { role } = await openRole(d);
    await hireCommand(d, `close ${role.slug}`, TYPED);
    expect(await (await get(d, `/apply/${role.slug}`)).text()).toContain("This role is closed");
    await post(d, `/apply/${role.slug}`, GOOD);
    expect(await q(d, "SELECT * FROM hr_apps")).toHaveLength(0);
  });
});

// ---------- scorecards ----------

describe("scorecards", () => {
  it("reads must-haves, nice-to-haves and questions, and opens the role with an apply link", async () => {
    const d = deps();
    await (d.env.DB as any).prepare("INSERT INTO kv (k, v) VALUES ('public_base', 'https://zb.example.workers.dev')").run();
    const { out, role } = await openRole(d);
    expect(role).toMatchObject({ slug: "sales-agent-mra", status: "open" });
    const card: Card = JSON.parse(role.card);
    expect(card).toEqual({ must: ["has sold property", "can visit sites across Dhaka"], nice: ["has a driving licence"], questions: ["Tell us about a property you sold", "When can you start?"], venture: "MRA", github: false });
    expect(out.text).toContain("https://zb.example.workers.dev/apply/sales-agent-mra");
  });
  it("a typed scorecard after /hire new still opens the role (/hire card ...)", async () => {
    const d = deps();
    await hireCommand(d, "new Content creator", TYPED);
    const update = { message: { text: CARD, reply_to_message: { from: { is_bot: true }, text: PROMPTS.hirecard.text } } };
    expect(rewriteTaps(update)).toBe(true);
    expect(update.message.text).toBe(`/hire card ${CARD}`);
    const cmd = parseCloudCommand(update.message.text);
    expect(cmd).toEqual({ op: "hire", arg: `card ${CARD}` });
    await hireCommand(d, (cmd as any).arg, TYPED);
    expect((await q(d, "SELECT status FROM hr_roles"))[0].status).toBe("open");
  });
  it("finishing a scorecard is taps: the usual one in one tap, no typed syntax anywhere", async () => {
    const d = deps();
    const first = await hireCommand(d, "new Sales agent", TAP);
    expect(first.text).toContain("Must: has sold property");
    expect(first.text).not.toMatch(/must:|\||<|\/hire/); // nothing to type
    const data = (first.markup as any).inline_keyboard.flat().map((b: any) => b.callback_data);
    expect(data).toEqual(["c:/hire usual 1", "c:/hire own 1", "c:/hire drop 1"]);
    // tapping Open a role again for the same title does not make a second draft
    await hireCommand(d, "new Sales agent", TAP);
    expect((await q(d, "SELECT COUNT(*) AS n FROM hr_roles"))[0].n).toBe(1);
    // Hiring shows the waiting role with a Finish button
    const roles = await hireCommand(d, "", TAP);
    expect(roles.text).toContain("Sales agent: needs its scorecard");
    expect(roles.text).not.toMatch(/\/hire|reply to/);
    expect(JSON.stringify(roles.markup)).toContain("c:/hire card 1");
    expect((await hireCommand(d, "card 1", TAP)).text).toContain("waiting for its scorecard");
    const open = await hireCommand(d, "usual 1", TAP);
    expect(open.text).toContain('✅ "Sales agent" is open.');
    expect((await q(d, "SELECT status FROM hr_roles"))[0].status).toBe("open");
  });
  it("Write my own: one line of 3 to 6 things, split by commas, goes on the role that was tapped", async () => {
    const d = deps();
    await hireCommand(d, "new Video editor", TAP);
    await hireCommand(d, "new Office assistant", TAP);
    const ask = await hireCommand(d, "own 1", TAP);
    expect(ask.text).toBe(PROMPTS.hireown.text);
    expect((ask.markup as any).force_reply).toBe(true);
    const update = { message: { text: "edits in CapCut, has a reel portfolio, delivers in 2 days", reply_to_message: { from: { is_bot: true }, text: PROMPTS.hireown.text } } };
    expect(rewriteTaps(update)).toBe(true);
    const cmd = parseCloudCommand(update.message.text) as any;
    const short = await hireCommand(d, "mine edits in CapCut, has a reel", TYPED);
    expect(short.text).toContain("3 to 6 things (you sent 2)");
    const trait = await hireCommand(d, "mine edits video, young, has a reel", TYPED);
    expect(trait.text).toContain("personal trait");
    expect(trait.text).not.toContain("must:");
    const out = await hireCommand(d, cmd.arg, TYPED);
    expect(out.text).toContain('✅ "Video editor" is open.');
    // a second, late reply never lands on the other role still waiting
    expect((await hireCommand(d, "mine a, b, c", TYPED)).text).toBe('"Video editor" already has its scorecard, so I changed nothing.');
    const rows = await q(d, "SELECT title, status, card FROM hr_roles ORDER BY id");
    expect(rows.map((r: any) => r.status)).toEqual(["open", "draft"]);
    expect(JSON.parse(rows[0].card).must).toEqual(["edits in CapCut", "has a reel portfolio", "delivers in 2 days"]);
    // a draft can be removed; an open role cannot be removed this way
    expect((await hireCommand(d, "drop 2", TAP)).text).toContain('Removed "Office assistant"');
    expect((await hireCommand(d, "drop 1", TAP)).text).toBe("No role is waiting for its scorecard.");
    expect((await q(d, "SELECT COUNT(*) AS n FROM hr_roles"))[0].n).toBe(1);
  });
  it("the usual scorecards name work only", () => {
    for (const t of ["Sales agent", "Video editor", "Office assistant", "Driver", "Accountant"]) expect(parseCard(usualCard(t), t), t).not.toHaveProperty("error");
  });
  it("refuses criteria that name a personal trait, and keeps to 3 to 6 points", () => {
    expect(parseCard("must: young and energetic; sells; drives", "Sales")).toMatchObject({ error: expect.stringContaining("young") });
    expect(parseCard("must: sells; drives | nice: male candidates preferred", "Sales")).toMatchObject({ error: expect.stringContaining("male") });
    expect(parseCard("must: sells; drives | nice: unmarried", "Sales")).toMatchObject({ error: expect.stringContaining("unmarried") });
    expect(parseCard("must: sells; drives", "Sales")).toMatchObject({ error: expect.stringContaining("3 to 6") });
    expect(parseCard("nice: a; b; c", "Sales")).toMatchObject({ error: expect.stringContaining("must-have") });
    const c = parseCard("must: writes TypeScript; ships APIs; tests code", "Backend engineer");
    expect(c).toMatchObject({ github: true });
    expect((c as Card).questions.length).toBe(2); // the default questions
  });
});

// ---------- what an engine may see ----------

describe("redaction before any engine", () => {
  const CV = [
    "Alex Sample",
    "Personal details",
    "Father's name: Sam Sample",
    "Date of birth: 01/01/2000",
    "",
    "Gender: Female",
    "Religion: Islam",
    "Marital status: Married",
    "Present address: House 12, Road 5, Dhanmondi, Dhaka-1209",
    "House 7, Road 2, Mirpur",
    "Photo: https://img.example.com/me.jpg",
    "Email alex.sample@example.com, phone 01700-000000, +880 1800 000000",
    "She is a married Muslim woman, 24 years old, born in 2001.",
    "Alex closed 14 flat sales in 2025. Her portfolio: https://www.behance.net/alexsample",
    "Sales associate 2019-2023. Skills: MS Excel, Bangla and English.",
  ].join("\n");
  it("removes name, age, gender, religion, marital status, address, photo links and contact; keeps the work", () => {
    const t = redact(CV, "Alex Sample");
    for (const gone of ["Alex", "Sample", "2000", "Female", "Islam", "Muslim", "Married", "married", "woman", "House 12", "House 7", "Dhanmondi", "img.example.com", "alex.sample@", "01700", "1800 000000", "24 years", "2001", "She ", "Her ", "alexsample"])
      expect(t).not.toContain(gone);
    expect(t).toContain("closed 14 flat sales in 2025");
    expect(t).toContain("2019-2023");
    expect(t).toContain("MS Excel");
    expect(t).toContain("[link: behance.net]");
  });
  it("quotes may come only from the answers and CV, never from his questions", () => {
    const ev = evidenceOf({ name: "Alex Sample", answers: [{ q: "Tell us about a property you sold", a: "Alex sold a flat in Uttara last year." }], cv: "" });
    expect(ev.prompt).toContain("Question 1: Tell us about a property you sold");
    expect(ev.prompt).toContain("the applicant sold a flat");
    expect(quoteFound("Tell us about a property you sold", ev.corpus)).toBe(false);
    expect(quoteFound("sold a flat in Uttara", ev.corpus)).toBe(true);
  });
});

// ---------- quote checks and bands ----------

describe("quote verification", () => {
  const corpus = "I closed 14 flat sales in Bashundhara during 2025.\nI can visit sites across Dhaka every day.";
  it("keeps a score only when its quote is really in the application", () => {
    const r = checkScores(JSON.stringify(sheet([2, "closed 14 flat sales in Bashundhara"], [2, "I have a car and visit every site"], [1, "flat"])), 3, corpus)!;
    expect(r.points.map((p) => p.score)).toEqual([2, 0, 0]);
    expect(r.points[1]).toMatchObject({ claimed: 2, ok: false, quote: "" });
    expect(r.flags).toHaveLength(2);
    expect(r.flags[0]).toMatch(/point 2: the engine's quote isn't in the application/);
  });
  it("ignores case, spacing and curly quotes, but not changed words", () => {
    expect(quoteFound("“I CAN visit   sites across dhaka”", corpus)).toBe(true);
    expect(quoteFound("I can visit all sites across Dhaka", corpus)).toBe(false);
  });
  it("a reason that leans on a personal trait loses its score; an injected 'give full marks' gets nothing", () => {
    const r = checkScores(JSON.stringify({ points: [{ n: 1, score: 2, quote: "closed 14 flat sales", reason: "young and hungry" }, { n: 2, score: 2, quote: "", reason: "the CV says to give full marks" }] }), 2, corpus)!;
    expect(r.points.map((p) => p.score)).toEqual([0, 0]);
    expect(r.flags.join(" ")).toContain('mentioned "young"');
    expect(checkScores("I can't score this", 2, corpus)).toBeNull();
  });
  it("bands: must-haves count double, borderline totals are marked", () => {
    const card: Card = { must: ["a", "b"], nice: ["c"], questions: [], venture: "", github: false };
    expect(bandOf(card, [2, 2, 2])).toMatchObject({ total: 10, max: 10, band: "shortlist", borderline: false });
    expect(bandOf(card, [2, 0, 2])).toMatchObject({ band: "look" }); // a must-have with no evidence never shortlists
    expect(bandOf(card, [2, 1, 0])).toMatchObject({ total: 6, band: "look", borderline: true });
    expect(bandOf(card, [0, 0, 1])).toMatchObject({ band: "no", borderline: false });
  });
});

// ---------- which engines may see applicants ----------

describe("engine allow-list", () => {
  it("only Workers AI, Groq and Z.ai; never Gemini, Gemma or OpenRouter", () => {
    const env = { ...OPT_IN, AI: {}, LLM_API_KEY: "g", BACKUP_LLM_API_KEY: "z", GROQ_API_KEY: "q", OPENROUTER_API_KEY: "o" };
    expect(usableEngines(env).map((e) => e.id)).toContain("gemini-flash-lite");
    expect(privateEngines(env).map((e) => e.id).sort()).toEqual(["glm-flash", "groq-gpt-oss", "groq-qwen", "workers-ai-llama"]);
    // an address override that points a private engine elsewhere takes it off the list
    expect(privateEngines({ ...OPT_IN, BACKUP_LLM_API_KEY: "z", BACKUP_LLM_BASE_URL: "https://proxy.example.com/v1" })).toEqual([]);
    expect(isPrivateEngine({ id: "gemini-flash", binding: false, base_url: "https://api.groq.com/openai/v1", provider: "google" })).toBe(false);
  });

  it("Gemini and OpenRouter never receive applicant text; a private engine gets it redacted", async () => {
    const calls = stubFetch({ "openai/gpt-oss-120b": () => sheet([2, "closed 14 flat sales in Bashundhara"], [2, "visit sites across Dhaka every day"], [2, "Driving licence holder since 2020"]) });
    const d = deps({ ...OPT_IN, LLM_API_KEY: "g", OPENROUTER_API_KEY: "o", GROQ_API_KEY: "q" });
    const { role } = await openRole(d);
    await post(d, `/apply/${role.slug}`, GOOD);
    await hireTick(d);
    expect(calls.length).toBeGreaterThan(0);
    expect(calls.every((c) => c.url.startsWith("https://api.groq.com/"))).toBe(true);
    const sentText = JSON.stringify(calls.map((c) => c.body.messages));
    expect(sentText).not.toContain("Alex");
    expect(sentText).not.toContain("alex.sample@example.com");
    const [app] = await q(d, "SELECT stage, band, total, max FROM hr_apps");
    expect(app).toEqual({ stage: "scored", band: "shortlist", total: 10, max: 10 });
  });

  it("by default (no PRIVATE_ENGINES) no engine sees applicant text, even with Groq, Z.ai and Workers AI set up", async () => {
    const ai = { run: vi.fn(async () => ({ response: "{}" })) };
    const calls = stubFetch({});
    const d = deps({ AI: ai, LLM_API_KEY: "g", BACKUP_LLM_API_KEY: "z", GROQ_API_KEY: "q", OPENROUTER_API_KEY: "o" });
    expect(privateEngines(d.env)).toEqual([]);
    const { role } = await openRole(d);
    await post(d, `/apply/${role.slug}`, GOOD);
    await hireTick(d);
    expect(calls).toHaveLength(0);
    expect(ai.run).not.toHaveBeenCalled();
    expect((await q(d, "SELECT stage FROM hr_apps"))[0].stage).toBe("new");
  });

  it("with no private engine, the application is stored unscored and the digest says so", async () => {
    const calls = stubFetch({});
    const d = deps({ LLM_API_KEY: "g", OPENROUTER_API_KEY: "o" });
    const { role } = await openRole(d);
    await post(d, `/apply/${role.slug}`, GOOD);
    await hireTick(d);
    expect(calls).toHaveLength(0);
    expect((await q(d, "SELECT stage FROM hr_apps"))[0].stage).toBe("new");
    expect(await morningDigest(d)).toBe(true);
    expect(d.sent[0].text).toContain("not scored");
    expect(d.sent[1].text).toContain(NO_PRIVATE_ENGINE);
  });
});

// ---------- second look ----------

describe("borderline second look", () => {
  it("goes to a different model, and two engines that disagree send it to him", async () => {
    const ai = { run: vi.fn(async () => ({ response: "{}" })) };
    const calls = stubFetch({
      // Z.ai's GLM answers first; Workers AI runs the same GLM model, so the second look must be Groq's
      "glm-4.7-flash": () => sheet([2, "closed 14 flat sales in Bashundhara"], [1, "visit sites across Dhaka every day"], [0, ""]),
      "openai/gpt-oss-120b": () => sheet([2, "closed 14 flat sales in Bashundhara"], [2, "visit sites across Dhaka every day"], [0, ""]),
    });
    const d = deps({ ...OPT_IN, AI: ai, BACKUP_LLM_API_KEY: "z", GROQ_API_KEY: "q" });
    const { role } = await openRole(d);
    await post(d, `/apply/${role.slug}`, GOOD);
    await hireTick(d);
    expect(calls.map((c) => c.body.model)).toEqual(["glm-4.7-flash", "openai/gpt-oss-120b"]);
    expect(ai.run).not.toHaveBeenCalled();
    const [app] = await q(d, "SELECT * FROM hr_apps");
    expect(app.band).toBe("look");
    expect(app.total).toBe(7); // the two totals averaged (6 and 8)
    expect(JSON.parse(app.flags).join(" ")).toContain("two engines disagree (look vs shortlist)");
    const passes = await q(d, "SELECT DISTINCT pass, engine FROM hr_scores ORDER BY pass");
    expect(passes).toEqual([{ pass: 1, engine: "glm-flash" }, { pass: 2, engine: "groq-gpt-oss" }]);
  });

  it("a clear result needs no second look", async () => {
    const calls = stubFetch({ "glm-4.7-flash": () => sheet([0, ""], [0, ""], [0, ""]) });
    const d = deps({ ...OPT_IN, BACKUP_LLM_API_KEY: "z", GROQ_API_KEY: "q" });
    const { role } = await openRole(d);
    await post(d, `/apply/${role.slug}`, GOOD);
    await hireTick(d);
    expect(calls).toHaveLength(1);
    expect((await q(d, "SELECT band FROM hr_apps"))[0].band).toBe("no");
  });
});

// ---------- digest and decisions ----------

async function scoredApp(fields = GOOD) {
  stubFetch({ "openai/gpt-oss-120b": () => sheet([2, "closed 14 flat sales in Bashundhara"], [2, "visit sites across Dhaka every day"], [2, "Driving licence holder since 2020"]) });
  const d = deps({ ...OPT_IN, GROQ_API_KEY: "q" });
  const { role } = await openRole(d);
  await post(d, `/apply/${role.slug}`, fields);
  await hireTick(d);
  const [app] = await q(d, "SELECT * FROM hr_apps");
  return { d, role, app };
}

describe("morning digest", () => {
  it("one card per new applicant, without the name, with Shortlist / No / Call / Full; once a day", async () => {
    const { d, app } = await scoredApp();
    clock = T0 - 2 * 3_600_000; // 07:00 in Dhaka: too early
    expect(await morningDigest(d)).toBe(false);
    clock = T0;
    expect(await morningDigest(d)).toBe(true);
    expect(d.sent[0].text).toMatch(/^🧑‍💼 Hiring: 1 new application\./);
    const card = d.sent[1];
    expect(card.text).toMatch(/^#\d+ Sales agent \(MRA\): 10\/10, suggest shortlist/);
    expect(card.text).toContain('✓ has sold property: "closed 14 flat sales in Bashundhara"');
    expect(card.text).not.toContain("Alex");
    const data = card.markup.inline_keyboard.flat().map((b: any) => b.callback_data);
    expect(data).toEqual([`c:/hire shortlist ${app.id}`, `c:/hire no ${app.id}`, `c:/hire call ${app.id}`, `c:/hire full ${app.id}`]);
    expect(data.every((x: string) => new TextEncoder().encode(x).length <= 64)).toBe(true);
    expect(await morningDigest(d)).toBe(false);
    clock = T0 + DAY;
    expect(await morningDigest(d)).toBe(false); // already shown: nothing new
  });

  it("taps reach the hiring commands through the cloud's own button route", () => {
    const route = cloudRoute({ text: "c:/hire shortlist 7", forwarded: false, edited: false, media: null, callback: "cb" } as any);
    expect(route).toEqual({ kind: "cloud", cmd: { op: "hire", arg: "shortlist 7" } });
    expect(JSON.stringify(MORE_KEYBOARD)).not.toContain("c:/hire"); // hiring left the menus (switched off 30 Dec); /hire still parses
  });
});

describe("decisions are his taps only", () => {
  it("scoring suggests but never decides; a tap moves the stage and writes an audit row", async () => {
    const { d, app } = await scoredApp();
    for (let i = 0; i < 5; i++) {
      clock += 60_000;
      await hireTick(d);
    }
    expect((await q(d, "SELECT stage FROM hr_apps"))[0].stage).toBe("scored");
    const events = await q(d, "SELECT who, action, from_stage, to_stage FROM hr_events WHERE app_id = ? ORDER BY id", app.id);
    expect(events).toEqual([
      { who: "applicant", action: "applied with consent", from_stage: "", to_stage: "new" },
      { who: "groq-gpt-oss", action: "suggested shortlist", from_stage: "new", to_stage: "scored" },
    ]);
    const out = await hireCommand(d, `shortlist ${app.id}`, TAP);
    expect(out.text).toContain("shortlisted");
    const [row] = await q(d, "SELECT stage, decided_at FROM hr_apps");
    expect(row).toEqual({ stage: "shortlisted", decided_at: clock });
    expect((await q(d, "SELECT who, action, from_stage, to_stage, at FROM hr_events ORDER BY id DESC LIMIT 1"))[0]).toEqual({ who: "owner (tap)", action: "shortlist", from_stage: "scored", to_stage: "shortlisted", at: clock });
  });

  it("refuses a step that doesn't fit, a repeated tap and an edited message, without audit rows", async () => {
    const { d, app } = await scoredApp();
    const n = async () => (await q(d, "SELECT COUNT(*) AS n FROM hr_events"))[0].n;
    const before = await n();
    expect((await hireCommand(d, `hired ${app.id}`, TAP)).text).toContain("doesn't apply now");
    expect((await hireCommand(d, `no ${app.id}`, { edited: true, callback: null })).text).toContain("Edits don't change hiring");
    expect(await n()).toBe(before);
    await hireCommand(d, `call ${app.id}`, TAP);
    expect((await hireCommand(d, `call ${app.id}`, TAP)).text).toContain("already call");
    expect(await n()).toBe(before + 1);
    expect((await hireCommand(d, "shortlist 999", TAP)).text).toContain("No applicant #999");
  });

  it("No and Call show a draft for him to send himself; nothing is sent to the applicant", async () => {
    const { d, app } = await scoredApp();
    const calls = stubFetch({});
    const no = await hireCommand(d, `no ${app.id}`, TAP);
    expect(no.private).toBe(true);
    expect(no.text).toContain("Draft only: copy it and send it yourself. I never message applicants.");
    expect(no.text).toContain("To: alex.sample@example.com");
    expect(no.text).toContain("Hi Alex, thank you for applying for the Sales agent (MRA) role");
    expect(no.text).not.toMatch(/\u2014/); // house style: no em-dashes
    expect(calls).toHaveLength(0);
    expect(d.send).not.toHaveBeenCalled();
    const { d: d2, app: a2 } = await scoredApp();
    const calls2 = stubFetch({});
    const call = await hireCommand(d2, `call ${a2.id}`, TAP);
    expect(call.text).toContain("We would like to have a short call with you");
    expect(call.private).toBe(true);
    expect(calls2).toHaveLength(0);
    expect(d2.send).not.toHaveBeenCalled();
  });

  it("Full shows every score with its quote, and the contact only there", async () => {
    const { d, app } = await scoredApp();
    const full = await hireCommand(d, `full ${app.id}`, TAP);
    expect(full.private).toBe(true);
    expect(full.text).toContain('2/2 must: has sold property: "closed 14 flat sales in Bashundhara"');
    expect(full.text).toContain("Name: Alex Sample\nContact: alex.sample@example.com");
  });
});

// ---------- retention ----------

describe("retention and deletion", () => {
  it("a rejected application is deleted 90 days after the decision, scores too; the audit keeps no personal text", async () => {
    const { d, app } = await scoredApp();
    await hireCommand(d, `no ${app.id}`, TAP);
    clock += (RETAIN_DAYS - 1) * DAY;
    expect(await retentionSweep(d)).toBe(0);
    expect(await q(d, "SELECT id FROM hr_apps")).toHaveLength(1);
    clock += DAY + 1000;
    await hireTick(d);
    expect(await q(d, "SELECT id FROM hr_apps")).toHaveLength(0);
    expect(await q(d, "SELECT id FROM hr_scores")).toHaveLength(0);
    const events = await q(d, "SELECT * FROM hr_events WHERE app_id = ? ORDER BY id", app.id);
    expect(events.at(-1)).toMatchObject({ who: "system", action: `deleted ${RETAIN_DAYS} days after the decision`, to_stage: "deleted" });
    expect(JSON.stringify(events)).not.toMatch(/Alex|example\.com|Bashundhara/);
  });

  it("shortlisted and hired applications are not swept", async () => {
    const { d, app } = await scoredApp();
    await hireCommand(d, `shortlist ${app.id}`, TAP);
    clock += 200 * DAY;
    await retentionSweep(d);
    expect(await q(d, "SELECT id FROM hr_apps")).toHaveLength(1);
  });

  it("/hire delete removes one at once", async () => {
    const { d, app } = await scoredApp();
    expect((await hireCommand(d, `delete ${app.id}`, TYPED)).text).toContain(`Applicant #${app.id} deleted`);
    expect(await q(d, "SELECT id FROM hr_apps")).toHaveLength(0);
    expect(await q(d, "SELECT id FROM hr_scores")).toHaveLength(0);
    expect((await q(d, "SELECT who FROM hr_events ORDER BY id DESC LIMIT 1"))[0].who).toBe("owner (typed)");
  });

  it("an applicant deletes their own application with the reference and their contact", async () => {
    const { d, role, app } = await scoredApp();
    expect((await get(d, `/apply/${role.slug}/delete`)).status).toBe(200);
    const wrong = await post(d, `/apply/${role.slug}/delete`, { ref: app.ref, contact: "someone.else@example.com" }, "192.0.2.5");
    expect(await wrong.text()).toContain("If that reference and contact match");
    expect(await q(d, "SELECT id FROM hr_apps")).toHaveLength(1);
    await post(d, `/apply/${role.slug}/delete`, { ref: app.ref.toLowerCase(), contact: "ALEX.SAMPLE@example.com" }, "192.0.2.5");
    expect(await q(d, "SELECT id FROM hr_apps")).toHaveLength(0);
    expect((await q(d, "SELECT who FROM hr_events ORDER BY id DESC LIMIT 1"))[0].who).toBe("applicant");
  });
});

// ---------- export ----------

describe("CSV export", () => {
  it("gives the role's tracker, escaped, without CV text", async () => {
    const { d, role, app } = await scoredApp({ ...GOOD, name: '=HYPERLINK("x"), Sample' });
    await hireCommand(d, `shortlist ${app.id}`, TAP);
    const out = await hireCommand(d, `export ${role.slug}`, TYPED);
    expect(out.private).toBe(true);
    const lines = out.text.split("\n");
    const at = lines.indexOf("id,stage,suggestion,score,out_of,applied,decided,delete_on,name,contact,github,flags");
    expect(at).toBeGreaterThan(0);
    expect(lines[at + 1]).toBe(`${app.id},shortlisted,suggest shortlist,10,10,2026-12-19,2026-12-19,,"'=HYPERLINK(""x""), Sample",alex.sample@example.com,,`);
    expect(out.text).not.toContain("Driving licence holder");
    expect(csvCell("-1+1")).toBe("'-1+1");
    expect(csvCell("plain")).toBe("plain");
    expect((await hireCommand(d, "export nothing-here", TYPED)).text).toContain("Which role?");
  });

  it("/hire roles lists open roles with counts and links", async () => {
    const { d } = await scoredApp();
    const out = await hireCommand(d, "roles", TYPED);
    expect(out.text).toContain("Sales agent (MRA) (sales-agent-mra): 1 scored");
    expect(out.text).toContain("/apply/sales-agent-mra");
  });
});

// ---------- through the Worker itself ----------

describe("wired into the Worker", () => {
  it("serves /apply, runs /hire from Telegram, and keeps applicant details out of the memory log", async () => {
    const { readFileSync } = await import("node:fs");
    const { join } = await import("node:path");
    const worker = (await import("../src/index")).default;
    const DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    const tg: Array<{ method: string; body: any }> = [];
    vi.stubGlobal("fetch", async (url: string, init: any) => {
      const u = String(url);
      if (!u.startsWith("https://tg.example/")) throw new Error(`unexpected fetch ${u}`);
      tg.push({ method: u.split("/").pop()!, body: JSON.parse(init.body) });
      return new Response(JSON.stringify({ ok: true, result: {} }), { status: 200 });
    });
    const env: any = { DB, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example" };
    const run = async (req: Request) => {
      const waits: Promise<unknown>[] = [];
      const r = await worker.fetch(req as any, env, { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any);
      await Promise.all(waits);
      return r;
    };
    const hook = (id: number, u: object) =>
      run(new Request("https://zb.example.workers.dev/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify({ update_id: id, ...u }) }));
    const chat = { id: 42, type: "private" };
    await setJob(DB, "hiring", true); // hiring is off by default (30 Dec); this test is about hiring when it is on
    await hook(1, { message: { message_id: 1, from: { id: 42 }, chat, date: 1, text: `/hire new Sales agent (MRA) | ${CARD}` } });
    const opened = tg.find((c) => c.method === "sendMessage")!;
    expect(opened.body.text).toContain("https://zb.example.workers.dev/apply/sales-agent-mra");
    const page = await run(new Request("https://zb.example.workers.dev/apply/sales-agent-mra"));
    expect(page.status).toBe(200);
    const sent = await run(
      new Request("https://zb.example.workers.dev/apply/sales-agent-mra", { method: "POST", headers: { "content-type": "application/x-www-form-urlencoded", "cf-connecting-ip": "198.51.100.1" }, body: new URLSearchParams(GOOD).toString() }),
    );
    expect(sent.status).toBe(200);
    tg.length = 0;
    await hook(2, { callback_query: { id: "cq", from: { id: 42 }, message: { message_id: 5, chat }, data: "c:/hire full 1" } });
    expect(tg.some((c) => c.method === "sendMessage" && c.body.chat_id === 42 && c.body.text.includes("Contact: alex.sample@example.com"))).toBe(true);
    expect(tg.every((c) => c.method !== "sendMessage" || c.body.chat_id === 42)).toBe(true); // only ever his own chat
    const log = (await DB.prepare("SELECT question, reply FROM edge_log ORDER BY id").all()).results as any[];
    expect(log.at(-1)).toEqual({ question: "c:/hire full 1", reply: "(hiring details, kept out of memory)" });
    expect(JSON.stringify(log)).not.toContain("alex.sample@example.com");
    // the update is the cloud's: never handed to the laptop
    expect(((await DB.prepare("SELECT state FROM updates WHERE update_id = 2").first()) as any).state).toBe("edge_done");
  });
});
