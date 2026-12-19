// ZeroBrain engine router simulation (no network, no model calls).
//
// Question: which engine should answer each kind of message, and which router constants work best, when every
// engine is free but capped per day, each engine is good at different kinds, only some answers ever get judged,
// the judges are noisy, and an engine's quality can quietly drop for a week?
//
// Strategies compared:
//   fixed   always try engines in engines.json order (today's behaviour), falling back on errors and quota.
//   router  the docs/AUTONOMY.md section 4 rule (deterministic UCB with prior, quota and slow penalties),
//           implemented exactly as written, over a grid of its constants.
//   hybrid  (not in AUTONOMY.md, tried because of what the grid showed) the router only for the verified kinds
//           (plan, write, code, long), engines.json order for chat, lookup and bangla.
//   oracle  knows every engine's true accuracy per kind on every day (upper bound; see oracleOrder).
//
// This is a model of the dynamics, not of real LLMs: every rate below is an assumption (WORLD MODEL). The real
// numbers come from the ledger (eng_calls) once it runs; rerun this with them.
//
// Run: node edge/sim/engine-router-sim.mjs [seeds=20] [days=60]   (add --json for raw numbers)
// The canonical router lives in src/engines.rs and edge/src/engines.ts; routeOrder() below is exported so a test
// can check them against this copy: import { routeOrder, scoreEngine } from "./engine-router-sim.mjs".

import { readFileSync } from "node:fs";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, join } from "node:path";

// ---------- the router, exactly as docs/AUTONOMY.md section 4 ----------
// stats: { pass, fail, strong (k in e.strengths), N (sum of n over usable engines for k), callsToday,
//          dailyRequests, medianMs (median of last 20 ok calls, or null) }
export function scoreEngine(s, cfg) {
  const prior = s.strong ? cfg.prior : 0;
  const mean = (s.pass + prior + 1) / (s.pass + s.fail + prior + 2);
  const n = s.pass + s.fail;
  const bonus = cfg.explore * Math.sqrt(Math.log(s.N + 1) / (n + 1));
  const used = s.callsToday / s.dailyRequests;
  const slow = s.medianMs != null && s.medianMs > cfg.slow_ms ? cfg.slow_penalty : 0;
  return mean + bonus - cfg.quota_weight * used - slow;
}

// engines: [{ id, daily_requests, strengths }] in engines.json order (all already usable for this kind).
// ledger: { [id]: { pass, fail, callsToday, medianMs, quotaErrLastHour } } with pass/fail over the last window_days.
// Returns engine ids, best first; engines at quota_stop or with a quota error in the last hour are dropped.
export function routeOrder(engines, kind, ledger, cfg) {
  const L = (e) => ledger[e.id] ?? { pass: 0, fail: 0, callsToday: 0, medianMs: null, quotaErrLastHour: false };
  const N = engines.reduce((a, e) => a + L(e).pass + L(e).fail, 0);
  return engines
    .map((e, i) => ({ e, i, l: L(e) }))
    .filter(({ e, l }) => l.callsToday / e.daily_requests < cfg.quota_stop && !l.quotaErrLastHour)
    .map(({ e, i, l }) => ({
      id: e.id,
      i,
      score: scoreEngine({ ...l, strong: (e.strengths ?? []).includes(kind), N, dailyRequests: e.daily_requests }, cfg),
    }))
    .sort((a, b) => b.score - a.score || a.i - b.i)
    .map((x) => x.id);
}

// ---------- WORLD MODEL (all assumptions) ----------
const HERE = dirname(fileURLToPath(import.meta.url));
const ENGINES_JSON = JSON.parse(readFileSync(join(HERE, "..", "..", "engines.json"), "utf8"));
export const BASE_CFG = ENGINES_JSON.router; // slow_ms, slow_penalty, quota_stop come from here; the grid sets the rest

export const KINDS = ["chat", "lookup", "plan", "write", "code", "long", "bangla"]; // vision/verify are not routed here
const MIX = [0.35, 0.2, 0.1, 0.12, 0.08, 0.05, 0.1]; // traffic share per kind
const NEED = [1, 1, 2, 2, 3, 1, 1]; // model calls per answer (plan/write/code run a short tool loop)
const VERIFIED = [false, false, true, true, true, true, false]; // verifier checks plan/write/code/long
const MSGS_PER_DAY = 120; // +-15% day to day
const BURST_P = 0.1; // share of days with 3x traffic (a busy launch day, a long forwarded thread...)
const THUMB_P = 0.15; // share of answers he rates with 👍/👎
const THUMB_RIGHT = 0.95; // his thumbs are right 95% of the time (misclicks, rating tone not content)
const TESTS_PER_NIGHT = 4; // syllabus tests, run on the engine least judged for their kind
const TEST_RIGHT = 0.95;
const VERIFIER_RIGHT = 0.85; // the second engine's PASS/FAIL is right 85% of the time
const ERR_P = 0.02; // random error rate per attempt (5xx, timeout, empty)
const OUTAGE_P = 0.02; // per provider per day: a 3-hour outage where every call fails
const DRIFT_DROP = 0.25; // an engine's accuracy on every kind drops this much...
const DRIFT_DAYS = 7; // ...for a week, twice per run (days 8-20 and 32-46), on a random engine
const RECOVER_TOL = 0.015; // "recovered" = gap to oracle back within 1.5 points of the week before the drift
const SCARCE = 50; // engines with fewer daily requests than this are "scarce" (gemini-flash: 20)

// Hidden true accuracy per kind (chat, lookup, plan, write, code, long, bangla), matched on the engine's model name
// so the sim follows engines.json as it changes, jittered +-0.06 per seed. The small fast model is good at
// chat/lookup/bangla and weaker at plan/code; the bigger Gemini is best almost everywhere but has 20 calls a day;
// GLM is good at code and weak at Bangla (a little worse on Workers AI, which runs it quantized); Llama on
// Workers AI is weaker overall; anything unknown (openrouter/free picks a random model) is "weaker overall".
// med = median latency in ms (lognormal, sigma 0.5).
const PROFILES = [
  { match: /flash-lite/, acc: [0.85, 0.82, 0.62, 0.74, 0.58, 0.74, 0.8], med: 1800 },
  { match: /gemini.*flash/, acc: [0.88, 0.87, 0.83, 0.84, 0.8, 0.83, 0.83], med: 5000 },
  { match: /glm/, acc: [0.78, 0.72, 0.76, 0.73, 0.85, 0.62, 0.5], med: 8000 },
  { match: /llama/, acc: [0.74, 0.65, 0.55, 0.64, 0.52, 0.45, 0.4], med: 2500 },
  { match: /gpt-oss/, acc: [0.8, 0.78, 0.8, 0.75, 0.82, 0.62, 0.55], med: 1500 },
  { match: /qwen/, acc: [0.82, 0.77, 0.72, 0.78, 0.76, 0.62, 0.6], med: 1200 },
  { match: /gemma/, acc: [0.8, 0.73, 0.66, 0.78, 0.62, 0.68, 0.72], med: 3000 },
  { match: /./, acc: [0.72, 0.65, 0.6, 0.66, 0.6, 0.55, 0.5], med: 6000 },
];
const profileOf = (e) => {
  const p = PROFILES.find((x) => x.match.test(e.model ?? e.id));
  const quant = e.base_url === "binding:AI" && /glm/.test(e.model ?? "") ? 0.04 : 0;
  return { acc: p.acc.map((a) => a - quant), med: p.med };
};
const SLOW_ENGINE = "glm-flash"; // has one slow week per run (provider congestion)
const SLOW_SPELL_MS = 20000;
const ERR_MS = 3000; // a failed attempt still costs time before the fallback
const SLOW_ANSWER_MS = 12000; // an answer slower than this counts as "slow" for the report

export const ENG = ENGINES_JSON.engines;
const E = ENG.length;
const K = KINDS.length;
const DAILY = ENG.map((e) => e.daily_requests);
const STRONG = ENG.map((e) => KINDS.map((k) => (e.strengths ?? []).includes(k)));
const PROVIDERS = [...new Set(ENG.map((e) => e.provider))];
const PROV = ENG.map((e) => PROVIDERS.indexOf(e.provider));
const VERIFY_ENGINES = ENG.map((e, i) => ((e.strengths ?? []).includes("verify") ? i : -1)).filter((i) => i >= 0);
const FLASH = ENG.findIndex((e) => e.id === "gemini-flash");
const SCARCEST = DAILY.indexOf(Math.min(...DAILY));
const CHEAP_KINDS = new Set([0, 1, 6]); // chat, lookup, bangla: should not use the scarce engine

// ---------- seeded random ----------
function rng(seed) {
  let s = seed >>> 0 || 1;
  return () => {
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    return (s >>> 0) / 4294967296;
  };
}
const pick = (r, w) => {
  let x = r() * w.reduce((a, b) => a + b, 0);
  for (let i = 0; i < w.length; i++) if ((x -= w[i]) <= 0) return i;
  return w.length - 1;
};
const gauss = (r) => Math.sqrt(-2 * Math.log(r() || 1e-12)) * Math.cos(2 * Math.PI * r());

// ---------- one seed's world and traffic (shared by every strategy: common random numbers) ----------
export function makeWorld(seed, DAYS) {
  const r = rng(seed * 7919 + 17);
  const acc = new Float32Array(DAYS * E * K);
  const med = new Float32Array(DAYS * E);
  const base = ENG.map((e) => profileOf(e).acc.map((a) => Math.min(0.97, Math.max(0.05, a + (r() - 0.5) * 0.12))));
  const drifts = [
    { start: 8 + Math.floor(r() * 13), eng: Math.floor(r() * E) },
    { start: 32 + Math.floor(r() * 15), eng: Math.floor(r() * E) },
  ].filter((d) => d.start + DRIFT_DAYS <= DAYS);
  const slowStart = Math.floor(r() * Math.max(1, DAYS - 7));
  const slowEng = ENG.findIndex((e) => e.id === SLOW_ENGINE);
  for (let d = 0; d < DAYS; d++)
    for (let e = 0; e < E; e++) {
      const drop = drifts.some((x) => x.eng === e && d >= x.start && d < x.start + DRIFT_DAYS) ? DRIFT_DROP : 0;
      for (let k = 0; k < K; k++) acc[(d * E + e) * K + k] = Math.max(0.05, base[e][k] - drop);
      med[d * E + e] = e === slowEng && d >= slowStart && d < slowStart + 7 ? SLOW_SPELL_MS : profileOf(ENG[e]).med;
    }
  const outage = new Float32Array(DAYS * PROVIDERS.length).fill(-1); // start hour or -1
  for (let i = 0; i < outage.length; i++) if (r() < OUTAGE_P) outage[i] = r() * 21;

  const dayStart = [0];
  const counts = [];
  for (let d = 0; d < DAYS; d++) {
    let n = Math.round(MSGS_PER_DAY * (0.85 + 0.3 * r()));
    if (r() < BURST_P) n *= 3;
    counts.push(n);
    dayStart.push(dayStart[d] + n);
  }
  const M = dayStart[DAYS];
  const kind = new Uint8Array(M);
  const hour = new Float32Array(M);
  const uC = new Float32Array(M), uR = new Float32Array(M), uT = new Float32Array(M), uTN = new Float32Array(M), uV = new Float32Array(M);
  const uErr = new Float32Array(M * E), lat = new Float32Array(M * E);
  for (let d = 0; d < DAYS; d++) {
    const n = counts[d];
    const hs = Array.from({ length: n }, () => 24 * r()).sort((a, b) => a - b);
    for (let j = 0; j < n; j++) {
      const m = dayStart[d] + j;
      kind[m] = pick(r, MIX);
      hour[m] = hs[j];
      uC[m] = r(); uR[m] = r(); uT[m] = r(); uTN[m] = r(); uV[m] = r();
      for (let e = 0; e < E; e++) {
        uErr[m * E + e] = r();
        lat[m * E + e] = med[d * E + e] * Math.exp(0.5 * gauss(r));
      }
    }
  }
  const testKind = new Uint8Array(DAYS * TESTS_PER_NIGHT), testU = new Float32Array(DAYS * TESTS_PER_NIGHT), testG = new Float32Array(DAYS * TESTS_PER_NIGHT);
  for (let i = 0; i < testKind.length; i++) { testKind[i] = pick(r, MIX); testU[i] = r(); testG[i] = r(); }
  return { DAYS, acc, med, drifts, outage, dayStart, M, kind, hour, uC, uR, uT, uTN, uV, uErr, lat, testKind, testU, testG };
}

// ---------- one strategy over one world ----------
// strat: { type: "fixed" | "router" | "oracle", cfg }
export function run(W, strat, verifier = true) {
  const { DAYS } = W;
  const cfg = strat.cfg;
  const isRouter = strat.type === "router" || strat.type === "hybrid";
  const win = isRouter ? cfg.window_days : DAYS;
  // ledger: judged rows per (day, engine, kind) and the running window sums
  const dPass = new Int32Array(DAYS * E * K), dFail = new Int32Array(DAYS * E * K);
  const wPass = new Int32Array(E * K), wFail = new Int32Array(E * K);
  const calls = new Int32Array(E);
  const quotaHit = new Uint8Array(E);
  const ring = new Float64Array(E * 20), ringN = new Int32Array(E), ringAt = new Int32Array(E), sortBuf = new Float64Array(20);
  const medOk = new Float64Array(E).fill(-1);
  const order = new Int8Array(E), sc = new Float64Array(E);
  let correct = 0, unanswered = 0, slowAns = 0, total = 0, flashCalls = 0, flashCheap = 0;
  const dayExp = new Float64Array(DAYS), dayShare = new Float64Array(DAYS * E);
  const kindFirst = new Float64Array(K * E), kindN = new Float64Array(K), kindOk = new Float64Array(K);

  const addVerdict = (d, e, k, v) => {
    const i = e * K + k, j = (d * E + e) * K + k;
    if (v) { wPass[i]++; dPass[j]++; } else { wFail[i]++; dFail[j]++; }
  };
  const countCall = (e, k, n) => {
    calls[e] += n;
    if (e === FLASH) { flashCalls += n; if (CHEAP_KINDS.has(k)) flashCheap += n; }
  };
  // median ms of the engine's last 20 ok calls (only the router reads it)
  const pushOk = (e, ms) => {
    if (!isRouter) return;
    ring[e * 20 + ringAt[e]] = ms;
    ringAt[e] = (ringAt[e] + 1) % 20;
    if (ringN[e] < 20) ringN[e]++;
    const n = ringN[e];
    const b = n === 20 ? sortBuf : new Float64Array(n);
    for (let i = 0; i < n; i++) b[i] = ring[e * 20 + i];
    b.sort();
    medOk[e] = n % 2 ? b[(n - 1) >> 1] : (b[n / 2 - 1] + b[n / 2]) / 2;
  };
  const down = (d, e, h) => {
    const o = W.outage[d * PROVIDERS.length + PROV[e]];
    return o >= 0 && h >= o && h < o + 3;
  };

  // fills `order`, returns its length
  const makeOrder = (d, k) => {
    if (strat.type === "fixed" || (strat.type === "hybrid" && !VERIFIED[k])) { for (let e = 0; e < E; e++) order[e] = e; return E; }
    let len = 0;
    if (strat.type === "oracle") {
      // knows true accuracy today. The scarce engine goes first only where it beats every other engine by more
      // than 4 points; otherwise it is kept second, as the retry/fallback, so its few calls go where they help most.
      let best = 0;
      for (let e = 0; e < E; e++) if (DAILY[e] >= SCARCE) best = Math.max(best, W.acc[(d * E + e) * K + k]);
      for (let e = 0; e < E; e++) {
        if (calls[e] / DAILY[e] >= BASE_CFG.quota_stop || quotaHit[e]) continue;
        const a = W.acc[(d * E + e) * K + k];
        sc[e] = DAILY[e] < SCARCE && a - best <= 0.04 ? best - 1e-6 : a;
        order[len++] = e;
      }
    } else {
      let N = 0;
      for (let e = 0; e < E; e++) N += wPass[e * K + k] + wFail[e * K + k];
      const lnN = Math.log(N + 1);
      for (let e = 0; e < E; e++) {
        const used = calls[e] / DAILY[e];
        if (used >= cfg.quota_stop || quotaHit[e]) continue;
        const p = wPass[e * K + k], f = wFail[e * K + k];
        const prior = STRONG[e][k] ? cfg.prior : 0;
        const mean = (p + prior + 1) / (p + f + prior + 2);
        const bonus = cfg.explore * Math.sqrt(lnN / (p + f + 1));
        const slow = medOk[e] > cfg.slow_ms ? cfg.slow_penalty : 0;
        sc[e] = mean + bonus - cfg.quota_weight * used - slow;
        order[len++] = e;
      }
    }
    // stable sort by score desc (ties: engines.json order); len <= 4 so insertion sort
    for (let i = 1; i < len; i++) {
      const x = order[i];
      let j = i - 1;
      while (j >= 0 && sc[order[j]] < sc[x]) { order[j + 1] = order[j]; j--; }
      order[j + 1] = x;
    }
    return len;
  };

  // try engines in order from position `from`; returns { e, pos, ms } or e = -1
  const attempt = (m, d, k, len, from, skip) => {
    let ms = 0;
    for (let p = from; p < len; p++) {
      const e = order[p];
      if (e === skip) continue;
      if (calls[e] + NEED[k] > DAILY[e]) { quotaHit[e] = 1; continue; } // 429, no time lost worth counting
      if (down(d, e, W.hour[m]) || W.uErr[m * E + e] < ERR_P) { countCall(e, k, 1); ms += ERR_MS; continue; }
      countCall(e, k, NEED[k]);
      const l = W.lat[m * E + e];
      pushOk(e, l);
      return { e, pos: p, ms: ms + l };
    }
    return { e: -1, pos: len, ms };
  };

  for (let d = 0; d < DAYS; d++) {
    // new day: quotas reset; judged rows older than window_days leave the window
    calls.fill(0);
    quotaHit.fill(0);
    if (d - win >= 0) {
      const o = (d - win) * E * K;
      for (let i = 0; i < E * K; i++) { wPass[i] -= dPass[o + i]; wFail[i] -= dFail[o + i]; }
    }
    let exp = 0;
    const n0 = W.dayStart[d], n1 = W.dayStart[d + 1];
    for (let m = n0; m < n1; m++) {
      const k = W.kind[m];
      total++;
      const len = makeOrder(d, k);
      const a = attempt(m, d, k, len, 0, -1);
      if (a.e < 0) { unanswered++; if (a.ms > SLOW_ANSWER_MS) slowAns++; continue; }
      let shown = a.e, ms = a.ms;
      kindFirst[k * E + a.e]++;
      kindN[k]++;
      let ok = W.uC[m] < W.acc[(d * E + a.e) * K + k];
      let firstVerdictByVerifier = -1;
      if (verifier && VERIFIED[k]) {
        let v = -1;
        for (const ve of VERIFY_ENGINES) {
          if (ve === a.e || calls[ve] + 1 > DAILY[ve] || (isRouter && calls[ve] / DAILY[ve] >= cfg.quota_stop)) continue;
          if (down(d, ve, W.hour[m])) continue;
          v = ve;
          break;
        }
        if (v >= 0) {
          countCall(v, k, 1);
          ms += W.lat[m * E + v];
          const verdict = W.uV[m] < VERIFIER_RIGHT ? ok : !ok;
          firstVerdictByVerifier = verdict ? 1 : 0;
          if (!verdict) {
            // FAIL: one retry on the next engine in the same order, with the reason added
            const b = attempt(m, d, k, len, a.pos + 1, a.e);
            if (b.e >= 0) {
              ms += b.ms;
              shown = b.e;
              ok = W.uR[m] < W.acc[(d * E + b.e) * K + k];
            }
          }
        }
      }
      const thumb = W.uT[m] < THUMB_P;
      const thumbV = W.uTN[m] < THUMB_RIGHT ? ok : !ok;
      // the first answer's row: his thumb replaces the verifier's word if he rated that answer
      if (shown === a.e) {
        if (thumb) addVerdict(d, a.e, k, thumbV);
        else if (firstVerdictByVerifier >= 0) addVerdict(d, a.e, k, firstVerdictByVerifier === 1);
      } else {
        addVerdict(d, a.e, k, firstVerdictByVerifier === 1);
        if (thumb) addVerdict(d, shown, k, thumbV);
      }
      if (ok) { correct++; kindOk[k]++; }
      if (ms > SLOW_ANSWER_MS) slowAns++;
      exp += W.acc[(d * E + shown) * K + k];
      dayShare[d * E + shown]++;
    }
    dayExp[d] = exp / (n1 - n0);
    for (let e = 0; e < E; e++) dayShare[d * E + e] /= n1 - n0;
    // night: 4 syllabus tests, each on the engine with the fewest judged rows for its kind (that has quota left)
    for (let t = 0; t < TESTS_PER_NIGHT; t++) {
      const k = W.testKind[d * TESTS_PER_NIGHT + t];
      let best = -1, bn = Infinity;
      for (let e = 0; e < E; e++) {
        if (calls[e] + NEED[k] > DAILY[e]) continue;
        const nn = wPass[e * K + k] + wFail[e * K + k];
        if (nn < bn) { bn = nn; best = e; }
      }
      if (best < 0) continue;
      countCall(best, k, NEED[k]);
      const right = W.testU[d * TESTS_PER_NIGHT + t] < W.acc[(d * E + best) * K + k];
      addVerdict(d, best, k, W.testG[d * TESTS_PER_NIGHT + t] < TEST_RIGHT ? right : !right);
    }
  }
  return { correct: correct / total, unanswered: unanswered / total, slow: slowAns / total, flashCalls, flashCheap, dayExp, dayShare, kindFirst, kindN, kindOk };
}

// days from a drift's start until the gap to the oracle is back near where it was the week before
function driftStats(W, res, oracle) {
  const rec = [], ret = [];
  for (const dr of W.drifts) {
    const s = dr.start;
    let share = 0;
    for (let d = s - 7; d < s; d++) share += res.dayShare[d * E + dr.eng];
    if (share / 7 < 0.1) continue; // this strategy barely used that engine: not affected
    const gap = (d) => oracle.dayExp[d] - res.dayExp[d];
    let pre = 0;
    for (let d = s - 7; d < s; d++) pre += gap(d);
    pre /= 7;
    let r = DRIFT_DAYS;
    for (let i = 0; i < DRIFT_DAYS; i++) if (gap(s + i) <= pre + RECOVER_TOL) { r = i; break; }
    rec.push(r);
    // after the engine gets better again: days until the strategy uses it again as well as before
    const end = s + DRIFT_DAYS, left = W.DAYS - end;
    if (left >= 7) {
      let b = left;
      for (let i = 0; i < left; i++) if (gap(end + i) <= pre + RECOVER_TOL) { b = i; break; }
      ret.push(b);
    }
  }
  return { rec, ret };
}

// ---------- main ----------
function main() {
  const args = process.argv.slice(2).filter((a) => !a.startsWith("--"));
  const SEEDS = Number(args[0] ?? 20);
  const DAYS = Number(args[1] ?? 60);
  const JSON_OUT = process.argv.includes("--json");
  const t0 = Date.now();
  const worlds = Array.from({ length: SEEDS }, (_, i) => makeWorld(i + 1, DAYS));
  const mean = (xs) => (xs.length ? xs.reduce((a, b) => a + b, 0) / xs.length : NaN);

  const oracles = worlds.map((W) => run(W, { type: "oracle", cfg: BASE_CFG }));
  const evaluate = (strat, verifier = true) => {
    const rows = worlds.map((W, i) => {
      const r = strat.type === "oracle" && verifier ? oracles[i] : run(W, strat, verifier);
      return { r, ds: driftStats(W, r, oracles[i]) };
    });
    return {
      correct: mean(rows.map((x) => x.r.correct)),
      unanswered: mean(rows.map((x) => x.r.unanswered)),
      slow: mean(rows.map((x) => x.r.slow)),
      flashPerDay: mean(rows.map((x) => x.r.flashCalls)) / DAYS,
      flashCheapShare: mean(rows.map((x) => (x.r.flashCalls ? x.r.flashCheap / x.r.flashCalls : 0))),
      recover: mean(rows.flatMap((x) => x.ds.rec)),
      ret: mean(rows.flatMap((x) => x.ds.ret)),
    };
  };

  const fixed = evaluate({ type: "fixed", cfg: BASE_CFG });
  const oracle = evaluate({ type: "oracle", cfg: BASE_CFG });
  const grid = [];
  for (const explore of [0, 0.1, 0.2, 0.3, 0.5, 0.8])
    for (const quota_weight of [0, 0.1, 0.2, 0.4])
      for (const prior of [0, 1, 2, 4])
        for (const window_days of [7, 14, 30, 60]) {
          const cfg = { ...BASE_CFG, explore, quota_weight, prior, window_days };
          grid.push({ cfg, ...evaluate({ type: "router", cfg }) });
        }
  grid.sort((a, b) => b.correct - a.correct || a.unanswered - b.unanswered);
  const current = grid.find((g) => ["explore", "quota_weight", "prior", "window_days"].every((k) => g.cfg[k] === BASE_CFG[k]));
  // does slow_penalty matter? rerun the top 5 with it off and doubled
  const top = grid.slice(0, 5).map((g) => ({
    ...g,
    off: evaluate({ type: "router", cfg: { ...g.cfg, slow_penalty: 0 } }),
    dbl: evaluate({ type: "router", cfg: { ...g.cfg, slow_penalty: BASE_CFG.slow_penalty * 2 } }),
  }));
  const hybrid = evaluate({ type: "hybrid", cfg: top[0].cfg });
  // stress: no verifier (laptop-side answers are not verified, or the verify engine is down), so no FAIL retry
  const nv = {
    fixed: evaluate({ type: "fixed", cfg: BASE_CFG }, false),
    best: evaluate({ type: "router", cfg: top[0].cfg }, false),
    current: evaluate({ type: "router", cfg: BASE_CFG }, false),
    hybrid: evaluate({ type: "hybrid", cfg: top[0].cfg }, false),
    oracle: evaluate({ type: "oracle", cfg: BASE_CFG }, false),
  };
  const secs = ((Date.now() - t0) / 1000).toFixed(1);

  if (JSON_OUT) {
    console.log(JSON.stringify({ seeds: SEEDS, days: DAYS, fixed, oracle, current, hybrid, top, noVerifier: nv, grid }, null, 1));
    return;
  }
  const p1 = (x) => (Number.isNaN(x) ? "-" : (x * 100).toFixed(1));
  const d1 = (x) => (Number.isNaN(x) ? "-" : x.toFixed(1));
  const name = (c) => `router e=${c.explore} q=${c.quota_weight} p=${c.prior} w=${c.window_days}`;
  console.log(`## Engine router, ${SEEDS} seeds x ${DAYS} days, ${grid.length} router configs (${secs}s)\n`);
  console.log(`Engines: ${ENG.map((e) => `${e.id} (${e.daily_requests}/day)`).join(", ")}. Scarcest: ${ENG[SCARCEST].id}.\n`);
  console.log("| Strategy | Correct % | Unanswered % | Slow (>12s) % | Days to recover from drift | Days to return after | gemini-flash calls/day | of them on chat/lookup/bangla % |");
  console.log("|---|---|---|---|---|---|---|---|");
  const p2 = (x) => (x * 100).toFixed(2);
  const row = (n, x, o = false) => console.log(`| ${n} | ${p1(x.correct)} | ${p2(x.unanswered)} | ${p1(x.slow)} | ${o ? "-" : d1(x.recover)} | ${o ? "-" : d1(x.ret)} | ${d1(x.flashPerDay)} | ${p1(x.flashCheapShare)} |`);
  row("oracle (knows true accuracy)", oracle, true);
  for (const g of top) row(name(g.cfg), g);
  if (current && !top.includes(current)) row(`${name(current.cfg)} (engines.json today)`, current);
  row("fixed (engines.json order)", fixed);
  row(`hybrid: ${name(top[0].cfg).replace("router ", "")} for plan/write/code/long, fixed for the rest`, hybrid);

  console.log(`\nslow_penalty (${BASE_CFG.slow_penalty} used above) on the top 5, correct % / slow %: off | ${BASE_CFG.slow_penalty} | ${BASE_CFG.slow_penalty * 2}`);
  for (const g of top) console.log(`- ${name(g.cfg)}: ${p1(g.off.correct)}/${p1(g.off.slow)} | ${p1(g.correct)}/${p1(g.slow)} | ${p1(g.dbl.correct)}/${p1(g.dbl.slow)}`);

  console.log(
    `\nNo verifier (no FAIL retry), correct %: fixed ${p1(nv.fixed.correct)} | ${name(top[0].cfg)} ${p1(nv.best.correct)}` +
      ` | engines.json today ${p1(nv.current.correct)} | hybrid ${p1(nv.hybrid.correct)} | oracle ${p1(nv.oracle.correct)}`,
  );

  // how much each constant matters: best correct % for each value, over everything else
  console.log("\nBest correct % for each value of a constant (others free):");
  for (const k of ["explore", "quota_weight", "prior", "window_days"]) {
    const vals = [...new Set(grid.map((g) => g.cfg[k]))].sort((a, b) => a - b);
    console.log(`- ${k}: ${vals.map((v) => `${v}=${p1(Math.max(...grid.filter((g) => g.cfg[k] === v).map((g) => g.correct)))}`).join("  ")}`);
  }

  const b = top[0];
  const slowMatters = Math.abs(b.off.correct - b.correct) > 0.002 || Math.abs(b.off.slow - b.slow) > 0.002;
  const cmp = (a, b) => (a > b + 0.002 ? "beats" : a < b - 0.002 ? "trails" : "ties");
  console.log(
    `\nConclusion: use explore=${b.cfg.explore}, quota_weight=${b.cfg.quota_weight}, prior=${b.cfg.prior}, window_days=${b.cfg.window_days}` +
      ` (slow_penalty ${slowMatters ? `${BASE_CFG.slow_penalty}: it moves slow answers ${p1(b.off.slow)}% -> ${p1(b.slow)}%` : "makes no measurable difference; keep it as a guard"}).` +
      ` With the verifier's retry on, the router ${cmp(b.correct, fixed.correct)} fixed (${p1(b.correct)}% vs ${p1(fixed.correct)}%, oracle ${p1(oracle.correct)}%);` +
      ` without it, ${cmp(nv.best.correct, nv.fixed.correct)} fixed (${p1(nv.best.correct)}% vs ${p1(nv.fixed.correct)}%, oracle ${p1(nv.oracle.correct)}%).` +
      ` Hybrid (router for verified kinds only) ${p1(hybrid.correct)}% / ${p1(nv.hybrid.correct)}% without verifier.` +
      ` Drift recovery ${d1(b.recover)} days vs ${d1(fixed.recover)} fixed; unanswered ${p2(b.unanswered)}% vs ${p2(fixed.unanswered)}%.`,
  );
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main();
