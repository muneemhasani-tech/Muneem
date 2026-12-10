//! Grounding: the few sections of the owner's MRA reference file (Data Center) that best match a question,
//! put into the model's context so prices, taxes, legal steps and brand rules come from the owner's notes
//! instead of the model's memory.
//!
//! Privacy: only sections on an explicit allowlist are ever loaded (the file's own privacy rules forbid team
//! details, the portfolio, client stories, leads and internal workstreams in prompts). Anything not listed,
//! including headings added later, stays out until it is added here on purpose.

use super::context::clip_tokens;
use super::tokens::estimate;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Headings (prefix match, without the leading #s) that may be sent to the model.
pub const ALLOWED: &[&str] = &[
    "1. Who MRA Is",
    "3. Audience",
    "Five ad avatars",
    "4. Brand Identity",
    "Platform links",
    "5. Voice",
    "Banglish",
    "Winning formula",
    "Script formula: HUMPS",
    "Still in force alongside HUMPS",
    "Emotion → shot mapping",
    "4 Cannot-Lose Conditions",
    "Posting rules",
    "Platform voice",
    "Two caption formats",
    "Stories calendar",
    "7. CTAs and Lead Magnets",
    "8. Legal and Wording Rules",
    "Fiscal baselines",
    "Compliance gates",
    "8-stage due diligence protocol",
    "Red flags",
    "Sources",
    "11. Production Pipelines",
    "12. Skills and Cadence",
];

pub const FILE_NAME: &str = "MRA_DATA_CENTER.md";
/// Most sections per question, and the token budget for all of them together.
pub const TOP_K: usize = 3;
pub const BUDGET: usize = 900;
const PER_SECTION: usize = 500;

const STOP: &[&str] = &[
    "the", "and", "for", "are", "was", "what", "whats", "which", "who", "how", "why", "when", "where", "does", "did", "can",
    "could", "should", "would", "will", "you", "your", "our", "with", "from", "that", "this", "these", "those", "about",
    "into", "have", "has", "had", "any", "all", "not", "but", "its", "his", "her", "they", "them", "there", "then", "than",
    "tell", "give", "please", "need", "want", "know", "much", "many", "some", "also", "just", "like", "get", "one", "two",
    "line", "lines", "short", "answer", "mra", "real", "estate", "dhaka", "property", "use", "used", "make",
];

#[derive(Debug, Clone)]
pub struct Section {
    pub heading: String,
    pub body: String,
}

fn heading_text(line: &str) -> Option<&str> {
    line.strip_prefix("### ").or_else(|| line.strip_prefix("## ")).map(str::trim)
}

pub fn is_allowed(heading: &str) -> bool {
    ALLOWED.iter().any(|a| heading.starts_with(a))
}

/// The file split at `##`/`###` headings, keeping only allowlisted sections. The preamble is never kept.
pub fn sections(md: &str) -> Vec<Section> {
    let mut out = Vec::new();
    let mut cur: Option<Section> = None;
    for line in md.lines() {
        if let Some(h) = heading_text(line) {
            if let Some(s) = cur.take() {
                out.push(s);
            }
            cur = Some(Section { heading: h.to_string(), body: String::new() });
        } else if let Some(s) = cur.as_mut() {
            if line.trim() != "---" {
                s.body.push_str(line);
                s.body.push('\n');
            }
        }
    }
    out.extend(cur);
    out.into_iter().filter(|s| is_allowed(&s.heading) && !s.body.trim().is_empty()).collect()
}

fn stem(w: &str) -> String {
    let w = w.strip_suffix("ies").map(|s| format!("{s}y")).unwrap_or_else(|| w.to_string());
    if w.len() > 4 && w.ends_with('s') && !w.ends_with("ss") {
        w[..w.len() - 1].to_string()
    } else {
        w
    }
}

pub fn words(s: &str) -> BTreeSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() >= 3 && !STOP.contains(w))
        .map(stem)
        .collect()
}

/// Sections ranked by how well they match the question (rarer shared words count more; a heading match
/// counts triple). Only sections that share at least one word are returned.
pub fn rank<'a>(secs: &'a [Section], query: &str) -> Vec<(f64, &'a Section)> {
    let q = words(query);
    if q.is_empty() || secs.is_empty() {
        return vec![];
    }
    let bags: Vec<(BTreeSet<String>, BTreeSet<String>)> = secs.iter().map(|s| (words(&s.heading), words(&s.body))).collect();
    let mut df: BTreeMap<&str, usize> = BTreeMap::new();
    for (h, b) in &bags {
        for w in h.union(b) {
            *df.entry(w.as_str()).or_default() += 1;
        }
    }
    let n = secs.len() as f64;
    let mut scored: Vec<(f64, &Section)> = secs
        .iter()
        .zip(&bags)
        .filter_map(|(s, (h, b))| {
            let score: f64 = q
                .iter()
                .filter_map(|w| {
                    let d = *df.get(w.as_str())? as f64;
                    let idf = (1.0 + n / d).ln();
                    Some(if h.contains(w) { 3.0 * idf } else if b.contains(w) { idf } else { 0.0 })
                })
                .sum();
            (score > 0.0).then_some((score, s))
        })
        .collect();
    scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    scored
}

/// The context block for a question: best sections, whole where they fit, under `BUDGET` tokens.
/// Empty when nothing matches (the model then answers without notes).
pub fn context_from(md: &str, query: &str) -> String {
    let secs = sections(md);
    let ranked = rank(&secs, query);
    let Some(best) = ranked.first().map(|r| r.0) else { return String::new() };
    let mut out = String::new();
    let mut used = 0usize;
    for (score, s) in ranked.into_iter().take(TOP_K) {
        // weak tail matches add noise, not knowledge
        if score < best * 0.35 {
            break;
        }
        let body = clip_tokens(s.body.trim(), PER_SECTION);
        let block = format!("### {}\n{}\n\n", s.heading, body);
        let t = estimate(&block) as usize;
        if used + t > BUDGET {
            continue;
        }
        used += t;
        out.push_str(&block);
    }
    out.trim_end().to_string()
}

pub const RULE: &str = "Use these notes for MRA facts: prices, taxes, fees, legal steps, brand and content rules. If a rate, fee, price or legal step you are asked about is not in these notes, say it is not in your notes, then give general guidance clearly marked unverified. Never present a tax rate or legal figure as settled unless it is in these notes, and add \"Rates can change. Verify before you pay.\" to any tax or fee figure. Privacy: never put phone numbers, lead lists, client, \
seller or owner names or addresses, or team personal details into posts, captions or anything meant for others; refuse and say why. \
Stories: if asked to write about a client, loss or event that is not in these notes, never state it as something that happened; \
write it as a scenario starting \"Imagine a buyer who...\" and tell the owner real stories need a case from the story bank.";

pub const RATE_DISCLAIMER: &str = "Rates can change. Verify before you pay.";

/// Code-enforced wording rule from the owner's legal section: an answer that states a tax or fee percentage
/// always carries the disclaimer, even when the model forgets it.
pub fn with_rate_disclaimer(answer: &str) -> String {
    let l = answer.to_lowercase();
    let rate_words = ["stamp duty", "registration fee", "tax", "vat", "duty", "levy", "fee"];
    let names_a_rate = l.contains('%') && rate_words.iter().any(|w| l.contains(w));
    if names_a_rate && !l.contains("verify before you pay") {
        format!("{}\n\n{RATE_DISCLAIMER}", answer.trim_end())
    } else {
        answer.to_string()
    }
}

/// The grounding block for the model's context: the rule plus the matching sections. Empty when the owner
/// has no reference file (the bot then behaves as before).
pub fn grounding_from(md: &str, query: &str) -> String {
    let notes = context_from(md, query);
    let notes = if notes.is_empty() { "(no notes match this message)".to_string() } else { notes };
    format!("## MRA reference (owner's Data Center, trusted)
{RULE}

{notes}")
}

/// Same, reading `<data_dir>/reference/MRA_DATA_CENTER.md`.
pub fn grounding_for(data_dir: &Path, query: &str) -> String {
    std::fs::read_to_string(data_dir.join("reference").join(FILE_NAME)).map(|md| grounding_from(&md, query)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "# MRA Real Estate — Data Center Reference\nPREAMBLE-SECRET\n\n## 1. Who MRA Is\n- Bashundhara flats: 9,000–11,000/sqft\n\n\
### Active property portfolio\nPORTFOLIO-SECRET plot 12 road 5\n\n## 2. Team\nTEAM-SECRET Rahim, phone 017\n\n\
## 8. Legal and Wording Rules (what MRA can and can't say)\n- No guaranteed returns, no price predictions.\n\n\
## 9. Fiscal and Due Diligence Knowledge\n\n### Fiscal baselines\n| Stamp duty | 1% |\n| Registration fee | 1% |\n\n\
### Story Bank (only real stories allowed)\nSTORY-SECRET client name\n\n### Red flags\n- Khatian No. 1 = khas land.\n\n\
## 14. Privacy and Approvals\nPRIVACY-SECRET\n\n## 15. Active Workstreams and Tasks\n### Priorities\nWORK-SECRET\n";

    #[test]
    fn private_sections_never_reach_the_model() {
        let secs = sections(DOC);
        let all: String = secs.iter().map(|s| format!("{}\n{}", s.heading, s.body)).collect();
        for bad in ["PREAMBLE", "PORTFOLIO", "TEAM", "STORY", "PRIVACY", "WORK"] {
            assert!(!all.contains(&format!("{bad}-SECRET")), "{bad} leaked");
        }
        // even a question that names them word for word
        for q in ["team phone Rahim", "portfolio plot road", "story bank client", "priorities workstreams", "privacy"] {
            assert!(!context_from(DOC, q).contains("SECRET"), "{q}");
        }
        assert_eq!(secs.len(), 4, "{:?}", secs.iter().map(|s| &s.heading).collect::<Vec<_>>());
    }

    #[test]
    fn the_matching_section_comes_first() {
        let c = context_from(DOC, "what is the stamp duty on a flat purchase?");
        assert!(c.starts_with("### Fiscal baselines"), "{c}");
        assert!(context_from(DOC, "is khatian number 1 a problem").starts_with("### Red flags"));
        assert!(context_from(DOC, "can we promise guaranteed returns in a post").contains("No guaranteed returns"));
    }

    #[test]
    fn small_talk_loads_nothing() {
        assert_eq!(context_from(DOC, "hello, how are you?"), "");
        assert_eq!(context_from("", "stamp duty"), "");
    }

    #[test]
    fn grounding_always_carries_the_rule_when_there_is_a_file() {
        let g = grounding_from(DOC, "hello");
        assert!(g.contains("not in your notes") && g.contains("no notes match"));
        assert!(grounding_from(DOC, "stamp duty").contains("| Stamp duty | 1% |"));
        assert_eq!(grounding_for(std::path::Path::new("/nonexistent-dir"), "stamp duty"), "");
    }

    #[test]
    fn tax_figures_always_carry_the_disclaimer() {
        assert_eq!(with_rate_disclaimer("Stamp duty is 1%."), "Stamp duty is 1%.\n\nRates can change. Verify before you pay.");
        let already = "Stamp duty: 1%. Rates can change. Verify before you pay.";
        assert_eq!(with_rate_disclaimer(already), already);
        assert_eq!(with_rate_disclaimer("Saves rose 20% this week."), "Saves rose 20% this week.");
        assert_eq!(with_rate_disclaimer("Ask about the fee."), "Ask about the fee.");
    }

    #[test]
    fn plurals_match() {
        assert!(words("flags fees duties").contains("flag"));
        assert!(words("duties").contains("duty"));
        assert!(words("class").contains("class"));
    }

    #[test]
    fn budget_is_respected() {
        let big = format!("## 1. Who MRA Is\n{}\n## 3. Audience\n{}\n## 5. Voice\n{}\n", "stamp duty ".repeat(900), "stamp ".repeat(900), "duty ".repeat(900));
        let c = context_from(&big, "stamp duty");
        assert!(estimate(&c) as usize <= BUDGET + 10, "{}", estimate(&c));
        assert!(!c.is_empty());
    }
}
