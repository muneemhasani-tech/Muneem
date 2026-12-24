//! Per-call context assembly under fixed token budgets. Stable parts come first (prompt-cache friendly),
//! query-dependent and volatile parts last. Every section is clipped to its own budget and the total is capped.

use super::store::MemoryStore;
use super::tokens::estimate;
use chrono::{DateTime, Utc};

#[derive(Clone, Copy, Debug)]
pub struct Budgets {
    pub persistent: usize,
    pub semantic: usize,
    pub summary: usize,
    pub episodic: usize,
    pub cap: usize,
}

impl Default for Budgets {
    fn default() -> Self {
        Budgets { persistent: 1200, semantic: 800, summary: 300, episodic: 400, cap: 2900 }
    }
}

impl Budgets {
    /// Small preload for recall-on-demand: the stable owner context stays whole (it is the cached prefix), the
    /// query-dependent parts shrink, and the model fetches more with `memory_recall` only when it needs it.
    pub fn lean() -> Self {
        Budgets { persistent: 1200, semantic: 250, summary: 150, episodic: 200, cap: 1700 }
    }
}

#[derive(Debug)]
pub struct Assembled {
    pub text: String,
    pub sections: Vec<(&'static str, usize)>,
    pub total: usize,
}

/// Clip to roughly `max_tokens` (chars/4), preferring a line boundary.
pub fn clip_tokens(s: &str, max_tokens: usize) -> String {
    let max_chars = max_tokens * 4;
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let cut: String = s.chars().take(max_chars).collect();
    let cut = match cut.rfind('\n') {
        Some(i) if i > max_chars / 2 => cut[..i].to_string(),
        _ => cut,
    };
    format!("{cut}\n…[clipped]")
}

/// The `## Persistent Context` section of AGENT_MEMORY.md: from its heading line to the next `## ` heading.
/// Only a line that is the heading counts: the file's intro mentions "`## Persistent Context`" in running text,
/// and taking that mention as the start once left the real section (and every owner fact in it) out of the prompt.
pub fn persistent_section(text: &str) -> Option<&str> {
    let mut start = None;
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let l = line.trim_end();
        if start.is_none() {
            if l == "## Persistent Context" {
                start = Some(pos);
            }
        } else if l.starts_with("## ") {
            return Some(&text[start?..pos]);
        }
        pos += line.len();
    }
    start.map(|a| &text[a..])
}

pub fn assemble_at(store: &MemoryStore, now: DateTime<Utc>, persistent: &str, query: &str, b: &Budgets) -> Assembled {
    let facts = store.retrieve_at(now, query, 6, b.semantic).join("\n");
    let parts: [(&'static str, &str, String); 4] = [
        ("persistent", "Persistent Context (owner-curated, trusted)", clip_tokens(persistent.trim(), b.persistent)),
        ("semantic", "Relevant remembered facts and past events", facts),
        ("summary", "Recent days (summarised)", store.recent_summaries_at(now, b.summary)),
        ("episodic", "Recent activity", store.recent_episodic_at(now, b.episodic)),
    ];
    let (mut text, mut sections, mut total) = (String::new(), Vec::new(), 0usize);
    for (name, title, body) in parts {
        if body.trim().is_empty() {
            continue;
        }
        // Earlier (stabler) sections get the cap first; a later one is clipped to what is left, or dropped.
        let left = b.cap.saturating_sub(total);
        if left < 20 {
            continue;
        }
        let body = if estimate(&body) as usize > left { clip_tokens(&body, left.saturating_sub(4)) } else { body };
        let t = estimate(&body) as usize;
        total += t;
        sections.push((name, t));
        text.push_str(&format!("## {title}\n{body}\n\n"));
    }
    Assembled { text: text.trim_end().to_string(), sections, total }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::brain::store::Origin;
    use chrono::TimeZone;

    #[test]
    fn lean_preload_keeps_the_owner_context_and_shrinks_the_rest() {
        let (l, d) = (Budgets::lean(), Budgets::default());
        assert_eq!(l.persistent, d.persistent, "the cached prefix must not change size");
        assert!(l.semantic < d.semantic && l.summary < d.summary && l.episodic < d.episodic);
        assert!(l.cap <= d.cap * 6 / 10);
    }

    #[test]
    fn sections_are_budgeted_ordered_stable_first_and_capped() {
        let d = tempfile::tempdir().unwrap();
        let s = MemoryStore::open(d.path(), 0, vec![]);
        let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap();
        s.remember(Some("sam"), &[], "Sam the investor prefers short emails").unwrap();
        for i in 0..300 {
            s.log_at(now, "owner_msg", Origin::Owner, &format!("recent thing {i} {}", "y".repeat(80)), false);
        }
        let persistent = "line of persistent context\n".repeat(2000);
        let b = Budgets::default();
        let a = assemble_at(&s, now, &persistent, "what does the investor like", &b);
        let names: Vec<_> = a.sections.iter().map(|x| x.0).collect();
        assert_eq!(names, vec!["persistent", "semantic", "episodic"], "stable first, volatile last");
        assert!(a.sections[0].1 <= b.persistent + 5 && a.sections[2].1 <= b.episodic + 5, "{:?}", a.sections);
        assert!(a.total <= b.cap && a.text.contains("[clipped]") && a.text.contains("- sam:"));
    }

    #[test]
    fn volatile_sections_are_dropped_first_when_over_the_cap() {
        let d = tempfile::tempdir().unwrap();
        let s = MemoryStore::open(d.path(), 0, vec![]);
        let now = Utc.with_ymd_and_hms(2026, 12, 10, 12, 0, 0).unwrap();
        s.log_at(now, "owner_msg", Origin::Owner, "hello", false);
        let b = Budgets { persistent: 100, semantic: 100, summary: 100, episodic: 100, cap: 50 };
        let a = assemble_at(&s, now, &"p".repeat(400), "", &b);
        assert_eq!(a.sections.iter().map(|x| x.0).collect::<Vec<_>>(), vec!["persistent"]);
        assert!(a.total <= 50);
    }

    #[test]
    fn empty_memory_yields_empty_context() {
        let d = tempfile::tempdir().unwrap();
        let s = MemoryStore::open(d.path(), 0, vec![]);
        assert_eq!(assemble_at(&s, Utc::now(), "", "anything", &Budgets::default()).text, "");
    }

    #[test]
    fn the_persistent_section_starts_at_its_heading_not_a_mention() {
        let t = "# Agent Memory\nEdit `## Persistent Context` freely.\n\n## Persistent Context\n- Purbachal ~76 lakh/katha\n\n## Resonance Order Queue\n- task\n";
        let p = super::persistent_section(t).unwrap();
        assert!(p.starts_with("## Persistent Context\n") && p.contains("76 lakh") && !p.contains("Resonance"), "{p}");
        assert!(super::persistent_section("no section here").is_none());
        assert!(super::persistent_section("## Persistent Context\nlast").unwrap().ends_with("last"));
    }
}
