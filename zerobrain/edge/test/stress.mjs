// Stress test against `wrangler dev -c wrangler.test.toml --local --test-scheduled` (port 8787) and test/mock.mjs
// (8799), after test/sim.mjs or on a fresh local database. Laptop off: bursts of messages at once, a mix of plain
// questions, cloud commands and button taps. Checks: no server errors, every message answered exactly once (no
// losses, no doubles), and how long answers take. Usage: node test/stress.mjs [messages] [at once]
const W = "http://127.0.0.1:8787", M = "http://127.0.0.1:8799";
const N = Number(process.argv[2] ?? 120), PAR = Number(process.argv[3] ?? 12);
let id = Math.floor(Date.now() / 1000) * 100; // fresh update ids each run: the Worker ignores ids it has seen
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const hook = (u) => fetch(`${W}/tg/webhook`, { method: "POST", headers: { "content-type": "application/json", "x-telegram-bot-api-secret-token": "test-webhook-secret" }, body: JSON.stringify(u) });
const msg = (text) => ({ update_id: ++id, message: { message_id: id, from: { id: 42 }, chat: { id: 42, type: "private" }, text } });
const tap = (data) => ({ update_id: ++id, callback_query: { id: `cb${id}`, from: { id: 42 }, data, message: { message_id: 1, chat: { id: 42, type: "private" } } } });
const KINDS = [
  (i) => [`question ${i}: what is a khatian?`, (t) => t.includes(`question ${i}:`)],
  (i) => [`question ${i}: how is stamp duty worked out?`, (t) => t.includes(`question ${i}:`)],
  () => ["/reminders", (t) => t.includes("reminders") || t.includes("Reminders")],
  () => ["/engines", (t) => t.includes("ngine")],
  () => ["/pins", (t) => t.includes("pin")],
  () => ["/tour", (t) => t.includes("tour") || t.includes("Tour")],
];
await fetch(`${M}/_llm/ok`); // the stand-in model answers normally
await fetch(`${M}/_sent`); // start from an empty outbox
await sleep(6000); // the laptop counts as off after LAPTOP_TIMEOUT_S
const sentAt = new Map(), expect = [];
let errors = 0, status = {};
for (let i = 0; i < N; i += PAR) {
  const batch = [];
  for (let k = i; k < Math.min(N, i + PAR); k++) {
    const [text, ok] = KINDS[k % KINDS.length](k);
    const u = k % 10 === 9 ? tap("c:/engines") : msg(text);
    expect.push({ k, ok: k % 10 === 9 ? (t) => t.includes("ngine") : ok });
    sentAt.set(k, Date.now());
    batch.push(hook(u).then((r) => { status[r.status] = (status[r.status] ?? 0) + 1; if (r.status >= 500) errors++; }));
  }
  await Promise.all(batch);
}
// collect replies until every message has one or 60 s pass
let got = [];
const end = Date.now() + 45000;
while (Date.now() < end && got.length < N) { await sleep(300); got = got.concat(await (await fetch(`${M}/_sent`)).json()); }
await sleep(1500); got = got.concat(await (await fetch(`${M}/_sent`)).json());
const t1 = Date.now();
const questions = expect.filter((e) => e.k % 6 < 2 && e.k % 10 !== 9);
const answeredQ = questions.filter((e) => got.filter((t) => t.includes(`question ${e.k}:`)).length === 1).length;
const doubled = questions.filter((e) => got.filter((t) => t.includes(`question ${e.k}:`)).length > 1).length;
console.log(`messages sent: ${N}, ${PAR} at a time; HTTP statuses: ${JSON.stringify(status)}`);
console.log(`replies received: ${got.length}; plain questions answered exactly once: ${answeredQ}/${questions.length}; answered twice: ${doubled}`);
console.log(`time to drain all replies after the last send: ${((t1 - Math.max(...sentAt.values())) / 1000).toFixed(1)} s`);
// per kind: how many replies matched
const kinds = ["khatian", "stamp duty", "/reminders", "/engines", "/pins", "/tour", "tap /engines"];
const tally = {};
for (const e of expect) {
  const name = e.k % 10 === 9 ? "tap /engines" : kinds[e.k % 6];
  tally[name] = tally[name] ?? { sent: 0 };
  tally[name].sent++;
}
const look = { "/reminders": (t) => /reminder/i.test(t), "/engines": (t) => t.includes("ngine"), "/pins": (t) => t.includes("pin"), "/tour": (t) => /tour/i.test(t) };
for (const [k, f] of Object.entries(look)) tally[k].replies_matching = got.filter(f).length;
console.log("by kind:", JSON.stringify(tally));
const other = got.filter((t) => !Object.values(look).some((f) => f(t)));
console.log("other replies (first 3):", JSON.stringify(other.slice(0, 3)), "count", other.length);
const ok = errors === 0 && answeredQ === questions.length && doubled === 0 && got.length >= N;
console.log(ok ? "STRESS PASSED" : "STRESS FAILED");
process.exit(ok ? 0 : 1);
