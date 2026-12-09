use super::*;
use anyhow::{anyhow, Context};
use serde_json::json;
use std::time::Duration;

pub struct OpenAiCompat {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
}

impl OpenAiCompat {
    pub fn new(http: reqwest::Client, base_url: &str, api_key: &str, model: &str) -> Result<Self> {
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').into(),
            api_key: api_key.into(),
            model: model.into(),
        })
    }

    pub fn build_body(&self, req: &ChatRequest) -> Value {
        let messages: Vec<Value> = req
            .messages
            .iter()
            .map(|m| {
                let mut v = json!({"role": m.role, "content": m.content});
                if !m.tool_calls.is_empty() {
                    v["tool_calls"] = m
                        .tool_calls
                        .iter()
                        .map(|c| json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments}}))
                        .collect();
                }
                if let Some(id) = &m.tool_call_id {
                    v["tool_call_id"] = json!(id);
                }
                v
            })
            .collect();
        let mut body = json!({"model": self.model, "messages": messages, "temperature": 0.3});
        if !req.tools.is_empty() {
            body["tools"] = req
                .tools
                .iter()
                .map(|t| json!({"type": "function", "function": {"name": t.name, "description": t.description, "parameters": t.parameters}}))
                .collect();
        }
        if req.json_mode {
            body["response_format"] = json!({"type": "json_object"});
        }
        body
    }

    pub fn parse_response(v: &Value) -> Result<Message> {
        let m = v
            .pointer("/choices/0/message")
            .ok_or_else(|| anyhow!("LLM response has no choices[0].message: {v}"))?;
        let calls = m["tool_calls"]
            .as_array()
            .map(|a| {
                a.iter()
                    .enumerate()
                    .map(|(i, c)| ToolCall {
                        id: c["id"].as_str().map(String::from).unwrap_or_else(|| format!("call_{i}")),
                        name: c.pointer("/function/name").and_then(Value::as_str).unwrap_or("").into(),
                        arguments: match c.pointer("/function/arguments") {
                            Some(Value::String(s)) => s.clone(),
                            Some(other) => other.to_string(),
                            None => "{}".into(),
                        },
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Message {
            role: "assistant".into(),
            content: m["content"].as_str().unwrap_or("").into(),
            tool_calls: calls,
            tool_call_id: None,
        })
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompat {
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        let body = self.build_body(&req);
        let url = format!("{}/chat/completions", self.base_url);
        let mut delay = 2u64;
        for attempt in 1..=4 {
            let mut rb = self.http.post(&url).timeout(Duration::from_secs(90)).json(&body);
            if !self.api_key.is_empty() {
                rb = rb.bearer_auth(&self.api_key);
            }
            let resp = match rb.send().await {
                Ok(r) => r,
                // timeouts and dropped connections are usually transient (slow thinking models, flaky links)
                Err(e) if attempt < 4 && (e.is_timeout() || e.is_connect() || e.is_request()) => {
                    tokio::time::sleep(Duration::from_secs(delay)).await;
                    delay *= 2;
                    continue;
                }
                Err(e) => return Err(anyhow::Error::new(e).context("LLM request failed")),
            };
            let status = resp.status();
            let retry_after = resp.headers().get("retry-after").and_then(|h| h.to_str().ok()).and_then(|s| s.trim().parse::<u64>().ok());
            // 503 + Retry-After is a cold start (llm-router): hand it to the caller instead of waiting here.
            if status.as_u16() == 503 {
                if let Some(secs) = retry_after {
                    return Err(anyhow::Error::new(super::ColdStart { retry_after_secs: secs }));
                }
            }
            if status.as_u16() == 429 || status.is_server_error() {
                if attempt == 4 {
                    return Err(anyhow!("LLM throttled/unavailable ({status}) after retries"));
                }
                let wait = retry_after.unwrap_or(delay).min(30);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                delay *= 2;
                continue;
            }
            let text = resp.text().await?;
            if !status.is_success() {
                return Err(anyhow!("LLM error {status}: {}", text.chars().take(300).collect::<String>()));
            }
            return Self::parse_response(&serde_json::from_str(&text).context("LLM returned non-JSON")?);
        }
        unreachable!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tool_calls_and_text() {
        let v = json!({"choices":[{"message":{"content":null,"tool_calls":[{"id":"a","type":"function","function":{"name":"shell","arguments":"{\"cmd\":\"uptime\"}"}}]}}]});
        let m = OpenAiCompat::parse_response(&v).unwrap();
        assert_eq!(m.tool_calls[0].name, "shell");
        assert_eq!(m.tool_calls[0].arguments, "{\"cmd\":\"uptime\"}");
        let v = json!({"choices":[{"message":{"content":"hi"}}]});
        assert_eq!(OpenAiCompat::parse_response(&v).unwrap().content, "hi");
    }

    #[test]
    fn body_has_tools_and_json_mode() {
        let p = OpenAiCompat::new(reqwest::Client::new(), "http://x/v1/", "k", "m").unwrap();
        let b = p.build_body(&ChatRequest {
            messages: vec![Message::new("user", "yo")],
            tools: vec![ToolSpec { name: "t".into(), description: "d".into(), parameters: json!({"type":"object"}) }],
            json_mode: true,
        });
        assert_eq!(b["tools"][0]["function"]["name"], "t");
        assert_eq!(b["response_format"]["type"], "json_object");
    }
}
