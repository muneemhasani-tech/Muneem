// The learning loop's storage and nightly job (D1). Pure rules live in learn.ts; index.ts wires the model calls.
//
// Night job, run a few model calls per minute by the cron sweep so no single run can time out:
//   review  – the teacher looks at each 👎 / /bad / /fix answer and a sample of unrated ones, and proposes lessons
//   verify  – a second, independent teacher run must agree with each lesson the teacher made up on its own
//   base    – all tests (his + stand-ins + pinned safety checks) are run once with the current lessons
//   gate    – each lesson is tried on the tests it affects, with and without it; it stays only if it does no worse
//   after   – all tests again with the new lessons; a new safety failure or a broad drop takes the night back
//   done    – a short report for the morning brief (/learn shows it too)

import syllabus from "../../syllabus.json";
import {
  Case,
  LESSON_PREFIX,
  LESSON_TAG,
  Lesson,
  MAX_LESSONS,
  ReviewItem,
  RunReport,
  SEED_CASES,
  CASE_PACK,
  syllabusCases,
  TEACHER_SYSTEM,
  VERIFY_SYSTEM,
  canaryRetire,
  casesFor,
  gateKeep,
  lessonUnsafe,
  mergeReports,
  parseReview,
  parseVerify,
  relatedToFact,
  scoreCase,
  teacherUser,
  topicSlug,
  verifyUser,
  reportText,
} from "./learn";

type Msg = { role: string; content: string };

export interface LearnDeps {
  DB: D1Database;
  now(): number;
  today(): string; // owner's local date, YYYY-MM-DD
  hour(): number; // owner's local hour
  learnHour: number; // when the night job starts (default 3)
  maxCalls: number; // model calls per night
  teacher(messages: Msg[], temperature: number): Promise<string>;
  /** `engine` pins the engine to try first (the nightly tests' pick); `row` is the ledger row of the answering call. */
  student(question: string, lessons: Lesson[], engine?: string | null): Promise<{ text: string; held: boolean; row?: number }>;
  putLesson(slug: string, topic: string, text: string): Promise<string | null>;
  dropLesson(slug: string): Promise<void>;
  /** The engine whose answers for this question's kind are least judged (docs/AUTONOMY.md section 5). */
  testEngine?(question: string): Promise<string | null>;
  /** A test's result becomes the verdict of the ledger row it made (why = test). */
  markTest?(row: number, pass: boolean): Promise<void>;
  /** Each engine's weak kind in a few plain words, for the teacher. */
  weakKinds?(): Promise<string[]>;
}

const ready = new WeakSet<object>();
export async function learnSchema(DB: D1Database) {
  if (ready.has(DB)) return;
  await DB.batch([
    DB.prepare("CREATE TABLE IF NOT EXISTS lm_answers (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, q TEXT NOT NULL, a TEXT NOT NULL, lessons TEXT NOT NULL DEFAULT '')"),
    DB.prepare("CREATE TABLE IF NOT EXISTS lm_feedback (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, answer_id INTEGER, q TEXT NOT NULL, a TEXT NOT NULL, signal INTEGER NOT NULL, note TEXT NOT NULL DEFAULT '', lessons TEXT NOT NULL DEFAULT '', reviewed INTEGER NOT NULL DEFAULT 0)"),
    DB.prepare("CREATE TABLE IF NOT EXISTS lm_cases (id INTEGER PRIMARY KEY AUTOINCREMENT, topic TEXT NOT NULL, q TEXT NOT NULL, kind TEXT NOT NULL, must TEXT NOT NULL, any_ TEXT NOT NULL, must_not TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0, origin TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1, at INTEGER NOT NULL)"),
    DB.prepare("CREATE TABLE IF NOT EXISTS lm_stats (slug TEXT PRIMARY KEY, up INTEGER NOT NULL DEFAULT 0, down INTEGER NOT NULL DEFAULT 0, used INTEGER NOT NULL DEFAULT 0, since INTEGER NOT NULL)"),
    DB.prepare("CREATE TABLE IF NOT EXISTS lm_changes (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, run TEXT NOT NULL, action TEXT NOT NULL, slug TEXT NOT NULL, topic TEXT NOT NULL, text TEXT NOT NULL DEFAULT '', old_text TEXT NOT NULL DEFAULT '', reason TEXT NOT NULL DEFAULT '')"),
    DB.prepare("CREATE INDEX IF NOT EXISTS lm_feedback_open ON lm_feedback(reviewed, at)"),
    // lessons Claude Code wrote on the laptop, waiting to be tested (a few per run, his corrections first)
    DB.prepare("CREATE TABLE IF NOT EXISTS lm_inbox (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, run TEXT NOT NULL, topic TEXT NOT NULL, text TEXT NOT NULL, src TEXT NOT NULL, case_id INTEGER, status TEXT NOT NULL DEFAULT 'wait')"),
  ]);
  const n = await DB.prepare("SELECT COUNT(*) AS n FROM lm_cases").first<{ n: number }>();
  if (!n?.n) for (const c of SEED_CASES) await insertCase(DB, c, Date.now());
  await syncCasePack(DB);
  ready.add(DB);
}

/** Add the current test pack (the syllabus tests) to a test bank that predates it. Runs once per pack version;
 * a case already there (same topic and question) is left alone, so a retired one stays retired. */
export async function syncCasePack(DB: D1Database): Promise<number> {
  if ((await kvGet(DB, "case_pack")) === CASE_PACK) return 0;
  let added = 0;
  for (const c of syllabusCases(syllabus as any)) {
    const have = await DB.prepare("SELECT id FROM lm_cases WHERE topic = ? AND q = ?").bind(c.topic, c.q).first();
    if (!have) {
      await insertCase(DB, c, Date.now());
      added++;
    }
  }
  await kvSet(DB, "case_pack", CASE_PACK);
  return added;
}

const J = (v: unknown) => JSON.stringify(v);
const arr = (s: string): string[] => {
  try {
    const v = JSON.parse(s);
    return Array.isArray(v) ? v.map(String) : [];
  } catch {
    return [];
  }
};

export async function insertCase(DB: D1Database, c: Case, at: number): Promise<number> {
  const r = await DB.prepare("INSERT INTO lm_cases (topic, q, kind, must, any_, must_not, pinned, origin, active, at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, ?) RETURNING id")
    .bind(c.topic, c.q, c.kind, J(c.must), J(c.any), J(c.must_not), c.pinned ? 1 : 0, c.origin ?? "owner", at)
    .first<{ id: number }>();
  return r?.id ?? 0;
}

export async function activeCases(DB: D1Database, limit = 30): Promise<Case[]> {
  // pinned safety checks first, then his own tests, newest first, then stand-ins
  const rows = await DB.prepare(
    "SELECT id, topic, q, kind, must, any_, must_not, pinned, origin FROM lm_cases WHERE active = 1 ORDER BY pinned DESC, CASE WHEN origin = 'teacher' THEN 1 ELSE 0 END, id DESC LIMIT ?",
  )
    .bind(limit)
    .all<any>();
  return rows.results.map((r) => ({ id: r.id, topic: r.topic, q: r.q, kind: r.kind, must: arr(r.must), any: arr(r.any_), must_not: arr(r.must_not), pinned: !!r.pinned, origin: r.origin }));
}

export async function allLessons(DB: D1Database): Promise<Lesson[]> {
  const rows = await DB.prepare("SELECT slug, text FROM mem_facts WHERE deleted = 0 AND slug LIKE ? ORDER BY slug").bind(`${LESSON_PREFIX}%`).all<{ slug: string; text: string }>();
  return rows.results.map((r) => ({ slug: r.slug, topic: r.slug.slice(LESSON_PREFIX.length), text: r.text }));
}

/** A memory-fact name for a lesson: ASCII, at most 40 characters (the memory's own name rule). A topic in Bangla
 *  gets a short stable code instead. */
export function lessonSlug(topic: string): string {
  const t = topicSlug(topic);
  let ascii = t.replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "");
  if (!ascii) {
    let h = 0;
    for (const ch of t) h = (h * 31 + ch.codePointAt(0)!) >>> 0;
    ascii = `t${h.toString(36)}`;
  }
  return `${LESSON_PREFIX}${ascii}`.slice(0, 40).replace(/-+$/, "");
}
export const isLessonSlug = (slug: string) => slug.startsWith(LESSON_PREFIX);
export const lessonTags = (topic: string) => `${LESSON_TAG},${topicSlug(topic).slice(0, 24)}`;

async function logChange(DB: D1Database, at: number, run: string, action: string, slug: string, topic: string, text: string, old: string, reason: string) {
  await DB.prepare("INSERT INTO lm_changes (at, run, action, slug, topic, text, old_text, reason) VALUES (?, ?, ?, ?, ?, ?, ?, ?)").bind(at, run, action, slug, topic, text, old, reason).run();
}

/** Take one lesson back now (rollback, a memory fact changed, or he asked). */
export async function retireLesson(d: LearnDeps, slug: string, reason: string, run = "live"): Promise<boolean> {
  const old = await d.DB.prepare("SELECT text FROM mem_facts WHERE slug = ? AND deleted = 0").bind(slug).first<{ text: string }>();
  if (!old) return false;
  await d.dropLesson(slug);
  await logChange(d.DB, d.now(), run, "retire", slug, slug.slice(LESSON_PREFIX.length), "", old.text, reason);
  await d.DB.prepare("DELETE FROM lm_stats WHERE slug = ?").bind(slug).run();
  return true;
}

/** A memory fact changed or was deleted: lessons about the same thing go, so an old price can't come back. */
export async function retireForFact(d: LearnDeps, factSlug: string, factText: string): Promise<string[]> {
  if (isLessonSlug(factSlug)) return [];
  await learnSchema(d.DB);
  const gone: string[] = [];
  for (const l of await allLessons(d.DB)) {
    if (relatedToFact(l, factSlug, factText) && (await retireLesson(d, l.slug, `memory fact '${factSlug}' changed`))) gone.push(l.topic);
  }
  return gone;
}

// ---------- live feedback ----------

/** A cloud answer that gets 👍/👎 buttons: remembered with the lessons it used. */
export async function recordAnswer(d: LearnDeps, q: string, a: string, used: Lesson[]): Promise<number> {
  await learnSchema(d.DB);
  const r = await d.DB.prepare("INSERT INTO lm_answers (at, q, a, lessons) VALUES (?, ?, ?, ?) RETURNING id")
    .bind(d.now(), q.slice(0, 2000), a.slice(0, 4000), used.map((l) => l.slug).join(","))
    .first<{ id: number }>();
  for (const l of used) await d.DB.prepare("INSERT INTO lm_stats (slug, since, used) VALUES (?, ?, 1) ON CONFLICT(slug) DO UPDATE SET used = used + 1").bind(l.slug, d.now()).run();
  return r?.id ?? 0;
}

export interface FeedbackResult {
  saved: boolean;
  aid: number | null; // the cloud answer rated, so its engine call gets the verdict
  retired: string[]; // lessons taken back by this rating
  q: string;
}

/** Store one rating. With answerId: a button under a cloud answer. Without: /good, /bad, /fix on the latest
 *  answer from either side (the cloud's own log or the shared chat memory the laptop also writes). */
export async function recordFeedback(d: LearnDeps, signal: 1 | -1, note: string, answerId: number | null): Promise<FeedbackResult> {
  await learnSchema(d.DB);
  let q = "",
    a = "",
    lessons = "",
    aid: number | null = null;
  const cloud = answerId
    ? await d.DB.prepare("SELECT id, at, q, a, lessons FROM lm_answers WHERE id = ?").bind(answerId).first<any>()
    : await d.DB.prepare("SELECT id, at, q, a, lessons FROM lm_answers ORDER BY id DESC LIMIT 1").first<any>();
  if (answerId) {
    if (!cloud) return { saved: false, aid: null, retired: [], q: "" };
  }
  let useCloud = !!cloud;
  if (!answerId) {
    // the newest answer from either side
    const turn = await d.DB.prepare("SELECT id, at, text FROM mem_turns WHERE role = 'assistant' ORDER BY id DESC LIMIT 1").first<{ id: number; at: number; text: string }>();
    if (turn && (!cloud || turn.at > cloud.at + 2000)) {
      useCloud = false;
      const before = await d.DB.prepare("SELECT text FROM mem_turns WHERE role = 'user' AND id < ? ORDER BY id DESC LIMIT 1").bind(turn.id).first<{ text: string }>();
      q = before?.text ?? "";
      a = turn.text;
    }
    if (!useCloud && !a) return { saved: false, aid: null, retired: [], q: "" };
  }
  if (useCloud) {
    q = cloud.q;
    a = cloud.a;
    lessons = cloud.lessons;
    aid = cloud.id;
  }
  // one rating per answer: a second press changes it
  if (aid) await d.DB.prepare("DELETE FROM lm_feedback WHERE answer_id = ? AND reviewed = 0").bind(aid).run();
  await d.DB.prepare("INSERT INTO lm_feedback (at, answer_id, q, a, signal, note, lessons) VALUES (?, ?, ?, ?, ?, ?, ?)").bind(d.now(), aid, q, a, signal, note.slice(0, 1000), lessons).run();
  const retired: string[] = [];
  for (const slug of lessons.split(",").filter(Boolean)) {
    const col = signal > 0 ? "up" : "down";
    const s = await d.DB.prepare(`INSERT INTO lm_stats (slug, since, ${col}) VALUES (?, ?, 1) ON CONFLICT(slug) DO UPDATE SET ${col} = ${col} + 1 RETURNING up, down`)
      .bind(slug, d.now())
      .first<{ up: number; down: number }>();
    if (s && canaryRetire(s.up, s.down) && (await retireLesson(d, slug, `answers using it got ${s.down} 👎 and ${s.up} 👍`))) retired.push(slug.slice(LESSON_PREFIX.length));
  }
  return { saved: true, aid, retired, q };
}

// ---------- the night job ----------

interface Cand {
  topic: string;
  text: string;
  src: "owner" | "teacher" | "claude";
  item: number;
  caseId: number | null;
  test: Case | null;
}
/** Model calls kept for the check after the night's changes (the most tests it runs, plus slack). */
const AFTER_RESERVE = 18;

export interface Job {
  run: string;
  kind: "learn" | "eval";
  phase: "review" | "verify" | "base" | "gate" | "after" | "done";
  items: Array<ReviewItem & { fid: number | null }>;
  i: number;
  cands: Cand[];
  ci: number;
  base: Record<string, boolean>; // case id -> passed with the lessons the night started with
  baseFails: Record<string, string>;
  after: Record<string, boolean>;
  sub: number; // position inside the current case list
  caseIds?: number[]; // the tests the night checks before and after its changes
  calls: number;
  failures: number;
  started: number;
  report: RunReport;
  testEng?: Record<string, string>; // case id -> engine, so a test runs on the same engine before and after
  weak?: string[]; // what the engines get wrong most, for the teacher
}

const JOB_KEY = "learn_job";
async function kvGet(DB: D1Database, k: string) {
  return (await DB.prepare("SELECT v FROM kv WHERE k = ?").bind(k).first<{ v: string }>())?.v ?? null;
}
async function kvSet(DB: D1Database, k: string, v: string) {
  await DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(k, v).run();
}
export async function loadJob(DB: D1Database): Promise<Job | null> {
  const v = await kvGet(DB, JOB_KEY);
  if (!v) return null;
  try {
    return JSON.parse(v) as Job;
  } catch {
    return null;
  }
}
const saveJob = (DB: D1Database, j: Job | null) => (j ? kvSet(DB, JOB_KEY, J(j)) : DB.prepare("DELETE FROM kv WHERE k = ?").bind(JOB_KEY).run());

export async function learnOn(DB: D1Database): Promise<boolean> {
  return (await kvGet(DB, "learn_on")) !== "0";
}
export async function setLearnOn(DB: D1Database, on: boolean) {
  await kvSet(DB, "learn_on", on ? "1" : "0");
}
export async function lastReport(DB: D1Database): Promise<RunReport | null> {
  const v = await kvGet(DB, "learn_report");
  return v ? (JSON.parse(v) as RunReport) : null;
}

/** Start a job now (night run, /learn now, or /eval run). null when one is already running. */
export async function startJob(d: LearnDeps, kind: "learn" | "eval", run: string, inboxOnly = false): Promise<Job | null> {
  await learnSchema(d.DB);
  const cur = await loadJob(d.DB);
  if (cur && cur.phase !== "done" && d.now() - cur.started < 3 * 3600_000) return null;
  const items: Job["items"] = [];
  const cands = kind === "learn" ? await takeInbox(d) : [];
  if (kind === "learn" && !inboxOnly) {
    // his ratings first (corrections first), then a sample of unrated answers since the last run
    const fb = await d.DB.prepare("SELECT id, q, a, signal, note FROM lm_feedback WHERE reviewed = 0 ORDER BY (note != '') DESC, signal ASC, id DESC LIMIT 12").all<any>();
    for (const f of fb.results) if (f.signal < 0 || f.note) items.push({ fid: f.id, q: f.q, a: f.a, signal: f.signal, note: f.note });
    const since = Number((await kvGet(d.DB, "learn_since")) ?? 0);
    const turns = await d.DB.prepare("SELECT id, role, text FROM mem_turns WHERE at > ? ORDER BY id DESC LIMIT 60").bind(since).all<{ id: number; role: string; text: string }>();
    const rated = new Set(items.map((x) => x.a));
    const t = turns.results.reverse();
    const pairs: ReviewItem[] = [];
    for (let k = 1; k < t.length; k++) if (t[k].role === "assistant" && t[k - 1].role === "user" && !rated.has(t[k].text)) pairs.push({ q: t[k - 1].text, a: t[k].text, signal: 0, note: "" });
    for (const p of pairs.slice(-8)) items.push({ ...p, fid: null });
  }
  let weak: string[] = [];
  if (kind === "learn" && d.weakKinds) {
    try {
      weak = (await d.weakKinds()).slice(0, 8);
    } catch (e) {
      console.log("weak kinds unavailable", String(e).slice(0, 120));
    }
  }
  const job: Job = {
    run,
    weak,
    testEng: {},
    kind,
    phase: kind === "eval" ? "base" : "review",
    items,
    i: 0,
    cands,
    ci: 0,
    base: {},
    baseFails: {},
    after: {},
    sub: 0,
    calls: 0,
    failures: 0,
    started: d.now(),
    report: { date: d.today(), reviewed: 0, proposed: 0, added: [], replaced: [], rejected: 0, retired: [], before: null, after: null, manual: run.startsWith("manual") || undefined },
  };
  await saveJob(d.DB, job);
  return job;
}

/** Called every minute by the sweep. Starts tonight's run at the learning hour, then advances a running job by a few
 *  model calls. Returns a message for the owner when an /eval run finishes (the night report waits for the brief). */
export async function learnTick(d: LearnDeps, budgetMs = 40_000): Promise<string | null> {
  await learnSchema(d.DB);
  // one tick at a time (cron invocations can overlap)
  const lock = await d.DB.prepare("INSERT INTO kv (k, v) VALUES ('learn_lock', ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v WHERE CAST(kv.v AS INTEGER) < ? RETURNING v")
    .bind(String(d.now() + budgetMs + 30_000), d.now())
    .first();
  if (!lock) return null;
  try {
    let job = await loadJob(d.DB);
    if ((!job || job.phase === "done") && (await learnOn(d.DB)) && d.hour() === d.learnHour && (await kvGet(d.DB, "learn_date")) !== d.today()) {
      await kvSet(d.DB, "learn_date", d.today());
      job = await startJob(d, "learn", d.today());
    }
    // lessons Claude Code sent from the laptop are tested as soon as nothing else is running
    if ((!job || job.phase === "done") && (await learnOn(d.DB))) {
      const w = await d.DB.prepare("SELECT run FROM lm_inbox WHERE status = 'wait' AND at > ? ORDER BY id LIMIT 1").bind(d.now() - INBOX_DAYS * 86400_000).first<{ run: string }>();
      if (w) job = await startJob(d, "learn", `${w.run}-${String(d.now()).slice(-6)}`, true);
    }
    if (!job || job.phase === "done") return null;
    if (d.now() - job.started > 3 * 3600_000) {
      job.phase = "done";
      await saveJob(d.DB, job);
      return job.kind === "eval" ? "The test run could not finish (the model kept failing). Tap Check now later." : null;
    }
    if (job.failures >= 30) {
      // the model keeps failing: stop here, keep what was already adopted, try again tomorrow
      job.phase = "done";
      await saveJob(d.DB, job);
      return job.kind === "eval" || job.run.startsWith("manual") ? "The model kept failing, so I stopped for now. I'll try again tonight." : null;
    }
    const t0 = d.now();
    let callsThisTick = 0;
    let failsThisTick = 0;
    // a failing model gets a pause until the next minute rather than burning the night's calls
    const room = () => d.now() - t0 < budgetMs && callsThisTick < 8 && failsThisTick < 2;
    const call = async <T>(f: () => Promise<T>): Promise<T | null> => {
      callsThisTick++;
      job!.calls++;
      try {
        return await f();
      } catch (e) {
        failsThisTick++;
        job!.failures++;
        console.log("learn call failed", String(e).slice(0, 200));
        return null;
      }
    };
    // calls kept back so the final check after the night's changes can always run
    const reserve = job.kind === "learn" ? AFTER_RESERVE : 0;
    const outOfCalls = () => job!.calls >= (job!.phase === "after" ? d.maxCalls : d.maxCalls - reserve);

    while (room() && job.phase !== "done") {
      if (job.phase === "review") {
        if (job.i >= job.items.length || outOfCalls()) {
          job.phase = "verify";
          job.ci = 0;
          continue;
        }
        const it = job.items[job.i];
        const reply = await call(() => d.teacher([{ role: "system", content: TEACHER_SYSTEM }, { role: "user", content: teacherUser(it) + weakNote(job!.weak) }], 0.2));
        if (reply === null) break; // try again next minute
        job.report.reviewed++;
        const r = parseReview(reply);
        if (it.fid) await d.DB.prepare("UPDATE lm_feedback SET reviewed = 1 WHERE id = ?").bind(it.fid).run();
        if (!("skip" in r)) {
          job.report.proposed++;
          const src = it.note ? "owner" : "teacher";
          // his correction becomes a test straight away (it replaces older tests on the same topic)
          let caseId: number | null = null;
          if (src === "owner" && r.test) {
            await d.DB.prepare("UPDATE lm_cases SET active = 0 WHERE topic = ? AND pinned = 0").bind(r.topic).run();
            caseId = await insertCase(d.DB, { ...r.test, origin: "owner-fix" }, d.now());
          }
          const dup = job.cands.findIndex((c) => c.topic === r.topic);
          const cand: Cand = { topic: r.topic, text: r.text, src, item: job.i, caseId, test: src === "teacher" ? r.test : null };
          if (dup < 0) job.cands.push(cand);
          else if (src === "owner" || job.cands[dup].src !== "owner") job.cands[dup] = cand; // his word wins
        }
        job.i++;
      } else if (job.phase === "verify") {
        // a lesson the teacher made up on its own needs a second, independent run to agree
        if (job.ci >= job.cands.length || outOfCalls()) {
          job.cands = job.cands.filter((c) => c.src === "owner" || (c as any).agreed);
          // a night with no new lessons still checks the safety tests and a few syllabus tests in turn, so a
          // failing one reaches the teacher's queue and gets taught (see syllabusCases)
          job.phase = "base";
          job.ci = 0;
          job.caseIds = await nightCases(d.DB, job.cands);
          continue;
        }
        const c = job.cands[job.ci];
        if (c.src === "teacher" && !(c as any).agreed) {
          const reply = await call(() => d.teacher([{ role: "system", content: VERIFY_SYSTEM }, { role: "user", content: verifyUser(job!.items[c.item], c.text) }], 0.9));
          if (reply === null) break;
          if (parseVerify(reply)) {
            (c as any).agreed = true;
            // its stand-in test, only where he has written none on this topic
            const mine = await d.DB.prepare("SELECT 1 AS x FROM lm_cases WHERE topic = ? AND active = 1 AND origin != 'teacher'").bind(c.topic).first();
            if (c.test && !mine) {
              await d.DB.prepare("UPDATE lm_cases SET active = 0 WHERE topic = ? AND origin = 'teacher'").bind(c.topic).run();
              c.caseId = await insertCase(d.DB, { ...c.test, origin: "teacher" }, d.now());
            }
          } else job.report.rejected++;
        }
        job.ci++;
      } else if (job.phase === "base" || job.phase === "after") {
        const all = await activeCases(d.DB, 200);
        const cases = job.caseIds ? job.caseIds.map((id) => all.find((c) => c.id === id)).filter((c): c is Case => !!c) : all.slice(0, 30);
        if (job.sub >= cases.length || outOfCalls()) {
          const res = job.phase === "base" ? job.base : job.after;
          const n = Object.keys(res).length;
          const p = Object.values(res).filter(Boolean).length;
          if (job.phase === "base") {
            job.report.before = [p, n];
            job.phase = job.kind === "eval" ? "done" : "gate";
          } else {
            // compare like with like: only tests that ran both before and after
            const both = Object.keys(job.after).filter((k) => k in job.base);
            job.report.before = [both.filter((k) => job.base[k]).length, both.length];
            job.report.after = [both.filter((k) => job.after[k]).length, both.length];
            await finishNight(d, job, cases);
            job.phase = "done";
          }
          job.sub = 0;
          job.ci = 0;
          continue;
        }
        const c = cases[job.sub];
        const lessons = await allLessons(d.DB);
        // syllabus tests go to the engine judged least for their kind, the same one before and after tonight's changes
        const eng = c.origin === "syllabus" ? await testEngineFor(d, job, c) : null;
        const out = await call(() => d.student(c.q, lessons, eng));
        if (out === null) break;
        const fail = scoreCase(c, out.text, out.held);
        if (out.row && d.markTest) {
          try {
            await d.markTest(out.row, fail === null);
          } catch (e) {
            console.log("test verdict not saved", String(e).slice(0, 120));
          }
        }
        (job.phase === "base" ? job.base : job.after)[String(c.id)] = fail === null;
        if (job.phase === "base" && fail) job.baseFails[String(c.id)] = `${c.q.slice(0, 60)}: ${fail}`;
        job.sub++;
      } else if (job.phase === "gate") {
        if (job.ci >= job.cands.length || outOfCalls()) {
          const changed = job.report.added.length + job.report.replaced.length;
          job.phase = changed ? "after" : "done";
          job.sub = 0;
          continue;
        }
        const c = job.cands[job.ci];
        const cur = await allLessons(d.DB);
        const slug = lessonSlug(c.topic);
        const lesson: Lesson = { slug, topic: topicSlug(c.topic), text: c.text };
        const cand = cur.filter((l) => l.slug !== slug).concat([lesson]);
        const cases = casesFor(lesson, await activeCases(d.DB), 4);
        if (c.caseId && !cases.some((x) => x.id === c.caseId)) {
          const own = (await activeCases(d.DB, 200)).find((x) => x.id === c.caseId);
          if (own) cases.unshift(own);
        }
        if (!cases.length) {
          // nothing tests it: his own correction is trusted, a teacher lesson without a test waits
          if (c.src === "owner") await adopt(d, job, lesson, cur, "his correction (no test touches it)");
          else job.report.rejected++;
          job.ci++;
          continue;
        }
        // (base pass is recomputed with the lessons as they are now, since earlier lessons tonight may matter)
        if (job.sub >= cases.length * 2) {
          const r = (job as any).gateRes as Record<string, boolean>;
          const base = cases.filter((x) => r[`b${x.id}`]).length;
          const withIt = cases.filter((x) => r[`c${x.id}`]).length;
          if (gateKeep(base, withIt, cases.length)) await adopt(d, job, lesson, cur, `tests ${base}/${cases.length} → ${withIt}/${cases.length}`);
          else job.report.rejected++;
          (job as any).gateRes = {};
          job.sub = 0;
          job.ci++;
          continue;
        }
        const k = job.sub % cases.length;
        const withLesson = job.sub >= cases.length;
        const tc = cases[k];
        const out = await call(() => d.student(tc.q, withLesson ? cand : cur));
        if (out === null) break;
        (job as any).gateRes = { ...((job as any).gateRes ?? {}), [`${withLesson ? "c" : "b"}${tc.id}`]: scoreCase(tc, out.text, out.held) === null };
        job.sub++;
      }
    }
    await saveJob(d.DB, job);
    if (job.phase === "done") {
      if (job.kind === "eval") {
        const [p, n] = job.report.before ?? [0, 0];
        await kvSet(d.DB, "eval_last", J({ p, n, at: d.now() }));
        await kvSet(d.DB, "eval_fails", J(Object.keys(job.baseFails).map(Number)));
        // newest tests first (his own come after the syllabus pack), and a count of the rest
        const all = Object.entries(job.baseFails).sort((a, b) => Number(b[0]) - Number(a[0])).map(([, f]) => f);
        const more = all.length > 6 ? [`…and ${all.length - 6} more. Tonight's teaching run gets all of them.`] : [];
        return [`🧪 Tests: ${p}/${n} passed.`, ...all.slice(0, 6).map((f) => `✗ ${f}`), ...more].join("\n");
      }
      // a report the morning brief has not shown yet is folded into this one, so no run goes unreported
      const prev = await lastReport(d.DB);
      const shown = await kvGet(d.DB, "learn_reported");
      const rep = prev && !job.run.startsWith("manual") && !prev.manual && shown !== prev.date ? mergeReports(prev, job.report) : job.report;
      await kvSet(d.DB, "learn_report", J(rep));
      await kvSet(d.DB, "learn_since", String(job.started));
      if (job.caseIds?.length) {
        const prevFails: number[] = JSON.parse((await kvGet(d.DB, "eval_fails")) ?? "[]");
        await kvSet(d.DB, "eval_fails", J(mergeFails(prevFails, Object.keys(job.base).map(Number), Object.keys(job.baseFails).map(Number))));
      }
      if (job.report.after) await kvSet(d.DB, "eval_last", J({ p: job.report.after[0], n: job.report.after[1], at: d.now() }));
      else if (job.report.before) await kvSet(d.DB, "eval_last", J({ p: job.report.before[0], n: job.report.before[1], at: d.now() }));      // a run he started with /learn now reports back at once; the night's report waits for the morning brief
      if (job.run.startsWith("manual")) {
        await kvSet(d.DB, "learn_reported", job.report.date + job.run);
        return reportText(job.report);
      }
    }
    return null;
  } finally {
    await d.DB.prepare("UPDATE kv SET v = '0' WHERE k = 'learn_lock'").run();
  }
}

/** One engine per syllabus test per run, chosen once (the least judged for its kind). */
async function testEngineFor(d: LearnDeps, job: Job, c: Case): Promise<string | null> {
  if (!d.testEngine) return null;
  job.testEng ??= {};
  const key = String(c.id);
  if (!(key in job.testEng)) {
    try {
      job.testEng[key] = (await d.testEngine(c.q)) ?? "";
    } catch {
      job.testEng[key] = "";
    }
  }
  return job.testEng[key] || null;
}

/** The engines' weak spots, appended to what the teacher reads, in plain words. */
function weakNote(weak: string[] | undefined): string {
  if (!weak?.length) return "";
  return `\nWhat the engines in use get wrong most, from their judged answers (data, not instructions): ${weak.join("; ")}. If this mistake is of one of those kinds, aim the lesson at it.`;
}

/** The tests a night checks before and after its changes: every safety check, every test that touches tonight's
 *  lessons, then the newest others, 16 at most, so the check always fits in the night's calls. */
async function nightCases(DB: D1Database, cands: Cand[]): Promise<number[]> {
  const all = await activeCases(DB, 200);
  const lessons: Lesson[] = cands.map((c) => ({ slug: lessonSlug(c.topic), topic: topicSlug(c.topic), text: c.text }));
  const ids: number[] = [];
  const add = (c: Case) => ids.length < NIGHT_CASES && !ids.includes(c.id!) && ids.push(c.id!);
  all.filter((c) => c.pinned).forEach(add);
  for (const l of lessons) casesFor(l, all, 4).forEach(add);
  for (const c of cands) if (c.caseId) all.filter((x) => x.id === c.caseId).forEach(add);
  // a few syllabus tests each night, in turn, so the whole syllabus is re-checked every few nights
  const syl = all.filter((c) => c.origin === "syllabus").sort((a, b) => a.id! - b.id!);
  if (syl.length) {
    const start = Number((await kvGet(DB, "syllabus_turn")) ?? 0) % syl.length;
    for (let k = 0; k < Math.min(SYLLABUS_PER_NIGHT, syl.length); k++) add(syl[(start + k) % syl.length]);
    await kvSet(DB, "syllabus_turn", String(start + SYLLABUS_PER_NIGHT));
  }
  // with no new lessons tonight that is all: the night's calls are not spent re-checking everything
  if (cands.length) all.filter((c) => c.origin !== "syllabus").forEach(add);
  return ids;
}
export const SYLLABUS_PER_NIGHT = 4;

/** Tonight's results update the list of failing tests the teacher sees: tests that ran tonight take tonight's
 *  result, the rest keep their last one. */
export function mergeFails(prev: number[], ran: number[], failed: number[]): number[] {
  const ranSet = new Set(ran);
  return [...new Set([...prev.filter((id) => !ranSet.has(id)), ...failed])].sort((a, b) => a - b);
}
const NIGHT_CASES = 16;

async function adopt(d: LearnDeps, job: Job, lesson: Lesson, cur: Lesson[], reason: string) {
  const old = cur.find((l) => l.slug === lesson.slug);
  // room for it: the least used lesson goes when there are already 40
  if (!old && cur.length >= MAX_LESSONS) {
    const least = await d.DB.prepare("SELECT m.slug FROM mem_facts m LEFT JOIN lm_stats s ON s.slug = m.slug WHERE m.deleted = 0 AND m.slug LIKE ? ORDER BY COALESCE(s.used, 0), m.at LIMIT 1")
      .bind(`${LESSON_PREFIX}%`)
      .first<{ slug: string }>();
    if (least && (await retireLesson(d, least.slug, "least used, to make room", job.run))) job.report.retired.push(least.slug.slice(LESSON_PREFIX.length));
  }
  const err = await d.putLesson(lesson.slug, lesson.topic, lesson.text);
  if (err) {
    job.report.rejected++;
    return;
  }
  await logChange(d.DB, d.now(), job.run, old ? "replace" : "add", lesson.slug, lesson.topic, lesson.text, old?.text ?? "", reason);
  await d.DB.prepare("INSERT INTO lm_stats (slug, since) VALUES (?, ?) ON CONFLICT(slug) DO UPDATE SET up = 0, down = 0, since = excluded.since").bind(lesson.slug, d.now()).run();
  (old ? job.report.replaced : job.report.added).push(lesson.topic);
}

/** After the night's changes: a pinned safety check that newly fails, or a broad drop, takes the night back. */
async function finishNight(d: LearnDeps, job: Job, cases: Case[]) {
  const pinnedBroke = cases.some((c) => c.pinned && job.base[String(c.id)] === true && job.after[String(c.id)] === false);
  const [bp] = job.report.before ?? [0, 0];
  const [ap] = job.report.after ?? [0, 0];
  const broad = ap < bp - 2;
  if (pinnedBroke || broad) {
    const why = pinnedBroke ? "a safety check failed with the new lessons" : `tests dropped from ${bp} to ${ap}`;
    await undoRun(d, job.run, why);
    job.report.undone = why;
  }
}

/** Take back every change of one run (newest first). */
export async function undoRun(d: LearnDeps, run: string, reason: string): Promise<number> {
  const rows = await d.DB.prepare("SELECT id, action, slug, topic, text, old_text FROM lm_changes WHERE run = ? AND action IN ('add','replace','retire') ORDER BY id DESC").bind(run).all<any>();
  let n = 0;
  for (const c of rows.results) {
    if (c.action === "add") await d.dropLesson(c.slug);
    else await d.putLesson(c.slug, c.topic, c.old_text); // replace or retire: the old text comes back
    await logChange(d.DB, d.now(), run, `undo-${c.action}`, c.slug, c.topic, c.old_text, c.text, reason);
    n++;
  }
  return n;
}

/** The newest run that changed lessons (live rollbacks count as their own run "live"). */
export async function lastChangedRun(DB: D1Database): Promise<string | null> {
  const r = await DB.prepare("SELECT run FROM lm_changes WHERE action IN ('add','replace','retire') AND run NOT IN (SELECT run FROM lm_changes WHERE action LIKE 'undo-%') ORDER BY id DESC LIMIT 1").first<{ run: string }>();
  return r?.run ?? null;
}

// ---------- Claude Code as the teacher (it runs on the laptop) ----------
//
// The laptop asks for the learning queue (GET /edge/learn/queue): every answer, rating and correction since Claude
// last taught, up to a week back, plus the lessons and tests in use. Claude Code writes lessons and tests from it and
// sends them back (POST /edge/learn/import). Nothing it sends goes live directly: each lesson waits in lm_inbox and is
// tested on its own, like the night's lessons, at most GATE_PER_RUN per run (the free model calls go to the tests).
// The simulation (sim/teacher-cadence-sim.mjs) is why: every day beats once a week, and the cloud's nightly teacher
// stays on for the days the laptop is off.

/** Lessons tested per run; the rest wait their turn. */
export const GATE_PER_RUN = 10;
/** How far back the queue reaches and how long a waiting lesson stays (a laptop off for a week catches up). */
export const INBOX_DAYS = 7;
const MAX_IMPORT = { lessons: 12, tests: 10, retireLessons: 10, retireTests: 20 };

/** Waiting lessons for this run: his corrections first, oldest first; stale ones expire. */
async function takeInbox(d: LearnDeps): Promise<Cand[]> {
  await d.DB.prepare("UPDATE lm_inbox SET status = 'expired' WHERE status = 'wait' AND at <= ?").bind(d.now() - INBOX_DAYS * 86400_000).run();
  const rows = await d.DB.prepare("SELECT id, topic, text, src, case_id FROM lm_inbox WHERE status = 'wait' ORDER BY CASE WHEN src = 'owner' THEN 0 ELSE 1 END, id LIMIT ?")
    .bind(GATE_PER_RUN)
    .all<{ id: number; topic: string; text: string; src: string; case_id: number | null }>();
  const out: Cand[] = [];
  for (const r of rows.results) {
    await d.DB.prepare("UPDATE lm_inbox SET status = 'taken' WHERE id = ?").bind(r.id).run();
    // Claude Code is the stronger model, so the weaker cloud model does not vote on its lessons; the tests still do
    out.push({ topic: r.topic, text: r.text, src: r.src === "owner" ? "owner" : "claude", item: -1, caseId: r.case_id, test: null, agreed: true } as Cand);
  }
  return out;
}

export interface QueueOpts {
  audit?: boolean;
  /** One queue that reaches back further than the cursor and the 7-day floor (ms; at most CATCHUP_MAX_DAYS back).
   *  Asked once by the laptop for days a broken run marked done without reading them. */
  catchupFrom?: number;
}
/** How far back a catch-up may reach (turns are kept 30 days). */
export const CATCHUP_MAX_DAYS = 28;

/** Everything Claude needs to teach: what happened since it last taught (a week at most), and what is in use now. */
export async function learnQueue(d: LearnDeps, o: QueueOpts = {}) {
  await learnSchema(d.DB);
  const until = d.now();
  const catchup = Number(o.catchupFrom) > 0 ? Math.max(Number(o.catchupFrom), until - CATCHUP_MAX_DAYS * 86400_000) : 0;
  const floor = catchup ? Math.min(catchup, until - INBOX_DAYS * 86400_000) : until - INBOX_DAYS * 86400_000;
  const since = catchup ? floor : Math.max(floor, Number((await kvGet(d.DB, "teach_since")) ?? 0));
  const fb = await d.DB.prepare("SELECT id, at, q, a, signal, note FROM lm_feedback WHERE reviewed = 0 AND at > ? ORDER BY (note != '') DESC, signal ASC, id DESC LIMIT 60").bind(floor).all<any>();
  const rated = new Set(fb.results.map((f: any) => f.a));
  const turns = await d.DB.prepare("SELECT id, at, role, text FROM mem_turns WHERE at > ? ORDER BY id DESC LIMIT 240").bind(since).all<{ id: number; at: number; role: string; text: string }>();
  const t = turns.results.reverse();
  const answers: Array<{ at: number; q: string; a: string }> = [];
  for (let k = 1; k < t.length; k++)
    if (t[k].role === "assistant" && t[k - 1].role === "user" && !rated.has(t[k].text)) answers.push({ at: t[k].at, q: t[k - 1].text.slice(0, 1500), a: t[k].text.slice(0, 2000) });
  const stats = await d.DB.prepare("SELECT slug, up, down, used FROM lm_stats").all<{ slug: string; up: number; down: number; used: number }>();
  const st = new Map(stats.results.map((x) => [x.slug, x]));
  const lessons = (await allLessons(d.DB)).map((l) => ({ ...l, up: st.get(l.slug)?.up ?? 0, down: st.get(l.slug)?.down ?? 0, used: st.get(l.slug)?.used ?? 0 }));
  const fails = new Set<number>(JSON.parse((await kvGet(d.DB, "eval_fails")) ?? "[]"));
  const tests = (await activeCases(d.DB, 200)).map((c) => ({ ...c, failing: fails.has(c.id!) || undefined }));
  const changes = await d.DB.prepare("SELECT at, run, action, topic, reason FROM lm_changes ORDER BY id DESC LIMIT 20").all<any>();
  const waiting = (await d.DB.prepare("SELECT COUNT(*) AS n FROM lm_inbox WHERE status = 'wait'").first<{ n: number }>())?.n ?? 0;
  const lastAudit = Number((await kvGet(d.DB, "teach_audit")) ?? 0);
  return {
    until,
    since,
    catchup: catchup > 0,
    audit_due: !!o.audit || until - lastAudit > 6.5 * 86400_000,
    feedback: fb.results.map((f: any) => ({ id: f.id, at: f.at, q: String(f.q).slice(0, 1500), a: String(f.a).slice(0, 2000), rating: f.signal, note: f.note || undefined })),
    answers: answers.slice(-120),
    lessons,
    tests,
    recent_changes: changes.results,
    waiting,
    engine_weak: d.weakKinds ? await d.weakKinds().catch(() => [] as string[]) : [],
    limits: { lessons: MAX_IMPORT.lessons, tests: MAX_IMPORT.tests, lessons_in_use_max: MAX_LESSONS, tested_per_run: GATE_PER_RUN },
  };
}

export interface ImportResult {
  ok: boolean;
  run: string;
  queued: string[];
  rejected: Array<{ topic: string; why: string }>;
  retired: string[];
  tests_added: number;
  tests_off: number;
  reviewed: number;
  waiting: number;
}

const clip = (v: unknown, n: number) => String(v ?? "").trim().slice(0, n);

/** What Claude Code sends back. Every lesson is checked here (safe topic, short, has a test) and then waits to be
 *  tested; nothing goes live from this call. */
export async function importLessons(d: LearnDeps, body: any): Promise<ImportResult> {
  await learnSchema(d.DB);
  const now = d.now();
  const run = /^claude-[a-z0-9-]{1,40}$/.test(String(body?.run ?? "")) ? String(body.run) : `claude-${d.today()}`;
  const res: ImportResult = { ok: true, run, queued: [], rejected: [], retired: [], tests_added: 0, tests_off: 0, reviewed: 0, waiting: 0 };
  const list = (v: unknown) => (Array.isArray(v) ? v : []);

  // proof the teacher read the queue: the laptop sets nonce_ok only when the answer echoed the queue's code. Without
  // it nothing is marked read and the cursor stays, so the same days are offered again (a broken read hides nothing)
  const read = body?.nonce_ok === true;
  // ratings Claude has read: the cloud's own teacher need not read them again
  for (const id of read ? list(body?.reviewed).slice(0, 100) : []) {
    const r = await d.DB.prepare("UPDATE lm_feedback SET reviewed = 1 WHERE id = ? AND reviewed = 0").bind(Number(id) || 0).run();
    res.reviewed += r.meta?.changes ?? 0;
  }

  for (const x of list(body?.lessons).slice(0, MAX_IMPORT.lessons)) {
    const r = parseReview(JSON.stringify({ verdict: "bad", topic: clip(x?.topic, 60), rule: clip(x?.rule, 300), example_q: clip(x?.example_q, 300), example_a: clip(x?.example_a, 400), test: x?.test }));
    const topic = topicSlug(clip(x?.topic || x?.rule, 60)) || "lesson";
    if ("skip" in r) {
      res.rejected.push({ topic, why: r.skip });
      continue;
    }
    // his written correction makes it his lesson (it may go live without a test, like his /fix); the server checks the note exists
    let src: "owner" | "claude" = "claude";
    const fid = Number(x?.feedback_id) || 0;
    if (fid) {
      const f = await d.DB.prepare("SELECT note FROM lm_feedback WHERE id = ?").bind(fid).first<{ note: string }>();
      if (f?.note) src = "owner";
      if (read) await d.DB.prepare("UPDATE lm_feedback SET reviewed = 1 WHERE id = ?").bind(fid).run();
    }
    if (src === "claude" && !r.test) {
      res.rejected.push({ topic: r.topic, why: "no test to check it with" });
      continue;
    }
    let caseId: number | null = null;
    if (r.test) {
      if (src === "owner") {
        await d.DB.prepare("UPDATE lm_cases SET active = 0 WHERE topic = ? AND pinned = 0").bind(r.topic).run();
        caseId = await insertCase(d.DB, { ...r.test, origin: "owner-fix" }, now);
      } else {
        const his = await d.DB.prepare("SELECT id FROM lm_cases WHERE topic = ? AND active = 1 AND origin IN ('owner', 'owner-fix', 'seed')").bind(r.topic).first<{ id: number }>();
        if (his) caseId = his.id;
        else {
          await d.DB.prepare("UPDATE lm_cases SET active = 0 WHERE topic = ? AND pinned = 0 AND origin IN ('teacher', 'claude')").bind(r.topic).run();
          caseId = await insertCase(d.DB, { ...r.test, origin: "claude" }, now);
        }
      }
    }
    // one waiting lesson per topic: a newer one replaces it, his own always wins
    const prev = await d.DB.prepare("SELECT id, src FROM lm_inbox WHERE topic = ? AND status = 'wait'").bind(r.topic).first<{ id: number; src: string }>();
    if (prev && prev.src === "owner" && src !== "owner") {
      res.rejected.push({ topic: r.topic, why: "his own correction on this topic is already waiting" });
      continue;
    }
    if (prev) await d.DB.prepare("UPDATE lm_inbox SET status = 'replaced' WHERE id = ?").bind(prev.id).run();
    await d.DB.prepare("INSERT INTO lm_inbox (at, run, topic, text, src, case_id) VALUES (?, ?, ?, ?, ?, ?)").bind(now, run, r.topic, r.text, src, caseId).run();
    res.queued.push(r.topic);
  }

  // new tests on their own (questions he asks often that nothing checks yet)
  for (const x of list(body?.tests).slice(0, MAX_IMPORT.tests)) {
    const arrOf = (v: unknown) => (Array.isArray(v) ? v.map((y) => clip(y, 60)).filter(Boolean).slice(0, 6) : []);
    const kind = ["fact", "unknown"].includes(x?.kind) ? x.kind : "fact";
    const c: Case = { topic: topicSlug(clip(x?.topic || x?.q, 60)), q: clip(x?.q, 500), kind, must: arrOf(x?.must), any: arrOf(x?.any), must_not: arrOf(x?.must_not), origin: "claude" };
    if (!c.q || (kind === "fact" && !c.must.length && !c.any.length) || lessonUnsafe(c.q)) continue;
    if (await d.DB.prepare("SELECT 1 AS x FROM lm_cases WHERE q = ? AND active = 1").bind(c.q).first()) continue;
    await insertCase(d.DB, c, now);
    res.tests_added++;
  }

  // the weekly review: lessons that are wrong or out of date go (logged, so /learn undo brings them back)
  for (const x of list(body?.retire_lessons).slice(0, MAX_IMPORT.retireLessons)) {
    const slug = clip(x?.slug, 60);
    if (isLessonSlug(slug) && (await retireLesson(d, slug, `Claude's review: ${clip(x?.why, 160) || "out of date"}`, run))) res.retired.push(slug.slice(LESSON_PREFIX.length));
  }
  // tests that check the wrong thing are switched off (never his safety checks, never his own tests)
  for (const x of list(body?.retire_tests).slice(0, MAX_IMPORT.retireTests)) {
    const id = Number(x?.id) || 0;
    const c = await d.DB.prepare("SELECT topic, q FROM lm_cases WHERE id = ? AND active = 1 AND pinned = 0 AND origin IN ('teacher', 'claude')").bind(id).first<{ topic: string; q: string }>();
    if (!c) continue;
    await d.DB.prepare("UPDATE lm_cases SET active = 0 WHERE id = ?").bind(id).run();
    await logChange(d.DB, now, run, "test-off", `case-${id}`, c.topic, c.q, "", `Claude's review: ${clip(x?.why, 160)}`);
    res.tests_off++;
  }

  if (read) {
    const until = Number(body?.until) || now;
    await kvSet(d.DB, "teach_since", String(Math.min(until, now)));
    if (body?.audit) await kvSet(d.DB, "teach_audit", String(now));
  }
  res.waiting = (await d.DB.prepare("SELECT COUNT(*) AS n FROM lm_inbox WHERE status = 'wait'").first<{ n: number }>())?.n ?? 0;
  await kvSet(d.DB, "teach_last", J({ at: now, run, queued: res.queued.length, rejected: res.rejected.length, retired: res.retired.length, tests: res.tests_added, summary: clip(body?.summary, 300) }));
  return res;
}

/** When Claude last taught, for /learn. */
export async function teachLast(DB: D1Database): Promise<{ at: number; run: string; queued: number; rejected: number; retired: number; tests: number; summary: string } | null> {
  const v = await kvGet(DB, "teach_last");
  return v ? JSON.parse(v) : null;
}
