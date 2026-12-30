// Engine routing for the cloud (docs/AUTONOMY.md, the shared contract; the laptop mirrors it in src/engines.rs).
// - engines.json lists every engine; usableEngines() keeps the ones this Worker can call right now.
// - kindOf() sorts a message into a kind of task with rules only (no model call).
// - routeOrder() picks the order to try engines in, from what each engine got right and wrong before (section 4).
// - Every call writes one row to the D1 ledger eng_calls (section 3): tokens, time, errors, and later a verdict.
// - askEngines() is what the rest of the Worker calls: it tries engines in router order inside a time budget and
//   records a row per call, so the next engine is the fallback.

import enginesJson from "../../engines.json";
import { PrivacyBlock, engineAllowed, guardMessages, isRestricted, privateEngineIds, type DataClass } from "./privacy";

export type Kind = "chat" | "lookup" | "plan" | "write" | "code" | "long" | "vision" | "bangla" | "verify";
export type ErrClass = "" | "quota" | "rate" | "timeout" | "http5xx" | "http4xx" | "empty" | "network";
export type Why = "thumb" | "fix" | "test" | "verify";
export type Msg = { role: string; content: string | Array<Record<string, unknown>> };

export interface EngineSpec {
  id: string;
  provider: string;
  base_url: string;
  model: string;
  key: string;
  /** engines.json "free": a free engine never sees restricted data (privacy.ts). Missing counts as free. */
  free?: boolean;
  daily_requests: number;
  rpm: number;
  ctx_tokens: number;
  tools: boolean;
  vision: boolean;
  strengths: string[];
  where: string[];
}
/** An engine as this Worker will call it: the model and address after env overrides. */
export interface Engine extends EngineSpec {
  binding: boolean; // Workers AI binding instead of HTTPS
}
export interface RouterCfg {
  explore: number;
  quota_weight: number;
  slow_ms: number;
  slow_penalty: number;
  prior: number;
  window_days: number;
  quota_stop: number;
  learned_kinds: string[];
}
/** What routeOrder needs to know about one engine (same shape as edge/sim/engine-router-sim.mjs). */
export interface EngStat {
  pass: number; // judged right, this kind, last window_days
  fail: number; // judged wrong, this kind, last window_days
  callsToday: number; // every call today (ok or not), any kind
  medianMs: number | null; // median ms of its last 20 ok calls, any kind
  quotaErrLastHour: boolean;
  /** a per-minute limit hit in the last 2 minutes: dropped briefly, not for an hour */
  rateErrRecent?: boolean;
  /** its last 2 calls in the last BUSY_PAUSE_MS both came back busy (5xx) or hung (timeout): paused for a while */
  busyRecent?: boolean;
}

export const ENGINES: EngineSpec[] = (enginesJson as any).engines;
export const ROUTER: RouterCfg = (enginesJson as any).router;
export const KINDS: Kind[] = (enginesJson as any).kinds;

const envStr = (env: object, k: string): string => {
  const v = (env as Record<string, unknown>)[k];
  return typeof v === "string" ? v.trim() : "";
};
/** GEMINI_FLASH_MODEL for gemini-flash, and so on. */
export const modelVar = (id: string) => `${id.toUpperCase().replace(/-/g, "_")}_MODEL`;
/** The Worker's older settings keep working: they name the model of the engine they used to drive. */
const LEGACY_MODEL: Record<string, string> = { "gemini-flash-lite": "LLM_MODEL", "workers-ai-llama": "WORKERS_AI_MODEL", "glm-flash": "BACKUP_LLM_MODEL" };
/** A key belongs to one provider, so the address set beside it (a test mock, a proxy) counts for every engine on it. */
const BASE_FOR_KEY: Record<string, string> = { LLM_API_KEY: "LLM_BASE_URL", BACKUP_LLM_API_KEY: "BACKUP_LLM_BASE_URL" };

const safeBase = (b: string) => /^https:\/\//.test(b) || /^http:\/\/(127\.0\.0\.1|localhost)[:/]/.test(b);

/** Engines this Worker can call now, in engines.json order. One without its key (or without the AI binding) is left
 *  out silently, so adding a free key is all it takes to turn an engine on. */
export function usableEngines(env: object): Engine[] {
  const out: Engine[] = [];
  for (const e of ENGINES) {
    if (!e.where.includes("cloud")) continue;
    const binding = e.base_url === "binding:AI";
    if (binding ? !(env as { AI?: unknown }).AI : !e.key || !envStr(env, e.key)) continue;
    const model = envStr(env, modelVar(e.id)) || (LEGACY_MODEL[e.id] ? envStr(env, LEGACY_MODEL[e.id]) : "") || e.model;
    const base = binding ? e.base_url : (envStr(env, BASE_FOR_KEY[e.key] ?? "") || e.base_url).replace(/\/+$/, "");
    if (!binding && !safeBase(base)) continue;
    out.push({ ...e, model, base_url: base, binding });
  }
  return out;
}

// ---------- kinds of task (section 2) ----------

const words = (list: string[]) => new RegExp(`\\b(?:${list.map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})\\b`, "i");
const CODE_RE = words(["code", "bug", "function", "python", "javascript", "regex", "sql", "api"]);
const CODE_EXTRA = /\berror:|```|\.(?:rs|ts|py|js)\b/i;
const PLAN_RE = words(["plan", "steps", "strategy", "roadmap", "schedule for", "break down", "how should i"]);
const WRITE_RE = words(["write", "draft", "email to", "post", "caption", "script for", "reply to", "rewrite"]);
const LOOKUP_RE = words(["what is", "who is", "when", "where", "how much", "how many", "price of", "define"]);

/** Share of letters in Bangla script. Letters are code points that are Unicode letters or fall in U+0980..U+09FF
 *  (so Bangla vowel signs count, digits and spaces do not). */
export function banglaShare(text: string): number {
  let letters = 0;
  let bn = 0;
  for (const ch of text) {
    const c = ch.codePointAt(0)!;
    const isBn = c >= 0x0980 && c <= 0x09ff;
    if (isBn || /\p{L}/u.test(ch)) letters++;
    if (isBn) bn++;
  }
  return letters ? bn / letters : 0;
}

/** Rules only, first match wins (section 2). `verify` is never chosen here. */
export function kindOf(text: string, hasImage: boolean): Kind {
  if (hasImage) return "vision";
  const t = text ?? "";
  if (banglaShare(t) > 0.3) return "bangla";
  if (CODE_RE.test(t) || CODE_EXTRA.test(t)) return "code";
  if ([...t].length > 6000) return "long";
  if (PLAN_RE.test(t)) return "plan";
  if (WRITE_RE.test(t)) return "write";
  if (LOOKUP_RE.test(t)) return "lookup";
  return "chat";
}

// ---------- the router (section 4) ----------

const NO_STAT: EngStat = { pass: 0, fail: 0, callsToday: 0, medianMs: null, quotaErrLastHour: false };

export function scoreEngine(e: Pick<EngineSpec, "daily_requests" | "strengths">, kind: string, s: EngStat, N: number, cfg: RouterCfg): number {
  const prior = e.strengths.includes(kind) ? cfg.prior : 0;
  const mean = (s.pass + prior + 1) / (s.pass + s.fail + prior + 2);
  const n = s.pass + s.fail;
  const bonus = cfg.explore * Math.sqrt(Math.log(N + 1) / (n + 1));
  const used = s.callsToday / Math.max(1, e.daily_requests);
  const slow = s.medianMs !== null && s.medianMs > cfg.slow_ms ? cfg.slow_penalty : 0;
  return mean + bonus - cfg.quota_weight * used - slow;
}

/** Engine ids to try, best first. Pure and deterministic, so the laptop gives the same order for the same ledger.
 *  Engines near their daily limit, or with a quota error in the last hour, are dropped. Only the learned kinds are
 *  ordered by score; every other kind keeps engines.json order (the simulation showed the first engine is already
 *  right there and judged answers are few). `nowMs` is part of the shared signature; the stats already carry time. */
export function routeOrder(engines: Array<Pick<EngineSpec, "id" | "daily_requests" | "strengths" | "vision">>, kind: string, stats: Record<string, EngStat>, router: RouterCfg, _nowMs = 0): string[] {
  const S = (id: string) => stats[id] ?? NO_STAT;
  const fit = engines.filter((e) => kind !== "vision" || e.vision);
  const N = fit.reduce((a, e) => a + S(e.id).pass + S(e.id).fail, 0);
  const left = fit.map((e, i) => ({ e, i, s: S(e.id) })).filter(({ e, s }) => s.callsToday / Math.max(1, e.daily_requests) < router.quota_stop && !s.quotaErrLastHour && !s.rateErrRecent && !s.busyRecent);
  if (!router.learned_kinds.includes(kind)) return left.map((x) => x.e.id);
  return left
    .map((x) => ({ ...x, score: scoreEngine(x.e, kind, x.s, N, router) }))
    .sort((a, b) => b.score - a.score || a.i - b.i)
    .map((x) => x.e.id);
}

/** Two engines run the same model when the name after the last "/" matches (a verifier must be a different model). */
export function sameModel(a: string, b: string): boolean {
  const tail = (m: string) => m.trim().toLowerCase().split("/").pop() ?? "";
  return tail(a) === tail(b);
}

// ---------- the ledger (section 3) ----------

const ready = new WeakSet<object>();
export async function engineSchema(DB: D1Database) {
  if (ready.has(DB)) return;
  await DB.batch([
    DB.prepare(
      "CREATE TABLE IF NOT EXISTS eng_calls (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, engine TEXT NOT NULL, kind TEXT NOT NULL, in_tok INTEGER NOT NULL DEFAULT 0, out_tok INTEGER NOT NULL DEFAULT 0, est INTEGER NOT NULL DEFAULT 0, ms INTEGER NOT NULL DEFAULT 0, ok INTEGER NOT NULL, err TEXT NOT NULL DEFAULT '', verdict INTEGER, why TEXT, ref TEXT)",
    ),
    DB.prepare("CREATE INDEX IF NOT EXISTS eng_calls_at ON eng_calls(at)"),
    DB.prepare("CREATE INDEX IF NOT EXISTS eng_calls_ref ON eng_calls(ref)"),
    DB.prepare("CREATE INDEX IF NOT EXISTS eng_calls_kind ON eng_calls(kind, at)"),
  ]);
  ready.add(DB);
}

export interface CallRow {
  at: number;
  engine: string;
  kind: string;
  in_tok: number;
  out_tok: number;
  est: number;
  ms: number;
  ok: number;
  err: ErrClass;
  ref?: string | null;
}
export async function recordCall(DB: D1Database, r: CallRow): Promise<number> {
  await engineSchema(DB);
  const row = await DB.prepare("INSERT INTO eng_calls (at, engine, kind, in_tok, out_tok, est, ms, ok, err, ref) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id")
    .bind(r.at, r.engine, r.kind, r.in_tok, r.out_tok, r.est, r.ms, r.ok, r.err, r.ref ?? null)
    .first<{ id: number }>();
  return row?.id ?? 0;
}

/** Ties a call to the answer it produced, so a later 👍/👎 or /fix finds it. */
export async function linkRef(DB: D1Database, rowId: number, ref: string) {
  if (!rowId) return;
  await engineSchema(DB);
  await DB.prepare("UPDATE eng_calls SET ref = ? WHERE id = ?").bind(ref, rowId).run();
}

const HUMAN = "('thumb','fix')";
/** A human verdict (👍/👎, /fix) replaces a test's or a verifier's; a test or verifier never replaces a human one. */
export async function setVerdict(DB: D1Database, ref: string, verdict: 0 | 1, why: Why): Promise<number> {
  await engineSchema(DB);
  const guard = why === "thumb" || why === "fix" ? "" : ` AND (why IS NULL OR why NOT IN ${HUMAN})`;
  const r = await DB.prepare(`UPDATE eng_calls SET verdict = ?, why = ? WHERE ref = ? AND ok = 1${guard}`).bind(verdict, why, ref).run();
  return r.meta?.changes ?? 0;
}
/** The same rule for one row (a test or a verifier judging the call it just made). */
export async function setVerdictRow(DB: D1Database, rowId: number, verdict: 0 | 1, why: Why): Promise<number> {
  if (!rowId) return 0;
  await engineSchema(DB);
  const guard = why === "thumb" || why === "fix" ? "" : ` AND (why IS NULL OR why NOT IN ${HUMAN})`;
  const r = await DB.prepare(`UPDATE eng_calls SET verdict = ?, why = ? WHERE id = ? AND ok = 1${guard}`).bind(verdict, why, rowId).run();
  return r.meta?.changes ?? 0;
}

const median = (xs: number[]): number | null => {
  if (!xs.length) return null;
  const s = [...xs].sort((a, b) => a - b);
  const n = s.length;
  return n % 2 ? s[(n - 1) >> 1] : (s[n / 2 - 1] + s[n / 2]) / 2;
};

/** What routeOrder needs, from the ledger. `dayStart` is his local midnight (quotas count his day). */
export async function engineStats(DB: D1Database, kind: string, nowMs: number, windowDays = ROUTER.window_days, dayStart = nowMs - (nowMs % 86_400_000)): Promise<Record<string, EngStat>> {
  await engineSchema(DB);
  const out: Record<string, EngStat> = {};
  const get = (id: string) => (out[id] ??= { pass: 0, fail: 0, callsToday: 0, medianMs: null, quotaErrLastHour: false });
  const judged = await DB.prepare("SELECT engine, SUM(CASE WHEN verdict = 1 THEN 1 ELSE 0 END) AS p, SUM(CASE WHEN verdict = 0 THEN 1 ELSE 0 END) AS f FROM eng_calls WHERE kind = ? AND verdict IS NOT NULL AND at >= ? GROUP BY engine")
    .bind(kind, nowMs - windowDays * 86_400_000)
    .all<{ engine: string; p: number; f: number }>();
  for (const r of judged.results) Object.assign(get(r.engine), { pass: Number(r.p) || 0, fail: Number(r.f) || 0 });
  const today = await DB.prepare("SELECT engine, COUNT(*) AS n FROM eng_calls WHERE at >= ? GROUP BY engine").bind(dayStart).all<{ engine: string; n: number }>();
  for (const r of today.results) get(r.engine).callsToday = Number(r.n) || 0;
  const quota = await DB.prepare("SELECT DISTINCT engine FROM eng_calls WHERE err = 'quota' AND at >= ?").bind(nowMs - 3_600_000).all<{ engine: string }>();
  for (const r of quota.results) get(r.engine).quotaErrLastHour = true;
  const rate = await DB.prepare("SELECT DISTINCT engine FROM eng_calls WHERE err = 'rate' AND at >= ?").bind(nowMs - RATE_PAUSE_MS).all<{ engine: string }>();
  for (const r of rate.results) get(r.engine).rateErrRecent = true;
  // Google's free models answer 503 "high demand" or hang for hours at a time (measured 29 Dec): an engine whose
  // last 2 calls were both busy or hung is skipped until BUSY_PAUSE_MS has passed, so each answer stops losing up
  // to 12 s on it before a working engine is asked. One bad call alone never pauses an engine.
  const last2 = await DB.prepare("SELECT engine, ok, err FROM (SELECT engine, ok, err, ROW_NUMBER() OVER (PARTITION BY engine ORDER BY id DESC) AS rn FROM eng_calls WHERE at >= ?) WHERE rn <= 2")
    .bind(nowMs - BUSY_PAUSE_MS)
    .all<{ engine: string; ok: number; err: string }>();
  const bad = new Map<string, number>();
  for (const r of last2.results) if (!Number(r.ok) && (r.err === "http5xx" || r.err === "timeout")) bad.set(r.engine, (bad.get(r.engine) ?? 0) + 1);
  for (const [id, n] of bad) if (n >= 2) get(id).busyRecent = true;
  const fast = await DB.prepare("SELECT engine, ms FROM (SELECT engine, ms, ROW_NUMBER() OVER (PARTITION BY engine ORDER BY id DESC) AS rn FROM eng_calls WHERE ok = 1) WHERE rn <= 20")
    .all<{ engine: string; ms: number }>();
  const ms = new Map<string, number[]>();
  for (const r of fast.results) ms.set(r.engine, [...(ms.get(r.engine) ?? []), Number(r.ms)]);
  for (const [id, xs] of ms) get(id).medianMs = median(xs);
  return out;
}

/** The kind each engine gets wrong most (lowest mean with at least 3 judged rows and at least one wrong), in plain
 *  words for the teacher. Uses the router's own mean, so "weak" means the same thing on both sides. */
export async function weakKinds(DB: D1Database, nowMs: number, windowDays = ROUTER.window_days): Promise<string[]> {
  await engineSchema(DB);
  const rows = await DB.prepare(
    "SELECT engine, kind, SUM(CASE WHEN verdict = 1 THEN 1 ELSE 0 END) AS p, SUM(CASE WHEN verdict = 0 THEN 1 ELSE 0 END) AS f FROM eng_calls WHERE verdict IS NOT NULL AND at >= ? GROUP BY engine, kind ORDER BY engine, kind",
  )
    .bind(nowMs - windowDays * 86_400_000)
    .all<{ engine: string; kind: string; p: number; f: number }>();
  const worst = new Map<string, { kind: string; mean: number; p: number; f: number }>();
  for (const r of rows.results) {
    const p = Number(r.p) || 0;
    const f = Number(r.f) || 0;
    if (p + f < 3 || !f) continue;
    const spec = ENGINES.find((e) => e.id === r.engine);
    const prior = spec?.strengths.includes(r.kind) ? ROUTER.prior : 0;
    const mean = (p + prior + 1) / (p + f + prior + 2);
    const cur = worst.get(r.engine);
    if (!cur || mean < cur.mean) worst.set(r.engine, { kind: r.kind, mean, p, f });
  }
  return [...worst.entries()].map(([id, w]) => `${id} gets ${w.kind} asks wrong most (${w.f} of ${w.p + w.f} judged wrong)`);
}

/** The engine whose answers for this kind are least certain (fewest judged rows), for the nightly tests. Ties go
 *  to engines.json order. Engines at their limit are skipped like the router skips them. */
export async function leastJudged(env: object, DB: D1Database, kind: Kind, nowMs: number, dayStart?: number): Promise<string | null> {
  const engines = usableEngines(env);
  const stats = await engineStats(DB, kind, nowMs, ROUTER.window_days, dayStart);
  const ok = new Set(routeOrder(engines, kind, stats, { ...ROUTER, learned_kinds: [] }, nowMs));
  let best: string | null = null;
  let bestN = Infinity;
  for (const e of engines) {
    if (!ok.has(e.id)) continue;
    const s = stats[e.id] ?? NO_STAT;
    if (s.pass + s.fail < bestN) {
      bestN = s.pass + s.fail;
      best = e.id;
    }
  }
  return best;
}

// ---------- calling an engine ----------

export interface CallResult {
  text: string | null;
  err: ErrClass;
  in_tok: number;
  out_tok: number;
  est: number;
  ms: number;
  status: number | null;
}

const textOf = (messages: Msg[]) =>
  messages.map((m) => (typeof m.content === "string" ? m.content : m.content.map((p) => (typeof p.text === "string" ? p.text : "")).join(" "))).join("\n");
const est = (s: string) => Math.ceil(s.length / 4);

/** A 429 is either the day's quota used up (drop the engine for an hour) or a per-minute limit (pause it for 2
 *  minutes). Found by the stress test: one burst used to knock the main engine out for an hour. */
export const RATE_PAUSE_MS = 120_000;
/** How long an engine that keeps coming back busy or hung is skipped (see engineStats). */
export const BUSY_PAUSE_MS = 15 * 60_000;
export function errOf(status: number, body = ""): ErrClass {
  if (status === 429) return /per\s*day|perday|daily|insufficient_quota|exceeded your current quota|quota.{0,40}(day|exhaust)/i.test(body) ? "quota" : "rate";
  return status >= 500 ? "http5xx" : "http4xx";
}

/** One call, no retry (the next engine is the fallback). Never throws: the result says what went wrong. */
export async function callEngine(env: object, e: Engine, messages: Msg[], timeoutMs: number, extra: Record<string, unknown> = {}): Promise<CallResult> {
  const t0 = Date.now();
  const done = (text: string | null, err: ErrClass, status: number | null, usage?: any): CallResult => {
    const pin = Number(usage?.prompt_tokens);
    const pout = Number(usage?.completion_tokens);
    const real = Number.isFinite(pin) && Number.isFinite(pout) && usage?.prompt_tokens !== undefined && usage?.completion_tokens !== undefined;
    return { text, err, status, ms: Date.now() - t0, in_tok: real ? pin : est(textOf(messages)), out_tok: real ? pout : est(text ?? ""), est: real ? 0 : 1 };
  };
  if (e.binding) {
    const ai = (env as { AI?: Ai }).AI;
    if (!ai) return done(null, "network", null);
    let timer: ReturnType<typeof setTimeout> | undefined;
    try {
      const run = ai.run(e.model as any, { messages, ...extra } as any) as Promise<any>;
      const out: any = await Promise.race([run, new Promise((_, rej) => (timer = setTimeout(() => rej(new Error("timeout")), timeoutMs)))]);
      // older models answer { response }, newer ones the OpenAI shape
      const c = typeof out?.response === "string" ? out.response : out?.choices?.[0]?.message?.content;
      return typeof c === "string" && c.trim() ? done(c.trim(), "", 200, out?.usage) : done(null, "empty", 200, out?.usage);
    } catch (err) {
      const s = String(err);
      console.log(e.id, "workers AI error", s.slice(0, 200));
      return done(null, /timeout/i.test(s) ? "timeout" : /daily|neurons/i.test(s) ? "quota" : /429|capacity|limit/i.test(s) ? "rate" : "network", null);
    } finally {
      if (timer !== undefined) clearTimeout(timer);
    }
  }
  const key = envStr(env, e.key);
  try {
    const r = await fetch(`${e.base_url}/chat/completions`, {
      method: "POST",
      headers: { "content-type": "application/json", authorization: `Bearer ${key}` },
      body: JSON.stringify({ model: e.model, messages, ...extra }),
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (!r.ok) {
      const body = (await r.text()).slice(0, 1000);
      console.log(e.id, "HTTP", r.status, body.slice(0, 200));
      return done(null, errOf(r.status, body), r.status);
    }
    const j: any = await r.json();
    const c = j?.choices?.[0]?.message?.content;
    return typeof c === "string" && c.trim() ? done(c.trim(), "", r.status, j?.usage) : done(null, "empty", r.status, j?.usage);
  } catch (err) {
    const s = String(err);
    console.log(e.id, "error", s.slice(0, 200));
    return done(null, /timeout|abort/i.test(s) ? "timeout" : "network", null);
  }
}

// ---------- asking: router order, a time budget, a ledger row per call ----------

export interface AskOpts {
  kind: Kind;
  start?: number; // when the budget started (default now)
  budgetMs?: number; // the whole answer must fit (default 25 s: a Worker lives about 30 s after its response)
  perCallMs?: number; // one engine's limit (default 12 s)
  first?: string | null; // try this engine first (the nightly tests' pick); the router order follows
  after?: string | null; // start after this engine (a retry on the next engine)
  skip?: (e: Engine) => boolean; // e.g. the verifier skips the answering engine's model
  ref?: string | null;
  dayStart?: number;
  now?: () => number;
  /** What the prompt is about (privacy.ts). Lead, seller, customer, buyer and applicant data never reaches a free
   *  engine; everything is scrubbed of phones, links, emails and names first. Default "general". */
  dataClass?: DataClass;
  /** Exact names from the request's own fields, scrubbed as well. */
  names?: string[];
}
export interface Answer {
  text: string;
  row: number; // the ledger row of the call that answered
  engine: Engine;
}

/** Time kept back for the next engine while one is still trying. */
const NEXT_RESERVE_MS = 7_000;
const MIN_CALL_MS = 3_000;

/** The engines to try for this ask, in order. */
export async function orderFor(env: object & { DB: D1Database }, o: AskOpts): Promise<Engine[]> {
  const t = (o.now ?? Date.now)();
  const engines = usableEngines(env).filter((e) => !o.skip?.(e));
  let stats: Record<string, EngStat> = {};
  try {
    stats = await engineStats(env.DB, o.kind, t, ROUTER.window_days, o.dayStart);
  } catch (err) {
    console.log("ledger unreadable, using engines.json order", String(err).slice(0, 200)); // an answer beats a perfect order
  }
  let ids = routeOrder(engines, o.kind, stats, ROUTER, t);
  // every engine dropped for limits: try them anyway in engines.json order rather than fail without asking (a limit
  // may have reset), as the laptop does
  if (!ids.length) ids = routeOrder(engines, o.kind, {}, { ...ROUTER, learned_kinds: [] }, t);
  if (o.after && ids.includes(o.after)) {
    const i = ids.indexOf(o.after);
    ids = [...ids.slice(i + 1), ...ids.slice(0, i)];
  } else if (o.after) ids = ids.filter((id) => id !== o.after);
  if (o.first && ids.includes(o.first)) ids = [o.first, ...ids.filter((id) => id !== o.first)];
  return ids.map((id) => engines.find((e) => e.id === id)!);
}

/** Tries engines in router order until one answers; throws when none did in time. One retry on a passing error
 *  (5xx, network, empty) only when there is no other engine left to fall back on. */
export async function askEngines(env: object & { DB: D1Database }, rawMessages: Msg[], o: AskOpts): Promise<Answer> {
  const now = o.now ?? Date.now;
  const start = o.start ?? now();
  const budget = o.budgetMs ?? 25_000;
  const left = () => Math.max(0, start + budget - now());
  // the privacy filter: the one place every engine call passes (privacy.ts); it throws PrivacyBlock, never calls
  const allowed = privateEngineIds(env);
  const order = (await orderFor(env, o)).filter((e) => engineAllowed(e, o.dataClass, allowed));
  if (isRestricted(o.dataClass) && !order.length) {
    console.log("privacy_block", o.dataClass, "no engine allowed");
    throw new PrivacyBlock(`${o.dataClass} data never goes to a free engine`);
  }
  const g = guardMessages(rawMessages, o.names ?? []);
  const nHits = g.hits.phone + g.hits.contact + g.hits.email + g.hits.name;
  if (nHits) console.log("privacy scrub", JSON.stringify(g.hits)); // counts only, never the text
  const messages = g.messages;
  for (let i = 0; i < order.length; i++) {
    const e = order[i];
    const later = i < order.length - 1;
    for (let attempt = 0; attempt < 2; attempt++) {
      const callMs = Math.min(o.perCallMs ?? 12_000, left() - (later ? NEXT_RESERVE_MS : 1_000));
      if (callMs < MIN_CALL_MS) break;
      const r = await callEngine(env, e, messages, callMs);
      let row = 0;
      try {
        row = await recordCall(env.DB, { at: now(), engine: e.id, kind: o.kind, in_tok: r.in_tok, out_tok: r.out_tok, est: r.est, ms: r.ms, ok: r.text ? 1 : 0, err: r.err, ref: r.text ? o.ref ?? null : null });
      } catch (err) {
        console.log("ledger write failed", String(err).slice(0, 200)); // an answer still goes out without its row
      }
      if (r.text) return { text: r.text, row, engine: e };
      const passing = r.err === "http5xx" || r.err === "network" || r.err === "empty";
      if (later || !passing) break;
    }
  }
  throw new Error("no engine answered in time");
}

// ---------- /engines ----------


/** Today's table, in plain numbers: one line per engine that can run here. Engines with no key can never answer,
 *  so they are left out of his view (they stay in ENGINES and come back by themselves once a key is set). */
export async function enginesText(env: object & { DB: D1Database }, dayStart: number): Promise<string> {
  await engineSchema(env.DB);
  const rows = await env.DB.prepare(
    "SELECT engine, COUNT(*) AS n, SUM(CASE WHEN ok = 0 THEN 1 ELSE 0 END) AS bad, SUM(CASE WHEN verdict = 1 THEN 1 ELSE 0 END) AS r, SUM(CASE WHEN verdict = 0 THEN 1 ELSE 0 END) AS w FROM eng_calls WHERE at >= ? GROUP BY engine",
  )
    .bind(dayStart)
    .all<{ engine: string; n: number; bad: number; r: number; w: number }>();
  const by = new Map(rows.results.map((r) => [r.engine, r]));
  const usable = usableEngines(env);
  if (!usable.length) return "🤖 AI engines today: none can answer on the cloud right now. Answers wait for the laptop.";
  const lines = ["🤖 AI engines today:"];
  for (const e of usable) {
    const r = by.get(e.id);
    if (!r) {
      lines.push(`${e.id}: not used yet`);
      continue;
    }
    const n = Number(r.n);
    const bad = Number(r.bad);
    const pct = Math.round((100 * n) / Math.max(1, e.daily_requests));
    const judged = Number(r.r) + Number(r.w) ? `, you rated ${r.r} right ${r.w} wrong` : "";
    lines.push(`${e.id}: ${n} ${n === 1 ? "try" : "tries"}, ${bad} failed${judged} (${pct}% of today's free limit)`);
  }
  return lines.join("\n");
}

/** Old ledger rows go; the router only reads window_days back. */
export async function ledgerHousekeeping(DB: D1Database, nowMs: number) {
  await engineSchema(DB);
  await DB.prepare("DELETE FROM eng_calls WHERE at < ?").bind(nowMs - (ROUTER.window_days + 30) * 86_400_000).run();
}
