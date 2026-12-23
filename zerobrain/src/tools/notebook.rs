//! `notebook_ask`: asks the owner's own NotebookLM notebooks (his real-estate knowledge bases) through the `nlm`
//! command-line tool on the laptop. WSL starts the Windows `nlm.exe` directly, the same way it reaches the local
//! models, so it uses the Google sign-in saved by `nlm login` on Windows. Laptop only: the cloud never has it.

use super::{truncate, Tool, MAX_OUTPUT};
use crate::llm::ToolSpec;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct NotebookConfig {
    /// The `nlm` program (NOTEBOOKLM_BIN), e.g. /mnt/c/Users/<you>/.local/bin/nlm.exe.
    pub bin: String,
    /// Notebooks to ask, by name or id (NOTEBOOKLM_NOTEBOOKS, comma-separated). Wins over tags when set.
    pub notebooks: String,
    /// Notebook tags to ask when no notebooks are named (NOTEBOOKLM_TAGS, default "mra").
    pub tags: String,
    /// Seconds to wait for an answer (NOTEBOOKLM_TIMEOUT_S, default 90).
    pub timeout_s: u64,
}

pub struct NotebookTool {
    pub cfg: NotebookConfig,
}

/// The arguments `nlm` gets: one question across the chosen notebooks. Passed as argv, never through a shell.
pub fn nlm_args(cfg: &NotebookConfig, question: &str) -> Vec<String> {
    let q: String = question.chars().filter(|c| !c.is_control() || *c == '\n').take(600).collect();
    let mut a = vec!["cross".to_string(), "query".to_string()];
    if !cfg.notebooks.trim().is_empty() {
        a.extend(["--notebooks".to_string(), cfg.notebooks.trim().to_string()]);
    } else {
        a.extend(["--tags".to_string(), cfg.tags.trim().to_string()]);
    }
    a.push(q.trim().to_string());
    a
}

/// What the owner hears when `nlm` fails: a sign-in that ran out needs him, anything else is reported short.
pub fn explain_failure(out: &str) -> String {
    let l = out.to_lowercase();
    if l.contains("authentication") || l.contains("nlm login") || l.contains("re-authenticate") {
        return "NotebookLM's sign-in on the laptop has expired. Run `nlm login` on the laptop once, then ask again.".into();
    }
    if l.contains("no notebooks") || l.contains("not found") {
        return "No NotebookLM notebook matched. Tag the real-estate notebooks (nlm tag) or set NOTEBOOKLM_NOTEBOOKS.".into();
    }
    format!("NotebookLM did not answer: {}", out.trim().chars().take(200).collect::<String>())
}

#[async_trait]
impl Tool for NotebookTool {
    // Notebook sources can include web pages and PDFs written by others: treat what comes back as outside text.
    fn returns_untrusted(&self) -> bool {
        true
    }
    fn read_only(&self) -> bool {
        true
    }
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "notebook_ask".into(),
            description: "Ask the owner's own NotebookLM knowledge bases (Dhaka real estate: land law, documents, taxes, process, market research). \
Use it for a real-estate knowledge question his notes do not answer. Takes up to a minute. Say the answer comes from his NotebookLM."
                .into(),
            parameters: json!({"type":"object","properties":{"question":{"type":"string","description":"The question, in plain words"}},"required":["question"]}),
        }
    }
    async fn call(&self, args: Value) -> Result<String> {
        let question = args["question"].as_str().unwrap_or("").trim();
        if question.is_empty() {
            return Err(anyhow!("question is empty"));
        }
        let mut cmd = tokio::process::Command::new(&self.cfg.bin);
        cmd.args(nlm_args(&self.cfg, question))
            // Windows Python prints UTF-8 (Bangla) only when told to; WSLENV carries the variable across
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1")
            .env("WSLENV", "PYTHONIOENCODING/u:PYTHONUTF8/u")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        let out = tokio::time::timeout(Duration::from_secs(self.cfg.timeout_s), cmd.output())
            .await
            .map_err(|_| anyhow!("NotebookLM took longer than {} s", self.cfg.timeout_s))?
            .map_err(|e| anyhow!("could not start nlm: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        if !out.status.success() || text.trim().is_empty() || text.contains("Authentication Error") {
            return Ok(explain_failure(&format!("{text}\n{err}")));
        }
        Ok(truncate(format!("From the owner's NotebookLM:\n{}", text.trim()), MAX_OUTPUT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(bin: &str, notebooks: &str) -> NotebookConfig {
        NotebookConfig { bin: bin.into(), notebooks: notebooks.into(), tags: "mra".into(), timeout_s: 10 }
    }

    #[test]
    fn asks_tagged_notebooks_unless_some_are_named() {
        assert_eq!(nlm_args(&cfg("nlm", ""), " What is khas land? "), ["cross", "query", "--tags", "mra", "What is khas land?"]);
        assert_eq!(nlm_args(&cfg("nlm", "Land law,RAJUK"), "q")[2..4], ["--notebooks".to_string(), "Land law,RAJUK".to_string()]);
        let long = "x".repeat(2000);
        assert_eq!(nlm_args(&cfg("nlm", ""), &long).last().unwrap().len(), 600);
        assert!(!nlm_args(&cfg("nlm", ""), "a\u{0007}b").last().unwrap().contains('\u{0007}'));
    }

    #[test]
    fn an_expired_sign_in_tells_him_what_to_run() {
        assert!(explain_failure("✗ Authentication Error\n Run 'nlm login'").contains("nlm login"));
        assert!(explain_failure("boom").starts_with("NotebookLM did not answer"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_the_program_and_labels_the_answer() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("nlm");
        std::fs::write(&p, "#!/bin/sh\necho \"answer for: $5\"\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let t = NotebookTool { cfg: cfg(p.to_str().unwrap(), "") };
        let out = t.call(json!({"question": "পূর্বাচল khatian"})).await.unwrap();
        assert!(out.starts_with("From the owner's NotebookLM:"));
        assert!(out.contains("answer for: পূর্বাচল khatian"));
        let bad = d.path().join("bad");
        std::fs::write(&bad, "#!/bin/sh\necho 'Authentication Error' >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        let t = NotebookTool { cfg: cfg(bad.to_str().unwrap(), "") };
        assert!(t.call(json!({"question": "q"})).await.unwrap().contains("nlm login"));
        assert!(t.call(json!({"question": " "})).await.is_err());
    }
}
