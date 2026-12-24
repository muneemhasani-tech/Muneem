use super::{path_policy::PathPolicy, truncate, Tool, MAX_OUTPUT};
use crate::llm::ToolSpec;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::io::{Read, Seek, SeekFrom};

pub struct ReadFileTool {
    pub policy: PathPolicy,
}

#[async_trait]
impl Tool for ReadFileTool {
    fn read_only(&self) -> bool {
        true
    }
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "read_file".into(),
            description: "Read a text file (max 8KB per call; use offset to continue). Secrets and files outside the workspace are refused.".into(),
            parameters: json!({"type":"object","properties":{"path":{"type":"string"},"offset":{"type":"integer"}},"required":["path"]}),
        }
    }
    async fn call(&self, args: Value) -> Result<String> {
        let path = args["path"].as_str().ok_or_else(|| anyhow!("path required"))?;
        let canon = self.policy.check(path)?;
        let offset = args["offset"].as_u64().unwrap_or(0);
        let mut f = std::fs::File::open(canon)?;
        f.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0u8; MAX_OUTPUT + 1];
        let n = f.read(&mut buf)?;
        buf.truncate(n);
        Ok(truncate(String::from_utf8_lossy(&buf).into_owned(), MAX_OUTPUT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reads_capped_and_refuses_env() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("big.txt"), "a".repeat(20_000)).unwrap();
        std::fs::write(d.path().join(".env"), "TOKEN=1").unwrap();
        let t = ReadFileTool { policy: PathPolicy::new(vec![d.path().to_path_buf()]) };
        let out = t.call(json!({"path": d.path().join("big.txt")})).await.unwrap();
        assert!(out.len() < MAX_OUTPUT + 50 && out.ends_with("[truncated]"));
        assert!(t.call(json!({"path": d.path().join(".env")})).await.is_err());
        assert!(t.call(json!({})).await.is_err());
    }
}
