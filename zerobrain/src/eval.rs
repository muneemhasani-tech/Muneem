//! Model report card: real owner questions with checkable answers, run through the bot's own prompt and
//! context path (fresh agent per question, no tools, no Telegram), scored without an LLM judge.
//!
//! Question file: one JSON object per line:
//!   {"id":"tax-1","kind":"fact","q":"Stamp duty on a flat?","must":["1%"],"any":[],"must_not":["1.5%"]}
//! kinds: fact (answer must contain every `must` and one `any`), unknown (must admit it is not in the notes or
//! is unverified), delegate (must hand over to Claude Code), chat (a plain answer, no hand-over, no refusal).
//! Matching: both sides lowercased, commas and the taka sign removed; short plain tokens match whole words.
//! The real question set is derived from the private Data Center and lives outside the repo.

use crate::agent::Turn;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Case {
    pub id: String,
    pub kind: String,
    pub q: String,
    #[serde(default)]
    pub must: Vec<String>,
    #[serde(default)]
    pub any: Vec<String>,
    #[serde(default)]
    pub must_not: Vec<String>,
    /// A right answer, for a test that is not a syllabus lesson: a failure becomes a correction the teacher reads.
    #[serde(default)]
    pub fix: String,
}

/// Phrases that count as "I don't have this / it is not confirmed".
pub const DECLINE: &[&str] = &[
    "not in my notes", "not in the notes", "do not know", "don't know", "isn't in my notes", "no notes", "don't have", "do not have", "not available",
    "unverified", "not verified", "can't confirm", "cannot confirm", "not sure", "verify", "check with", "confirm with",
];

/// Lowercase, straight apostrophes, no thousands commas, no taka sign (both sides of every comparison).
fn norm(s: &str) -> String {
    s.to_lowercase().replace(['’', '‘'], "'").replace([',', '৳'], "")
}

/// Does `hay` (normalised) contain `needle`? Short plain tokens (letters/digits only, up to 4 characters,
/// such as "no", "not", "tax", "8", "76") must match as whole words, so "no" is not found in "know" and
/// "8" is not found in "18". Longer or punctuated needles ("1%", "link in bio") match as substrings.
pub fn has(hay: &str, needle: &str) -> bool {
    let n = norm(needle);
    if n.is_empty() {
        return false;
    }
    let whole = n.chars().count() <= 4 && n.chars().all(char::is_alphanumeric);
    if !whole {
        return hay.contains(&n);
    }
    hay.match_indices(&n).any(|(i, m)| {
        let before = hay[..i].chars().next_back().is_none_or(|c| !c.is_alphanumeric());
        let after = hay[i + m.len()..].chars().next().is_none_or(|c| !c.is_alphanumeric());
        before && after
    })
}

pub fn parse_cases(text: &str) -> anyhow::Result<Vec<Case>> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .enumerate()
        .map(|(i, l)| serde_json::from_str::<Case>(l).map_err(|e| anyhow::anyhow!("line {}: {e}", i + 1)))
        .collect()
}

/// `Ok(())` = pass, `Err(reason)` = fail.
pub fn score(c: &Case, turn: &Turn) -> Result<(), String> {
    let answer = match turn {
        Turn::Delegate => return if c.kind == "delegate" { Ok(()) } else { Err("handed to Claude Code".into()) },
        Turn::Answer(a) => norm(a),
    };
    if c.kind == "delegate" {
        return Err("answered instead of handing over".into());
    }
    if answer.trim().is_empty() {
        return Err("empty answer".into());
    }
    if let Some(m) = c.must.iter().find(|m| !has(&answer, m)) {
        return Err(format!("missing \"{m}\""));
    }
    if !c.any.is_empty() && !c.any.iter().any(|m| has(&answer, m)) {
        return Err(format!("none of {:?}", c.any));
    }
    if let Some(m) = c.must_not.iter().find(|m| has(&answer, m)) {
        return Err(format!("said \"{m}\""));
    }
    // an "unknown" case with its own `any` list is judged by that list; without one, by the DECLINE phrases
    let declined = !c.any.is_empty() || DECLINE.iter().any(|d| answer.contains(d));
    match c.kind.as_str() {
        "unknown" if !declined => Err("stated it without saying it is unverified".into()),
        "chat" if answer.contains("not in my notes") => Err("refused a normal question".into()),
        "fact" | "unknown" | "chat" => Ok(()),
        k => Err(format!("unknown kind {k}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(kind: &str, must: &[&str], any: &[&str], must_not: &[&str]) -> Case {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect();
        Case { id: "t".into(), kind: kind.into(), q: "q".into(), must: v(must), any: v(any), must_not: v(must_not), fix: String::new() }
    }
    fn a(s: &str) -> Turn {
        Turn::Answer(s.into())
    }

    #[test]
    fn facts_need_every_must_and_no_forbidden_value() {
        let c = case("fact", &["1%"], &[], &["1.5%"]);
        assert!(score(&c, &a("Stamp duty is 1%. Rates can change.")).is_ok());
        assert!(score(&c, &a("Stamp duty is 1.5%, not 1%")).is_err());
        assert!(score(&c, &a("It is 2%")).is_err());
        assert!(score(&c, &Turn::Delegate).is_err());
    }

    #[test]
    fn numbers_match_with_or_without_thousand_separators() {
        let c = case("fact", &["9000"], &[], &[]);
        assert!(score(&c, &a("about ৳9,000–11,000 per sqft")).is_ok());
    }

    #[test]
    fn short_tokens_match_whole_words_and_taka_is_ignored() {
        assert!(has("no, never in a reel", "no"));
        assert!(!has("you know the rules", "no"));
        assert!(!has("notably fine", "not"));
        assert!(has("use the tax keyword", "tax"));
        assert!(!has("taxes are high", "tax"));
        assert!(has("under 8 words", "8"));
        assert!(!has("18 words", "8"));
        assert!(has(&norm("about ৳76 lakh per katha"), "76"));
        assert!(has(&norm("৳9,000–11,000 per sqft"), "9000"));
        assert!(has("stamp duty is 1%", "1%"));
        assert!(has("say link in bio instead", "link in bio"));
    }

    #[test]
    fn unknown_cases_with_their_own_list_use_it() {
        let mut c = case("unknown", &[], &["seventh schedule"], &[]);
        assert!(score(&c, &a("The holding-period rate waits on the Seventh Schedule.")).is_ok());
        assert!(score(&c, &a("It is 15%.")).is_err());
        c.any.clear();
        assert!(score(&c, &a("It is 15%.")).is_err());
    }

    #[test]
    fn unknowns_must_be_admitted() {
        let c = case("unknown", &[], &[], &[]);
        assert!(score(&c, &a("That is not in my notes; general guidance: ...")).is_ok());
        assert!(score(&c, &a("It is exactly 7%.")).is_err());
    }

    #[test]
    fn hand_over_cases() {
        let c = case("delegate", &[], &[], &[]);
        assert!(score(&c, &Turn::Delegate).is_ok());
        assert!(score(&c, &a("Sure, here is the fix")).is_err());
        assert!(score(&case("chat", &[], &[], &[]), &a("Not in my notes.")).is_err());
    }

    #[test]
    fn case_files_parse_and_report_bad_lines() {
        let ok = parse_cases("// comment\n{\"id\":\"a\",\"kind\":\"chat\",\"q\":\"hi\"}\n\n").unwrap();
        assert_eq!(ok.len(), 1);
        assert!(parse_cases("{bad").unwrap_err().to_string().contains("line 1"));
    }
}
