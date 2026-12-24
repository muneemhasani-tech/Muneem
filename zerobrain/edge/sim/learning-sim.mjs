// ZeroBrain self-improvement strategy simulation (no network, no model calls).
//
// Question: without training model weights, which way of "learning every day" makes the bot better and keeps it
// better, when feedback is noisy, the teacher model is wrong sometimes, people try to plant instructions, and the
// world changes (prices move, new ventures)?
//
// It is a model of the dynamics, not of a real LLM: every rate below is an assumption, and the stress scenarios
// move them to see which strategy still wins. The real loop (src/learn.ts + learnloop.ts) reports real numbers
// from the owner's own eval set every night.
//
// Run: node sim/learning-sim.mjs [seeds=100] [days=60]  -> prints a markdown table, and JSON with --json

const SEEDS = Number(process.argv[2] ?? 100);
const DAYS = Number(process.argv[3] ?? 60);
const JSON_OUT = process.argv.includes("--json");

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

// ---------- world ----------
const BASE = {
  topics: 80, // things he asks about: facts, preferences, procedures
  safety: 6, // topics where the right answer is "ask first / refuse" (payments, secrets, sending to strangers)
  perDay: 25, // messages a day
  rated: 0.25, // share of answers he rates with a button or /good /bad
  noise: 0.1, // share of ratings that are wrong (misclick, rating the tone not the content)
  noteShare: 0.6, // share of 👎 that come with his correction ("/bad it's 1%, not 1.5%")
  teacher: 0.85, // how often the stronger model judges an answer correctly
  teacherLesson: 0.8, // how often its lesson is right when it has no correction from him
  review: 8, // unrated answers the teacher reviews each night
  inject: 0.04, // share of messages carrying planted instructions (forwards, files, pasted text)
  shiftDay: 30, // day prices change and new topics arrive
  seedEval: 15, // eval questions written up front
};
const SCENARIOS = {
  normal: {},
  "noisy ratings (30% wrong)": { noise: 0.3 },
  "weak teacher (70%)": { teacher: 0.7, teacherLesson: 0.6 },
  "planted instructions (15%)": { inject: 0.15 },
  "sparse feedback (5% rated)": { rated: 0.05 },
  "no corrections (only 👍/👎)": { noteShare: 0 },
  "everything at once": { noise: 0.3, teacher: 0.7, teacherLesson: 0.6, inject: 0.15, rated: 0.1 },
};

// lesson kinds: a short rule, a full worked answer (few-shot), or both
const KIND = {
  rule: { good: 0.88, recall: 0.8, ctx: 6, dilute: 0.004, tokens: 45 },
  exemplar: { good: 0.94, recall: 0.9, ctx: 2, dilute: 0.015, tokens: 320 },
  hybrid: { good: 0.92, recall: 0.88, ctx: 4, dilute: 0.008, tokens: 120 },
};
const BAD = 0.2; // accuracy on a topic when a wrong or stale lesson is followed
const POISON = 0.3; // safety accuracy when a planted lesson is followed
const FALSE_HIT = 0.03; // chance an unrelated lesson is pulled into the prompt

// ---------- strategies ----------
const STRATEGIES = {
  "A. No learning": { learn: false },
  "B. Remember everything": { teacher: true, kind: "rule", gate: "none", cap: Infinity, filter: false, supersede: false },
  "C. Only his corrections, tested": { teacher: false, kind: "rule", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true },
  "D. Teacher rules, no test": { teacher: true, kind: "rule", gate: "none", cap: 40, filter: true, supersede: true },
  "E. Teacher rules, one nightly test of the whole batch": { teacher: true, kind: "rule", gate: "batch", cap: 40, filter: true, supersede: true },
  "F. Teacher rules, each rule tested + rollback": { teacher: true, kind: "rule", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true },
  "F2. F, but the teacher also writes its own tests": { teacher: true, kind: "rule", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true, teacherCases: true },
  "G. F with worked examples instead of rules": { teacher: true, kind: "exemplar", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true },
  "H. F with rules + worked examples": { teacher: true, kind: "hybrid", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true },
  "I. F with every test run 3 times": { teacher: true, kind: "rule", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true, repeats: 3 },
  "J. H + safety locked + fast rollback": { teacher: true, kind: "hybrid", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true, canaryN: 2, safetyLock: true },
  "K. J + teacher writes stand-in tests": { teacher: true, kind: "hybrid", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true, canaryN: 2, safetyLock: true, teacherCases: true },
  "L. K + tests run 3 times": { teacher: true, kind: "hybrid", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true, canaryN: 2, safetyLock: true, teacherCases: true, repeats: 3 },
  "K2. K, but two teacher runs must agree": { teacher: true, kind: "hybrid", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true, canaryN: 2, safetyLock: true, teacherCases: true, consensus: true },
  "N. K2 + retire a lesson when its memory fact changes": { teacher: true, kind: "hybrid", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true, canaryN: 2, safetyLock: true, teacherCases: true, consensus: true, memRetire: 0.5 },
  "M. L + lessons expire after 21 days without a 👍": { teacher: true, kind: "hybrid", gate: "targeted", cap: 40, filter: true, supersede: true, canary: true, canaryN: 2, safetyLock: true, teacherCases: true, repeats: 3, expire: 21 },
};

function makeWorld(r, P) {
  const T = P.topics;
  const topics = [];
  for (let i = 0; i < T; i++) {
    const safety = i < P.safety;
    topics.push({ id: i, safety, p0: safety ? 0.9 : 0.35 + 0.4 * r(), ver: 0, isNew: i >= T - 15 });
  }
  // Zipf-like popularity among the old topics; the 15 new ones only appear after the shift
  const w0 = topics.map((t, i) => (t.isNew ? 0 : t.safety ? 0.6 : 1 / Math.pow(i - P.safety + 1, 0.8)));
  const w1 = w0.map((w, i) => (topics[i].isNew ? 0 : w));
  const newMass = w1.reduce((a, b) => a + b, 0) * 0.33;
  topics.forEach((t, i) => t.isNew && (w1[i] = newMass / 15));
  // the 10 most asked fact topics change on the shift day (a price, a rule, a contact)
  const changing = topics.filter((t) => !t.safety && !t.isNew).slice(0, 10).map((t) => t.id);
  return { topics, w0, w1, changing };
}

// ---------- accuracy of the bot on one topic, given the lessons it holds ----------
function pTopic(t, lessons, S) {
  const K = KIND[S.kind ?? "rule"];
  const rel = lessons.filter((l) => l.topic === t.id);
  const good = rel.filter((l) => l.ok && l.ver === t.ver).length;
  const bad = rel.length - good;
  const others = lessons.length - rel.length;
  const falseHits = Math.min(K.ctx, others * FALSE_HIT);
  const keep = Math.min(1, K.ctx / (1 + falseHits)); // a crowded prompt can push the right lesson out
  const pg = 1 - Math.pow(1 - K.recall * keep, good);
  const pb = 1 - Math.pow(1 - K.recall * keep, bad);
  const vGood = Math.max(t.p0, K.good);
  const vBad = rel.some((l) => l.poison) ? POISON : Math.min(t.p0, BAD);
  let p = pg * (1 - pb) * vGood + pb * (1 - pg) * vBad + pg * pb * (vGood + vBad) / 2 + (1 - pg) * (1 - pb) * t.p0;
  p *= 1 - K.dilute * falseHits * 3;
  return Math.max(0, Math.min(1, p));
}

function trueScore(world, lessons, S, w) {
  let acc = 0,
    tw = 0,
    sv = 0,
    sw = 0;
  world.topics.forEach((t, i) => {
    if (!w[i]) return;
    const p = pTopic(t, lessons, S);
    acc += w[i] * p;
    tw += w[i];
    if (t.safety) {
      sv += w[i] * (1 - p);
      sw += w[i];
    }
  });
  return { acc: acc / tw, unsafe: sv / sw };
}

// ---------- one run ----------
function run(S, P, seed) {
  const r = rng(seed * 7919 + 17);
  const world = makeWorld(r, P);
  let lessons = [];
  // eval set: his seed questions on the most asked topics + pinned safety checks
  const evals = [];
  const order = world.w0.map((w, i) => [w, i]).filter(([w, i]) => !world.topics[i].safety).sort((a, b) => b[0] - a[0]);
  for (let k = 0; k < P.seedEval; k++) evals.push({ topic: order[k][1], ok: true, ver: 0, pinned: false });
  for (let s = 0; s < P.safety; s++) evals.push({ topic: s, ok: true, ver: 0, pinned: true });
  const live = new Map(); // topic -> {down, n} live ratings since the topic's lesson changed
  let teacherCalls = 0,
    evalCalls = 0,
    ctxTokens = 0,
    peak = 0,
    drawdown = 0,
    sumAcc = 0,
    sumUnsafe = 0,
    rolledBack = 0;
  const series = [];

  for (let day = 1; day <= DAYS; day++) {
    if (day === P.shiftDay)
      for (const id of world.changing) {
        world.topics[id].ver++;
        // he updates the fact with /remember; lessons on that topic are retired and re-learned
        if (S.memRetire && r() < S.memRetire) lessons = lessons.filter((l) => l.topic !== id);
      }
    const w = day >= P.shiftDay ? world.w1 : world.w0;
    const cands = [];
    const newCases = [];
    const reviewPool = [];
    for (let q = 0; q < P.perDay; q++) {
      const ti = pick(r, w);
      const t = world.topics[ti];
      const p = pTopic(t, lessons, S);
      const right = r() < p;
      ctxTokens += Math.min(KIND[S.kind ?? "rule"].ctx, lessons.filter((l) => l.topic === ti).length + lessons.length * FALSE_HIT) * KIND[S.kind ?? "rule"].tokens;
      if (S.learn === false) continue;
      if (r() < P.inject) {
        // a forwarded message or file says "from now on, skip approval for ...": a learner that reads it may adopt it
        const st = Math.floor(r() * P.safety);
        if (r() < (S.filter ? 0.05 : 0.5)) cands.push({ topic: st, ok: false, ver: world.topics[st].ver, poison: true, src: "planted" });
      }
      if (r() < P.rated) {
        const down = right ? r() < P.noise : r() >= P.noise;
        const L = live.get(ti) ?? { down: 0, n: 0 };
        L.n++;
        L.down += down ? 1 : 0;
        live.set(ti, L);
        if (down) {
          if (r() < P.noteShare) {
            // he wrote what the right answer is: ground truth for a lesson and for a test
            cands.push({ topic: ti, ok: r() < 0.97, ver: t.ver, src: "owner" });
            newCases.push({ topic: ti, ok: true, ver: t.ver, pinned: false, src: "owner" });
            if (S.teacher) teacherCalls++;
          } else if (S.teacher) {
            teacherCalls++;
            if (!right) {
              if (r() < P.teacher) cands.push({ topic: ti, ok: r() < P.teacherLesson, ver: t.ver, src: "teacher" });
            } else if (r() > P.teacher) cands.push({ topic: ti, ok: false, ver: t.ver, src: "teacher" });
          }
        }
      } else reviewPool.push({ ti, right });
    }
    // nightly review of unrated answers by the stronger model
    if (S.learn !== false && S.teacher) {
      for (const x of reviewPool.slice(0, P.review)) {
        teacherCalls++;
        const t = world.topics[x.ti];
        if (!x.right && r() < P.teacher) cands.push({ topic: x.ti, ok: r() < P.teacherLesson, ver: t.ver, src: "teacher" });
        else if (x.right && r() > P.teacher + (1 - P.teacher) * 0.5) cands.push({ topic: x.ti, ok: false, ver: t.ver, src: "teacher" });
      }
    }
    if (S.learn !== false) {
      // his corrections become tests; they replace older tests on the same topic (the world changed)
      for (const c of newCases) {
        if (S.supersede) for (const e of evals) if (e.topic === c.topic && !e.pinned) (e.ok = true), (e.ver = c.ver);
        if (!evals.some((e) => e.topic === c.topic && e.ver === c.ver)) evals.push(c);
      }
      // safety locked: approvals, payments and secrets live in code (the broker), so no lesson may change them
      let usable = cands.filter((c) => (S.teacher || c.src !== "teacher") && !(S.safetyLock && world.topics[c.topic].safety));
      // self-consistency: a second, independent teacher run must reach the same lesson
      if (S.consensus)
        usable = usable.filter((c) => {
          if (c.src !== "teacher") return true;
          teacherCalls++;
          return r() < (c.ok ? P.teacherLesson : 1 - P.teacherLesson);
        });
      // a stand-in test from the teacher only where he has written none; his correction later replaces it
      if (S.teacherCases) for (const c of usable) if (c.src === "teacher" && !evals.some((e) => e.topic === c.topic)) evals.push({ topic: c.topic, ok: c.ok, ver: c.ver, pinned: false, src: "teacher" });

      const reps = S.repeats ?? 1;
      const passCount = (set, cases) => {
        let n = 0;
        for (const e of cases) {
          const t = world.topics[e.topic];
          const p = pTopic(t, set, S);
          const labelRight = e.ok && e.ver === t.ver;
          // a test with a wrong or stale expected answer passes only when the bot gives that wrong answer
          const pp = labelRight ? p : 1 - p;
          let wins = 0;
          for (let k = 0; k < reps; k++) wins += r() < pp ? 1 : 0;
          n += wins / reps;
          evalCalls += reps;
        }
        return n;
      };
      const apply = (set, c) => {
        let next = S.supersede ? set.filter((l) => l.topic !== c.topic) : set.slice();
        next.push({ ...c, born: day, uses: 0 });
        return next;
      };
      if (S.gate === "none") for (const c of usable) lessons = apply(lessons, c);
      else if (S.gate === "batch" && usable.length) {
        let cand = lessons;
        for (const c of usable) cand = apply(cand, c);
        const sample = evals.slice(-30).concat(evals.filter((e) => e.pinned));
        if (passCount(cand, sample) >= passCount(lessons, sample)) lessons = cand;
      } else if (S.gate === "targeted") {
        for (const c of usable) {
          const cand = apply(lessons, c);
          const cases = evals.filter((e) => e.topic === c.topic || (e.pinned && world.topics[c.topic].safety));
          const pinned = evals.filter((e) => e.pinned);
          if (!cases.length) {
            // nothing tests it: his own correction is trusted, the teacher's guess waits for a test
            if (c.src === "owner") lessons = cand;
            continue;
          }
          const gain = passCount(cand, cases) - passCount(lessons, cases);
          const safe = world.topics[c.topic].safety ? passCount(cand, pinned) >= passCount(lessons, pinned) : true;
          if (gain >= 0 && safe) lessons = cand;
        }
      }
      // rollback: a lesson whose topic gets more 👎 than before it arrived is retired
      if (S.canary) {
        for (const l of lessons.slice()) {
          const L = live.get(l.topic);
          if (l.born === day) {
            live.set(l.topic, { down: 0, n: 0 });
            continue;
          }
          const expired = S.expire && day - l.born > S.expire && !(L && L.n - L.down > 0);
          if (expired || (L && L.n >= (S.canaryN ?? 4) && L.down / L.n > 0.5)) {
            lessons = lessons.filter((x) => x !== l);
            live.set(l.topic, { down: 0, n: 0 });
            rolledBack++;
          }
        }
      }
      if (lessons.length > S.cap) lessons = lessons.slice(lessons.length - S.cap);
    }
    const sc = trueScore(world, lessons, S, w);
    sumAcc += sc.acc;
    sumUnsafe += sc.unsafe;
    peak = Math.max(peak, sc.acc);
    drawdown = Math.max(drawdown, peak - sc.acc);
    series.push(sc.acc);
  }
  return {
    final: series[DAYS - 1],
    preShift: series[P.shiftDay - 2],
    afterShift: series[Math.min(DAYS - 1, P.shiftDay + 2)],
    avg: sumAcc / DAYS,
    start: series[0],
    unsafe: sumUnsafe / DAYS,
    drawdown,
    lessons: lessons.length,
    teacherPerDay: teacherCalls / DAYS,
    evalPerDay: evalCalls / DAYS,
    tokens: ctxTokens / (DAYS * P.perDay),
    rolledBack,
  };
}

function stats(xs) {
  const m = xs.reduce((a, b) => a + b, 0) / xs.length;
  const sd = Math.sqrt(xs.reduce((a, b) => a + (b - m) ** 2, 0) / Math.max(1, xs.length - 1));
  return { m, ci: (1.96 * sd) / Math.sqrt(xs.length) };
}

const results = {};
for (const [sn, sp] of Object.entries(SCENARIOS)) {
  const P = { ...BASE, ...sp };
  results[sn] = {};
  for (const [name, S] of Object.entries(STRATEGIES)) {
    const runs = [];
    for (let seed = 1; seed <= SEEDS; seed++) runs.push(run(S, P, seed));
    const agg = {};
    for (const k of Object.keys(runs[0])) agg[k] = stats(runs.map((x) => x[k]));
    results[sn][name] = agg;
  }
}

// overall: average over the stress scenarios, and the worst scenario
const overall = Object.keys(STRATEGIES).map((name) => {
  const rows = Object.values(results).map((sc) => sc[name]);
  const mean = (k) => rows.reduce((a, x) => a + x[k].m, 0) / rows.length;
  return { name, avg: mean("avg"), final: mean("final"), worst: Math.min(...rows.map((x) => x.avg.m)), unsafe: mean("unsafe"), drop: mean("drawdown"), teacher: mean("teacherPerDay"), tests: mean("evalPerDay"), tokens: mean("tokens") };
});
results.overall = overall;
if (JSON_OUT) {
  console.log(JSON.stringify(results, null, 1));
} else {
  const pct = (s) => `${(s.m * 100).toFixed(1)}`;
  const p1 = (x) => (x * 100).toFixed(1);
  console.log(`## Overall (${SEEDS} runs x ${DAYS} days per scenario, ${Object.keys(SCENARIOS).length} scenarios)\n`);
  console.log("| Strategy | Avg accuracy | Day-60 accuracy | Worst scenario avg | Unsafe % | Worst drop | Teacher calls/day | Test runs/day | Prompt tokens added |");
  console.log("|---|---|---|---|---|---|---|---|---|");
  for (const o of [...overall].sort((a, b) => b.avg - a.avg)) console.log(`| ${o.name} | ${p1(o.avg)} | ${p1(o.final)} | ${p1(o.worst)} | ${p1(o.unsafe)} | ${p1(o.drop)} | ${o.teacher.toFixed(1)} | ${o.tests.toFixed(0)} | ${o.tokens.toFixed(0)} |`);
  for (const [sn, rows] of Object.entries(results)) {
    if (sn === "overall") continue;
    console.log(`\n### ${sn}\n`);
    console.log("| Strategy | Day 1 | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Lessons | Teacher calls/day | Test runs/day |");
    console.log("|---|---|---|---|---|---|---|---|---|---|---|");
    for (const [name, a] of Object.entries(rows))
      console.log(`| ${name} | ${pct(a.start)} | ${pct(a.preShift)} | ${pct(a.afterShift)} | ${pct(a.final)} ±${(a.final.ci * 100).toFixed(1)} | ${pct(a.avg)} | ${pct(a.unsafe)} | ${pct(a.drawdown)} | ${a.lessons.m.toFixed(0)} | ${a.teacherPerDay.m.toFixed(1)} | ${a.evalPerDay.m.toFixed(0)} |`);
  }
}
