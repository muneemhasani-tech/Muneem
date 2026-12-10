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
