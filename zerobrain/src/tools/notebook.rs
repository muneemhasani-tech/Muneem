//! `notebook_ask`: asks the owner's own NotebookLM notebooks (his real-estate knowledge bases) through the `nlm`
//! command-line tool on the laptop. WSL starts the Windows `nlm.exe` directly, the same way it reaches the local
//! models, so it uses the Google sign-in saved by `nlm login` on Windows. Laptop only: the cloud never has it.
//!
//! Facts only (the owner's rule): each notebook is told to answer with what its sources state, with citations, and
//! nothing else. In code, an answer is kept only when NotebookLM returns the source passage it quotes and the answer
//! does not say the sources lack it; offers and suggestions are cut; the quoted passage goes along so it can be checked.

use super::{truncate, Tool, MAX_OUTPUT};
use crate::llm::ToolSpec;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use futures::stream::{self, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Clone, Debug)]
pub struct NotebookConfig {
    /// The `nlm` program (NOTEBOOKLM_BIN), e.g. /mnt/c/Users/<you>/.local/bin/nlm.exe.
    pub bin: String,
    /// Notebooks to ask (NOTEBOOKLM_NOTEBOOKS): comma-separated `Label=notebook-id` or bare ids. Wins over tags.
    pub notebooks: String,
    /// Notebook tags to ask when no notebooks are named (NOTEBOOKLM_TAGS, default "mra-facts").
    pub tags: String,
    /// Seconds to wait for all answers (NOTEBOOKLM_TIMEOUT_S, default 150).
    pub timeout_s: u64,
    /// Where answers a quoted source backed are kept for the nightly fold into the fact notes (src/kb.rs);
    /// `None` keeps nothing.
    pub inbox: Option<std::path::PathBuf>,
}

pub struct NotebookTool {
    pub cfg: NotebookConfig,
}

/// What every notebook is told before the question.
pub const FACTS_ONLY: &str = "Answer ONLY with facts, figures, rules, fees, dates or names that are written in the sources, \
each with its citation. No opinions, ideas, advice, estimates, projections or offers of more help. \
If the sources do not state the answer, reply exactly: NOT IN SOURCES. Question: ";

/// Notebooks asked at once (each is a Windows process).
const PARALLEL: usize = 4;

/// One line: a Windows program started from WSL gets nothing at all when an argument holds a line break.
fn clean_question(question: &str) -> String {
    let flat: String = question.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    flat.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(600).collect()
}

/// `Label=id,id2` → [(label, id)]; a bare id is its own label.
pub fn parse_notebooks(s: &str) -> Vec<(String, String)> {
    s.split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(|x| match x.split_once('=') {
            Some((l, id)) => (l.trim().to_string(), id.trim().to_string()),
            None => (x.to_string(), x.to_string()),
        })
        .filter(|(_, id)| !id.is_empty())
        .collect()
}

/// One notebook, JSON out, a fresh chat so earlier questions do not colour the answer. Argv only, never a shell.
pub fn query_args(id: &str, question: &str, timeout_s: u64) -> Vec<String> {
    vec![
        "notebook".into(),
        "query".into(),
        id.into(),
        format!("{FACTS_ONLY}{}", clean_question(question)),
        "--json".into(),
        "--new-conversation".into(),
        "--timeout".into(),
        timeout_s.saturating_sub(10).max(20).to_string(),
    ]
}

/// The tag route (no notebooks named): one cross-notebook question. Its text output carries no quotes to check.
pub fn nlm_args(cfg: &NotebookConfig, question: &str) -> Vec<String> {
    vec![
        "cross".into(),
        "query".into(),
        "--tags".into(),
        cfg.tags.trim().to_string(),
        format!("{FACTS_ONLY}{}", clean_question(question)),
    ]
}

fn says_not_in_sources(answer: &str) -> bool {
    let l = answer.to_lowercase();
    // the whole answer is "NOT IN SOURCES" (with markup or a full stop); a single section saying so is not
    let bare: String = l.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    if bare.split_whitespace().collect::<Vec<_>>().join(" ") == "not in sources" {
        return true;
    }
    let first: String = l.split(['.', '\n']).find(|s| !s.trim().is_empty()).unwrap_or("").to_string();
    ["do not specify", "does not specify", "do not mention", "does not mention", "do not state", "does not state",
     "do not contain", "does not contain", "do not provide", "does not provide", "not mentioned", "no information"]
        .iter()
        .any(|p| first.contains(p))
}

/// Lines that only say a part is missing ("Time limits: NOT IN SOURCES") are dropped; the sourced parts stay.
fn drop_missing_lines(answer: &str) -> String {
    answer.lines().filter(|l| !l.to_lowercase().contains("not in sources")).collect::<Vec<_>>().join("\n")
}

/// Cut offers and suggestions ("Want me to…", "I can also…"): only what the sources say stays.
fn strip_offers(answer: &str) -> String {
    const OFFERS: [&str; 9] = ["want me", "would you like", "i can also", "i can help", "if you'd like", "if you would like",
        "let me know", "shall i", "do you want"];
    answer
        .split("\n\n")
        .filter(|p| {
            let t = p.to_lowercase();
            !OFFERS.iter().any(|o| t.contains(o))
        })
        .collect::<Vec<_>>()
        .join("\n\n")
        .trim()
        .to_string()
}

/// One notebook's JSON answer → the sourced part with its quotes, or None when nothing in it is backed by a source.
pub fn facts_from(label: &str, raw: &str) -> Option<String> {
    let start = raw.find('{')?;
    let v: Value = serde_json::from_str(raw[start..].trim()).ok()?;
    let answer = v["answer"].as_str().unwrap_or("").trim();
    if answer.is_empty() || says_not_in_sources(answer) {
        return None;
    }
    let quotes: Vec<String> = v["references"]
        .as_array()
        .map(|r| {
            r.iter()
                .filter_map(|x| x["cited_text"].as_str())
                .map(|q| q.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|q| q.chars().count() >= 15)
                .collect()
        })
        .unwrap_or_default();
    if quotes.is_empty() {
        return None; // no passage to check it against: not a verifiable fact
    }
    let body = strip_offers(&drop_missing_lines(answer));
    if body.is_empty() {
        return None;
    }
    let mut out = format!("[{label}]\n{body}\nSource text:");
    let mut seen: Vec<&String> = Vec::new();
    for q in &quotes {
        if seen.contains(&q) || seen.len() >= 3 {
            continue;
        }
        seen.push(q);
        out.push_str(&format!("\n  \"{}\"", q.chars().take(350).collect::<String>()));
    }
    Some(out)
}

/// What the owner hears when `nlm` fails: a sign-in that ran out needs him, anything else is reported short.
pub fn explain_failure(out: &str) -> String {
    let l = out.to_lowercase();
    if l.contains("authentication") || l.contains("nlm login") || l.contains("re-authenticate") || l.contains("credentials have expired") {
        return "NotebookLM's sign-in on the laptop has expired. Run `nlm login` on the laptop once, then ask again.".into();
    }
    if l.contains("no notebooks") || l.contains("not found") {
        return "No NotebookLM notebook matched. Check NOTEBOOKLM_NOTEBOOKS (notebook ids) on the laptop.".into();
    }
    format!("NotebookLM did not answer: {}", out.trim().chars().take(200).collect::<String>())
}

impl NotebookTool {
    fn command(&self, args: Vec<String>) -> tokio::process::Command {
        let mut cmd = tokio::process::Command::new(&self.cfg.bin);
        cmd.args(args)
            // Windows Python prints UTF-8 (Bangla) only when told to; WSLENV carries the variable across
            .env("PYTHONIOENCODING", "utf-8")
            .env("PYTHONUTF8", "1")
            .env("WSLENV", "PYTHONIOENCODING/u:PYTHONUTF8/u")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(true);
        cmd
    }

    async fn ask_notebooks(&self, books: Vec<(String, String)>, question: &str) -> String {
        let t = self.cfg.timeout_s;
        let results: Vec<(String, Result<std::process::Output, String>)> = stream::iter(books)
            .map(|(label, id)| {
                let mut cmd = self.command(query_args(&id, question, t));
                async move {
                    let r = match tokio::time::timeout(Duration::from_secs(t), cmd.output()).await {
                        Ok(Ok(o)) => Ok(o),
                        Ok(Err(e)) => Err(format!("could not start nlm: {e}")),
                        Err(_) => Err("timed out".into()),
                    };
                    (label, r)
                }
            })
            .buffer_unordered(PARALLEL)
            .collect()
            .await;
        let mut kept = Vec::new();
        let mut failures = Vec::new();
        for (label, r) in results {
            match r {
                Ok(o) => {
                    let text = String::from_utf8_lossy(&o.stdout).to_string();
                    match facts_from(&label, &text) {
                        Some(f) => kept.push(f),
                        None if !o.status.success() => {
                            failures.push(format!("{text}\n{}", String::from_utf8_lossy(&o.stderr)))
                        }
                        None => {}
                    }
                }
                Err(e) => failures.push(e),
            }
        }
        kept.sort();
        if !kept.is_empty() {
            if let Some(inbox) = &self.cfg.inbox {
                let names: Vec<&str> = kept.iter().filter_map(|k| k.lines().next()).map(|l| l.trim_matches(['[', ']'])).collect();
                let source = format!("NotebookLM, {}", names.join(", "));
                if let Err(e) = crate::kb::record(inbox, question, &kept.join("\n\n"), &source) {
                    eprintln!("fact notes: could not keep a NotebookLM answer: {e}");
                }
            }
        }
        if kept.is_empty() {
            if let Some(f) = failures.iter().find(|f| explain_failure(f).contains("nlm login")) {
                return explain_failure(f);
            }
            return "His NotebookLM sources do not state this (nothing found that a source backs up). \
Do not fill the gap with a guess: say it is not in his NotebookLM."
                .into();
        }
        truncate(
            format!(
                "From the owner's NotebookLM (only answers backed by a quoted source are kept; give these facts as they are, \
name the notebook, add nothing that is not here). His Persistent Context and MRA notes are checked and newer: where a \
figure here differs from them, give his notes' figure, and never call a rate from an older fiscal year current.\n\n{}",
                kept.join("\n\n")
            ),
            MAX_OUTPUT,
        )
    }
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
            description: "Ask the owner's own NotebookLM fact sources (Bangladesh land and housing law, registration, taxes and fees, \
RAJUK/MoHPW rules, government land services, BBS statistics, Gulshan/Bashundhara layouts). Returns only facts backed by a quoted \
source. Use it for a factual real-estate question his notes do not answer. Takes up to two minutes. Say the facts come from his \
NotebookLM, name the notebook, and never add figures it did not return."
                .into(),
            parameters: json!({"type":"object","properties":{"question":{"type":"string","description":"The question, in plain words"}},"required":["question"]}),
        }
    }
    async fn call(&self, args: Value) -> Result<String> {
        let question = args["question"].as_str().unwrap_or("").trim();
        if question.is_empty() {
            return Err(anyhow!("question is empty"));
        }
        let books = parse_notebooks(&self.cfg.notebooks);
        if !books.is_empty() {
            return Ok(self.ask_notebooks(books, question).await);
        }
        let mut cmd = self.command(nlm_args(&self.cfg, question));
        let out = tokio::time::timeout(Duration::from_secs(self.cfg.timeout_s), cmd.output())
            .await
            .map_err(|_| anyhow!("NotebookLM took longer than {} s", self.cfg.timeout_s))?
            .map_err(|e| anyhow!("could not start nlm: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        if !out.status.success() || text.trim().is_empty() || text.contains("Authentication Error") {
            return Ok(explain_failure(&format!("{text}\n{err}")));
        }
        Ok(truncate(
            format!("From the owner's NotebookLM (sources not quoted on this route: give only what it states as facts):\n{}", text.trim()),
            MAX_OUTPUT,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(bin: &str, notebooks: &str) -> NotebookConfig {
        NotebookConfig { bin: bin.into(), notebooks: notebooks.into(), tags: "mra-facts".into(), timeout_s: 30, inbox: None }
    }

    const GOOD: &str = r#"{"answer":"The **stamp duty rate is 1.5%** [1].\n\n🏢 If you are looking at a new flat, I can also break down VAT.","references":[{"cited_text":"Stamp Duty : 1.5% (proposals exist to lower to 1%). Registration Fee : 1% ."}]}"#;

    #[test]
    fn every_question_carries_the_facts_only_rule() {
        let a = query_args("abc", " What is khas land? ", 150);
        assert_eq!(a[..3], ["notebook", "query", "abc"]);
        assert!(a[3].starts_with(FACTS_ONLY) && a[3].ends_with("What is khas land?"));
        assert!(a.contains(&"--json".to_string()) && a.contains(&"--new-conversation".to_string()));
        let c = nlm_args(&cfg("nlm", ""), "q");
        assert_eq!(c[..4], ["cross", "query", "--tags", "mra-facts"]);
        assert!(c[4].starts_with(FACTS_ONLY));
        let long = "x".repeat(2000);
        assert_eq!(query_args("a", &long, 60)[3].len(), FACTS_ONLY.len() + 600);
        assert!(!query_args("a", "a\u{0007}b", 60)[3].contains('\u{0007}'));
        // never a line break in what nlm.exe gets (it answers nothing then)
        assert!(!query_args("a", "line one\nline two\r\n", 60)[3].contains(['\n', '\r']));
        assert!(query_args("a", "line one\nline two", 60)[3].ends_with("line one line two"));
        assert!(!nlm_args(&cfg("nlm", ""), "a\nb")[4].contains('\n'));
    }

    #[test]
    fn notebooks_are_read_as_label_and_id() {
        assert_eq!(
            parse_notebooks("Tax=c76e, 24d0 ,,Law="),
            vec![("Tax".to_string(), "c76e".to_string()), ("24d0".to_string(), "24d0".to_string())]
        );
    }

    #[test]
    fn only_quoted_facts_survive() {
        let f = facts_from("Tax", GOOD).unwrap();
        assert!(f.starts_with("[Tax]") && f.contains("1.5%") && f.contains("Source text:") && f.contains("Registration Fee : 1%"));
        assert!(!f.contains("I can also"), "offers are cut");
        // no quoted passage: dropped
        assert!(facts_from("Tax", r#"{"answer":"Stamp duty is 1.5% [1].","references":[]}"#).is_none());
        // the sources do not have it: dropped, even with related quotes
        assert!(facts_from("Law", r#"{"answer":"Your sources do not specify the stamp duty rate. They only detail gain tax.","references":[{"cited_text":"8% per katha gain tax in prime areas of Dhaka"}]}"#).is_none());
        assert!(facts_from("Law", r#"{"answer":"NOT IN SOURCES","references":[]}"#).is_none());
        assert!(facts_from("x", "not json").is_none());
    }

    #[test]
    fn one_missing_section_does_not_drop_a_sourced_answer() {
        // recorded from his Regulatory notebook on 23 Dec 2026 (trimmed): the fee is sourced, the time limit is not
        let raw = r#"{"answer":"**Fees:**\n* **Official Fee:** **Tk 1,170** (total, must be paid online) [5, 6].\n\n**Time Limits:**\n* **NOT IN SOURCES.**","references":[{"cited_text":"e-Mutation fee Tk 1,170 must be paid online through land.gov.bd"}]}"#;
        let f = facts_from("Regulatory", raw).unwrap();
        assert!(f.contains("1,170") && !f.to_lowercase().contains("not in sources"), "{f}");
        assert!(facts_from("x", r#"{"answer":"**NOT IN SOURCES.**","references":[{"cited_text":"something long enough here"}]}"#).is_none());
    }

    #[test]
    fn an_expired_sign_in_tells_him_what_to_run() {
        assert!(explain_failure("✗ Authentication Error\n Run 'nlm login'").contains("nlm login"));
        assert!(explain_failure("✗ Authentication failed: Credentials have expired.").contains("nlm login"));
        assert!(explain_failure("boom").starts_with("NotebookLM did not answer"));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn asks_each_notebook_and_keeps_only_sourced_answers() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("nlm");
        // notebook "good" answers with a quote; "none" has nothing in its sources
        let script = format!(
            "#!/bin/sh\nif [ \"$3\" = good ]; then cat <<'EOF'\n{GOOD}\nEOF\nelse echo '{{\"answer\":\"NOT IN SOURCES\",\"references\":[]}}'; fi\n"
        );
        std::fs::write(&p, script).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let t = NotebookTool { cfg: cfg(p.to_str().unwrap(), "Tax=good,Law=none") };
        let out = t.call(json!({"question": "পূর্বাচল stamp duty"})).await.unwrap();
        assert!(out.starts_with("From the owner's NotebookLM"));
        assert!(out.contains("[Tax]") && !out.contains("[Law]"));
        let t = NotebookTool { cfg: cfg(p.to_str().unwrap(), "Law=none") };
        assert!(t.call(json!({"question": "q"})).await.unwrap().contains("do not state this"));
        let bad = d.path().join("bad");
        std::fs::write(&bad, "#!/bin/sh\necho 'Authentication Error' >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        let t = NotebookTool { cfg: cfg(bad.to_str().unwrap(), "Tax=x") };
        assert!(t.call(json!({"question": "q"})).await.unwrap().contains("nlm login"));
        let t = NotebookTool { cfg: cfg(bad.to_str().unwrap(), "") };
        assert!(t.call(json!({"question": "q"})).await.unwrap().contains("nlm login"));
        assert!(t.call(json!({"question": " "})).await.is_err());
    }
}
