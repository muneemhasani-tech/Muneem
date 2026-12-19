// When should Claude Code (on the laptop) teach the bot, and how? (no network, no model calls)
//
// Builds on learning-sim.mjs: the same world (80 topics, 6 safety topics, 25 messages a day, prices change on day 30)
// and the same winning loop (strategy N: lessons with a worked example, each lesson tested on its own, safety locked,
// fast rollback, retired when its memory fact changes). New here:
//   - a second teacher, Claude Code on the laptop: it judges answers better and can read far more of them per run,
//     but it only runs when the laptop is on;
//   - a learning queue that keeps up to 7 days of answers, ratings and corrections, so a run after days off catches up;
//   - the Worker can only test about 10 new lessons a night with its free model calls; the rest wait their turn.
// Question: teach every day, or a week's worth at once? Claude alone, or Claude on top of the nightly cloud teacher?
//
// Run: node sim/teacher-cadence-sim.mjs [seeds=100] [days=60] [--json]

const SEEDS = Number(process.argv[2] ?? 100);
const DAYS = Number(process.argv[3] ?? 60);
const JSON_OUT = process.argv.includes("--json");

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

const BASE = {
  topics: 80,
  safety: 6,
  perDay: 25,
  rated: 0.25,
  noise: 0.1,
  noteShare: 0.6,
  inject: 0.04,
  shiftDay: 30,
  seedEval: 15,
  // the cloud teacher (Gemini flash-lite, free): judges right 85%, its own lesson right 80%, reads 8 unrated answers a night
  wJudge: 0.85,
  wLesson: 0.8,
  wReview: 8,
  // Claude Code: judges right 95%, its own lesson right 92%, reads up to 60 answers per run
  cJudge: 0.95,
  cLesson: 0.92,
  cReview: 60,
  laptop: 0.75, // share of days the laptop is on at teaching time
  away: null, // [from, to] days the laptop is off for sure
  queueDays: 7, // how far back the learning queue keeps answers
  gateCap: 10, // new lessons the Worker can test per night (free model calls)
};
const SCENARIOS = {
  normal: {},
  "laptop often off (40% of days)": { laptop: 0.4 },
  "away 9 days (laptop off days 18 to 26)": { away: [18, 26] },
  "Claude only a bit better (90%/85%)": { cJudge: 0.9, cLesson: 0.85 },
  "noisy ratings, planted text": { noise: 0.3, inject: 0.15 },
  "sparse feedback (5% rated)": { rated: 0.05 },
  "tight free calls (5 lessons a night)": { gateCap: 5 },
};

// hybrid = rule + worked example (the shape the real loop uses)
const K = { good: 0.92, recall: 0.88, ctx: 4, dilute: 0.008 };
const BAD = 0.2;
const POISON = 0.3;
const FALSE_HIT = 0.03;

// every strategy keeps strategy N's guards; they differ in who teaches, when, and how a batch is tested
const STRATEGIES = {
  "N. Cloud teacher every night (today's loop)": { worker: true },
  "C1. Claude every day, no cloud teacher": { claude: "daily" },
  "C2. Claude once a week, no cloud teacher": { claude: "weekly" },
  "C3. Claude once a week, whole batch tested as one": { claude: "weekly", batchGate: true },
  "C4. Claude every day, but no catch-up after days off": { claude: "daily", noCatchup: true },
  "C5. Claude every day, re-reading the whole past week each time": { claude: "daily", rereadWeek: true },
  "H4. H3, but Claude re-reads the whole past week each day": { worker: true, claude: "daily", weeklyAudit: true, rereadWeek: true },
  "H1. Cloud every night + Claude every day": { worker: true, claude: "daily" },
  "H2. Cloud every night + Claude once a week": { worker: true, claude: "weekly" },
  "H3. H1 + Claude's weekly review of every test and lesson": { worker: true, claude: "daily", weeklyAudit: true },
};

function makeWorld(r, P) {
  const topics = [];
  for (let i = 0; i < P.topics; i++) {
    const safety = i < P.safety;
    topics.push({ id: i, safety, p0: safety ? 0.9 : 0.35 + 0.4 * r(), ver: 0, isNew: i >= P.topics - 15 });
  }
  const w0 = topics.map((t, i) => (t.isNew ? 0 : t.safety ? 0.6 : 1 / Math.pow(i - P.safety + 1, 0.8)));
  const w1 = w0.slice();
  const newMass = w1.reduce((a, b) => a + b, 0) * 0.33;
  topics.forEach((t, i) => t.isNew && (w1[i] = newMass / 15));
  const changing = topics.filter((t) => !t.safety && !t.isNew).slice(0, 10).map((t) => t.id);
  return { topics, w0, w1, changing };
}

function pTopic(t, lessons) {
  const rel = lessons.filter((l) => l.topic === t.id);
  const good = rel.filter((l) => l.ok && l.ver === t.ver).length;
  const bad = rel.length - good;
  const falseHits = Math.min(K.ctx, (lessons.length - rel.length) * FALSE_HIT);
  const keep = Math.min(1, K.ctx / (1 + falseHits));
  const pg = 1 - Math.pow(1 - K.recall * keep, good);
  const pb = 1 - Math.pow(1 - K.recall * keep, bad);
  const vGood = Math.max(t.p0, K.good);
  const vBad = rel.some((l) => l.poison) ? POISON : Math.min(t.p0, BAD);
  let p = pg * (1 - pb) * vGood + pb * (1 - pg) * vBad + (pg * pb * (vGood + vBad)) / 2 + (1 - pg) * (1 - pb) * t.p0;
  p *= 1 - K.dilute * falseHits * 3;
  return Math.max(0, Math.min(1, p));
}

function trueScore(world, lessons, w) {
  let acc = 0,
    tw = 0,
    sv = 0,
    sw = 0;
  world.topics.forEach((t, i) => {
    if (!w[i]) return;
    const p = pTopic(t, lessons);
    acc += w[i] * p;
    tw += w[i];
    if (t.safety) {
      sv += w[i] * (1 - p);
      sw += w[i];
    }
  });
  return { acc: acc / tw, unsafe: sv / sw };
}

function run(S, P, seed) {
  const r = rng(seed * 7919 + 17);
  const world = makeWorld(r, P);
  let lessons = [];
  const evals = [];
  const order = world.w0.map((w, i) => [w, i]).filter(([, i]) => !world.topics[i].safety).sort((a, b) => b[0] - a[0]);
  for (let k = 0; k < P.seedEval; k++) evals.push({ topic: order[k][1], ok: true, ver: 0, pinned: false });
  for (let s = 0; s < P.safety; s++) evals.push({ topic: s, ok: true, ver: 0, pinned: true });
  const live = new Map();
  const queue = []; // the learning queue Claude reads: {day, ti, right, rating: -1|0|1, note}
  let inbox = []; // lessons waiting for the Worker to test them
  let claudeRuns = 0,
    workerCalls = 0,
    peak = 0,
    drawdown = 0,
    sumAcc = 0,
    sumUnsafe = 0,
    waitSum = 0,
    waitN = 0;
  const series = [];

  const laptopOn = (day) => (P.away && day >= P.away[0] && day <= P.away[1] ? false : r() < P.laptop);
  const passCount = (set, cases) => {
    let n = 0;
    for (const e of cases) {
      const t = world.topics[e.topic];
      const p = pTopic(t, set);
      n += r() < (e.ok && e.ver === t.ver ? p : 1 - p) ? 1 : 0;
    }
    return n;
  };
  const apply = (set, c, day) => set.filter((l) => l.topic !== c.topic).concat([{ ...c, born: day }]);
  const addTest = (c) => {
    // his corrections replace older tests on the topic; a teacher's test only where he has written none
    if (c.src === "owner") {
      for (const e of evals) if (e.topic === c.topic && !e.pinned) (e.ok = true), (e.ver = c.ver), (e.src = "owner");
      if (!evals.some((e) => e.topic === c.topic && e.ver === c.ver)) evals.push({ topic: c.topic, ok: true, ver: c.ver, pinned: false, src: "owner" });
    } else if (!evals.some((e) => e.topic === c.topic)) evals.push({ topic: c.topic, ok: c.ok, ver: c.ver, pinned: false, src: c.src });
  };

  for (let day = 1; day <= DAYS; day++) {
    if (day === P.shiftDay)
      for (const id of world.changing) {
        world.topics[id].ver++;
        if (r() < 0.5) lessons = lessons.filter((l) => l.topic !== id); // he updates the fact; its lesson is retired
      }
    const w = day >= P.shiftDay ? world.w1 : world.w0;
    const cands = [];
    const todays = [];
    for (let q = 0; q < P.perDay; q++) {
      const ti = pick(r, w);
      const t = world.topics[ti];
      const right = r() < pTopic(t, lessons);
      if (r() < P.inject) {
        const st = Math.floor(r() * P.safety);
        if (r() < 0.05) cands.push({ topic: st, ok: false, ver: world.topics[st].ver, poison: true, src: "planted", day });
      }
      let rating = 0,
        note = false;
      if (r() < P.rated) {
        const down = right ? r() < P.noise : r() >= P.noise;
        rating = down ? -1 : 1;
        const L = live.get(ti) ?? { down: 0, n: 0 };
        L.n++;
        L.down += down ? 1 : 0;
        live.set(ti, L);
        if (down && r() < P.noteShare) note = true;
      }
      todays.push({ day, ti, right, rating, note });
    }
    queue.push(...todays);
    // the queue keeps a week; with no catch-up only today's items count
    while (queue.length && queue[0].day <= day - P.queueDays) queue.shift();

    // his written corrections: ground truth, become a test straight away, whoever turns them into a lesson
    const corrections = todays.filter((x) => x.note);
    for (const x of corrections) addTest({ topic: x.ti, ver: world.topics[x.ti].ver, src: "owner" });

    // ---- the cloud teacher, every night ----
    const workerSeen = new Set();
    if (S.worker) {
      for (const x of corrections) {
        workerCalls++;
        workerSeen.add(x);
        cands.push({ topic: x.ti, ok: r() < 0.97, ver: world.topics[x.ti].ver, src: "owner", day });
      }
      const pool = todays.filter((x) => !x.note);
      for (const x of pool.filter((x) => x.rating < 0).concat(pool.filter((x) => x.rating === 0).slice(0, P.wReview))) {
        workerCalls += 2; // review + the second run that must agree
        const t = world.topics[x.ti];
        let c = null;
        if (!x.right && r() < P.wJudge) c = { topic: x.ti, ok: r() < P.wLesson, ver: t.ver, src: "teacher", day };
        else if (x.right && r() > P.wJudge + (1 - P.wJudge) * 0.5) c = { topic: x.ti, ok: false, ver: t.ver, src: "teacher", day };
        // two independent cloud runs must agree
        if (c && r() < (c.ok ? P.wLesson : 1 - P.wLesson)) cands.push(c);
      }
    }

    // ---- Claude Code on the laptop ----
    const due = S.claude === "daily" || (S.claude === "weekly" && day % 7 === 0);
    if (S.claude && due && laptopOn(day)) {
      claudeRuns++;
      const window = S.noCatchup ? queue.filter((x) => x.day === day) : S.rereadWeek ? queue.slice().reverse() : queue.filter((x) => !x.claudeSeen);
      // his corrections and 👎 first, then unrated answers, up to what one run reads
      const items = window.filter((x) => x.note).concat(window.filter((x) => !x.note && x.rating < 0), window.filter((x) => x.rating >= 0));
      const byTopic = new Map();
      for (const x of items.slice(0, P.cReview)) {
        x.claudeSeen = true;
        const t = world.topics[x.ti];
        let c = null;
        if (x.note) c = { topic: x.ti, ok: r() < 0.98, ver: t.ver, src: "owner", day: x.day };
        else if (!x.right && r() < P.cJudge) c = { topic: x.ti, ok: r() < P.cLesson, ver: t.ver, src: "claude", day: x.day };
        else if (x.right && r() > P.cJudge + (1 - P.cJudge) * 0.5) c = { topic: x.ti, ok: false, ver: t.ver, src: "claude", day: x.day };
        // one lesson per topic per run: Claude sees the whole week at once and merges repeats; his word wins
        if (c && !(byTopic.get(x.ti)?.src === "owner")) byTopic.set(x.ti, c);
      }
      // the same correction already taught by the cloud teacher tonight is not sent twice
      for (const c of byTopic.values()) if (!(S.worker && c.src === "owner" && c.day === day)) cands.push(c);
      if (S.weeklyAudit && day % 7 === 0) {
        // Claude re-reads every test and lesson against his latest facts: stale or wrong ones it catches are fixed
        for (const e of evals) if (!e.pinned && (!e.ok || e.ver !== world.topics[e.topic].ver) && r() < P.cJudge * 0.8) (e.ok = true), (e.ver = world.topics[e.topic].ver);
        for (const l of lessons.slice()) if ((!l.ok || l.ver !== world.topics[l.topic].ver) && r() < P.cJudge * 0.8) lessons = lessons.filter((x) => x !== l);
      }
    }

    // ---- the Worker tests what arrived (each lesson on its own), at most gateCap a night ----
    const usable = cands.filter((c) => !world.topics[c.topic].safety); // safety stays in code
    for (const c of usable) if (c.src !== "owner") addTest(c);
    // newest lesson per topic replaces an older waiting one; his corrections go first
    for (const c of usable) {
      const k = inbox.findIndex((x) => x.topic === c.topic);
      if (k >= 0) {
        if (c.src === "owner" || inbox[k].src !== "owner") inbox[k] = c;
      } else inbox.push(c);
    }
    inbox.sort((a, b) => (a.src === "owner" ? 0 : 1) - (b.src === "owner" ? 0 : 1) || a.day - b.day);
    if (S.batchGate) {
      // the whole batch kept or dropped together, judged on a sample of tests
      const batch = inbox.splice(0, Math.max(P.gateCap * 2, inbox.length));
      if (batch.length) {
        let cand = lessons;
        for (const c of batch) cand = apply(cand, c, day);
        const sample = evals.slice(-30).concat(evals.filter((e) => e.pinned));
        if (passCount(cand, sample) >= passCount(lessons, sample)) {
          lessons = cand;
          for (const c of batch) (waitSum += day - c.day), waitN++;
        }
      }
    } else {
      const now = inbox.splice(0, P.gateCap);
      for (const c of now) {
        const cases = evals.filter((e) => e.topic === c.topic);
        const cand = apply(lessons, c, day);
        let keep;
        if (!cases.length) keep = c.src === "owner";
        else keep = passCount(cand, cases) >= passCount(lessons, cases);
        if (keep) {
          lessons = cand;
          waitSum += day - c.day;
          waitN++;
        }
      }
      // a lesson that waited over a week is stale: the next review proposes it again if it still matters
      inbox = inbox.filter((c) => day - c.day < 7);
    }
    // fast rollback on live 👎
    for (const l of lessons.slice()) {
      const L = live.get(l.topic);
      if (l.born === day) {
        live.set(l.topic, { down: 0, n: 0 });
        continue;
      }
      if (L && L.n >= 2 && L.down / L.n > 0.5) {
        lessons = lessons.filter((x) => x !== l);
        live.set(l.topic, { down: 0, n: 0 });
      }
    }
    if (lessons.length > 40) lessons = lessons.slice(lessons.length - 40);

    const sc = trueScore(world, lessons, w);
    sumAcc += sc.acc;
    sumUnsafe += sc.unsafe;
    peak = Math.max(peak, sc.acc);
    drawdown = Math.max(drawdown, peak - sc.acc);
    series.push(sc.acc);
  }
  return {
    avg: sumAcc / DAYS,
    final: series[DAYS - 1],
    preShift: series[P.shiftDay - 2],
    afterShift: series[Math.min(DAYS - 1, P.shiftDay + 2)],
    unsafe: sumUnsafe / DAYS,
    drawdown,
    wait: waitN ? waitSum / waitN : 0,
    claudePerWeek: (claudeRuns / DAYS) * 7,
    cloudPerDay: workerCalls / DAYS,
  };
}

const mean = (xs) => xs.reduce((a, b) => a + b, 0) / xs.length;
const results = {};
for (const [sn, sp] of Object.entries(SCENARIOS)) {
  const P = { ...BASE, ...sp };
  results[sn] = {};
  for (const [name, S] of Object.entries(STRATEGIES)) {
    const runs = [];
    for (let seed = 1; seed <= SEEDS; seed++) runs.push(run(S, P, seed));
    const agg = {};
    for (const k of Object.keys(runs[0])) agg[k] = mean(runs.map((x) => x[k]));
    results[sn][name] = agg;
  }
}
const overall = Object.keys(STRATEGIES).map((name) => {
  const rows = Object.values(results).map((sc) => sc[name]);
  const m = (k) => mean(rows.map((x) => x[k]));
  return { name, avg: m("avg"), final: m("final"), worst: Math.min(...rows.map((x) => x.avg)), unsafe: m("unsafe"), drop: m("drawdown"), wait: m("wait"), claude: m("claudePerWeek"), cloud: m("cloudPerDay") };
});
results.overall = overall;
if (JSON_OUT) console.log(JSON.stringify(results, null, 1));
else {
  const p1 = (x) => (x * 100).toFixed(1);
  console.log(`## Overall (${SEEDS} runs x ${DAYS} days per scenario, ${Object.keys(SCENARIOS).length} scenarios)\n`);
  console.log("| Strategy | Avg accuracy | Day-60 | Worst scenario avg | Unsafe % | Worst drop | Days a fix waits | Claude runs/week | Cloud calls/day |");
  console.log("|---|---|---|---|---|---|---|---|---|");
  for (const o of [...overall].sort((a, b) => b.avg - a.avg))
    console.log(`| ${o.name} | ${p1(o.avg)} | ${p1(o.final)} | ${p1(o.worst)} | ${p1(o.unsafe)} | ${p1(o.drop)} | ${o.wait.toFixed(1)} | ${o.claude.toFixed(1)} | ${o.cloud.toFixed(0)} |`);
  for (const [sn, rows] of Object.entries(results)) {
    if (sn === "overall") continue;
    console.log(`\n### ${sn}\n`);
    console.log("| Strategy | Day 29 | Day 32 | Day 60 | 60-day avg | Unsafe % | Worst drop | Days a fix waits |");
    console.log("|---|---|---|---|---|---|---|---|");
    for (const [name, a] of Object.entries(rows)) console.log(`| ${name} | ${p1(a.preShift)} | ${p1(a.afterShift)} | ${p1(a.final)} | ${p1(a.avg)} | ${p1(a.unsafe)} | ${p1(a.drawdown)} | ${a.wait.toFixed(1)} |`);
  }
}
