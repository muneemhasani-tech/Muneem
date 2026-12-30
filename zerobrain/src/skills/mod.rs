//! Skills: owner-authored workflows the daemon can run by name, on a schedule, or from a trigger phrase.
//!
//! A skill is a directory under `SKILLS_DIR` (default `DATA_DIR/skills`):
//!   skill.json  machine metadata (kind, phrases, schedule, params)
//!   SKILL.md    the workflow and rules in plain words (shown with `/skill show`, loaded on demand)
//!   lessons.jsonl  findings and lessons (owner can add and drop them)
//! Kinds: `native:posts` (written posts with code-enforced rules), `native:visual` (briefs, master prompts,
//! revision prompts, image checks), `claude` (hand the work to Claude Code with the skill's directive),
//! `laptop` (needs the owner's laptop/browser: the daemon only reminds).
//! Native skills call the Fast Brain WITHOUT tools, so text they read can never trigger an action.

pub mod lessons;
pub mod design;
pub mod library;
pub mod posts;
pub mod schedule;
pub mod visual;

use crate::brain::context::clip_tokens;
use anyhow::{anyhow, Result};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const MAX_META_BYTES: u64 = 16 * 1024;
pub const MAX_BODY_BYTES: u64 = 24 * 1024;
pub const KINDS: &[&str] = &["native:posts", "native:visual", "claude", "laptop"];

#[derive(Deserialize, Clone, Debug)]
pub struct Meta {
    pub name: String,
    #[serde(default = "one")]
    pub version: u32,
    pub desc: String,
    pub kind: String,
    /// Lower-case phrases that run the skill when the owner's message contains one.
    #[serde(default)]
    pub phrases: Vec<String>,
    #[serde(default)]
    pub schedule: Option<schedule::ScheduleSpec>,
    #[serde(default)]
    pub params: Value,
    /// `claude`/`laptop`: what to tell Claude Code / the owner.
    #[serde(default)]
    pub directive: Option<String>,
    /// `claude`: env var holding the workspace path to run in.
    #[serde(default)]
    pub workspace_env: Option<String>,
    /// `claude` only: "free" = always OpenCode with the private-safe free brains, never Claude Code (src/freeskill.rs).
    #[serde(default)]
    pub engine: Option<String>,
    /// Free skills: headings the result must contain (checked in code before anything is shown).
    #[serde(default)]
    pub required_sections: Vec<String>,
    /// Free skills: "none" (no measured-looking figures) or "from:<file>" (every figure must be in that file).
    #[serde(default)]
    pub figures: Option<String>,
    /// Free skills: the heading whose first line becomes the one morning-brief line.
    #[serde(default)]
    pub brief_from: Option<String>,
}

impl Meta {
    pub fn is_free(&self) -> bool {
        self.engine.as_deref() == Some("free")
    }
}

fn one() -> u32 {
    1
}

#[derive(Clone, Debug)]
pub struct Skill {
    pub meta: Meta,
    pub dir: PathBuf,
    pub body: String,
}

#[derive(Default)]
pub struct Registry {
    pub skills: Vec<Skill>,
    pub warnings: Vec<String>,
    pub shared_rules: String,
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 40 && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') && !n.starts_with('-')
}

fn read_capped(p: &Path, max: u64) -> Result<String> {
    if std::fs::metadata(p)?.len() > max {
        return Err(anyhow!("{} is larger than {max} bytes", p.display()));
    }
    Ok(std::fs::read_to_string(p)?)
}

impl Registry {
    pub fn load(dir: &Path) -> Registry {
        let mut r = Registry::default();
        let Ok(rd) = std::fs::read_dir(dir) else { return r };
        let mut dirs: Vec<_> = rd.flatten().filter(|e| e.path().is_dir()).collect();
        dirs.sort_by_key(|e| e.file_name());
        for e in dirs {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('_') || name.starts_with('.') {
                continue;
            }
            match Self::load_one(&e.path(), &name) {
                Ok(s) => r.skills.push(s),
                Err(err) => r.warnings.push(format!("skill '{name}' not loaded: {err}")),
            }
        }
        r.shared_rules = read_capped(&dir.join("_shared_rules.md"), MAX_BODY_BYTES).unwrap_or_default();
        r
    }

    fn load_one(dir: &Path, name: &str) -> Result<Skill> {
        let meta: Meta = serde_json::from_str(&read_capped(&dir.join("skill.json"), MAX_META_BYTES)?).map_err(|e| anyhow!("skill.json: {e}"))?;
        if meta.name != name || !valid_name(name) {
            return Err(anyhow!("skill.json name '{}' must equal the folder name and be lowercase letters, digits, dashes", meta.name));
        }
        if !KINDS.contains(&meta.kind.as_str()) {
            return Err(anyhow!("unknown kind '{}' (known: {})", meta.kind, KINDS.join(", ")));
        }
        if let Some(s) = &meta.schedule {
            s.validate()?;
        }
        match meta.engine.as_deref() {
            None => {}
            Some("free") if meta.kind == "claude" => {}
            Some("free") => return Err(anyhow!("\"engine\": \"free\" is only for kind claude")),
            Some(e) => return Err(anyhow!("unknown engine '{e}' (known: free)")),
        }
        // A missing SKILL.md is fine (empty body); an oversize or unreadable one is an error, never a silent empty skill.
        let md = dir.join("SKILL.md");
        let body = if md.exists() { read_capped(&md, MAX_BODY_BYTES)? } else { String::new() };
        Ok(Skill { meta, dir: dir.to_path_buf(), body })
    }

    pub fn get(&self, name: &str) -> Option<&Skill> {
        self.skills.iter().find(|s| s.meta.name == name)
    }

    /// One line per skill; always cheap enough to sit in the system prompt.
    pub fn index_text(&self, max_tokens: usize) -> String {
        // the weekly R&D chiefs (one per department) share one line, so they never push the daily skills out
        let rnd: Vec<&str> = self.skills.iter().filter_map(|s| s.meta.name.strip_prefix("mra-rnd-")).collect();
        let mut t: Vec<String> = self.skills.iter().filter(|s| !s.meta.name.starts_with("mra-rnd-")).map(|s| format!("- {}: {}", s.meta.name, s.meta.desc)).collect();
        if !rnd.is_empty() {
            t.push(format!("- mra-rnd-<dept> ({}): the weekly R&D chief for one department. Proposals only. Runs in Claude Code.", rnd.join(", ")));
        }
        if t.is_empty() {
            return String::new();
        }
        clip_tokens(&format!("{}\n(run with /skill <name>; details with /skill show <name>)", t.join("\n")), max_tokens)
    }

    /// Longest matching phrase wins; slash commands are never phrase-matched. The phrase must be the point of
    /// the message: only polite filler may surround it, so "today's posts were bad" does not run anything.
    pub fn match_phrase(&self, text: &str) -> Option<&Skill> {
        let t = text.to_lowercase();
        let t = t.as_str();
        if t.trim_start().starts_with('/') {
            return None;
        }
        let words = |x: &str| -> Vec<String> { x.split(|c: char| !(c.is_alphanumeric() || c == '\'')).filter(|w| !w.is_empty()).map(String::from).collect() };
        const FILLER: &[&str] = &["hey", "hi", "please", "pls", "can", "could", "would", "you", "give", "me", "run", "make", "do", "the", "send", "write", "get", "i", "need", "want", "like", "to", "my", "us", "a", "now", "thanks", "thank", "thx", "again", "today", "for", "mra", "ok", "okay", "and", "then", "just"];
        let ok_around = |x: &str| words(x).iter().all(|w| FILLER.contains(&w.as_str()));
        self.skills
            .iter()
            .flat_map(|s| s.meta.phrases.iter().filter(|p| !p.is_empty()).filter_map(move |p| t.find(p.as_str()).map(|i| (i, p, s))))
            .filter(|(i, p, _)| ok_around(&t[..*i]) && ok_around(&t[*i + p.len()..]))
            .max_by_key(|(_, p, _)| p.len())
            .map(|(_, _, s)| s)
    }
}

/// Bundled skills, written into SKILLS_DIR on first boot (never overwriting the owner's edits).
pub const BUNDLED: &[(&str, &str)] = &[
    ("_shared_rules.md", include_str!("../../skills/_shared_rules.md")),
    ("mra-written-posts/skill.json", include_str!("../../skills/mra-written-posts/skill.json")),
    ("mra-written-posts/SKILL.md", include_str!("../../skills/mra-written-posts/SKILL.md")),
    ("mra-visual-posts/skill.json", include_str!("../../skills/mra-visual-posts/skill.json")),
    ("mra-visual-posts/SKILL.md", include_str!("../../skills/mra-visual-posts/SKILL.md")),
    ("mra-property-scout/skill.json", include_str!("../../skills/mra-property-scout/skill.json")),
    ("mra-property-scout/SKILL.md", include_str!("../../skills/mra-property-scout/SKILL.md")),
    ("mra-weekly-manager/skill.json", include_str!("../../skills/mra-weekly-manager/skill.json")),
    ("mra-weekly-manager/SKILL.md", include_str!("../../skills/mra-weekly-manager/SKILL.md")),
    ("mra-chrome-helper/skill.json", include_str!("../../skills/mra-chrome-helper/skill.json")),
    ("mra-chrome-helper/SKILL.md", include_str!("../../skills/mra-chrome-helper/SKILL.md")),
    ("mra-website-manager/skill.json", include_str!("../../skills/mra-website-manager/skill.json")),
    ("mra-website-manager/SKILL.md", include_str!("../../skills/mra-website-manager/SKILL.md")),
    ("mra-rnd-leads/skill.json", include_str!("../../skills/mra-rnd-leads/skill.json")),
    ("mra-rnd-leads/SKILL.md", include_str!("../../skills/mra-rnd-leads/SKILL.md")),
    ("mra-rnd-content/skill.json", include_str!("../../skills/mra-rnd-content/skill.json")),
    ("mra-rnd-content/SKILL.md", include_str!("../../skills/mra-rnd-content/SKILL.md")),
    ("mra-rnd-seo/skill.json", include_str!("../../skills/mra-rnd-seo/skill.json")),
    ("mra-rnd-seo/SKILL.md", include_str!("../../skills/mra-rnd-seo/SKILL.md")),
    ("mra-rnd-ads/skill.json", include_str!("../../skills/mra-rnd-ads/skill.json")),
    ("mra-rnd-ads/SKILL.md", include_str!("../../skills/mra-rnd-ads/SKILL.md")),
    ("mra-rnd-land/skill.json", include_str!("../../skills/mra-rnd-land/skill.json")),
    ("mra-rnd-land/SKILL.md", include_str!("../../skills/mra-rnd-land/SKILL.md")),
    ("mra-rnd-ops/skill.json", include_str!("../../skills/mra-rnd-ops/skill.json")),
    ("mra-rnd-ops/SKILL.md", include_str!("../../skills/mra-rnd-ops/SKILL.md")),
];

/// Returns how many files were written. A skill folder that already exists is left alone entirely.
pub fn install_bundled(dir: &Path) -> Result<usize> {
    let mut n = 0;
    // Decide per skill folder BEFORE writing anything, so a half-installed folder is never "completed" over edits.
    let existing: std::collections::BTreeSet<String> = BUNDLED.iter().filter_map(|(rel, _)| rel.split_once('/').map(|(t, _)| t)).filter(|t| dir.join(t).exists()).map(String::from).collect();
    for (rel, text) in BUNDLED {
        let path = dir.join(rel);
        match rel.split_once('/') {
            Some((top, _)) if existing.contains(top) => continue,
            None if path.exists() => continue,
            _ => {}
        }
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::write(&path, text)?;
        n += 1;
    }
    Ok(n)
}
