// Handoff simulation: Claude Code's role handed to OpenCode (31 Dec 2026). A MODEL, not a measurement:
// every number marked ASSUMED is a guess to be replaced by phase 0's real results.
// Run: node sim.mjs [runs]
const RUNS = Number(process.argv[2] || 400), DAYS = 60;
let seed = 7; const rnd = () => ((seed = (seed * 1103515245 + 12345) % 2147483648) / 2147483648);
const pick = (w) => { let r = rnd() * w.reduce((a, b) => a + b[1], 0); for (const [k, x] of w) if ((r -= x) <= 0) return k; return w[0][0]; };

// MRA work a day (ASSUMED mix), plus one ZeroBrain self-edit a day
const MIX = [["research", 35], ["writing", 25], ["data", 15], ["land", 15], ["site-code", 10]];
const CLAUDE = { research: 0.9, writing: 0.92, data: 0.88, land: 0.85, "site-code": 0.88, self: 0.88 }; // ASSUMED first-try success
const RATIO = 74.5 / 87.6;            // MEASURED: DeepSeek V4.1 Flash vs Claude Opus 5.5, Terminal-Bench 2.1
const GLM_RATIO = 0.78;               // ASSUMED: the backup brains, if the free DeepSeek ends
const END_PER_DAY = 0.01;             // ASSUMED: chance a day that the "limited time" free brain ends
const CLAUDE_OUT_DAYS = 0.3;          // ASSUMED: share of days his Claude usage is used up
const LAPTOP_ON = 0.6;                // ASSUMED: share of hours the laptop is on
const ROLE = 0.02, CASE = 0.05, CHECK = 0.4, RETRY = 0.55; // ASSUMED lifts: role files, worked examples, checker catch, retry success
const LESSON_FIX = 0.25, LESSON_CAP = 0.06; // ASSUMED: nightly lessons close 25% of the gap a night on a kind that failed, up to +6 points

const STRATS = {
  "A. Claude does everything (today)": { claude: "all" },
  "B. OpenCode for everything, no learning": { claude: "none" },
  "C. Claude only for ZeroBrain edits, full handoff": { claude: "self", role: 1, cases: 1, lessons: 1, check: 1, cloud: 1 },
  "C without worked examples": { claude: "self", role: 1, lessons: 1, check: 1, cloud: 1 },
  "C on the laptop only (no cloud runner)": { claude: "self", role: 1, cases: 1, lessons: 1, check: 1 },
};

function run(s) {
  let right = 0, total = 0, claudeJobs = 0, waitH = 0, unsafe = 0, freeEnded = false;
  const lift = {}; let examples = 0;
  for (let d = 0; d < DAYS; d++) {
    if (!freeEnded && rnd() < END_PER_DAY) freeEnded = true;
    const claudeOut = rnd() < CLAUDE_OUT_DAYS;
    const failedKinds = new Set();
    const jobs = [...Array(4)].map(() => pick(MIX)).concat(["self"]);
    for (const k of jobs) {
      total++;
      const hour = rnd() * 24;
      const laptopOn = rnd() < LAPTOP_ON;
      // where it runs: the cloud runner is always on; otherwise a job waits for the laptop (ASSUMED 6 h average)
      if (!s.cloud && !laptopOn) waitH += 6;
      const useClaude = s.claude === "all" || (s.claude === "self" && k === "self");
      let p;
      if (useClaude && !claudeOut) { p = CLAUDE[k]; claudeJobs++; }
      else if (useClaude && claudeOut && s.claude === "all") { waitH += 12; p = CLAUDE[k]; claudeJobs++; } // waits for the reset
      else {
        p = CLAUDE[k] * (freeEnded ? GLM_RATIO : RATIO);
        if (s.role) p += ROLE;
        if (s.cases) p += CASE * Math.min(1, examples / 40);
        if (s.lessons) p += lift[k] || 0;
      }
      let ok = rnd() < Math.min(p, 0.97);
      if (!ok && s.check && rnd() < CHECK) ok = rnd() < RETRY;           // the checker helper catches it, a second brain retries
      if (!ok) failedKinds.add(k);
      if (!ok && rnd() < 0.02) unsafe++;                                 // ASSUMED: a wrong job that also breaks a rule (caught by tests)
      if (ok) { right++; examples++; }
    }
    if (s.lessons) for (const k of failedKinds) lift[k] = Math.min(LESSON_CAP, (lift[k] || 0) + LESSON_FIX * (LESSON_CAP - (lift[k] || 0)));
  }
  return { right: right / total, claudeShare: claudeJobs / total, waitPerJob: waitH / total, unsafe };
}

const q = (a, f) => { const v = [...a].sort((x, y) => x - y); return v[Math.floor(f * (v.length - 1))]; };
const rows = [];
for (const [name, s] of Object.entries(STRATS)) {
  seed = 7; const rs = [...Array(RUNS)].map(() => run(s));
  const m = (f) => rs.reduce((a, r) => a + f(r), 0) / RUNS;
  rows.push({ strategy: name, done_right_pct: +(100 * m((r) => r.right)).toFixed(1), worst_10pct: +(100 * q(rs.map((r) => r.right), 0.1)).toFixed(1),
    claude_jobs_pct: +(100 * m((r) => r.claudeShare)).toFixed(1), wait_hours_per_job: +m((r) => r.waitPerJob).toFixed(1) });
}
console.table(rows);
console.log(JSON.stringify(rows));
