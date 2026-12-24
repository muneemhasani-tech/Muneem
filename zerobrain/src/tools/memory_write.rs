//! `memory_write`: lets the Fast Brain save a durable fact when the OWNER asks it to remember something.
//! Owner turns only (the broker denies it after untrusted content was read), because stored text is later
//! injected into prompts as trusted memory.

use super::Tool;
use crate::brain::store::MemoryStore;
use crate::llm::ToolSpec;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;

pub struct MemoryWriteTool {
    pub store: Arc<MemoryStore>,
}

#[async_trait]
impl Tool for MemoryWriteTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "memory_write".into(),
            description: "Save one short durable fact the owner asked you to remember (<=500 chars). op=remember needs text (optional name, tags); op=forget needs name.".into(),
            parameters: json!({"type":"object","properties":{
                "op":{"type":"string","enum":["remember","forget"]},
                "text":{"type":"string"},"name":{"type":"string"},"tags":{"type":"array","items":{"type":"string"}},
                "replace":{"type":"boolean","description":"true only after the owner agreed to drop details from an existing fact"}},
                "required":["op"]}),
        }
    }
    async fn call(&self, args: Value) -> Result<String> {
        match args["op"].as_str().unwrap_or("") {
            "remember" => {
                // a rewrite of an existing fact may not silently drop a name, place or number (owner's /remember may)
                if let (Some(name), Some(text)) = (args["name"].as_str(), args["text"].as_str()) {
                    let slug = crate::brain::store::slugify(name);
                    if let Some(old) = self.store.list_facts().into_iter().find(|f| f.slug == slug) {
                        let lost = crate::brain::store::dropped_details(&old.text, text);
                        if !lost.is_empty() && args["replace"].as_bool() != Some(true) {
                            return Ok(format!(
                                "not saved: this would drop {} from the fact '{slug}' (\"{}\"). Keep them in the new text, save it under a new name, or ask the owner whether to replace it (then call again with replace=true).",
                                lost.join(", "),
                                old.text
                            ));
                        }
                    }
                }
                let tags: Vec<String> = args["tags"].as_array().map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect()).unwrap_or_default();
                let slug = self.store.remember(args["name"].as_str(), &tags, args["text"].as_str().ok_or_else(|| anyhow!("text required"))?)?;
                Ok(format!("remembered as '{slug}'"))
            }
            "forget" => {
                let n = args["name"].as_str().ok_or_else(|| anyhow!("name required"))?;
                Ok(if self.store.forget(n)? { format!("forgot '{n}'") } else { format!("no fact '{n}'") })
            }
            other => Err(anyhow!("unknown op '{other}'")),
        }
    }
}
