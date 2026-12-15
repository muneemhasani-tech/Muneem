// The learning loop's storage and nightly job (D1). Pure rules live in learn.ts; index.ts wires the model calls.
//
// Night job, run a few model calls per minute by the cron sweep so no single run can time out:
//   review  – the teacher looks at each 👎 / /bad / /fix answer and a sample of unrated ones, and proposes lessons
//   verify  – a second, independent teacher run must agree with each lesson the teacher made up on its own
//   base    – all tests (his + stand-ins + pinned safety checks) are run once with the current lessons
//   gate    – each lesson is tried on the tests it affects, with and without it; it stays only if it does no worse
//   after   – all tests again with the new lessons; a new safety failure or a broad drop takes the night back
//   done    – a short report for the morning brief (/learn shows it too)

import {
  Case,
  LESSON_PREFIX,
  LESSON_TAG,
  Lesson,
  MAX_LESSONS,
  ReviewItem,
  RunReport,
  SEED_CASES,
  TEACHER_SYSTEM,
  VERIFY_SYSTEM,
  canaryRetire,
  casesFor,
  gateKeep,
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
  student(question: string, lessons: Lesson[]): Promise<{ text: string; held: boolean }>;
  putLesson(slug: string, topic: string, text: string): Promise<string | null>;
  dropLesson(slug: string): Promise<void>;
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
  ]);
  const n = await DB.prepare("SELECT COUNT(*) AS n FROM lm_cases").first<{ n: number }>();
  if (!n?.n) for (const c of SEED_CASES) await insertCase(DB, c, Date.now());
  ready.add(DB);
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
    if (!cloud) return { saved: false, retired: [], q: "" };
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
    if (!useCloud && !a) return { saved: false, retired: [], q: "" };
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
  return { saved: true, retired, q };
}

// ---------- the night job ----------

interface Cand {
  topic: string;
  text: string;
  src: "owner" | "teacher";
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
export async function startJob(d: LearnDeps, kind: "learn" | "eval", run: string): Promise<Job | null> {
  await learnSchema(d.DB);
  const cur = await loadJob(d.DB);
  if (cur && cur.phase !== "done" && d.now() - cur.started < 3 * 3600_000) return null;
  const items: Job["items"] = [];
  if (kind === "learn") {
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
  const job: Job = {
    run,
    kind,
    phase: kind === "eval" ? "base" : "review",
    items,
    i: 0,
    cands: [],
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
    if (!job || job.phase === "done") return null;
    if (d.now() - job.started > 3 * 3600_000) {
      job.phase = "done";
      await saveJob(d.DB, job);
      return job.kind === "eval" ? "The test run could not finish (the model kept failing). Try /eval run later." : null;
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
        const reply = await call(() => d.teacher([{ role: "system", content: TEACHER_SYSTEM }, { role: "user", content: teacherUser(it) }], 0.2));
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
          job.phase = job.cands.length ? "base" : "done";
          job.ci = 0;
          if (job.cands.length) job.caseIds = await nightCases(d.DB, job.cands);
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
        const out = await call(() => d.student(c.q, lessons));
        if (out === null) break;
        const fail = scoreCase(c, out.text, out.held);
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
          if (gateKeep(base, withIt)) await adopt(d, job, lesson, cur, `tests ${base}/${cases.length} → ${withIt}/${cases.length}`);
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
        const fails = Object.values(job.baseFails).slice(0, 6);
        return [`🧪 Tests: ${p}/${n} passed.`, ...fails.map((f) => `✗ ${f}`)].join("\n");
      }
      await kvSet(d.DB, "learn_report", J(job.report));
      await kvSet(d.DB, "learn_since", String(job.started));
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
  all.forEach(add);
  return ids;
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
