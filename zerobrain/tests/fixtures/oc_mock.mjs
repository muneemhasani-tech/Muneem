// A pretend OpenAI-compatible brain for the OpenCode sandbox test (tests/opencode_live.rs).
// PORT: where to listen. FAIL=429: answer every call "rate limit". Otherwise: the first call writes hello.txt
// with OpenCode's write tool, the next one says it is done. Each request is logged to stderr.
import http from "node:http";
const port = Number(process.env.PORT || 8791);
http.createServer((req, res) => {
  let body = "";
  req.on("data", d => (body += d));
  req.on("end", () => {
    const j = body ? JSON.parse(body) : {};
    console.error(JSON.stringify({ url: req.url, model: j.model, auth: (req.headers.authorization || "").slice(0, 12), tools: (j.tools || []).map(t => t.function?.name), system: (j.messages || []).filter(m => m.role === "system").map(m => String(m.content).slice(0, 4000)).join("\n") }));
    if (process.env.FAIL === "429") {
      res.writeHead(429, { "content-type": "application/json" });
      return res.end(JSON.stringify({ error: { message: "rate limit" } }));
    }
    const done = (j.messages || []).some(m => m.role === "tool");
    res.writeHead(200, { "content-type": "text/event-stream" });
    const send = o => res.write("data: " + JSON.stringify(o) + "\n\n");
    const base = { id: "c", object: "chat.completion.chunk", created: 1, model: j.model };
    if (!done) {
      const args = JSON.stringify({ filePath: process.env.WS + "/hello.txt", content: "hi from the pretend brain\n" });
      send({ ...base, choices: [{ index: 0, delta: { role: "assistant", tool_calls: [{ index: 0, id: "call1", type: "function", function: { name: "write", arguments: args } }] }, finish_reason: null }] });
      send({ ...base, choices: [{ index: 0, delta: {}, finish_reason: "tool_calls" }], usage: { prompt_tokens: 100, completion_tokens: 10, total_tokens: 110 } });
    } else {
      send({ ...base, choices: [{ index: 0, delta: { role: "assistant", content: "Done: wrote hello.txt." }, finish_reason: null }] });
      send({ ...base, choices: [{ index: 0, delta: {}, finish_reason: "stop" }], usage: { prompt_tokens: 120, completion_tokens: 5, total_tokens: 125 } });
    }
    res.write("data: [DONE]\n\n");
    res.end();
  });
}).listen(port, "127.0.0.1", () => console.error("listening " + port));
