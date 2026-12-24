// How should ZeroBrain split work across agents to spend the fewest tokens per task without losing quality?
// (no network, no model calls: a model of token flows, built from what Grok Bot, OpenAI dots, Duet's open-source
// agent and Anthropic's own multi-agent write-up say they do)
//
// Each simulated day the owner sends ~40 tasks of six kinds. Every strategy handles the same tasks.
// Token cost is counted per model call: prefix (system + persistent context) + loaded context + the task + tool
// results read back + output. A prefix that is identical to the previous call to the same model within 5 minutes is
// read from the provider's prompt cache at 10% of the price. Paid tokens are weighted by model: free cloud model and
// laptop model = 0, haiku = 1, sonnet = 3 (relative prices; real prices vary, so only the ratios matter).
//
// Quality model (assumptions, not measurements):
//   - each part of a task succeeds with the model's base skill, lowered by irrelevant context (distraction) and by
//     missing context (a scoped brief that left out something needed);
//   - a summary passed between agents loses detail ("game of telephone"); a reference to a saved file does not;
//   - several agents reading in parallel cover more sources (Anthropic: research quality rises with breadth);
//   - coding parts share context, so splitting them across agents loses more than it gains.
//
// Run: node sim/swarm-token-sim.mjs [seeds=100] [days=30] [--json]

const SEEDS = Number(process.argv[2] ?? 100);
const DAYS = Number(process.argv[3] ?? 30);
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
const ri = (r, a, b) => a + Math.floor(r() * (b - a + 1));

// ---- task kinds -----------------------------------------------------------------------------------------------
// parts: independent pieces; split: how well the parts can run apart (0..1); readTok: tool output read per part;
// needHist: share of parts that need something from memory; det: share of routine steps a script can do with no model.
const KINDS = [
  { name: "chat", w: 45, parts: [1, 1], split: 0, readTok: 0, needHist: 0.4, det: 0, heavy: false, out: 120 },
  { name: "lookup", w: 18, parts: [1, 1], split: 0, readTok: 1500, needHist: 0.6, det: 0, heavy: false, out: 150 },
  { name: "compare", w: 10, parts: [2, 4], split: 0.9, readTok: 3000, needHist: 0.3, det: 0, heavy: true, out: 300 },
  { name: "research", w: 7, parts: [5, 10], split: 0.95, readTok: 4000, needHist: 0.3, det: 0, heavy: true, out: 500 },
  { name: "code", w: 8, parts: [1, 3], split: 0.3, readTok: 6000, needHist: 0.5, det: 0, heavy: true, out: 800 },
  { name: "routine", w: 12, parts: [3, 6], split: 0.6, readTok: 1200, needHist: 0.4, det: 0.7, heavy: true, out: 200 },
];

// ---- models ---------------------------------------------------------------------------------------------------
const MODELS = {
  free: { price: 0, skill: 0.74, cloud: true }, // free Gemini on the Worker (rate-limited)
  local: { price: 0, skill: 0.62, cloud: false }, // laptop model, only when the laptop is on
  haiku: { price: 1, skill: 0.84, cloud: false }, // Claude Code subagent on the laptop
  sonnet: { price: 3, skill: 0.92, cloud: false }, // Claude Code main model on the laptop
};
const OUT_MULT = 5; // output tokens cost ~5x input
const CACHE = 0.1;

// ---- strategies -----------------------------------------------------------------------------------------------
// hist: how prior context is loaded: "full" (whole history), "budget" (ZeroBrain's 2,500-token assembly),
//       "recall" (small 600-token preload, the rest fetched on demand with a recall tool)
// swarm: "none" | "shared" (every agent sees the shared thread, Grok-style group chat) | "scoped" (coordinator writes
//        a short brief; agent returns a condensed result)
// refs: results passed as a reference to a saved file instead of pasted text
// scale: spawn agents only when the task splits well (effort scaling); otherwise one agent per part, always
// scripts: deterministic routine steps run as scripts with no model call
// leaf: model for sub-agents; lead: model for the coordinator / single heavy agent
// frozen: prefix rebuilt only at compaction, so cache hits survive memory writes (Duet)
const STRATS = [
  { id: "S0", name: "One agent, whole history in every call", hist: "full", swarm: "none", lead: "sonnet", leaf: "sonnet", fast: "sonnet" },
  { id: "S1", name: "ZeroBrain today (budgeted context, free model for chat, one Claude run for heavy work)", hist: "budget", swarm: "none", lead: "sonnet", leaf: "sonnet", fast: "free" },
  { id: "M1", name: "Swarm where every agent sees the shared thread (group-chat style)", hist: "budget", swarm: "shared", lead: "sonnet", leaf: "sonnet", fast: "free", scale: false },
  { id: "M2", name: "Coordinator with short scoped briefs and condensed results", hist: "budget", swarm: "scoped", lead: "sonnet", leaf: "sonnet", fast: "free", scale: false },
  { id: "M3", name: "M2 + results passed as saved files, not pasted text", hist: "budget", swarm: "scoped", refs: true, lead: "sonnet", leaf: "sonnet", fast: "free", scale: false },
  { id: "M4", name: "M3 + split only when the work splits well (effort scaling)", hist: "budget", swarm: "scoped", refs: true, scale: true, lead: "sonnet", leaf: "sonnet", fast: "free" },
  { id: "M5", name: "M4 + small preload and recall on demand, frozen cache prefix", hist: "recall", swarm: "scoped", refs: true, scale: true, frozen: true, lead: "sonnet", leaf: "sonnet", fast: "free" },
  { id: "M6", name: "M5 + routine steps run as scripts with no model", hist: "recall", swarm: "scoped", refs: true, scale: true, frozen: true, scripts: true, lead: "sonnet", leaf: "sonnet", fast: "free" },
  { id: "M7", name: "M6 + cheap models for sub-agents (haiku), Claude main model only to plan and check", hist: "recall", swarm: "scoped", refs: true, scale: true, frozen: true, scripts: true, lead: "sonnet", leaf: "haiku", fast: "free" },
  { id: "M8", name: "M7 + free laptop model for sub-agents when it's on", hist: "recall", swarm: "scoped", refs: true, scale: true, frozen: true, scripts: true, lead: "sonnet", leaf: "local", fast: "free" },
  { id: "M9", name: "M6 + pick the sub-agent model by kind of work (haiku for routine and comparisons, main model for research)", hist: "recall", swarm: "scoped", refs: true, scale: true, frozen: true, scripts: true, lead: "sonnet", leaf: "sonnet", leafBy: { routine: "haiku", compare: "haiku" }, fast: "free" },
  { id: "X1", name: "M9 but split every heavy task, coding too (no effort scaling)", hist: "recall", swarm: "scoped", refs: true, scale: false, frozen: true, scripts: true, lead: "sonnet", leaf: "sonnet", leafBy: { routine: "haiku", compare: "haiku" }, fast: "free" },
  { id: "X2", name: "M9 but even simple chat goes through a coordinator and a sub-agent", hist: "recall", swarm: "scoped", refs: true, scale: true, all: true, frozen: true, scripts: true, lead: "sonnet", leaf: "sonnet", leafBy: { routine: "haiku", compare: "haiku" }, fast: "free" },
];

const SCENARIOS = [
  { name: "normal", laptopOn: 0.85, growth: 1 },
  { name: "laptop often off (50%)", laptopOn: 0.5, growth: 1 },
  { name: "long history (4x memory)", laptopOn: 0.85, growth: 4 },
  { name: "research-heavy week", laptopOn: 0.85, growth: 1, mix: { research: 20, compare: 20 } },
];

const PREFIX = 1400; // system prompt + rules + skill index (ZeroBrain's stable prefix is ~1,300)
const BRIEF = 220; // a scoped brief
const SUMMARY = 180; // a condensed result
const REF = 40; // a file reference with a one-line gist

function simulate(st, sc, seed) {
  const r = rng(seed * 7919 + st.id.charCodeAt(0) * 31 + st.id.charCodeAt(1));
  let histTok = 2000; // grows with use
  const acc = { tasks: 0, ok: 0, cost: 0, tokens: 0, calls: 0, freeCalls: 0, wall: 0, waited: 0, doneOff: 0, off: 0, byKind: {} };
  let lastPrefixAt = { free: -1e9, local: -1e9, haiku: -1e9, sonnet: -1e9 };
  let clock = 0;
  const weights = KINDS.map((k) => sc.mix?.[k.name] ?? k.w);

  function call(model, inTok, outTok, prefixTok, now) {
    // cache: prefix reused within 5 minutes on the same model (frozen prefix survives memory writes)
    const warm = now - lastPrefixAt[model] < 300;
    const hitP = st.frozen ? 0.95 : 0.6; // without a frozen prefix, memory writes break the cache often
    const cached = warm && r() < hitP ? prefixTok : 0;
    lastPrefixAt[model] = now;
    const billedIn = inTok - cached + cached * CACHE;
    const p = MODELS[model].price;
    acc.cost += p * (billedIn + outTok * OUT_MULT);
    acc.tokens += inTok + outTok;
    acc.calls++;
    if (model === "free") acc.freeCalls++;
  }

  function loadCtx(needed) {
    // returns [tokensLoaded, pMissing, distraction]
    const h = Math.min(histTok, 400000);
    if (st.hist === "full") return [h, 0.02, Math.min(0.12, h / 400000)];
    if (st.hist === "budget") return [2500, 0.12, 0.02];
    // recall: 600 preload; when needed, one recall call adds ~350 tokens and finds it 92% of the time
    if (needed) return [600 + 350, 0.08, 0.01];
    return [600, 0.08, 0.005];
  }

  for (let day = 0; day < DAYS; day++) {
    const laptopOn = r() < sc.laptopOn;
    const n = ri(r, 32, 48);
    for (let t = 0; t < n; t++) {
      clock += ri(r, 60, 1500);
      const kind = KINDS[pick(r, weights)];
      const parts = ri(r, kind.parts[0], kind.parts[1]);
      acc.tasks++;
      const kb = (acc.byKind[kind.name] ??= { n: 0, ok: 0, cost: 0 });
      kb.n++;
      const before = acc.cost;
      if (!laptopOn) acc.off++;

      // simple tasks: one call on the fast model (cloud) - unless this strategy swarms everything
      if (!kind.heavy && !st.all) {
        const need = r() < kind.needHist;
        const [ctx, pMiss, dis] = loadCtx(need);
        const model = st.fast === "free" ? "free" : st.fast;
        call(model, PREFIX + ctx + 80 + kind.readTok, kind.out, PREFIX, clock);
        let p = MODELS[model].skill - dis;
        if (need) p *= 1 - pMiss;
        const ok = r() < p;
        acc.ok += ok;
        kb.ok += ok;
        acc.wall += 6;
        if (!laptopOn) acc.doneOff++;
        kb.cost += acc.cost - before;
        histTok += 150 * sc.growth;
        continue;
      }

      // X2: a simple task still gets a coordinator call and one sub-agent call, both on the free model
      if (!kind.heavy && st.all) {
        const need = r() < kind.needHist;
        const [ctx, pMiss, dis] = loadCtx(need);
        call("free", PREFIX + ctx + 80, 80 + BRIEF, PREFIX, clock);
        call("free", PREFIX + BRIEF + kind.readTok, kind.out, PREFIX, clock + 3);
        call("free", PREFIX + ctx + SUMMARY + 120, kind.out, PREFIX, clock + 8);
        let p = MODELS.free.skill - dis;
        if (need) p *= 1 - pMiss * 1.3; // the brief can drop what the owner meant
        p = Math.min(1, p + (1 - p) * 0.1);
        const ok = r() < p;
        acc.ok += ok;
        kb.ok += ok;
        acc.wall += 15;
        if (!laptopOn) acc.doneOff++;
        kb.cost += acc.cost - before;
        histTok += 150 * sc.growth;
        continue;
      }

      // heavy tasks need Claude Code on the laptop
      if (!laptopOn) {
        acc.waited++;
        // it waits for the laptop: counted later as done, but slow
      }
      const need = r() < kind.needHist;
      const [ctx, pMiss, dis] = loadCtx(need);
      const lead = st.lead;
      let leaf = st.leafBy?.[kind.name] ?? st.leaf;
      if (leaf === "local" && !laptopOn) leaf = "haiku";
      // how many steps actually need a model
      let modelParts = parts;
      let scriptParts = 0;
      if (st.scripts && kind.det > 0) {
        scriptParts = Math.round(parts * kind.det);
        modelParts = parts - scriptParts;
      }
      const swarmIt = st.swarm !== "none" && (st.all || !st.scale || (kind.split >= 0.6 && modelParts >= 2));
      let success = 1;

      if (!swarmIt) {
        // one agent does all parts in one growing conversation
        let conv = PREFIX + ctx + 120;
        for (let i = 0; i < modelParts; i++) {
          conv += kind.readTok;
          call(lead, conv, kind.out / 2, PREFIX, clock + i * 20);
          conv += kind.out / 2;
          let p = MODELS[lead].skill - dis - Math.min(0.1, conv / 300000);
          if (need) p *= 1 - pMiss / 2;
          success *= Math.pow(p, 0.35); // parts within one context support each other
        }
        if (modelParts === 0) call(lead, PREFIX + ctx + 120, 60, PREFIX, clock);
        acc.wall += 30 * Math.max(1, modelParts) + 2 * scriptParts;
      } else {
        // coordinator plans
        call(lead, PREFIX + ctx + 120, 80 + BRIEF * modelParts * 0.6, PREFIX, clock);
        let gathered = 0;
        let shared = 0; // group-chat thread
        for (let i = 0; i < modelParts; i++) {
          let inTok;
          if (st.swarm === "shared") {
            inTok = PREFIX + ctx + 120 + shared + kind.readTok;
          } else {
            inTok = PREFIX + BRIEF + kind.readTok; // scoped: brief only
          }
          const m = leaf;
          call(m, inTok, kind.out / 2, PREFIX, clock + 5);
          const back = st.refs ? REF : SUMMARY;
          shared += kind.out / 2 + kind.readTok * 0.3; // shared thread fills with everyone's messages
          gathered += back;
          let p = MODELS[m].skill - (st.swarm === "shared" ? Math.min(0.12, shared / 120000) : 0.005);
          // scoped briefs can miss shared context; coding needs it most
          const missP = st.swarm === "scoped" ? (1 - kind.split) * 0.3 + (need ? pMiss : 0) * 0.5 : 0;
          p *= 1 - missP;
          // summaries lose detail; refs keep it (the lead re-reads the file only when it must)
          if (!st.refs) p *= 0.985;
          success *= Math.pow(p, 0.35);
        }
        if (st.refs) {
          // the lead opens about a third of the saved files to check them
          gathered += Math.round(modelParts / 3) * kind.out;
        }
        // coordinator merges and checks
        call(lead, PREFIX + ctx + gathered + 200, kind.out, PREFIX, clock + 60);
        // breadth: parallel readers cover more (only for work that splits well)
        if (kind.split >= 0.6) success = 1 - (1 - success) * (1 - 0.25 * kind.split);
        // checking by the stronger lead catches some leaf mistakes
        success = Math.min(1, success + (1 - success) * 0.15);
        acc.wall += 30 + 30 + 2 * scriptParts; // parallel
      }
      if (scriptParts > 0) {
        // a script step can break when the site or data changes; the agent notices and falls back
        for (let i = 0; i < scriptParts; i++) if (r() < 0.03) {
          call(lead, PREFIX + 300 + kind.readTok, kind.out / 2, PREFIX, clock + 90);
        }
      }
      const ok = r() < success;
      acc.ok += ok;
      kb.ok += ok;
      kb.cost += acc.cost - before;
      histTok += 400 * sc.growth;
    }
  }
  return acc;
}

const results = [];
for (const sc of SCENARIOS) {
  for (const st of STRATS) {
    const agg = { tasks: 0, ok: 0, cost: 0, tokens: 0, calls: 0, freeCalls: 0, wall: 0, waited: 0, doneOff: 0, off: 0, byKind: {} };
    for (let s = 1; s <= SEEDS; s++) {
      const a = simulate(st, sc, s);
      for (const k of ["tasks", "ok", "cost", "tokens", "calls", "freeCalls", "wall", "waited", "doneOff", "off"]) agg[k] += a[k];
      for (const [k, v] of Object.entries(a.byKind)) {
        const b = (agg.byKind[k] ??= { n: 0, ok: 0, cost: 0 });
        b.n += v.n;
        b.ok += v.ok;
        b.cost += v.cost;
      }
    }
    results.push({
      scenario: sc.name,
      id: st.id,
      name: st.name,
      success: (100 * agg.ok) / agg.tasks,
      costPerTask: agg.cost / agg.tasks,
      tokensPerTask: agg.tokens / agg.tasks,
      callsPerTask: agg.calls / agg.tasks,
      freeCallsPerDay: agg.freeCalls / (SEEDS * DAYS),
      wallPerTask: agg.wall / agg.tasks,
      byKind: Object.fromEntries(Object.entries(agg.byKind).map(([k, v]) => [k, { success: (100 * v.ok) / v.n, cost: v.cost / v.n }])),
    });
  }
}

if (JSON_OUT) {
  console.log(JSON.stringify(results, null, 2));
  process.exit(0);
}

const f1 = (x) => x.toFixed(1);
const f0 = (x) => Math.round(x).toLocaleString("en-US");
const base = (sc) => results.find((x) => x.scenario === sc && x.id === "S1").costPerTask;
// overall: mean over scenarios
const ids = STRATS.map((s) => s.id);
const overall = ids.map((id) => {
  const rs = results.filter((x) => x.id === id);
  const m = (f) => rs.reduce((a, x) => a + f(x), 0) / rs.length;
  return {
    id,
    name: rs[0].name,
    success: m((x) => x.success),
    worst: Math.min(...rs.map((x) => x.success)),
    cost: m((x) => x.costPerTask),
    vsToday: m((x) => (100 * x.costPerTask) / base(x.scenario)),
    tokens: m((x) => x.tokensPerTask),
    calls: m((x) => x.callsPerTask),
    free: m((x) => x.freeCallsPerDay),
    wall: m((x) => x.wallPerTask),
  };
});
overall.sort((a, b) => a.cost - b.cost);
console.log(`## Overall (${SEEDS} runs x ${DAYS} days per scenario, ${SCENARIOS.length} scenarios)\n`);
console.log("| Strategy | Tasks done right | Worst scenario | Paid cost per task (relative) | vs ZeroBrain today | Tokens read per task | Model calls per task | Free cloud calls per day | Seconds per task |");
console.log("|---|---|---|---|---|---|---|---|---|");
for (const o of overall) {
  console.log(`| ${o.id}. ${o.name} | ${f1(o.success)}% | ${f1(o.worst)}% | ${f0(o.cost)} | ${f0(o.vsToday)}% | ${f0(o.tokens)} | ${f1(o.calls)} | ${f0(o.free)} | ${f0(o.wall)} |`);
}
for (const sc of SCENARIOS) {
  console.log(`\n### ${sc.name}\n`);
  console.log("| Strategy | Done right | Paid cost per task | research done right | research cost | code done right | code cost | routine cost |");
  console.log("|---|---|---|---|---|---|---|---|");
  for (const x of results.filter((y) => y.scenario === sc.name)) {
    const k = x.byKind;
    console.log(`| ${x.id} | ${f1(x.success)}% | ${f0(x.costPerTask)} | ${f1(k.research?.success ?? 0)}% | ${f0(k.research?.cost ?? 0)} | ${f1(k.code?.success ?? 0)}% | ${f0(k.code?.cost ?? 0)} | ${f0(k.routine?.cost ?? 0)} |`);
  }
}
