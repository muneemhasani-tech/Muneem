//! `cli_help`: read the instructions (SKILL.md) that come with each installed CLI-Anything program, so the agent
//! knows its commands before asking to run one with `computer_run`. Read-only, no approval.
//!
//! The text comes from packages the owner installed. It is not marked untrusted, because then the turn could not go
//! on to `computer_run`; that is safe because every `computer_run` still waits for the owner's approval of the
//! exact command, which he sees in full.

use super::computer::installed_clis;
use super::{truncate, Tool, MAX_OUTPUT};
use crate::llm::ToolSpec;
use anyhow::{bail, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

pub struct CliHelpTool {
    /// the folder with the programs (the virtualenv's bin); SKILL.md files live in ../lib/python*/site-packages
    pub dir: PathBuf,
}

/// SKILL.md of `cli-anything-<x>`: <venv>/lib/python*/site-packages/cli_anything/<x>/skills/SKILL.md
pub fn skill_file(bin_dir: &Path, program: &str) -> Option<PathBuf> {
    let x = program.strip_prefix("cli-anything-")?.replace('-', "_");
    let lib = bin_dir.parent()?.join("lib");
    for e in std::fs::read_dir(&lib).ok()?.flatten() {
        let f = e.path().join("site-packages").join("cli_anything").join(&x).join("skills").join("SKILL.md");
        if f.is_file() {
            return Some(f);
        }
    }
    None
}

/// The `description:` line of a SKILL.md front matter (folded `>-` form or one line), else its first text line.
pub fn short_desc(md: &str) -> String {
    let mut lines = md.lines();
    let mut out = String::new();
    while let Some(l) = lines.next() {
        if let Some(rest) = l.trim_start().strip_prefix("description:") {
            let rest = rest.trim();
            if !rest.is_empty() && rest != ">-" && rest != ">" && rest != "|" {
                out = rest.to_string();
            } else if let Some(n) = lines.next() {
                out = n.trim().to_string();
            }
            break;
        }
    }
    if out.is_empty() {
        out = md.lines().map(str::trim).find(|l| !l.is_empty() && *l != "---" && !l.starts_with('#')).unwrap_or("").to_string();
    }
    out.chars().take(200).collect()
}

#[async_trait]
impl Tool for CliHelpTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "cli_help".into(),
            description: "List the CLI-Anything programs installed on the owner's computer (no name), or read one program's instructions (name, e.g. cli-anything-mermaid) before asking to run it with computer_run.".into(),
            parameters: json!({"type":"object","properties":{"name":{"type":"string"}}}),
        }
    }
    fn read_only(&self) -> bool {
        true
    }
    async fn call(&self, args: Value) -> Result<String> {
        let have = installed_clis(&self.dir);
        let name = args["name"].as_str().unwrap_or("").trim();
        if name.is_empty() {
            if have.is_empty() {
                return Ok("No CLI-Anything programs are installed yet.".into());
            }
            let rows: Vec<String> = have
                .iter()
                .map(|p| {
                    let d = skill_file(&self.dir, p).and_then(|f| std::fs::read_to_string(f).ok()).map(|m| short_desc(&m)).unwrap_or_default();
                    format!("- {p}: {d}")
                })
                .collect();
            return Ok(format!("Installed CLI-Anything programs:\n{}", rows.join("\n")));
        }
        if !have.iter().any(|p| p == name) {
            bail!("'{name}' is not installed. Installed: {}", if have.is_empty() { "none".into() } else { have.join(", ") });
        }
        let Some(f) = skill_file(&self.dir, name) else {
            return Ok(format!("{name} has no instructions file; run it with --help through computer_run."));
        };
        Ok(truncate(std::fs::read_to_string(f)?, MAX_OUTPUT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn venv() -> (tempfile::TempDir, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        for n in ["cli-anything-mermaid", "cli-anything-no-docs", "cli-hub", "pip"] {
            std::fs::write(bin.join(n), "").unwrap();
        }
        let sk = d.path().join("lib/python3.14/site-packages/cli_anything/mermaid/skills");
        std::fs::create_dir_all(&sk).unwrap();
        std::fs::write(sk.join("SKILL.md"), "---\nname: >-\n  cli-anything-mermaid\ndescription: >-\n  Create and render Mermaid diagrams.\n---\n\n# cli-anything-mermaid\nUse --json.\n").unwrap();
        (d, bin)
    }

    #[tokio::test]
    async fn lists_installed_programs_and_reads_their_instructions() {
        let (_d, bin) = venv();
        let t = CliHelpTool { dir: bin };
        let list = t.call(json!({})).await.unwrap();
        assert!(list.contains("- cli-anything-mermaid: Create and render Mermaid diagrams."), "{list}");
        assert!(list.contains("- cli-anything-no-docs: "));
        assert!(!list.contains("cli-hub") && !list.contains("pip"));
        let md = t.call(json!({"name": "cli-anything-mermaid"})).await.unwrap();
        assert!(md.contains("Use --json."));
        assert!(t.call(json!({"name": "cli-anything-no-docs"})).await.unwrap().contains("--help"));
        let e = t.call(json!({"name": "cli-anything-gimp"})).await.unwrap_err().to_string();
        assert!(e.contains("not installed") && e.contains("cli-anything-mermaid"));
        assert!(t.call(json!({"name": "../../etc/passwd"})).await.is_err());
    }

    #[test]
    fn short_desc_reads_one_line_and_folded_forms() {
        assert_eq!(short_desc("---\ndescription: One line.\n---"), "One line.");
        assert_eq!(short_desc("---\ndescription: >-\n  Folded.\n---"), "Folded.");
        assert_eq!(short_desc("# T\nPlain first line."), "Plain first line.");
    }
}
