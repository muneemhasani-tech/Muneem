//! Skills that run on the free brains only (`"engine": "free"` in skill.json, kind "claude").
//!
//! Such a skill's task always runs on OpenCode with the private-safe free brains (Cloudflare GLM, Z.ai GLM,
//! DeepSeek on Zen; never Gemini, whose free tier trains on prompts) and never falls back to Claude Code. OpenCode
//! can't use Claude skills by name, so the directive says "Read <dir>/SKILL.md and follow it", where <dir> is a
//! private laptop folder (SKILLS_FREE_DIR, default ~/zb/skills-free/<name>/) outside the public repo and inside the
//! workspace allowlist.
//!
//! When the task ends, a code check runs on its result (the sections the skill names are there; no figures that
//! look made up). A run that fails is not shown to the owner. A run that passes becomes ONE line in the next 09:00
//! morning brief (POST <worker>/edge/brief/line), never a message of its own.

use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The first line of a free skill's directive. The executor keys off it, so a restart can't lose it.
pub const MARK: &str = "FREE ENGINE ONLY";

pub fn dir_for(root: &Path, name: &str) -> PathBuf {
    root.join(name)
}

/// The task text for a free skill run.
pub fn directive(name: &str, dir: &Path, extra: &str, rules: &str) -> String {
    let mut d = format!(
        "{MARK} (skill {name}): this job runs on the free brains only, never Claude Code.\nRead {}/SKILL.md and follow it. Everything it needs is in that folder; write nothing outside the workspace.",
        dir.display()
    );
    d.push_str(extra);
    if !rules.is_empty() {
        d.push_str("\n\nShared rules:\n");
        d.push_str(rules);
    }
    d
}

/// The free skill a task belongs to, from its directive's first line.
pub fn skill_of(directive: &str) -> Option<String> {
    let first = directive.lines().next()?;
    let rest = first.strip_prefix(MARK)?.trim_start().strip_prefix("(skill ")?;
    let name = rest.split(')').next()?.trim();
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).then(|| name.to_string())
}

fn output_path(data_dir: &Path, id: &str) -> Option<PathBuf> {
    id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-').then(|| data_dir.join("freeskill").join("out").join(format!("{id}.md")))
}

/// Keep a free run's full answer (private, on this laptop) for the check.
pub fn save_output(data_dir: &Path, id: &str, text: &str) -> std::io::Result<()> {
    let Some(p) = output_path(data_dir, id) else { return Ok(()) };
    std::fs::create_dir_all(p.parent().unwrap())?;
    std::fs::write(p, text)
}

/// Whether the run's full answer has been kept yet.
pub fn saved(data_dir: &Path, id: &str) -> bool {
    output_path(data_dir, id).is_some_and(|p| p.exists())
}

/// The run's answer: OpenCode's last message when it was kept, else the task block's result.
pub fn output(data_dir: &Path, id: &str, block_result: &str) -> String {
    let saved = output_path(data_dir, id).and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default();
    if saved.trim().len() >= block_result.trim().len() { saved } else { block_result.to_string() }
}

/// What the result must look like, from skill.json.
#[derive(Clone, Debug, Default)]
pub struct Check {
    /// Headings (or words) the result must contain, e.g. "## Primary keyword".
    pub sections: Vec<String>,
    /// "none": no measured-looking figures at all (no search volumes, %, KD...), for work done with no data tool.
    /// "from:<file>": every figure must appear in that file (the data the skill was given).
    pub figures: Option<String>,
}

fn volume_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // a number that claims to be measured: searches, a month, volume, KD, CTR, %, visits, views, clicks
    R.get_or_init(|| Regex::new(r"(?i)\b\d[\d,.]*\s*(k\b|searches|search volume|/\s*mo\b|per month|a month|monthly|volume|kd\b|difficulty|ctr|%|visits|views|clicks|impressions)").unwrap())
}

fn figure_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\d[\d,]*(?:\.\d+)?").unwrap())
}

/// Ok, or the plain reason the run is not shown.
pub fn check(text: &str, c: &Check) -> Result<(), String> {
    let t = text.trim();
    if t.chars().count() < 40 {
        return Err("the result is empty or too short".into());
    }
    let lower = t.to_lowercase();
    let missing: Vec<&str> = c.sections.iter().map(|s| s.as_str()).filter(|s| !lower.contains(&s.to_lowercase())).collect();
    if !missing.is_empty() {
        return Err(format!("missing {}", missing.join(", ")));
    }
    match c.figures.as_deref().map(str::trim) {
        Some("none") => {
            if let Some(m) = volume_re().find(t) {
                return Err(format!("a figure that looks made up ({})", m.as_str()));
            }
        }
        Some(f) if f.starts_with("from:") => {
            let src = std::fs::read_to_string(f.trim_start_matches("from:").trim()).map_err(|_| "its data file can't be read".to_string())?;
            let norm = |s: &str| s.replace(',', "");
            let have = norm(&src);
            for m in figure_re().find_iter(t) {
                let n = norm(m.as_str());
                // dates and small counts (1-2 digits) are not figures worth checking
                if n.len() < 3 || looks_like_date(t, m.start()) {
                    continue;
                }
                if !have.contains(&n) {
                    return Err(format!("the figure {} is not in its data", m.as_str()));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

fn looks_like_date(t: &str, at: usize) -> bool {
    let tail: String = t[at..].chars().take(10).collect();
    Regex::new(r"^\d{4}-\d{2}-\d{2}").map(|r| r.is_match(&tail)).unwrap_or(false) || Regex::new(r"^(19|20)\d{2}\b").map(|r| r.is_match(&tail)).unwrap_or(false)
}

/// The one brief line: the first real line under `from` (a heading), else the first real line of the result.
pub fn brief_line(title: &str, text: &str, from: Option<&str>) -> String {
    let real = |l: &&&str| {
        let l = l.trim();
        !l.is_empty() && !l.starts_with('#') && !l.starts_with("---") && !l.starts_with('|')
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = from.and_then(|h| lines.iter().position(|l| l.trim().to_lowercase().starts_with(&h.to_lowercase()))).map(|i| i + 1).unwrap_or(0);
    let pick = lines[start..].iter().find(real).or_else(|| lines.iter().find(real)).map(|l| l.trim()).unwrap_or("done");
    let pick = pick.replace("**", "").trim_start_matches(['-', '*', ' ']).trim().to_string();
    let line = format!("🆓 {title}: {pick}");
    let clipped: String = line.chars().take(200).collect();
    clipped.replace('\n', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "# Keyword Brief\n\n## Primary keyword\n**জমি খতিয়ান যাচাই** (jomi khatian jachai)\nWhy: a real autocomplete.\n\n## Long-tail / supporting variants\n- নামজারি খতিয়ান চেক করার নিয়ম\n\n## Difficulty note\nNumbers left as unknown: no volume tool.\nDate 2026-12-30\n";

    #[test]
    fn the_directive_names_the_skill_and_points_at_its_private_folder() {
        let d = directive("mra-keywords", Path::new("/home/u/zb/skills-free/mra-keywords"), "\nOwner note: x", "be kind");
        assert!(d.starts_with("FREE ENGINE ONLY (skill mra-keywords)"));
        assert!(d.contains("Read /home/u/zb/skills-free/mra-keywords/SKILL.md and follow it"));
        assert!(d.contains("Shared rules:\nbe kind"));
        assert_eq!(skill_of(&d).as_deref(), Some("mra-keywords"));
        assert_eq!(skill_of("Use the mra-keywords skill."), None);
        assert_eq!(skill_of("FREE ENGINE ONLY (skill ../x)"), None);
    }

    #[test]
    fn a_good_brief_passes_and_missing_sections_or_made_up_figures_fail() {
        let c = Check { sections: vec!["## Primary keyword".into(), "## Long-tail".into(), "## Difficulty note".into()], figures: Some("none".into()) };
        assert_eq!(check(GOOD, &c), Ok(()));
        assert!(check(&GOOD.replace("## Difficulty note", "## Notes"), &c).unwrap_err().contains("missing ## Difficulty note"));
        assert!(check(&format!("{GOOD}\nIt gets 2,400 searches a month."), &c).unwrap_err().contains("made up"));
        assert!(check(&format!("{GOOD}\nKD 12, CTR 35%"), &c).is_err());
        assert!(check("ok", &c).is_err());
    }

    #[test]
    fn figures_from_a_file_must_be_in_that_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("performance.csv");
        std::fs::write(&f, "date,post,views,saves\n2026-12-29,khatian,1,250,40\n2026-12-30,stamp duty,980,12\n").unwrap();
        let c = Check { sections: vec!["## Top post".into()], figures: Some(format!("from:{}", f.display())) };
        let ok = "## Top post\nkhatian: 1,250 views and 40 saves on 2026-12-29, ahead of stamp duty at 980.";
        assert_eq!(check(ok, &c), Ok(()));
        assert!(check(&ok.replace("980", "9,800"), &c).unwrap_err().contains("9,800"));
        let gone = Check { figures: Some("from:/no/such.csv".into()), ..c };
        assert!(check(ok, &gone).is_err());
    }

    #[test]
    fn one_short_brief_line_from_the_named_section() {
        assert_eq!(brief_line("Keyword research", GOOD, Some("## Primary keyword")), "🆓 Keyword research: জমি খতিয়ান যাচাই (jomi khatian jachai)");
        assert_eq!(brief_line("X", "# T\n\nfirst line\n", None), "🆓 X: first line");
        assert!(brief_line("X", &"a".repeat(500), None).chars().count() <= 200);
    }
}
