// The 30 laptop-only jobs, sent with the laptop off, against `wrangler dev -c wrangler.test.toml` and test/mock.mjs
// (deploy/stress-local.sh starts both). Prints, for each, whether the cloud did it or held it for the laptop.
// Usage: node test/offline30.mjs [--json]
const W = "http://127.0.0.1:8787", M = "http://127.0.0.1:8799";
let id = 50000;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const msg = (text, extra = {}) => ({ update_id: ++id, message: { message_id: id, from: { id: 42 }, chat: { id: 42, type: "private" }, text, ...extra } });
const hook = (u) => fetch(`${W}/tg/webhook`, { method: "POST", headers: { "content-type": "application/json", "x-telegram-bot-api-secret-token": "test-webhook-secret" }, body: JSON.stringify(u) });
const sent = async () => (await fetch(`${M}/_sent`)).json();
export const COMMANDS = [
  ["memory", "/remember rahim-budget: Rahim's budget is 1.5 crore for a Bashundhara flat"],
  ["memory", "/memory"],
  ["memory", "/wrong The registration fee is 1%, not 2%"],
  ["memory", "/ventures"],
  ["memory", "/venture insectech first buyer call is on 5 Jan"],
  ["memory", "/forget rahim-budget"],
  ["memory", "/tidy"],
  ["status", "/usage"],
  ["status", "/syllabus"],
  ["status", "/tasks"],
  ["status", "/jobs"],
  ["content", "give me posts for mra"],
  ["content", "/skills"],
  ["content", "/skill mra-written-posts"],
  ["content", "/skill mra-visual-posts"],
  ["content", "write 3 Instagram captions for a 5 katha Purbachal plot listing"],
  ["content", "/skill mra-weekly-manager"],
  ["content", "/skill mra-property-scout 3 bed flats under 1.2 crore in Bashundhara"],
  ["website", "update the website hero text to Every deed checked"],
  ["meetings", "/meetings"],
  ["meetings", "/recording"],
  ["code", "/code add a rates button to the property menu"],
  ["code", "/approve TASK-20261223-000000"],
  ["jobs", "every Monday 9 AM send me a summary of new leads"],
  ["tools", "check my email for anything from Rahim"],
  ["tools", "what does my NotebookLM say about khas land?"],
  ["tools", "read the file quotes.xlsx on my laptop"],
  ["control", "/stop"],
  ["control", "/resume"],
  ["plan", "plan three site visits in Bashundhara next week"],
];
export const MIRROR = {
  at: Date.now() - 20 * 60_000,
  texts: {
    "/usage": "Usage today\n\nClaude: 12% of the 5-hour limit\nGemini: 41 of 1,500 free calls",
    "/syllabus": "Claude Code syllabus\n\nDay 9 of 30: subagents. Next lesson tonight at 9 PM.",
    "/tasks": "Open tasks\n\n1. Call Rahim about the Bashundhara flat\n2. REHAB fair stall payment",
    "/jobs": "No jobs running. Last: #41 website copy, done 3:10 PM.",
    "/skills": "Skills\n\n• mra-written-posts: daily posts for X, Threads, LinkedIn\n• mra-visual-posts\n• mra-weekly-manager\n• mra-property-scout",
    "/meetings": "Recent meetings\n\n1. REHAB stall call, 22 Dec, 18 min, 3 action items",
    "/recording": "Not recording. Send /record to start.",
  },
  posts: {
    skill: "mra-written-posts", brand: "MRA",
    platforms: [
      { key: "x", label: "X", count: 1, max_chars: 280, shape: "x", no_hashtags: true },
      { key: "linkedin", label: "LinkedIn", count: 1, max_chars: 3000, shape: "linkedin", no_hashtags: false },
    ],
    banned: ["leverage"], hedges: ["might"], allowed_phrases: [], disclaimer: null, cta_required: [], repeat_threshold: 0.6,
    messages: [{ role: "system", content: "ZB_POSTS_TEST You write MRA posts." }, { role: "user", content: "Write today's posts as JSON." }],
    sources: "MRA checks every deed before a client pays.", recent: [], last_batch: null,
  },
};
const held = (t) => /Queued for the laptop|needs the laptop|waiting for the laptop|when the laptop is (on|back)/i.test(t);
if (import.meta.url === `file://${process.argv[1]}`) {
  await sent();
  // what the laptop last sent the cloud before it went off (src/brain/mirror.rs); --no-mirror shows the old behaviour
  if (!process.argv.includes("--no-mirror")) await fetch(`${W}/edge/mirror`, { method: "POST", headers: { "content-type": "application/json", "x-edge-key": "test-edge-key" }, body: JSON.stringify(MIRROR) });
  await sleep(6500); // LAPTOP_TIMEOUT_S in wrangler.test.toml: the laptop counts as off
  const rows = [];
  for (const [area, text] of COMMANDS) {
    await hook(msg(text));
    let got = [];
    const end = Date.now() + 8000;
    while (Date.now() < end) { await sleep(250); got = got.concat(await sent()); if (got.length && Date.now() > end - 6000) break; }
    await sleep(400); got = got.concat(await sent());
    const reply = got.join(" | ");
    rows.push({ area, text, result: !got.length ? "no reply" : held(reply) ? "held for laptop" : "done in cloud", reply: reply.slice(0, 140) });
  }
  if (process.argv.includes("--json")) console.log(JSON.stringify(rows, null, 1));
  else for (const r of rows) console.log(`${r.result.padEnd(16)} ${r.area.padEnd(9)} ${r.text.slice(0, 60).padEnd(60)} → ${r.reply.replace(/\n/g, " ").slice(0, 90)}`);
  const n = rows.filter((r) => r.result === "done in cloud").length;
  console.log(`\n${n} of ${rows.length} done in the cloud`);
}
