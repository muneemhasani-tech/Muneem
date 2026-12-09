// End-to-end local simulation against `wrangler dev -c wrangler.test.toml` (port 8787) and test/mock.mjs (8799).
const W = "http://127.0.0.1:8787", M = "http://127.0.0.1:8799";
let id = 1000, fails = 0;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const msg = (text, from = 42, chat = 42, extra = {}) => ({ update_id: ++id, message: { message_id: id, from: { id: from }, chat: { id: chat, type: "private" }, text, ...extra } });
const hook = (u, secret = "test-webhook-secret") => fetch(`${W}/tg/webhook`, { method: "POST", headers: { "content-type": "application/json", "x-telegram-bot-api-secret-token": secret }, body: JSON.stringify(u) });
const pull = (offset, timeout = 0, key = "test-edge-key") => fetch(`${W}/bot${key}/getUpdates`, { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ offset, timeout }) });
const sent = async () => (await fetch(`${M}/_sent`)).json();
// replies are sent in the background after the webhook returns: collect until `n` arrived, then a short quiet period
const settle = async (n = 1, maxMs = 5000) => {
  let all = [];
  const end = Date.now() + maxMs;
  while (Date.now() < end && all.length < n) { await sleep(100); all = all.concat(await sent()); }
  await sleep(300); all = all.concat(await sent());
  return all;
};
const check = (name, ok, detail = "") => { console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? "  " + detail : ""}`); if (!ok) fails++; };

await sent();
check("wrong webhook secret -> 403", (await hook(msg("hi"), "nope")).status === 403);
check("wrong edge key -> 401", (await pull(0, 0, "nope")).status === 401);
await sleep(5200); // laptop "seen" by the 401? no: rejected before marking; wait out any earlier session

let r = await hook(msg("what is stamp duty?"));
let s = await settle();
check("laptop off: question answered in cloud", r.status === 200 && s.length === 1 && s[0].startsWith("☁️ answer to: what is stamp duty?"), JSON.stringify(s));

await hook(msg("/skill mra-written-posts")); s = await settle();
check("laptop off: command held", s.length === 1 && s[0].includes("Queued for the laptop (1 waiting)"), JSON.stringify(s));

await hook(msg("update the website hero")); s = await settle();
check("laptop off: model says HOLD -> held", s.length === 1 && s[0].includes("(2 waiting)"), JSON.stringify(s));

await fetch(`${M}/_llm/down`);
await hook(msg("tell me a fact")); s = await settle();
check("primary LLM down, no fallback -> held, not lost", s.length === 1 && s[0].includes("(3 waiting)"), JSON.stringify(s));
await fetch(`${M}/_llm/ok`);

await hook(msg("hi", 7, 7)); s = await settle(0, 0); await sleep(1500); s = s.concat(await sent());
check("stranger ignored silently", s.length === 0);

await hook(msg("/status")); s = await settle();
check("/status in cloud mode", s.length === 1 && s[0].includes("cloud mode") && s[0].includes("3 message(s)"), JSON.stringify(s));

const fwd = msg("/code rm -rf", 42, 42, { forward_origin: { type: "user" } });
await hook(fwd); s = await settle();
check("forwarded message not acted on", s.length === 1 && s[0].includes("Forwarded"), JSON.stringify(s));

// laptop comes back: it receives exactly the 3 held updates, in order, Telegram-shaped
let j = await (await pull(0)).json();
const texts = j.result.map((u) => u.message.text);
check("laptop gets held jobs in order", j.ok && JSON.stringify(texts) === JSON.stringify(["/skill mra-written-posts", "update the website hero", "tell me a fact"]), JSON.stringify(texts));
const next = j.result.at(-1).update_id + 1;
j = await (await pull(next)).json();
check("offset acks them (no redelivery)", j.ok && j.result.length === 0);

// laptop online: new messages wait for the laptop, cloud stays silent
await hook(msg("hello laptop")); await sleep(1500); s = await sent();
j = await (await pull(next)).json();
check("laptop on: message queued, cloud silent", s.length === 0 && j.result.length === 1 && j.result[0].message.text === "hello laptop", JSON.stringify(s));

// long-poll wakes up when a message arrives
const p = pull(j.result[0].update_id + 1, 10);
await sleep(1000);
await hook(msg("arrives during poll"));
const t0 = Date.now(); j = await (await p).json();
check("long poll returns the new message", j.result.length === 1 && j.result[0].message.text === "arrives during poll", `${Date.now() - t0}ms`);

// a message re-queued with an id below the laptop's offset (failed cloud reply, Telegram retry) is still delivered
const arrived = j.result[0].update_id; // left unconfirmed on purpose: the sweep scenario below needs it
const low = { ...msg("re-queued below the offset"), update_id: 500 };
await hook(low);
j = await (await pull(arrived)).json();
check("re-queued row below the offset still reaches the laptop", j.result.some((u) => u.update_id === 500), JSON.stringify(j.result.map((u) => u.update_id)));
j = await (await pull(arrived)).json();
check("...and is not handed out twice once confirmed", !j.result.some((u) => u.update_id === 500));

// laptop goes off mid-way with an unacked message: the sweep (cron) answers it
await sleep(6000);
const ff = await fetch(`${W}/__scheduled?cron=*+*+*+*+*`); s = await settle();
check("sweep: laptop left mid-way -> cloud answers stale message", ff.ok && s.length === 1 && s[0].includes("arrives during poll"), JSON.stringify(s));

const h = await (await fetch(`${W}/health`)).json();
check("/health", h.ok === true && h.laptop_online === false, JSON.stringify(h));

console.log(fails ? `\n${fails} FAILED` : "\nALL PASSED");
process.exit(fails ? 1 : 0);
