pub mod browser;
pub mod computer;
pub mod email;
pub mod email_read;
pub mod path_policy;
pub mod read_file;
pub mod schedule_job;
pub mod shell;
pub mod status;

use crate::llm::ToolSpec;
use anyhow::Result;
use async_trait::async_trait;
use serde_json::Value;

/// A capability the Fast Brain may call. Swap/extend by implementing this trait.
#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;
    async fn call(&self, args: Value) -> Result<String>;
    /// True if the output carries attacker-controlled text (web pages, email). After such a tool runs, the rest
    /// of the turn is treated as untrusted by the broker, so injected instructions cannot reach owner-level tools.
    fn returns_untrusted(&self) -> bool {
        false
    }
}

pub const MAX_OUTPUT: usize = 8 * 1024;

pub fn truncate(mut s: String, max: usize) -> String {
    if s.len() > max {
        let mut cut = max;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str("\n…[truncated]");
    }
    s
}
