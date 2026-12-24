use super::*;
use anyhow::{anyhow, Context};
use serde_json::json;
use std::time::Duration;

pub struct OpenAiCompat {
    http: reqwest::Client,
    base_url: String,
    api_key: String,
    model: String,
    /// HTTP attempts for 429/5xx/timeouts (4 alone; fewer inside a ModelChain, which has other models to try).
    attempts: u32,
}

/// A 429 that means "today's quota for this model is gone" (Gemini names the per-day quota in the body),
/// as opposed to a per-minute limit, which is worth waiting for.
pub fn is_daily_quota_body(body: &str) -> bool {
    body.contains("PerDay")
}

/// `(prompt_tokens, completion_tokens)` from an OpenAI-style `usage` object; None when the provider sends none.
pub fn usage_of(v: &Value) -> Option<(u64, u64)> {
    let u = v.get("usage")?;
    let (i, o) = (u["prompt_tokens"].as_u64(), u["completion_tokens"].as_u64());
    if i.is_none() && o.is_none() {
        return None;
    }
    Some((i.unwrap_or(0), o.unwrap_or(0)))
}

impl OpenAiCompat {
    pub fn new(http: reqwest::Client, base_url: &str, api_key: &str, model: &str) -> Result<Self> {
        Ok(Self {
            http,
            base_url: base_url.trim_end_matches('/').into(),
            api_key: api_key.into(),
            model: model.into(),
            attempts: 4,
        })
    }

    pub fn with_attempts(mut self, n: u32) -> Self {
        self.attempts = n.max(1);
        self
    }

    pub fn model(&self) -> &str {
        &self.model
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
                        .map(|c| {
                            let mut call = json!({"id": c.id, "type": "function", "function": {"name": c.name, "arguments": c.arguments}});
                            if let Some(x) = &c.extra {
                                call["extra_content"] = x.clone();
                            }
                            call
                        })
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
                        extra: c.get("extra_content").filter(|x| !x.is_null()).cloned(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Message {
            role: "assistant".into(),
            content: m["content"].as_str().unwrap_or("").into(),
            tool_calls: calls,
            tool_call_id: None,
            finish: v.pointer("/choices/0/finish_reason").and_then(Value::as_str).map(String::from),
            usage: usage_of(v),
        })
    }
}

#[async_trait]
impl LlmProvider for OpenAiCompat {
    fn last_model(&self) -> Option<String> {
        Some(self.model().to_string())
    }
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        let body = self.build_body(&req);
        let url = format!("{}/chat/completions", self.base_url);
        let mut delay = 2u64;
        let last = self.attempts;
        for attempt in 1..=last {
            let mut rb = self.http.post(&url).timeout(Duration::from_secs(90)).json(&body);
            if !self.api_key.is_empty() {
                rb = rb.bearer_auth(&self.api_key);
            }
            let resp = match rb.send().await {
                Ok(r) => r,
                // timeouts and dropped connections are usually transient (slow thinking models, flaky links)
                Err(e) if attempt < last && (e.is_timeout() || e.is_connect() || e.is_request()) => {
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
            if status.as_u16() == 429 {
                let body = resp.text().await.unwrap_or_default();
                if is_daily_quota_body(&body) {
                    return Err(anyhow::Error::new(super::QuotaExhausted).context(format!("{} quota used up for today", self.model)));
                }
                if attempt == last {
                    return Err(anyhow!("LLM throttled/unavailable ({status}) after retries"));
                }
                let wait = retry_after.unwrap_or(delay).min(30);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                delay *= 2;
                continue;
            }
            if status.is_server_error() {
                if attempt == last {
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
    fn gemini_thought_signature_is_sent_back_with_the_tool_call() {
        let v = json!({"choices":[{"message":{"content":null,"tool_calls":[{"id":"a","type":"function","function":{"name":"shell","arguments":"{}"},"extra_content":{"google":{"thought_signature":"SIG"}}}]}}]});
        let m = OpenAiCompat::parse_response(&v).unwrap();
        let c = OpenAiCompat::new(reqwest::Client::new(), "http://x", "", "m").unwrap();
        let body = c.build_body(&ChatRequest { messages: vec![m], ..Default::default() });
        assert_eq!(body.pointer("/messages/0/tool_calls/0/extra_content/google/thought_signature"), Some(&json!("SIG")));
        // providers that send nothing get nothing extra
        let plain = OpenAiCompat::parse_response(&json!({"choices":[{"message":{"tool_calls":[{"id":"a","function":{"name":"x","arguments":"{}"}}]}}]})).unwrap();
        let body = c.build_body(&ChatRequest { messages: vec![plain], ..Default::default() });
        assert!(body.pointer("/messages/0/tool_calls/0/extra_content").is_none());
    }

    #[test]
    fn only_a_per_day_quota_counts_as_used_up() {
        assert!(is_daily_quota_body(r#"{"error":{"code":429,"details":[{"quotaId":"GenerateRequestsPerDayPerProjectPerModel-FreeTier"}]}}"#));
        assert!(!is_daily_quota_body(r#"{"error":{"code":429,"details":[{"quotaId":"GenerateRequestsPerMinutePerProjectPerModel-FreeTier"}]}}"#));
    }

    #[test]
    fn real_usage_is_read_when_the_provider_sends_it() {
        let v = json!({"choices":[{"message":{"content":"hi"}}],"usage":{"prompt_tokens":120,"completion_tokens":7,"total_tokens":127}});
        assert_eq!(OpenAiCompat::parse_response(&v).unwrap().usage, Some((120, 7)));
        assert_eq!(OpenAiCompat::parse_response(&json!({"choices":[{"message":{"content":"hi"}}]})).unwrap().usage, None);
        assert_eq!(usage_of(&json!({"usage":{}})), None);
    }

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
