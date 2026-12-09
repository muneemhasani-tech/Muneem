// Mock Telegram + LLM for the local simulation. Records every sendMessage; /llm answers per the user text.
import http from "node:http";
const sent = [];
let llmMode = "ok";
http
  .createServer(async (req, res) => {
    let body = "";
    for await (const c of req) body += c;
    const j = body ? JSON.parse(body) : {};
    const out = (code, v) => { res.writeHead(code, { "content-type": "application/json" }); res.end(JSON.stringify(v)); };
    if (req.url.endsWith("/sendMessage")) { sent.push(j.text); return out(200, { ok: true }); }
    if (req.url === "/llm/chat/completions") {
      const user = j.messages?.[1]?.content || "";
      if (llmMode === "down") return out(503, { error: "busy" });
      if (/website|deploy|post/i.test(user)) return out(200, { choices: [{ message: { content: "HOLD_FOR_LAPTOP" } }] });
      return out(200, { choices: [{ message: { content: `answer to: ${user}` } }] });
    }
    if (req.url === "/_sent") { const s = sent.splice(0); return out(200, s); }
    if (req.url.startsWith("/_llm/")) { llmMode = req.url.slice(6); return out(200, { llmMode }); }
    out(404, {});
  })
  .listen(8799, "127.0.0.1", () => console.log("mock ready 8799"));
