// Department chiefs (30 Dec 2026): for each of MRA's six departments, an honest chief that
//  - keeps the laptop's nightly R&D summaries (skills/mra-rnd-<dept>, POST /edge/rnd, laptop key),
//  - answers /chief <dept> with a candid scorecard (this week's numbers vs his goals, what went wrong, the top 3
//    improvements with their strength of evidence, open experiments),
//  - turns an idea he taps "Try it" on into an experiment (metric, baseline, end date) and, when it ends, says
//    pass / fail / can't tell from the data and recommends keep or drop,
//  - checks a short list of official feeds once a week (0 tokens) and hands new titles to the next R&D run.
// It never changes a rule, prompt, schedule or anything live. Only his taps start, keep or drop anything. It sends
// no message of its own: it answers /chief, and chiefWeeklyLines() is there for the Saturday review.
//
// ---------------------------------------------------------------------------------------------------------------
// CONTRACT 1, laptop -> Worker: POST /edge/rnd   (header x-edge-key: <EDGE_KEY>, the laptop's existing key)
//   {"dept":"leads|content|seo|ads|land|ops", "date":"YYYY-MM-DD",
//    "new":[{"text":"<= 160 chars","strength":"official|large_study|case_study|opinion"}]  (<= 3),
//    "try":"<= 200 chars", "stop":"<= 160 chars" | null,
//    "evidence":"official|large_study|case_study|opinion",
//    "test":{"metric":"<a key of METRICS>", "baseline":number|null, "bar":number, "direction":"up|down", "days":7..42},
//    "sources":[{"title":"<= 120","url":"https://...","date":"YYYY-MM-DD"|null,"strength":"official|large_study|case_study|opinion"}]  (<= 8)}
//   -> {"ok":true,"id":<experiment id>|null}. Idempotent on (dept, date): a repeat replaces the note, never adds a
//   second proposal. Rejected (400): unknown dept/metric, bad date, anything too long, non-https links, a text field
//   with a phone number (Bangladeshi mobile, or "+" and 8+ digits; dates and ranges are fine) or an email address,
//   or a link with an email address in it. A POST can only create a proposal; it never starts one.
// CONTRACT 2, laptop <- Worker: GET /edge/rnd/radar?dept=<dept>   (same key)
//   -> {"ok":true,"items":[{"title","link","feed","seen":"YYYY-MM-DD"}]}  (<= 20 new items from the last 21 days,
//   not yet used by a run of that department; titles are cleaned to plain text). Items a GET handed out are
//   marked used by that department's next POST; items it never pulled stay for the next run.
// ---------------------------------------------------------------------------------------------------------------
// MERGE NOTE (manager branch, zb/manager): the chief does not import manager.ts. It reads the manager's D1 rows
// directly when they exist (manager_runs, kv mgr_goals) and returns "no runs log yet" otherwise. After the merge,
// ChiefDeps.leadStats can be wired to the Lead Desk's leadStats (same shape as manager.ts LeadStats), and the
// manager's weeklyText can append chiefWeeklyLines(); note WEEKLY_MAX_LINES = 12 there, so either fold the six
// lines into one "Chiefs:" line or raise the cap.

import { cmdBtn, kb, type Markup } from "./buttons";
import { localDateKey } from "./extras";

const MIN = 60_000;
const DAY = 86_400_000;

export type Out = { text: string; markup?: Markup };
export type Strength = "official" | "large_study" | "case_study" | "opinion";
export const STRENGTHS: Strength[] = ["official", "large_study", "case_study", "opinion"];
const STRENGTH_WORD: Record<Strength, string> = { official: "official", large_study: "large study", case_study: "case study", opinion: "opinion" };

export type DeptKey = "leads" | "content" | "seo" | "ads" | "land" | "ops";
export const DEPTS: Record<DeptKey, { name: string; jobs: string[]; goals: string[]; aliases: string[] }> = {
  leads: { name: "Leads & sales", jobs: ["leaddesk", "scout"], goals: ["leads", "shortlist", "thumbs", "assigned"], aliases: ["lead", "sales", "leaddesk", "scout"] },
  content: { name: "Content & social", jobs: ["posts", "picture"], goals: ["posts"], aliases: ["social", "posts", "captions", "video"] },
  seo: { name: "SEO", jobs: ["website"], goals: [], aliases: ["website", "search", "site"] },
  ads: { name: "Paid ads", jobs: [], goals: [], aliases: ["ad", "paid", "boost"] },
  land: { name: "Land & legal checks", jobs: ["landlook", "plotfind"], goals: [], aliases: ["legal", "papers", "rajuk", "dlrms"] },
  ops: { name: "Operations", jobs: ["compaction", "health", "brief", "pack", "scorecard", "learn", "teach", "mirror"], goals: ["budget"], aliases: ["operations", "manager", "budget", "reliability"] },
};
export const DEPT_KEYS = Object.keys(DEPTS) as DeptKey[];

export function deptOf(word: string): DeptKey | null {
  const w = word.trim().toLowerCase();
  if (!w) return null;
  for (const k of DEPT_KEYS) if (k === w || DEPTS[k].aliases.includes(w)) return k;
  return null;
}

/** Goal keys the manager keeps in kv mgr_goals (manager.ts GOALS), with how to read them. */
const GOAL_INFO: Record<string, { label: string; pct?: boolean; most?: boolean }> = {
  leads: { label: "Leads in" },
  shortlist: { label: "Shortlist decided within a day", pct: true },
  thumbs: { label: "Leads you liked", pct: true },
  assigned: { label: "Leads given to someone within a day", pct: true },
  posts: { label: "Posts published" },
  budget: { label: "Busiest free AI day", pct: true, most: true },
};

/** Same shape as manager.ts LeadStats (percentages 0-100). */
export interface LeadStats {
  leads_in?: number;
  shortlist_24h_pct?: number;
  thumbs_up_pct?: number;
  assigned_24h_pct?: number;
}

export interface ChiefDeps {
  DB: D1Database;
  now(): number;
  /** owner's clock offset in minutes (Dhaka +360) */
  off: number;
  /** Lead Desk counts for a week (stub until the Lead Desk lands; see MERGE NOTE) */
  leadStats?(fromDay: string, toDay: string): Promise<LeadStats>;
  /** a metric reader for keys this file cannot count itself (GSC, GA4, ads...); null = no data */
  extraMetric?(key: string, from: number, to: number): Promise<number | null>;
  /** /stop: the radar waits while he has paused ZeroBrain */
  paused?(): Promise<boolean>;
  /** for the radar; defaults to the global fetch */
  fetch?: typeof fetch;
}

// ---------------- metrics an experiment may use ----------------

type Reader = (d: ChiefDeps, from: number, to: number) => Promise<number | null>;
const count = (sql: string): Reader => async (d, from, to) => {
  try {
    const r = await d.DB.prepare(sql).bind(from, to).first<{ n: number }>();
    return r ? Number(r.n) : null;
  } catch {
    return null; // the table is not there yet
  }
};
const jobsPassed = (jobs: string[] | null): Reader => async (d, from, to) => {
  try {
    const days: string[] = [];
    for (let t = from; t < to; t += DAY) days.push(localDateKey(t, d.off));
    if (!days.length) return null;
    const marks = days.map(() => "?").join(",");
    const jm = jobs ? ` AND job IN (${jobs.map(() => "?").join(",")})` : "";
    const r = await d.DB.prepare(`SELECT COUNT(*) AS n, SUM(ok) AS ok FROM manager_runs WHERE day IN (${marks})${jm}`).bind(...days, ...(jobs ?? [])).first<{ n: number; ok: number }>();
    if (!r || !r.n) return null;
    return Math.round((Number(r.ok) / Number(r.n)) * 100);
  } catch {
    return null;
  }
};

/** Every metric an R&D test may name. A metric without a reader here is counted by deps.extraMetric, or by the
 *  owner (/chief result <id> <number>); without either, the end result is "can't tell", never a pass. */
export const METRICS: Record<string, { label: string; unit?: "%"; read?: Reader }> = {
  posts_published: { label: "posts published", read: count("SELECT COUNT(*) AS n FROM sched_results WHERE step = 'done' AND done_at >= ? AND done_at < ?") },
  ig_comments: { label: "Instagram/Facebook comments", read: count("SELECT COUNT(*) AS n FROM ig_events WHERE at >= ? AND at < ?") },
  ig_leads: { label: "leads from comments and DMs", read: count("SELECT COUNT(*) AS n FROM ig_leads WHERE at >= ? AND at < ?") },
  jobs_passed_pct: { label: "jobs passed", unit: "%", read: jobsPassed(null) },
  leads_jobs_passed_pct: { label: "Lead Desk and scout runs passed", unit: "%", read: jobsPassed(DEPTS.leads.jobs) },
  content_jobs_passed_pct: { label: "post jobs passed", unit: "%", read: jobsPassed(DEPTS.content.jobs) },
  land_jobs_passed_pct: { label: "land lookups passed", unit: "%", read: jobsPassed(DEPTS.land.jobs) },
  leads_in: { label: "leads in" },
  thumbs_up_pct: { label: "leads you liked", unit: "%" },
  post_reach: { label: "post reach" },
  post_saves: { label: "post saves" },
  video_views: { label: "video views" },
  gsc_clicks: { label: "Google Search clicks" },
  gsc_ctr_pct: { label: "Google Search click rate", unit: "%" },
  ga4_sessions: { label: "website visits" },
  calc_uses: { label: "property calculator uses" },
  ad_cost_per_lead: { label: "ad cost per lead (BDT)" },
  ad_leads: { label: "leads from ads" },
  land_checks: { label: "land checks done" },
  site_visits: { label: "site visits" },
};

export async function measure(d: ChiefDeps, key: string, from: number, to: number): Promise<number | null> {
  const m = METRICS[key];
  if (!m) return null;
  if (m.read) {
    const v = await m.read(d, from, to);
    if (v !== null) return v;
  }
  return d.extraMetric ? d.extraMetric(key, from, to).catch(() => null) : null;
}

// ---------------- schema ----------------

const ready = new WeakSet<object>();
export async function chiefSchema(DB: D1Database) {
  if (ready.has(DB)) return;
  await DB.batch([
    DB.prepare("CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL)"),
    DB.prepare("CREATE TABLE IF NOT EXISTS chief_rnd (dept TEXT NOT NULL, day TEXT NOT NULL, note TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (dept, day))"),
    DB.prepare(
      "CREATE TABLE IF NOT EXISTS chief_exp (id INTEGER PRIMARY KEY AUTOINCREMENT, dept TEXT NOT NULL, day TEXT NOT NULL, idea TEXT NOT NULL, evidence TEXT NOT NULL, metric TEXT NOT NULL, baseline REAL, bar REAL NOT NULL, direction TEXT NOT NULL, days INTEGER NOT NULL, state TEXT NOT NULL DEFAULT 'proposed', started_at INTEGER, ends_at INTEGER, result REAL, owner_result REAL, decided_at INTEGER, at INTEGER NOT NULL, UNIQUE (dept, day))",
    ),
    DB.prepare("CREATE TABLE IF NOT EXISTS chief_radar (link TEXT NOT NULL, dept TEXT NOT NULL, feed TEXT NOT NULL, title TEXT NOT NULL, seen_at INTEGER NOT NULL, used INTEGER NOT NULL DEFAULT 0, handed INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (link, dept))"),
  ]);
  ready.add(DB);
}

async function kvGet(DB: D1Database, k: string): Promise<string | null> {
  const r = await DB.prepare("SELECT v FROM kv WHERE k = ?").bind(k).first<{ v: string }>();
  return r?.v ?? null;
}
async function kvSet(DB: D1Database, k: string, v: string) {
  await DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(k, v).run();
}

// ---------------- the R&D note from the laptop ----------------

export interface Source {
  title: string;
  url: string;
  date: string | null;
  strength: Strength;
}
export interface RndNote {
  dept: DeptKey;
  date: string;
  new: Array<{ text: string; strength: Strength }>;
  try: string;
  stop: string | null;
  evidence: Strength;
  test: { metric: string; baseline: number | null; bar: number; direction: "up" | "down"; days: number };
  sources: Source[];
}

const EMAIL = /[\w.+-]+@[\w-]+\.[\w.]+/;
/** A Bangladeshi mobile number (01[3-9] + 8 digits, any separators, with or without +88). */
const BD_MOBILE = /(?<!\d)(?:\+?88[\s.-]?)?01[3-9](?:[\s.-]?\d){8}(?!\d)/;
/** Any number written as an international phone: "+" then 8 or more digits. */
const INTL = /\+\d(?:[\s().-]?\d){7,}/;
const toLatin = (s: string) => s.replace(/[০-৯]/g, (c) => String(c.charCodeAt(0) - 0x09e6));
/** Phone numbers (Latin or Bangla digits) and email addresses are never stored. Dates (2026-12-10), year ranges
 *  (2025-2026), decimals and long ids are not phone numbers. */
export function hasPersonal(s: string): boolean {
  const t = toLatin(s);
  return EMAIL.test(t) || BD_MOBILE.test(t) || INTL.test(t);
}
const DAY_RE = /^\d{4}-\d{2}-\d{2}$/;
const tidy = (s: string) => s.replace(/[\u0000-\u001f\u007f]/g, " ").replace(/\s+/g, " ").trim();

function text(v: unknown, max: number): string | null {
  if (typeof v !== "string") return null;
  const t = tidy(v);
  if (!t || t.length > max || hasPersonal(t)) return null;
  return t;
}
function httpsUrl(v: unknown): string | null {
  if (typeof v !== "string" || v.length > 300 || /\s/.test(v)) return null;
  try {
    const u = new URL(v);
    // links carry long numeric ids, so only an email address in them is refused
    return u.protocol === "https:" && !EMAIL.test(decodeURIComponent(u.pathname + u.search).replace(/^.*?:\/\//, "")) && !u.username ? u.toString() : null;
  } catch {
    return null;
  }
}

/** A note from the laptop, or a reason it was refused. Nothing loose gets in. */
export function parseNote(raw: unknown): RndNote | string {
  const r = raw as Record<string, unknown>;
  if (!r || typeof r !== "object") return "not an object";
  const dept = typeof r.dept === "string" ? (r.dept as DeptKey) : null;
  if (!dept || !DEPT_KEYS.includes(dept)) return "unknown dept";
  if (typeof r.date !== "string" || !DAY_RE.test(r.date)) return "bad date";
  if (!Array.isArray(r.new) || r.new.length > 3) return "new must be a list of at most 3";
  const nw: RndNote["new"] = [];
  for (const x of r.new as Array<Record<string, unknown>>) {
    const t = text(x?.text, 160);
    if (!t) return "a 'new' line is empty, too long or has a phone number or email";
    if (!STRENGTHS.includes(x.strength as Strength)) return "a 'new' line needs its own strength";
    nw.push({ text: t, strength: x.strength as Strength });
  }
  const tr = text(r.try, 200);
  if (!tr) return "try is missing, too long or has a phone number or email";
  let stop: string | null = null;
  if (r.stop != null && r.stop !== "") {
    stop = text(r.stop, 160);
    if (!stop) return "stop is too long or has a phone number or email";
  }
  if (!STRENGTHS.includes(r.evidence as Strength)) return "evidence must be official, large_study, case_study or opinion";
  const t = r.test as Record<string, unknown>;
  if (!t || typeof t !== "object") return "test is missing";
  if (typeof t.metric !== "string" || !METRICS[t.metric]) return "unknown metric";
  const num = (v: unknown) => typeof v === "number" && Number.isFinite(v) && Math.abs(v) < 1e9;
  if (t.baseline != null && !num(t.baseline)) return "baseline must be a number or null";
  if (!num(t.bar)) return "bar must be a number";
  if (t.direction !== "up" && t.direction !== "down") return "direction must be up or down";
  if (typeof t.days !== "number" || !Number.isInteger(t.days) || t.days < 7 || t.days > 42) return "days must be 7 to 42";
  if (!Array.isArray(r.sources) || r.sources.length > 8) return "sources must be a list of at most 8";
  const sources: Source[] = [];
  for (const s of r.sources as Array<Record<string, unknown>>) {
    const title = text(s?.title, 120);
    const url = httpsUrl(s?.url);
    if (!title || !url) return "a source needs a short title and an https link";
    if (s.date != null && (typeof s.date !== "string" || !DAY_RE.test(s.date))) return "a source date must be YYYY-MM-DD or null";
    if (!STRENGTHS.includes(s.strength as Strength)) return "a source strength is unknown";
    sources.push({ title, url, date: (s.date as string) ?? null, strength: s.strength as Strength });
  }
  return {
    dept,
    date: r.date,
    new: nw,
    try: tr,
    stop,
    evidence: r.evidence as Strength,
    test: { metric: t.metric, baseline: t.baseline == null ? null : Number(t.baseline), bar: Number(t.bar), direction: t.direction, days: t.days },
    sources,
  };
}

/** Store a note and its proposal (state 'proposed' only). Returns the experiment id. */
export async function saveNote(d: ChiefDeps, n: RndNote): Promise<number | null> {
  await chiefSchema(d.DB);
  const now = d.now();
  await d.DB.prepare("INSERT INTO chief_rnd (dept, day, note, at) VALUES (?, ?, ?, ?) ON CONFLICT(dept, day) DO UPDATE SET note = excluded.note, at = excluded.at")
    .bind(n.dept, n.date, JSON.stringify(n), now)
    .run();
  // the proposal is made once per night; a repeat POST only refreshes a proposal he has not answered yet
  await d.DB.prepare(
    "INSERT INTO chief_exp (dept, day, idea, evidence, metric, baseline, bar, direction, days, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT(dept, day) DO UPDATE SET idea = excluded.idea, evidence = excluded.evidence, metric = excluded.metric, baseline = excluded.baseline, bar = excluded.bar, direction = excluded.direction, days = excluded.days WHERE chief_exp.state = 'proposed'",
  )
    .bind(n.dept, n.date, n.try, n.evidence, n.test.metric, n.test.baseline, n.test.bar, n.test.direction, n.test.days, now)
    .run();
  // radar items the laptop pulled for this department were handed to this run: used now
  await d.DB.prepare("UPDATE chief_radar SET used = 1 WHERE dept = ? AND handed = 1").bind(n.dept).run();
  const row = await d.DB.prepare("SELECT id FROM chief_exp WHERE dept = ? AND day = ?").bind(n.dept, n.date).first<{ id: number }>();
  return row?.id ?? null;
}

const reply = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status, headers: { "content-type": "application/json" } });

/** POST /edge/rnd (the caller has checked the laptop key). */
export async function onRnd(req: Request, d: ChiefDeps): Promise<Response> {
  const raw = await req.text();
  if (raw.length > 12_000) return reply({ ok: false, description: "too large" }, 413);
  let body: unknown;
  try {
    body = JSON.parse(raw);
  } catch {
    return reply({ ok: false, description: "not JSON" }, 400);
  }
  const n = parseNote(body);
  if (typeof n === "string") return reply({ ok: false, description: n }, 400);
  const id = await saveNote(d, n);
  return reply({ ok: true, id });
}

/** GET /edge/rnd/radar?dept= (the caller has checked the laptop key). */
export async function onRadarGet(d: ChiefDeps, url: URL): Promise<Response> {
  const dept = deptOf(url.searchParams.get("dept") ?? "");
  if (!dept) return reply({ ok: false, description: "unknown dept" }, 400);
  await chiefSchema(d.DB);
  const rows = (
    await d.DB.prepare("SELECT title, link, feed, seen_at FROM chief_radar WHERE dept = ? AND used = 0 AND seen_at >= ? ORDER BY seen_at DESC LIMIT 20")
      .bind(dept, d.now() - 21 * DAY)
      .all<{ title: string; link: string; feed: string; seen_at: number }>()
  ).results;
  for (const r of rows) await d.DB.prepare("UPDATE chief_radar SET handed = 1 WHERE dept = ? AND link = ?").bind(dept, r.link).run();
  return reply({ ok: true, items: rows.map((r) => ({ title: r.title, link: r.link, feed: r.feed, seen: localDateKey(r.seen_at, d.off) })) });
}

// ---------------- experiments ----------------

export interface Exp {
  id: number;
  dept: DeptKey;
  day: string;
  idea: string;
  evidence: Strength;
  metric: string;
  baseline: number | null;
  bar: number;
  direction: "up" | "down";
  days: number;
  state: "proposed" | "notnow" | "running" | "pass" | "fail" | "unclear" | "kept" | "dropped";
  started_at: number | null;
  ends_at: number | null;
  result: number | null;
  owner_result: number | null;
}

async function getExp(DB: D1Database, id: number): Promise<Exp | null> {
  return (await DB.prepare("SELECT * FROM chief_exp WHERE id = ?").bind(id).first<Exp>()) ?? null;
}

const fmtNum = (v: number | null, metric: string) => (v === null ? "?" : `${Math.round(v * 10) / 10}${METRICS[metric]?.unit ?? ""}`);
const passes = (e: Pick<Exp, "bar" | "direction">, v: number) => (e.direction === "up" ? v >= e.bar : v <= e.bar);

/** He tapped Try it: the proposal becomes an experiment. The baseline is measured from the data when it can be
 *  (the same number of days just before today); otherwise the R&D note's baseline stands. */
export async function startExp(d: ChiefDeps, id: number): Promise<string> {
  await chiefSchema(d.DB);
  const e = await getExp(d.DB, id);
  if (!e) return `There is no idea number ${id}.`;
  if (e.state !== "proposed" && e.state !== "notnow") return `Idea ${id} is already ${stateWord(e.state)}.`;
  const now = d.now();
  const measured = await measure(d, e.metric, now - e.days * DAY, now);
  const baseline = measured ?? e.baseline;
  if (measured !== null && passes(e, measured)) {
    await d.DB.prepare("UPDATE chief_exp SET state = 'notnow', baseline = ?, decided_at = ? WHERE id = ?").bind(measured, now, id).run();
    return `I didn't start test ${id}: our data already shows ${fmtNum(measured, e.metric)} for ${METRICS[e.metric].label}, which meets its bar of ${fmtNum(e.bar, e.metric)}. Doing nothing would pass, so it proves nothing.`;
  }
  const ends = now + e.days * DAY;
  await d.DB.prepare("UPDATE chief_exp SET state = 'running', started_at = ?, ends_at = ?, baseline = ?, decided_at = ? WHERE id = ? AND state IN ('proposed','notnow')").bind(now, ends, baseline, now, id).run();
  const m = METRICS[e.metric].label;
  return [
    `🧪 Test ${id} started: ${e.idea}`,
    `Measure: ${m}. Before: ${fmtNum(baseline, e.metric)}${measured === null ? " (from the research note, not our data)" : " (our data)"}. Pass if it ${e.direction === "up" ? "reaches" : "drops to"} ${fmtNum(e.bar, e.metric)}.`,
    `Ends ${localDateKey(ends, d.off)}. I change nothing myself: you make the change, I keep the score.`,
  ].join("\n");
}

/** A running experiment past its end date gets its result, from the data or his number. */
export async function settle(d: ChiefDeps, e: Exp): Promise<Exp> {
  if (e.state !== "running" || e.ends_at === null || e.started_at === null || d.now() < e.ends_at) return e;
  const measured = await measure(d, e.metric, e.started_at, e.ends_at);
  const v = measured ?? e.owner_result;
  const state: Exp["state"] = v === null ? "unclear" : passes(e, v) ? "pass" : "fail";
  await d.DB.prepare("UPDATE chief_exp SET state = ?, result = ? WHERE id = ? AND state = 'running'").bind(state, v, e.id).run();
  return { ...e, state, result: v };
}

function stateWord(s: Exp["state"]): string {
  return { proposed: "waiting for your answer", notnow: "set aside", running: "running", pass: "passed", fail: "failed", unclear: "ended with no data", kept: "kept", dropped: "dropped" }[s];
}

/** One line on an experiment, with its recommendation once it ended. */
function expLine(e: Exp, d: ChiefDeps): string {
  const m = METRICS[e.metric]?.label ?? e.metric;
  if (e.state === "running") {
    const left = Math.max(0, Math.ceil(((e.ends_at ?? 0) - d.now()) / DAY));
    return `🧪 Test ${e.id}: ${e.idea} (${m}, ${left} day${left === 1 ? "" : "s"} left)`;
  }
  if (e.state === "pass") return `✅ Test ${e.id} passed: ${m} ${fmtNum(e.result, e.metric)} vs ${fmtNum(e.baseline, e.metric)} before (bar ${fmtNum(e.bar, e.metric)}). I'd keep it.`;
  if (e.state === "fail") return `❌ Test ${e.id} failed: ${m} ${fmtNum(e.result, e.metric)} vs ${fmtNum(e.baseline, e.metric)} before (bar ${fmtNum(e.bar, e.metric)}). I'd drop it.`;
  if (e.state === "unclear") return `⚪ Test ${e.id} ended but I can't tell: no figures for ${m}. Send /chief result ${e.id} <number>, or drop it.`;
  return `Test ${e.id}: ${stateWord(e.state)}.`;
}

// ---------------- the scorecard ----------------

async function lastNote(DB: D1Database, dept: DeptKey): Promise<RndNote | null> {
  const r = await DB.prepare("SELECT note FROM chief_rnd WHERE dept = ? ORDER BY day DESC LIMIT 1").bind(dept).first<{ note: string }>();
  try {
    return r ? (JSON.parse(r.note) as RndNote) : null;
  } catch {
    return null;
  }
}

async function goals(DB: D1Database): Promise<Record<string, number>> {
  try {
    return JSON.parse((await kvGet(DB, "mgr_goals")) ?? "{}");
  } catch {
    return {};
  }
}

interface JobWeek {
  have: boolean;
  /** days of the week the runs log has any row (days before it started are not judged) */
  logged: number;
  passed: number;
  total: number;
  worst: { job: string; fails: number; missed: number; check: string | null } | null;
}
/** Jobs that should run every day: a logged day with no row is a miss, not a pass. */
const DAILY = new Set(["leaddesk", "scout", "posts", "picture", "website", "compaction", "health", "brief", "pack", "scorecard", "learn", "teach"]);

/** The department's jobs this week from the manager's runs log, if it exists. */
async function jobWeek(d: ChiefDeps, dept: DeptKey, days: string[]): Promise<JobWeek> {
  const none: JobWeek = { have: false, logged: 0, passed: 0, total: 0, worst: null };
  const jobs = DEPTS[dept].jobs;
  if (!jobs.length) return none;
  try {
    const marks = days.map(() => "?").join(",");
    const loggedDays = new Set(
      (await d.DB.prepare(`SELECT DISTINCT day FROM manager_runs WHERE day IN (${marks})`).bind(...days).all<{ day: string }>()).results.map((r) => r.day),
    );
    if (!loggedDays.size) return none;
    const rows = (
      await d.DB.prepare(`SELECT day, job, ok, failed_check, started FROM manager_runs WHERE day IN (${marks}) AND job IN (${jobs.map(() => "?").join(",")}) ORDER BY started`)
        .bind(...days, ...jobs)
        .all<{ day: string; job: string; ok: number; failed_check: string | null }>()
    ).results;
    // the latest row of each job each day counts, as in the manager's dayResults
    const last = new Map<string, { ok: number; check: string | null }>();
    for (const r of rows) last.set(`${r.day}|${r.job}`, { ok: r.ok, check: r.failed_check });
    let passed = 0, total = 0;
    const bad = new Map<string, { fails: number; missed: number; check: string | null }>();
    for (const job of jobs) {
      const b = { fails: 0, missed: 0, check: null as string | null };
      for (const day of days) {
        const v = last.get(`${day}|${job}`);
        if (!v) {
          if (DAILY.has(job) && loggedDays.has(day)) {
            total++;
            b.missed++;
          }
          continue;
        }
        total++;
        if (v.ok) passed++;
        else {
          b.fails++;
          b.check = v.check ?? b.check;
        }
      }
      if (b.fails || b.missed) bad.set(job, b);
    }
    const w = [...bad.entries()].sort((a, b) => b[1].fails + b[1].missed - (a[1].fails + a[1].missed))[0];
    return { have: true, logged: loggedDays.size, passed, total, worst: w ? { job: w[0], ...w[1] } : null };
  } catch {
    return none;
  }
}

const JOB_WORDS: Record<string, string> = {
  leaddesk: "Lead Desk", scout: "property scout", posts: "written posts", picture: "picture post", website: "website session", landlook: "land lookup",
  plotfind: "plot search", compaction: "memory tidy-up", health: "health check", brief: "morning brief", pack: "approve pack", scorecard: "night scorecard",
  learn: "nightly learning", teach: "teaching", mirror: "laptop mirror",
};

function wentWrong(w: NonNullable<JobWeek["worst"]>, logged: number): string {
  const parts: string[] = [];
  if (w.fails) parts.push(`failed ${w.fails}`);
  if (w.missed) parts.push(`did not run ${w.missed}`);
  const check = w.check ? ` (check that failed: ${w.check.replace(/_/g, " ")})` : "";
  return `⚠️ Went wrong: ${JOB_WORDS[w.job] ?? w.job} ${parts.join(" and ")} of ${logged} days${check}. Fix that before trying anything new.`;
}

function weekDays(d: ChiefDeps): string[] {
  const out: string[] = [];
  for (let i = 6; i >= 0; i--) out.push(localDateKey(d.now() - i * DAY, d.off));
  return out;
}

/** The goal lines for this department (only goals he has set). */
async function goalLines(d: ChiefDeps, dept: DeptKey, days: string[]): Promise<string[]> {
  const g = await goals(d.DB);
  const keys = DEPTS[dept].goals.filter((k) => g[k] != null);
  if (!keys.length) return [];
  let stats: LeadStats = {};
  if (dept === "leads" && d.leadStats) stats = await d.leadStats(days[0], days[6]).catch(() => ({}));
  const from = d.now() - 7 * DAY;
  const actual: Record<string, number | null | undefined> = {
    leads: stats.leads_in,
    shortlist: stats.shortlist_24h_pct,
    thumbs: stats.thumbs_up_pct,
    assigned: stats.assigned_24h_pct,
    posts: keys.includes("posts") ? await measure(d, "posts_published", from, d.now()) : undefined,
    budget: undefined,
  };
  const out: string[] = [];
  for (const k of keys) {
    const info = GOAL_INFO[k];
    const v = actual[k];
    const u = info.pct ? "%" : "";
    const goal = `goal ${info.most ? "at most " : ""}${g[k]}${u}`;
    if (v == null) out.push(`⚪ ${info.label}: no figures yet (${goal})`);
    else out.push(`${(info.most ? v <= g[k] : v >= g[k]) ? "🟢" : "🔴"} ${info.label}: ${v}${u} (${goal})`);
  }
  return out;
}

export const CHIEF_MAX_LINES = 12;

/** /chief <dept>: the honest scorecard, at most 12 lines, with Try it / Not now under a new idea. Order: the week's
 *  numbers, what went wrong, test results, then the research ideas (the ideas give way first when it is long). */
export async function chiefCard(d: ChiefDeps, dept: DeptKey): Promise<Out> {
  await chiefSchema(d.DB);
  const days = weekDays(d);
  const head = [`🧑‍💼 ${DEPTS[dept].name}: the chief's week (${days[0]} to ${days[6]})`];
  const jw = await jobWeek(d, dept, days);
  const gl = await goalLines(d, dept, days);
  if (jw.have && jw.total) head.push(`${jw.passed === jw.total ? "🟢" : "🔴"} Jobs done right: ${jw.passed} of ${jw.total}${jw.logged < 7 ? ` (runs log has ${jw.logged} of 7 days)` : ""}`);
  head.push(...gl);
  if (!jw.have && !gl.length) head.push(DEPTS[dept].jobs.length ? "⚪ No runs log or goals yet, so I can't score this week. Set goals with /goals." : "⚪ Nothing runs in this department yet, so there is nothing to score.");
  if (jw.worst) head.push(wentWrong(jw.worst, jw.logged));
  else if (jw.have && jw.total) head.push("✅ Nothing failed or was missed this week.");
  const reds = gl.filter((l) => l.startsWith("🔴")).length;
  const redLine = reds ? `That's ${reds} goal${reds === 1 ? "" : "s"} missed. No excuses in the numbers: see the ideas below.` : null;
  // experiments: settle the ended ones, then show results and open tests
  const exps = (await d.DB.prepare("SELECT * FROM chief_exp WHERE dept = ? AND state IN ('proposed','running','pass','fail','unclear') ORDER BY id DESC LIMIT 6").bind(dept).all<Exp>()).results;
  const settled: Exp[] = [];
  for (const e of exps) settled.push(await settle(d, e));
  const shown = settled.filter((e) => e.state !== "proposed").slice(0, 3);
  const rows: Array<Array<[string, string]>> = [];
  const exp: string[] = [];
  for (const e of shown) {
    exp.push(expLine(e, d));
    if (e.state === "pass" || e.state === "fail" || e.state === "unclear") rows.push([cmdBtn(`✅ Keep test ${e.id}`, `/chief keep ${e.id}`), cmdBtn(`Drop test ${e.id}`, `/chief drop ${e.id}`)]);
  }
  // the top 3 improvements from the latest research, each with its own strength of evidence
  const note = await lastNote(d.DB, dept);
  const ideas: string[] = [];
  if (!note) ideas.push(`🔎 No research yet. It runs one night a week once you turn it on: /skill enable mra-rnd-${dept}`);
  else {
    ideas.push(`🔎 Research of ${note.date}, top ideas:`);
    ideas.push(`1. ${note.try} (${STRENGTH_WORD[note.evidence]})`);
    note.new.slice(0, 2).forEach((x, i) => ideas.push(`${i + 2}. ${x.text} (${STRENGTH_WORD[x.strength] ?? "?"})`));
    if (note.stop) ideas.push(`🛑 Stop: ${note.stop}`);
    if (!shown.length) ideas.push("🧪 No tests running.");
  }
  const tail: string[] = [];
  const fresh = settled.find((e) => e.state === "proposed");
  if (fresh) {
    tail.push(`➡️ Try idea ${fresh.id} for ${fresh.days} days? Measured by ${METRICS[fresh.metric]?.label ?? fresh.metric}.`);
    rows.unshift([cmdBtn("✅ Try it", `/chief try ${fresh.id}`), cmdBtn("Not now", `/chief no ${fresh.id}`)]);
  }
  // at most 12 lines: the "goals missed" line goes first, then ideas from the bottom; numbers, results and the
  // question always stay
  let room = CHIEF_MAX_LINES - head.length - exp.length - tail.length;
  const lines = [...head];
  if (redLine && room - 1 >= Math.min(ideas.length, 2)) {
    lines.push(redLine);
    room--;
  }
  lines.push(...exp, ...ideas.slice(0, Math.max(0, room)), ...tail);
  return { text: lines.slice(0, CHIEF_MAX_LINES).join("\n"), markup: kb(rows) };
}

/** One line per department for the Saturday review (no buttons, no new messages). */
export async function chiefWeeklyLines(d: ChiefDeps): Promise<string[]> {
  await chiefSchema(d.DB);
  const days = weekDays(d);
  const out: string[] = [];
  for (const k of DEPT_KEYS) {
    const bits: string[] = [];
    const jw = await jobWeek(d, k, days);
    if (jw.have && jw.total) bits.push(`${jw.passed}/${jw.total} jobs ok`);
    const exps = (await d.DB.prepare("SELECT * FROM chief_exp WHERE dept = ? AND state IN ('proposed','running','pass','fail','unclear') ORDER BY id DESC LIMIT 6").bind(k).all<Exp>()).results;
    const settled: Exp[] = [];
    for (const e of exps) settled.push(await settle(d, e));
    const running = settled.filter((e) => e.state === "running").length;
    if (running) bits.push(`${running} test${running === 1 ? "" : "s"} running`);
    for (const e of settled.filter((x) => x.state === "pass" || x.state === "fail" || x.state === "unclear")) bits.push(`test ${e.id} ${e.state === "pass" ? "passed" : e.state === "fail" ? "failed" : "needs your number"}`);
    if (settled.some((e) => e.state === "proposed")) bits.push("new idea waiting");
    if (!bits.length) bits.push((await lastNote(d.DB, k)) ? "quiet week" : "no research yet");
    out.push(`🧑‍💼 ${DEPTS[k].name}: ${bits.join(" · ")}`);
  }
  return out;
}

// ---------------- his command ----------------

export const CHIEF_HELP = [
  "🧑‍💼 Department chiefs. Type /chief and a department:",
  "leads · content · seo · ads · land · ops",
  "Each one gives you the week's honest scorecard and its best ideas, with how strong the proof is.",
  "Ideas only become tests when you tap Try it. I never change anything myself.",
  "Weekly news check from official sites: /chief radar on (or off).",
].join("\n");

export async function chiefCommand(d: ChiefDeps, arg: string): Promise<Out> {
  await chiefSchema(d.DB);
  const [w0 = "", w1 = "", w2 = ""] = arg.trim().split(/\s+/);
  const verb = w0.toLowerCase();
  const id = Number(w1);
  const okId = Number.isInteger(id) && id > 0;
  if (!verb) return { text: [CHIEF_HELP, "", ...(await chiefWeeklyLines(d))].join("\n"), markup: kb([DEPT_KEYS.slice(0, 3).map((k) => cmdBtn(`🧑‍💼 ${k}`, `/chief ${k}`)), DEPT_KEYS.slice(3).map((k) => cmdBtn(`🧑‍💼 ${k}`, `/chief ${k}`))]) };
  if (verb === "try") return { text: okId ? await startExp(d, id) : "Which idea? /chief try <number>" };
  if (verb === "no") {
    if (!okId) return { text: "Which idea? /chief no <number>" };
    const r = await d.DB.prepare("UPDATE chief_exp SET state = 'notnow', decided_at = ? WHERE id = ? AND state = 'proposed' RETURNING id").bind(d.now(), id).first();
    return { text: r ? `Idea ${id} set aside. Nothing changes.` : `Idea ${id} is not waiting for an answer.` };
  }
  if (verb === "keep" || verb === "drop") {
    if (!okId) return { text: `Which test? /chief ${verb} <number>` };
    const to = verb === "keep" ? "kept" : "dropped";
    const r = await d.DB.prepare("UPDATE chief_exp SET state = ?, decided_at = ? WHERE id = ? AND state IN ('pass','fail','unclear') RETURNING id").bind(to, d.now(), id).first();
    if (!r) return { text: `Test ${id} has not ended yet, or you already decided.` };
    return { text: verb === "keep" ? `✅ Test ${id} kept. Keep doing it the new way; I'll watch the number.` : `Test ${id} dropped. Go back to the old way.` };
  }
  if (verb === "result") {
    const v = Number(w2);
    if (!okId || !w2 || !Number.isFinite(v)) return { text: "Send it like this: /chief result <test number> <number>" };
    const e = await getExp(d.DB, id);
    if (!e || !["running", "unclear"].includes(e.state)) return { text: `Test ${id} is not running or waiting for a number.` };
    await d.DB.prepare("UPDATE chief_exp SET owner_result = ? WHERE id = ?").bind(v, id).run();
    if (e.state === "unclear") {
      const state = passes(e, v) ? "pass" : "fail";
      await d.DB.prepare("UPDATE chief_exp SET state = ?, result = ? WHERE id = ? AND state = 'unclear'").bind(state, v, id).run();
      return { text: expLine({ ...e, state, result: v }, d), markup: kb([[cmdBtn(`✅ Keep test ${id}`, `/chief keep ${id}`), cmdBtn(`Drop test ${id}`, `/chief drop ${id}`)]]) };
    }
    return { text: `Noted ${fmtNum(v, e.metric)} for test ${id}. I use it at the end if the data has no figure.` };
  }
  if (verb === "radar") {
    const want = w1.toLowerCase();
    if (want === "on" || want === "off") {
      await kvSet(d.DB, RADAR_SWITCH, want === "on" ? "1" : "0");
      return { text: want === "on" ? `📡 News check on: once a week I read ${FEEDS.length} official feeds (no AI) and give new titles to the next research run.` : "News check off." };
    }
    const n = await d.DB.prepare("SELECT COUNT(*) AS n FROM chief_radar WHERE used = 0").first<{ n: number }>();
    return { text: `📡 News check is ${(await radarOn(d.DB)) ? "on" : "off"}. ${n?.n ?? 0} new titles wait for the next research runs. /chief radar on|off` };
  }
  const dept = deptOf(verb);
  if (!dept) return { text: CHIEF_HELP };
  return chiefCard(d, dept);
}

// ---------------- trend radar: official feeds, weekly, 0 tokens ----------------

export interface Feed {
  dept: DeptKey;
  name: string;
  url: string;
  /** keep only titles with one of these words (lower case); none = keep all */
  words?: string[];
}

/** Checked on 30 Dec 2026 from the laptop (HTTP 200, a real RSS/Atom feed, items dated December 2026). Dropped:
 *  TikTok newsroom, Instagram blog, Think with Google (HTML, no feed), Search Central "updates" (404), RAJUK,
 *  Ministry of Land, bangladesh.gov.bd (no feed, 404), Bangladesh Bank (refused), The Business Standard (last item
 *  2021), HubSpot sales (vendor, 1.5 MB) and Cloudflare's full changelog (3.5 MB: too big for a free Worker).
 *  Land & legal has no official feed at all; its research relies on web search and the laptop's page watches. */
export const FEEDS: Feed[] = [
  { dept: "leads", name: "Meta Newsroom: WhatsApp", url: "https://about.fb.com/news/category/technologies/whatsapp/feed/" },
  { dept: "leads", name: "Google Ads & Commerce", url: "https://blog.google/products/ads-commerce/rss/", words: ["lead", "local", "message", "whatsapp", "call"] },
  { dept: "content", name: "YouTube Official Blog", url: "https://blog.youtube/rss/" },
  { dept: "content", name: "YouTube Insider (was Creator Insider)", url: "https://www.youtube.com/feeds/videos.xml?channel_id=UCGg-UqjRgzhYDPJMr-9HXCg" },
  { dept: "content", name: "Meta Newsroom: Instagram", url: "https://about.fb.com/news/tag/instagram/feed/" },
  { dept: "seo", name: "Google Search Central Blog", url: "https://developers.google.com/search/blog/feed.xml" },
  { dept: "seo", name: "Google Search Status (ranking updates)", url: "https://status.search.google.com/en/feed.atom" },
  { dept: "seo", name: "Bing Webmaster Blog", url: "https://blogs.bing.com/webmaster/feed" },
  { dept: "seo", name: "Google Search blog", url: "https://blog.google/products/search/rss/" },
  { dept: "seo", name: "Google Analytics blog", url: "https://blog.google/products/marketingplatform/analytics/rss/" },
  { dept: "ads", name: "Google Ads & Commerce", url: "https://blog.google/products/ads-commerce/rss/" },
  { dept: "ads", name: "Google Ads Developer Blog", url: "https://ads-developers.googleblog.com/feeds/posts/default" },
  { dept: "ads", name: "Meta for Developers blog (Graph changes)", url: "https://developers.facebook.com/blog/feed/" },
  { dept: "ops", name: "Claude Code releases", url: "https://github.com/anthropics/claude-code/releases.atom" },
  { dept: "ops", name: "Cloudflare Workers changelog", url: "https://developers.cloudflare.com/workers/platform/changelog/index.xml" },
  { dept: "ops", name: "Google Developers Blog (Gemini API)", url: "https://developers.googleblog.com/feeds/posts/default", words: ["gemini", "api", "ai studio", "free"] },
];

export const RADAR_SWITCH = "chief_radar_on";
const RADAR_ROUND = "chief_radar_round";
export const RADAR_EVERY_MS = 7 * DAY;
export const RADAR_MAX_BYTES = 300_000;
const RADAR_ITEMS = 15;

async function radarOn(DB: D1Database): Promise<boolean> {
  return (await kvGet(DB, RADAR_SWITCH)) === "1"; // off until he turns it on
}

const ENTITIES: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'", nbsp: " " };
/** A feed title as plain, harmless text: no tags, no control characters, no shell or markup characters. */
export function cleanTitle(raw: string): string {
  let t = raw.replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, "$1").replace(/<[^>]*>/g, " ");
  t = t.replace(/&(#\d+|#x[0-9a-f]+|[a-z]+);/gi, (m, e: string) => {
    if (e[0] === "#") {
      const n = e[1] === "x" || e[1] === "X" ? parseInt(e.slice(2), 16) : parseInt(e.slice(1), 10);
      return Number.isFinite(n) && n > 31 && n < 0x10ffff ? String.fromCodePoint(n) : " ";
    }
    return ENTITIES[e.toLowerCase()] ?? " ";
  });
  t = t.replace(/[`$<>\\{}|;]/g, " ").replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\u202a-\u202e\u2066-\u2069]/g, " ");
  return tidy(t).slice(0, 140);
}

/** Up to 15 items of an RSS or Atom feed: title + https link. Cheap string work only (10 ms CPU on the free plan). */
export function parseFeed(xml: string): Array<{ title: string; link: string }> {
  const out: Array<{ title: string; link: string }> = [];
  const re = /<(item|entry)\b[\s\S]*?<\/\1>/gi;
  let m: RegExpExecArray | null;
  while ((m = re.exec(xml)) && out.length < RADAR_ITEMS) {
    const block = m[0];
    const title = cleanTitle(block.match(/<title\b[^>]*>([\s\S]*?)<\/title>/i)?.[1] ?? "");
    let link = block.match(/<link\b[^>]*rel=["']alternate["'][^>]*href=["']([^"']+)["']/i)?.[1] ?? block.match(/<link\b[^>]*href=["']([^"']+)["']/i)?.[1] ?? block.match(/<link\b[^>]*>([\s\S]*?)<\/link>/i)?.[1] ?? "";
    link = link.replace(/<!\[CDATA\[([\s\S]*?)\]\]>/g, "$1").replace(/&amp;/g, "&").trim();
    const url = httpsUrl(link);
    if (title && url) out.push({ title, link: url });
  }
  return out;
}

async function readCapped(res: Response, max: number): Promise<string> {
  if (!res.body) return (await res.text()).slice(0, max);
  const reader = res.body.getReader();
  const dec = new TextDecoder();
  let s = "";
  while (s.length < max) {
    const { value, done } = await reader.read();
    if (done) break;
    s += dec.decode(value, { stream: true });
  }
  reader.cancel().catch(() => {});
  return s.slice(0, max);
}

/** Every minute from the cron: when on and a week has passed, read ONE feed per tick (kept to the free plan's CPU
 *  and subrequest limits), store new titles, and move on. Returns what it did, for tests. */
export async function radarTick(d: ChiefDeps): Promise<"off" | "idle" | "checked" | "failed" | "done"> {
  await chiefSchema(d.DB);
  if (!(await radarOn(d.DB))) return "off";
  if (d.paused && (await d.paused())) return "idle";
  const now = d.now();
  let round: { start: number; next: number } = { start: 0, next: FEEDS.length };
  try {
    round = { ...round, ...JSON.parse((await kvGet(d.DB, RADAR_ROUND)) ?? "{}") };
  } catch {}
  if (round.next >= FEEDS.length) {
    if (now - round.start < RADAR_EVERY_MS) return "idle";
    round = { start: now, next: 0 };
  }
  const feed = FEEDS[round.next];
  round.next++;
  await kvSet(d.DB, RADAR_ROUND, JSON.stringify(round));
  let result: "checked" | "failed" = "failed";
  try {
    const f = d.fetch ?? fetch;
    const res = await f(feed.url, { headers: { "user-agent": "Mozilla/5.0 (compatible; feed-reader)", accept: "application/rss+xml, application/atom+xml, application/xml, text/xml" }, signal: AbortSignal.timeout(10_000) });
    if (res.ok) {
      const items = parseFeed(await readCapped(res, RADAR_MAX_BYTES)).filter((i) => !feed.words || feed.words.some((w) => i.title.toLowerCase().includes(w)));
      for (const i of items) {
        await d.DB.prepare("INSERT INTO chief_radar (link, dept, feed, title, seen_at) VALUES (?, ?, ?, ?, ?) ON CONFLICT(link, dept) DO NOTHING").bind(i.link, feed.dept, feed.name, i.title, now).run();
      }
      result = "checked";
    }
  } catch {
    result = "failed"; // one bad feed never stops the round
  }
  await d.DB.prepare("DELETE FROM chief_radar WHERE seen_at < ?").bind(now - 90 * DAY).run();
  return round.next >= FEEDS.length && result === "checked" ? "done" : result;
}
