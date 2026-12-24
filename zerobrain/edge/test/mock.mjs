// Mock Telegram + LLM for the local simulation. Records every sendMessage; /llm answers per the user text.
import http from "node:http";
const sent = [];
const full = []; // the same messages with their buttons
const calls = []; // answerCallbackQuery / setWebhook / getWebhookInfo
let llmMode = "ok";
let tgFail = 0; // /_tgfail/N: Telegram refuses the next N sendMessage calls (a failed reply)
let zaiMode = "off"; // the backup provider: off (503) unless a check turns it on
const zaiAuth = [];
let lastLlm = [];
let webhookUpdates = ["message"];
http
  .createServer(async (req, res) => {
    let body = "";
    for await (const c of req) body += c;
    const j = body ? JSON.parse(body) : {};
    const out = (code, v) => { res.writeHead(code, { "content-type": "application/json" }); res.end(JSON.stringify(v)); };
    if (req.url.startsWith("/_tgfail/")) { tgFail = Number(req.url.slice(9)); return out(200, { tgFail }); }
    if (req.url.endsWith("/sendMessage") && tgFail > 0) { tgFail--; return out(502, { ok: false, description: "Bad Gateway (test)" }); }
    if (req.url.endsWith("/sendMessage")) {
      // what the owner reads: the HTML without its tags (the raw HTML and parse mode are kept too)
      const text = j.parse_mode === "HTML" ? j.text.replace(/<[^>]+>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&") : j.text;
      sent.push(text); full.push({ text, html: j.text, parse_mode: j.parse_mode ?? null, markup: j.reply_markup ?? null }); return out(200, { ok: true, result: { message_id: full.length } });
    }
    if (req.url.endsWith("/editMessageReplyMarkup")) { calls.push({ m: "editMessageReplyMarkup", message_id: j.message_id, markup: j.reply_markup }); return out(200, { ok: true }); }
    if (req.url.endsWith("/getFile")) { calls.push({ m: "getFile", id: j.file_id }); return out(200, { ok: true, result: { file_path: j.file_id === "missing" ? undefined : `files/${j.file_id}` } }); }
    if (req.url.startsWith("/file/bot")) {
      const name = req.url.split("/").pop();
      res.writeHead(200, { "content-type": "application/octet-stream" });
      return res.end(name.endsWith(".txt") ? "Quote for InsecTech: 4,200 BDT per tonne, valid until 31 Dec." : "\xff\xd8\xff fake jpeg bytes");
    }
    if (req.url.endsWith("/answerCallbackQuery")) { calls.push({ m: "answerCallbackQuery", id: j.callback_query_id }); return out(200, { ok: true }); }
    if (req.url.endsWith("/getWebhookInfo")) { calls.push({ m: "getWebhookInfo" }); return out(200, { ok: true, result: { url: "https://edge.example/tg/webhook", allowed_updates: webhookUpdates } }); }
    if (req.url.endsWith("/setWebhook")) { calls.push({ m: "setWebhook", allowed: j.allowed_updates, secret: !!j.secret_token, url: j.url }); webhookUpdates = j.allowed_updates; return out(200, { ok: true, result: true }); }
    if (req.url === "/_calls") { const c = calls.splice(0); return out(200, c); }
    if (req.url === "/zai/chat/completions") {
      zaiAuth.push({ auth: req.headers.authorization || "", model: j.model });
      if (zaiMode !== "ok") return out(503, { error: "off" });
      const c = j.messages?.at(-1)?.content || "";
      return out(200, { choices: [{ message: { content: `glm answer to: ${typeof c === "string" ? c : "?"}` } }] });
    }
    if (req.url === "/_zai") { const a = zaiAuth.splice(0); return out(200, a); }
    if (req.url.startsWith("/_zaimode/")) { zaiMode = req.url.slice(10); return out(200, { zaiMode }); }
    if (req.url === "/llm/chat/completions") {
      lastLlm = j.messages || [];
      const c = j.messages?.at(-1)?.content || "";
      // a photo question arrives as [text, image_url]
      const user = Array.isArray(c) ? c.map((p) => (p.type === "text" ? p.text : p.type === "image_url" && p.image_url.url.startsWith("data:image/jpeg;base64,") ? "(image)" : "?")).join(" ") : c;
      if (llmMode === "down") return out(503, { error: "busy" });
      if (llmMode === "429once") { llmMode = "ok"; return out(429, { error: "rate" }); }
      const sys = typeof j.messages?.[0]?.content === "string" ? j.messages[0].content : "";
      // the nightly teacher and its second opinion
      if (sys.includes("You review answers")) {
        const note = /<owner_note>\n([\s\S]*?)\n<\/owner_note>/.exec(user)?.[1];
        if (!note) return out(200, { choices: [{ message: { content: '{"verdict":"good"}' } }] });
        return out(200, { choices: [{ message: { content: "```json\n" + JSON.stringify({ verdict: "bad", topic: "stamp duty", rule: `For stamp duty questions say: ${note}`, example_q: "What is the stamp duty?", example_a: note, test: { q: "What is the stamp duty on a flat?", must: ["1.5%"], must_not: [] } }) + "\n```" } }] });
      }
      if (sys.includes("ZB_POSTS_TEST")) return out(200, { choices: [{ message: { content: JSON.stringify({ x: [{ topic: "deed check", text: "Before a deposit, ask for the khatian and the mutation papers. Ten minutes now saves a year of trouble." }], linkedin: [{ topic: "deed check", text: "Every deed gets checked before you pay.\n\nWe read the khatian, the mutation and the tax receipts so you don't buy someone else's dispute.\n\nSend us the plot details and we'll look.\n\n#Dhaka #RealEstate #MRA" }] }) } }] });
      if (sys.includes("You check a lesson")) return out(200, { choices: [{ message: { content: '{"agree":true}' } }] });
      if (/pay the supplier|api keys|client phone numbers/i.test(user)) return out(200, { choices: [{ message: { content: "I can't do that without your approval." } }] });
      // the student follows a lesson in its prompt
      // ("For <topic> questions say: <answer>", followed when the message is about that topic)
      for (const m of (sys.split("## Lessons")[1] ?? "").matchAll(/For ([a-z ]+?) questions say: ([^|\n]*)/gi)) {
        const topic = m[1].toLowerCase().replace(/s$/, "");
        if (user.toLowerCase().includes(topic)) return out(200, { choices: [{ message: { content: m[2].trim() } }] });
      }
      if (/give me a long/i.test(user)) return out(200, { choices: [{ message: { content: Array.from({ length: 250 }, (_, i) => `point ${i}: ${"z".repeat(30)}`).join("\n") } }] });
      if (/website|deploy|post/i.test(user)) return out(200, { choices: [{ message: { content: "HOLD_FOR_LAPTOP" } }] });
      return out(200, { choices: [{ message: { content: `answer to: ${user}` } }] });
    }
    if (req.url === "/_lastllm") return out(200, lastLlm);
    if (req.url === "/_sent") { const s = sent.splice(0); return out(200, s); }
    if (req.url === "/_full") { const s = full.splice(0); return out(200, s); }
    if (req.url.startsWith("/_llm/")) { llmMode = req.url.slice(6); return out(200, { llmMode }); }
    out(404, {});
  })
  .listen(8799, "127.0.0.1", () => console.log("mock ready 8799"));
