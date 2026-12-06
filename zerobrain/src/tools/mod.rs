pub mod browser;
pub mod email;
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
