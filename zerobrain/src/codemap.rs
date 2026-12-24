//! A code map for Claude Code jobs: CodeGraph (MIT, local, free; the tool Google's SpannerCG is built on).
//! When CODEGRAPH=on and the job's folder has been indexed once (`codegraph init` makes `.codegraph/`), the job
//! gets CodeGraph's MCP server, so Claude Code asks the map for the code it needs instead of searching and reading
//! whole files. Measured on ZeroBrain's own code: 3 to 9 times less text read for the same answer (docs/inhouse/codemap.md).
//! Off by default; a folder without an index runs exactly as before. Nothing is sent anywhere: the map stays in
//! the folder, and telemetry is off on every call.

use anyhow::{anyhow, Result};
use serde_json::json;
use std::path::Path;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub struct CodeMap {
    pub bin: String,
}

/// What the job's system prompt says when the map is there.
pub const MAP_NOTE: &str = "\n\nA code map of this folder is available through the codegraph_explore tool. Ask it first for the code you need \
(name the functions, files or behaviour); it returns the exact current source and the call paths. Read or search files only for what the map does not show.";

impl CodeMap {
    /// CODEGRAPH=on|off (default off), CODEGRAPH_BIN = the codegraph command.
    pub fn from_settings(mode: &str, bin: &str) -> Result<Option<CodeMap>> {
        match mode.trim().to_ascii_lowercase().as_str() {
            "" | "off" | "false" | "0" => Ok(None),
            "on" | "true" | "1" => {
                let bin = bin.trim();
                if bin.is_empty() || bin.contains(char::is_whitespace) {
                    return Err(anyhow!("CODEGRAPH_BIN must be one command with no spaces"));
                }
                Ok(Some(CodeMap { bin: bin.to_string() }))
            }
            other => Err(anyhow!("CODEGRAPH must be on or off, not '{other}'")),
        }
    }

    /// Whether this folder has been indexed (only then is the map offered).
    pub fn indexed(ws: &Path) -> bool {
        ws.join(".codegraph").is_dir()
    }

    /// The `--mcp-config` value: CodeGraph's MCP server for this folder, no file watcher, no telemetry.
    pub fn mcp_config(&self, ws: &Path) -> String {
        json!({"mcpServers": {"codegraph": {"type": "stdio", "command": self.bin,
            "args": ["serve", "--mcp", "--path", ws.display().to_string(), "--no-watch", "--no-telemetry"],
            "env": {"CODEGRAPH_TELEMETRY": "0"}}}})
        .to_string()
    }

    /// The tool list with the map's tool added (the server's own tools only).
    pub fn tools(allowed: &str) -> String {
        if allowed.split(',').any(|t| t.trim() == "mcp__codegraph") { allowed.to_string() } else { format!("{allowed},mcp__codegraph") }
    }

    /// Brings the map up to date with the folder before a job (best effort, at most a minute).
    pub async fn sync(&self, ws: &Path) -> Result<()> {
        let mut cmd = tokio::process::Command::new(&self.bin);
        cmd.arg("sync").arg(ws).env("CODEGRAPH_TELEMETRY", "0").stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).kill_on_drop(true);
        let st = tokio::time::timeout(Duration::from_secs(60), cmd.status()).await
            .map_err(|_| anyhow!("codegraph sync took over a minute"))?
            .map_err(|e| anyhow!("could not start '{}': {e}", self.bin))?;
        if st.success() { Ok(()) } else { Err(anyhow!("codegraph sync failed ({st})")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_unless_turned_on() {
        assert_eq!(CodeMap::from_settings("off", "codegraph").unwrap(), None);
        assert_eq!(CodeMap::from_settings("", "codegraph").unwrap(), None);
        assert_eq!(CodeMap::from_settings("on", "codegraph").unwrap(), Some(CodeMap { bin: "codegraph".into() }));
        assert!(CodeMap::from_settings("maybe", "codegraph").is_err());
        assert!(CodeMap::from_settings("on", "rm -rf /").is_err());
    }

    #[test]
    fn mcp_config_points_at_the_folder_with_no_telemetry() {
        let m = CodeMap { bin: "codegraph".into() };
        let v: serde_json::Value = serde_json::from_str(&m.mcp_config(Path::new("/w/zb"))).unwrap();
        let s = &v["mcpServers"]["codegraph"];
        assert_eq!(s["command"], "codegraph");
        assert_eq!(s["args"], json!(["serve", "--mcp", "--path", "/w/zb", "--no-watch", "--no-telemetry"]));
        assert_eq!(s["env"]["CODEGRAPH_TELEMETRY"], "0");
    }

    #[test]
    fn tools_and_index() {
        assert_eq!(CodeMap::tools("Edit,Write,Bash,Read"), "Edit,Write,Bash,Read,mcp__codegraph");
        assert_eq!(CodeMap::tools("Read,mcp__codegraph"), "Read,mcp__codegraph");
        let d = std::env::temp_dir().join(format!("zb-codemap-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(!CodeMap::indexed(&d));
        std::fs::create_dir_all(d.join(".codegraph")).unwrap();
        assert!(CodeMap::indexed(&d));
        std::fs::remove_dir_all(&d).ok();
    }
}
