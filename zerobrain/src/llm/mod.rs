pub mod chain;
pub mod openai_compat;

use anyhow::Result;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// Raw JSON string, as returned by the model.
    pub arguments: String,
    /// Provider data that must be sent back unchanged with this call (Gemini's `extra_content`, which
    /// carries the thought signature: without it the follow-up request is rejected with HTTP 400).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default)]
pub struct Message {
    pub role: String, // system | user | assistant | tool
    pub content: String,
    pub tool_calls: Vec<ToolCall>,
    pub tool_call_id: Option<String>,
    /// Why the model stopped ("stop", "length", "tool_calls"), when the provider says. Never sent back.
    pub finish: Option<String>,
    /// Real token counts (prompt, completion) from the provider's `usage`, when it sends them. Never sent back;
    /// the engine ledger uses them instead of the chars/4 estimate.
    pub usage: Option<(u64, u64)>,
}

impl Message {
    pub fn new(role: &str, content: &str) -> Message {
        Message { role: role.into(), content: content.into(), ..Default::default() }
    }
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value, // JSON schema
}

#[derive(Debug, Clone, Default)]
pub struct ChatRequest {
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub json_mode: bool,
}

/// Swap point for the Fast Brain's model. One implementation: any OpenAI-compatible endpoint.
#[async_trait]
pub trait LlmProvider: Send + Sync {
    async fn chat(&self, req: ChatRequest) -> Result<Message>;
    /// The model that produced the last successful answer, when known (for the call log).
    fn last_model(&self) -> Option<String> {
        None
    }
}

/// The model endpoint answered `503` with `Retry-After` (llm-router: the laptop model is loading).
/// Returned as-is (no silent retries) so the Telegram handler can tell the owner and retry once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColdStart {
    pub retry_after_secs: u64,
}

impl std::fmt::Display for ColdStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "model is loading; retry after {} s", self.retry_after_secs)
    }
}

impl std::error::Error for ColdStart {}

/// The model's daily free quota is used up (Gemini 429 with a per-day quota id). Retrying the same model is
/// pointless until it resets, so the client returns at once and a `ModelChain` moves on to its next model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaExhausted;

impl std::fmt::Display for QuotaExhausted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "daily model quota used up")
    }
}

impl std::error::Error for QuotaExhausted {}

pub fn is_quota_exhausted(e: &anyhow::Error) -> bool {
    e.chain().any(|c| c.downcast_ref::<QuotaExhausted>().is_some())
}

/// `Some(seconds)` if this error (or anything it wraps) is a cold start.
pub fn cold_start_of(e: &anyhow::Error) -> Option<u64> {
    e.chain().find_map(|c| c.downcast_ref::<ColdStart>()).map(|c| c.retry_after_secs)
}

/// One plain sentence for a model failure, saying what happened and what helps. The raw error (with the
/// provider's reply in it) is for the log only. Unknown failures get a general sentence, never the raw text.
pub fn plain_error(e: &anyhow::Error) -> String {
    if is_quota_exhausted(e) {
        return "The AI service's free limit for today is used up, and the backup didn't answer either. It resets within a day.".into();
    }
    let t = format!("{e:#}").to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    if has(&["401", "403", "invalid api key", "api key not valid", "invalid_api_key", "unauthorized", "permission denied", "incorrect api key"]) {
        "The AI service refused my key. Check the API key in the bot's settings (.env).".into()
    } else if has(&["insufficient_quota", "exceeded your current quota", "insufficient balance", "payment required", "402", "credit"]) {
        "The AI service says the account is out of credits or quota.".into()
    } else if has(&["500 ", "502 ", "503 ", "504 ", "(500", "(502", "(503", "(504", "overloaded", "server error"]) {
        "The AI service had a problem on its side. Try again in a minute.".into()
    } else if has(&["429", "throttled", "rate limit", "too many requests", "resource_exhausted"]) {
        "The AI service is busy or rate limited right now. Try again in a minute.".into()
    } else if has(&["timed out", "timeout", "deadline"]) {
        "The AI service took too long to answer. Try again, or ask something shorter.".into()
    } else if has(&["connection refused", "dns error", "failed to lookup", "error trying to connect", "error sending request", "connect error", "network is unreachable", "no route to host"]) {
        "I can't reach the AI service right now (no internet, or the service is down).".into()
    } else if has(&["404", "model_not_found", "not a valid model", "does not exist", "unknown model", "no such model", "name no model"]) {
        "The AI service doesn't know the model name in the bot's settings (LLM_MODEL).".into()
    } else if has(&["non-json", "no choices", "expected value", "eof while parsing"]) {
        "The AI service sent back an answer I couldn't read. Try again.".into()
    } else {
        "Something went wrong talking to the AI service.".into()
    }
}

#[cfg(test)]
mod plain_error_tests {
    use super::*;
    use anyhow::anyhow;

    #[test]
    fn known_failures_become_plain_sentences_without_the_raw_reply() {
        let cases = [
            (anyhow!("LLM error 401 Unauthorized: {{\"error\":{{\"message\":\"API key not valid. sk-abc\"}}}}"), "key"),
            (anyhow!("LLM throttled/unavailable (429 Too Many Requests) after retries"), "rate limited"),
            (anyhow!("LLM throttled/unavailable (503 Service Unavailable) after retries"), "on its side"),
            (anyhow!("LLM error 404 Not Found: model gemini-9 does not exist"), "model name"),
            (anyhow!("error sending request for url (https://x): connection refused").context("LLM request failed"), "can't reach"),
            (anyhow!("operation timed out").context("LLM request failed"), "too long"),
            (anyhow::Error::new(QuotaExhausted).context("gemini quota used up for today"), "free limit"),
            (anyhow!("something odd"), "Something went wrong"),
        ];
        for (e, want) in cases {
            let p = plain_error(&e);
            assert!(p.contains(want), "{e:#} -> {p}");
            assert!(!p.contains("sk-abc") && !p.contains('{'), "raw text leaked: {p}");
        }
    }
}
