//! `memory_recall`: the Fast Brain loads only a small memory preload and looks up older facts and past events
//! here when the preload does not have what it needs (recall on demand, as in Duet's open-source agent).
//! Read-only. Owner turns only, so text from an email or page cannot make it pull private memory into a reply.

use super::Tool;
use crate::brain::store::MemoryStore;
use crate::llm::ToolSpec;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;

/// Most memory one lookup may return (tokens, chars/4).
pub const RECALL_TOKENS: usize = 700;

pub struct MemoryRecallTool {
    pub store: Arc<MemoryStore>,
}

#[async_trait]
impl Tool for MemoryRecallTool {
    fn read_only(&self) -> bool {
        true
    }
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "memory_recall".into(),
            description: "Look up older remembered facts and past events when the context you were given does not have what you need. Give a few specific words (names, places, topics). Read-only.".into(),
            parameters: json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}),
        }
    }
    async fn call(&self, args: Value) -> Result<String> {
        let q = args["query"].as_str().map(str::trim).filter(|q| !q.is_empty()).ok_or_else(|| anyhow!("query required"))?;
        let hits = self.store.retrieve_at(chrono::Utc::now(), q, 8, RECALL_TOKENS);
        Ok(if hits.is_empty() { format!("nothing remembered about '{q}'") } else { hits.join("\n") })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn finds_a_fact_that_is_not_in_the_preload_and_stays_bounded() {
        let d = tempfile::tempdir().unwrap();
        let store = Arc::new(MemoryStore::open(d.path(), 0, vec![]));
        store.remember(Some("dana-discount"), &["mra".into()], "Dana's contract has a 5% discount until March.").unwrap();
        for i in 0..200 {
            store.remember(Some(&format!("filler-{i}")), &[], &format!("Unrelated note number {i} about something else entirely, with padding text.")).unwrap();
        }
        let t = MemoryRecallTool { store };
        let out = t.call(json!({"query":"Dana contract discount"})).await.unwrap();
        assert!(out.contains("5% discount"), "{out}");
        assert!(out.len() / 4 <= RECALL_TOKENS + 50, "recall must stay within its budget");
        assert!(t.call(json!({"query":"  "})).await.is_err());
        let none = t.call(json!({"query":"zebra photography"})).await.unwrap();
        assert!(none.starts_with("nothing remembered") || !none.contains("Dana"));
    }
}
