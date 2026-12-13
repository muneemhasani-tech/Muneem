// Mock Telegram + LLM for the local simulation. Records every sendMessage; /llm answers per the user text.
import http from "node:http";
const sent = [];
const calls = []; // answerCallbackQuery / setWebhook / getWebhookInfo
let llmMode = "ok";
let lastLlm = [];
let webhookUpdates = ["message"];
http
  .createServer(async (req, res) => {
    let body = "";
    for await (const c of req) body += c;
    const j = body ? JSON.parse(body) : {};
    const out = (code, v) => { res.writeHead(code, { "content-type": "application/json" }); res.end(JSON.stringify(v)); };
    if (req.url.endsWith("/sendMessage")) { sent.push(j.text); return out(200, { ok: true }); }
    if (req.url.endsWith("/answerCallbackQuery")) { calls.push({ m: "answerCallbackQuery", id: j.callback_query_id }); return out(200, { ok: true }); }
    if (req.url.endsWith("/getWebhookInfo")) { calls.push({ m: "getWebhookInfo" }); return out(200, { ok: true, result: { url: "https://edge.example/tg/webhook", allowed_updates: webhookUpdates } }); }
    if (req.url.endsWith("/setWebhook")) { calls.push({ m: "setWebhook", allowed: j.allowed_updates, secret: !!j.secret_token, url: j.url }); webhookUpdates = j.allowed_updates; return out(200, { ok: true, result: true }); }
    if (req.url === "/_calls") { const c = calls.splice(0); return out(200, c); }
    if (req.url === "/llm/chat/completions") {
      lastLlm = j.messages || [];
      const user = j.messages?.at(-1)?.content || "";
      if (llmMode === "down") return out(503, { error: "busy" });
      if (llmMode === "429once") { llmMode = "ok"; return out(429, { error: "rate" }); }
      if (/give me a long/i.test(user)) return out(200, { choices: [{ message: { content: Array.from({ length: 250 }, (_, i) => `point ${i}: ${"z".repeat(30)}`).join("\n") } }] });
      if (/website|deploy|post/i.test(user)) return out(200, { choices: [{ message: { content: "HOLD_FOR_LAPTOP" } }] });
      return out(200, { choices: [{ message: { content: `answer to: ${user}` } }] });
    }
    if (req.url === "/_lastllm") return out(200, lastLlm);
    if (req.url === "/_sent") { const s = sent.splice(0); return out(200, s); }
    if (req.url.startsWith("/_llm/")) { llmMode = req.url.slice(6); return out(200, { llmMode }); }
    out(404, {});
  })
  .listen(8799, "127.0.0.1", () => console.log("mock ready 8799"));
