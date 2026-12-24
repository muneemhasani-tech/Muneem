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

/// Word search: the best sections that clear the weak-tail cutoff, at most `TOP_K`.
pub fn word_pick<'a>(secs: &'a [Section], query: &str) -> Vec<&'a Section> {
    let ranked = rank(secs, query);
    let Some(best) = ranked.first().map(|r| r.0) else { return vec![] };
    // weak tail matches add noise, not knowledge
    ranked.into_iter().take(TOP_K).take_while(|(score, _)| *score >= best * 0.35).map(|(_, s)| s).collect()
}

/// Picked sections, whole where they fit, under `BUDGET` tokens.
pub fn render(picked: &[&Section]) -> String {
    let mut out = String::new();
    let mut used = 0usize;
    for s in picked {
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

/// The context block for a question (word search only). Empty when nothing matches.
pub fn context_from(md: &str, query: &str) -> String {
    let secs = sections(md);
    render(&word_pick(&secs, query))
}

/// Meaning results first (they found the right note 28/30 vs 20/30 for words on paraphrased questions,
/// 2026-12-10), word results fill any empty slots. Rank fusion was tried and scored lower: wrong word hits
/// pushed right meaning hits out of the top 3.
pub fn fuse<'a>(word: &[&'a Section], meaning: &[&'a Section]) -> Vec<&'a Section> {
    let mut out: Vec<&'a Section> = Vec::new();
    for s in meaning.iter().chain(word) {
        if out.len() < TOP_K && !out.iter().any(|x| x.heading == s.heading) {
            out.push(s);
        }
    }
    out
}

/// Meaning search over the allowed sections with a cached index of section vectors.
pub struct Retriever {
    pub embedder: super::embed::Embedder,
    cache: std::sync::Mutex<std::collections::HashMap<String, Vec<f32>>>,
    cache_path: std::path::PathBuf,
    /// Below this similarity a section is not a match (small talk must load nothing).
    pub floor: f32,
    /// How far the best section must stand above the median section. A real question matches one note
    /// clearly better than the rest; "Tasks", "status" or "thanks" match everything about equally.
    pub min_margin: f32,
}

impl Retriever {
    pub fn with_margin(mut self, m: f32) -> Retriever {
        self.min_margin = m;
        self
    }

    pub fn new(embedder: super::embed::Embedder, data_dir: &Path, floor: f32) -> Retriever {
        let safe: String = embedder.model().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '.' { c } else { '_' }).collect();
        let cache_path = data_dir.join("reference").join(format!(".embeddings-{safe}.json"));
        let cache = std::fs::read_to_string(&cache_path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Retriever { embedder, cache: std::sync::Mutex::new(cache), cache_path, floor, min_margin: 0.0 }
    }

    fn key(&self, s: &Section) -> String {
        crate::hashmem::manifest::sha256_hex(&self.embedder.doc_text(&s.heading, &s.body))
    }

    /// Are all sections of this file indexed?
    pub fn ready(&self, md: &str) -> bool {
        let c = self.cache.lock().unwrap();
        sections(md).iter().all(|s| c.contains_key(&self.key(s)))
    }

    /// Index every section not yet cached (slow the first time: run it in the background), then save.
    pub async fn warm(&self, md: &str) -> anyhow::Result<usize> {
        let secs = sections(md);
        let missing: Vec<&Section> = {
            let c = self.cache.lock().unwrap();
            secs.iter().filter(|s| !c.contains_key(&self.key(s))).collect()
        };
        if missing.is_empty() {
            return Ok(0);
        }
        let slow = self.embedder.with_timeout(std::time::Duration::from_secs(120));
        let mut done = 0;
        for chunk in missing.chunks(4) {
            let texts: Vec<String> = chunk.iter().map(|s| self.embedder.doc_text(&s.heading, &s.body)).collect();
            let vecs = slow.embed(&texts).await?;
            let mut c = self.cache.lock().unwrap();
            for (s, v) in chunk.iter().zip(vecs) {
                c.insert(self.key(s), v);
                done += 1;
            }
        }
        // keep only vectors of the current file, then save privately
        let keep: BTreeSet<String> = secs.iter().map(|s| self.key(s)).collect();
        let snapshot = {
            let mut c = self.cache.lock().unwrap();
            c.retain(|k, _| keep.contains(k));
            serde_json::to_string(&*c)?
        };
        let tmp = self.cache_path.with_extension("tmp");
        std::fs::write(&tmp, snapshot)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &self.cache_path)?;
        Ok(done)
    }

    /// Similarity of the query to every section, in section order.
    pub async fn scores(&self, secs: &[Section], query: &str) -> anyhow::Result<Vec<f32>> {
        let keys: Vec<String> = secs.iter().map(|s| self.key(s)).collect();
        if !{
            let c = self.cache.lock().unwrap();
            keys.iter().all(|k| c.contains_key(k))
        } {
            anyhow::bail!("meaning index not ready");
        }
        let q = self.embedder.embed(&[self.embedder.query_text(query)]).await?.remove(0);
        let c = self.cache.lock().unwrap();
        Ok(keys.iter().map(|k| super::embed::cosine(&q, &c[k])).collect())
    }

    /// Sections above the similarity floor, best first, at most `TOP_K`, with their similarity.
    /// Errors when the index is not ready or the embedder does not answer in time.
    pub async fn meaning_pick<'a>(&self, secs: &'a [Section], query: &str) -> anyhow::Result<Vec<(f32, &'a Section)>> {
        let all = self.scores(secs, query).await?;
        Ok(select(&all, secs, self.floor, self.min_margin))
    }
}

/// Sections at or above `floor`, best first, at most `TOP_K`; none at all when the best one does not
/// stand at least `min_margin` above the median section (the message is not about any note in particular).
pub fn select<'a>(scores: &[f32], secs: &'a [Section], floor: f32, min_margin: f32) -> Vec<(f32, &'a Section)> {
    let mut sorted = scores.to_vec();
    sorted.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
    let (Some(&top), Some(&median)) = (sorted.first(), sorted.get(sorted.len() / 2)) else { return vec![] };
    if top - median < min_margin {
        return vec![];
    }
    let mut v: Vec<(f32, &Section)> = scores.iter().copied().zip(secs).filter(|(x, _)| *x >= floor).collect();
    v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    v.truncate(TOP_K);
    v
}

/// Which notes were picked for a question, and how.
pub struct Picked {
    pub text: String,
    pub headings: Vec<String>,
    /// "hybrid", "words" (no embedder) or "words (meaning search unavailable: ...)".
    pub method: String,
}

/// Word search, plus meaning search when a retriever is given and answers; any embedder problem falls back
/// to word search alone (the bot never waits on, or fails because of, the local model).
pub async fn pick(md: &str, query: &str, retr: Option<&Retriever>) -> Picked {
    let secs = sections(md);
    let words = word_pick(&secs, query);
    let (chosen, method) = match retr {
        None => (words, "words".to_string()),
        Some(r) => match r.meaning_pick(&secs, query).await {
            // meaning search decides whether the message needs notes at all; words only fill free slots
            Ok(m) if m.is_empty() => (vec![], "hybrid (no note needed)".to_string()),
            Ok(m) => {
                let meaning: Vec<&Section> = m.iter().map(|(_, s)| *s).collect();
                (fuse(&words, &meaning), "hybrid".to_string())
            }
            Err(e) => (words, format!("words (meaning search unavailable: {e})")),
        },
    };
    Picked { text: render(&chosen), headings: chosen.iter().map(|s| s.heading.clone()).collect(), method }
}

pub const RULE: &str = "Use these notes for MRA facts: prices, taxes, fees, legal steps, brand and content rules. The \"MRA verified figures\" in the Persistent Context count as your notes too: answer from them directly. If a price, rent, rate or fee you are asked about is not in these notes, those verified figures or the owner's messages, say it is not in your notes and give NO figure for it, not even a range or an estimate: say where to check instead (a current listing, the sub-registry office, RAJUK, an MRA associate). A legal step not in these notes may get general guidance clearly marked unverified. Never present a tax rate or legal figure as settled unless it is in these notes, and add \"Rates can change. Verify before you pay.\" to any tax or fee figure. Listings and property descriptions: use only the details the owner gave; never add rooms, bathrooms, balconies, parking, amenities or features he did not mention; list what is missing as \"Add: ...\" instead. Privacy: never put phone numbers, lead lists, client, \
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

pub fn wrap_grounding(notes: &str) -> String {
    let notes = if notes.is_empty() { "(no notes match this message)" } else { notes };
    format!("## MRA reference (owner's Data Center, trusted)\n{RULE}\n\n{notes}")
}

/// Hybrid version for owner turns: the grounding block plus which headings were used and how.
/// `None` when the owner has no reference file.
pub async fn grounding_hybrid(data_dir: &Path, query: &str, retr: Option<&Retriever>) -> Option<(String, Picked)> {
    let md = std::fs::read_to_string(data_dir.join("reference").join(FILE_NAME)).ok()?;
    let p = pick(&md, query, retr).await;
    Some((wrap_grounding(&p.text), p))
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

    #[tokio::test]
    async fn a_dead_embedder_falls_back_to_word_search() {
        let d = tempfile::tempdir().unwrap();
        let e = super::super::embed::Embedder::new(reqwest::Client::new(), "http://127.0.0.1:9/v1", "http", "m", super::super::embed::Style::Gemma, std::time::Duration::from_millis(300)).unwrap();
        let r = Retriever::new(e, d.path(), 0.25);
        assert!(r.warm(DOC).await.is_err());
        let p = pick(DOC, "stamp duty on a flat", Some(&r)).await;
        assert!(p.method.starts_with("words (meaning search unavailable"), "{}", p.method);
        assert!(p.headings.iter().any(|h| h.starts_with("Fiscal")));
        let p = pick(DOC, "stamp duty on a flat", None).await;
        assert_eq!(p.method, "words");
    }

    #[test]
    fn a_message_that_matches_everything_equally_loads_nothing() {
        let secs = sections(DOC);
        let n = secs.len();
        // flat: every section about as similar (a command like "Tasks")
        let flat: Vec<f32> = (0..n).map(|i| 0.36 + 0.001 * i as f32).collect();
        assert!(select(&flat, &secs, 0.25, 0.14).is_empty());
        // peaked: one section stands out (a real question)
        let mut peaked = vec![0.15; n];
        peaked[1] = 0.40;
        let s = select(&peaked, &secs, 0.25, 0.14);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].1.heading, secs[1].heading);
        // no margin rule: the old behaviour
        assert_eq!(select(&flat, &secs, 0.25, 0.0).len(), TOP_K.min(n));
    }

    #[test]
    fn meaning_results_come_first_and_words_fill_the_rest() {
        let secs = sections(DOC);
        let by = |h: &str| secs.iter().find(|s| s.heading.starts_with(h)).unwrap();
        let (fiscal, red, legal) = (by("Fiscal"), by("Red"), by("8. Legal"));
        let f = fuse(&[red, fiscal], &[legal]);
        assert_eq!(f.iter().map(|s| &s.heading[..4]).collect::<Vec<_>>(), vec!["8. L", "Red ", "Fisc"]);
        assert_eq!(fuse(&[red], &[red]).len(), 1, "no duplicates");
        assert_eq!(fuse(&[], &[]).len(), 0);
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
