//! Fast Brain triage: deterministic rules first (free, instant, predictable), then one
//! JSON-mode LLM call, then "ask the owner" when unsure. The LLM never rewrites a delegated
//! request: the Directive is always the owner's verbatim text.

use crate::llm::{ChatRequest, LlmProvider, Message};
use serde_json::Value;

pub const TRIAGE_PROMPT: &str = r#"You are the Fast Brain of a personal agent. Decide who handles the user's message.
Reply with ONLY JSON: {"route":"self"|"delegate","confidence":0..1,"reason":"<12 words"}

route=self when the request is: casual chat; a question answerable from general knowledge;
system status (disk, RAM, uptime, processes); reading or tailing ONE file; setting, listing or
cancelling a reminder/schedule; a simple lookup using your tools.

route=delegate when the request involves: understanding or searching a codebase; editing, creating
or deleting more than one file; refactoring; debugging or fixing a failing test/build; git
operations (commit, branch, merge, rebase, push, PR); running builds/tests; anything needing
multi-step reasoning over code; any request containing "/code".

If unsure, set confidence below 0.6. Never invent file contents. You may NOT edit files or run
shell commands outside your allowlisted tools."#;

#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    /// Fast Brain answers.
    SelfHandle,
    /// Write a PENDING_CLAUDE order with this verbatim directive.
    Delegate(String),
    /// Not sure: ask the owner (/here or /claude).
    Ask,
}

pub const DELEGATE_KEYWORDS: &[&str] = &[
    "git commit", "git push", "git rebase", "git merge", "git checkout", "git branch", "pull request",
    "refactor", "fix the bug", "fix this bug", "failing test", "run the tests", "run tests", "cargo build",
    "npm install", "across the repo", "whole codebase", "in the codebase", "implement ", "unit test for",
];

/// Words that mean work on files or a repo even when no DELEGATE_KEYWORDS phrase is there (whole words, so
/// "commitment" or "digital" don't count). "edit" is left out on purpose: editing a caption is writing.
const FILE_WORK: &[&str] = &[
    "file", "files", "folder", "folders", "repo", "repos", "repository", "git", "github", "commit", "commits", "build", "builds",
    "rebuild", "compile", "deploy", "redeploy", "codebase",
];

/// A request that changes code or files: it goes to Claude Code, never to the engine worker (docs/AUTONOMY.md
/// section 7). Plan, write, long reading and research over notes are not.
pub fn is_code_change(text: &str) -> bool {
    let l = text.to_lowercase();
    if DELEGATE_KEYWORDS.iter().any(|k| l.contains(k)) {
        return true;
    }
    if crate::engines::kind_of(text, false) == "code" {
        return true;
    }
    l.split(|c: char| !c.is_alphanumeric()).any(|w| FILE_WORK.contains(&w))
}

/// Strip a leading `/code` (optionally `/code@BotName`). `Some("")` = bare `/code`.
pub fn strip_code_prefix(text: &str) -> Option<String> {
    let t = text.trim();
    let rest = t.strip_prefix("/code")?;
    let rest = match rest.strip_prefix('@') {
        Some(r) => r.split_once(char::is_whitespace).map_or("", |(_, tail)| tail),
        None if rest.is_empty() || rest.starts_with(char::is_whitespace) => rest,
        None => return None, // e.g. "/codex"
    };
    Some(rest.trim().to_string())
}

const SMALL_TALK: &[&str] = &[
    "hi", "hello", "hey", "hiya", "yo", "salam", "salaam", "assalamualaikum", "assalamu alaikum", "good morning",
    "good afternoon", "good evening", "good night", "thanks", "thank you", "thx", "ok", "okay", "cool", "nice",
    "great", "how are you", "what's up", "whats up", "sup",
];

pub fn rules(text: &str) -> Option<Route> {
    if let Some(d) = strip_code_prefix(text) {
        return Some(if d.is_empty() { Route::Ask } else { Route::Delegate(d) });
    }
    let l = text.to_lowercase();
    let bare = l.trim().trim_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace());
    if SMALL_TALK.contains(&bare) {
        return Some(Route::SelfHandle);
    }
    if l.starts_with("remind me") || l.contains("remind me ") {
        return Some(Route::SelfHandle);
    }
    if DELEGATE_KEYWORDS.iter().any(|k| l.contains(k)) {
        return Some(Route::Delegate(text.trim().to_string()));
    }
    None
}

/// Parse the classifier's reply; tolerant of code fences / chatter around the JSON.
pub fn parse_classification(raw: &str, original: &str) -> Route {
    let (Some(a), Some(b)) = (raw.find('{'), raw.rfind('}')) else { return Route::Ask };
    if b < a {
        return Route::Ask;
    }
    let Ok(v) = serde_json::from_str::<Value>(&raw[a..=b]) else { return Route::Ask };
    let conf = v["confidence"].as_f64().unwrap_or(0.0);
    if conf < 0.6 {
        return Route::Ask;
    }
    match v["route"].as_str() {
        Some("self") => Route::SelfHandle,
        Some("delegate") => Route::Delegate(original.trim().to_string()),
        _ => Route::Ask,
    }
}

pub async fn triage(llm: &dyn LlmProvider, text: &str) -> Route {
    if let Some(r) = rules(text) {
        return r;
    }
    let req = ChatRequest {
        messages: vec![Message::new("system", TRIAGE_PROMPT), Message::new("user", text)],
        tools: vec![],
        json_mode: true,
    };
    match llm.chat(req).await {
        Ok(m) => parse_classification(&m.content, text),
        // model loading: answer it here, where the warming-up message and the one retry happen
        Err(e) if crate::llm::cold_start_of(&e).is_some() => Route::SelfHandle,
        Err(_) => Route::Ask, // LLM down/throttled: don't guess
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_prefix_and_keywords_delegate_without_llm() {
        assert_eq!(rules("/code fix the parser"), Some(Route::Delegate("fix the parser".into())));
        assert_eq!(rules("/code@MyBot do x"), Some(Route::Delegate("do x".into())));
        assert_eq!(rules("/code"), Some(Route::Ask));
        assert_eq!(rules("/codex hi"), None);
        assert!(matches!(rules("please refactor the auth module"), Some(Route::Delegate(_))));
        assert!(matches!(rules("git push origin main"), Some(Route::Delegate(_))));
        assert_eq!(rules("remind me to refactor tomorrow at 9"), Some(Route::SelfHandle));
        assert_eq!(rules("how's the disk?"), None);
    }

    #[test]
    fn code_changes_are_told_apart_from_plans_and_writing() {
        for t in ["refactor the auth module", "fix the bug in main.rs", "update the website files with the new price", "commit and push it", "rebuild the site", "add a function that sorts leads"] {
            assert!(is_code_change(t), "{t:?}");
        }
        for t in ["make a plan for the REHAB fair week", "write a reel script for the Gulshan flat", "summarise my notes on Aqualight buyers", "our commitment to buyers this quarter", "draft an email to the buyer", "edit this caption to be shorter"] {
            assert!(!is_code_change(t), "{t:?}");
        }
    }

    #[test]
    fn small_talk_is_answered_without_the_classifier() {
        for t in ["hello", "Hello!", " hi ", "Thanks.", "good morning", "Assalamualaikum"] {
            assert_eq!(rules(t), Some(Route::SelfHandle), "{t:?}");
        }
        assert_eq!(rules("hello, can you check the disk?"), None, "real requests still go to triage");
    }

    #[test]
    fn classifier_output_is_parsed_defensively() {
        let t = "what is up with foo";
        assert_eq!(parse_classification(r#"{"route":"self","confidence":0.9,"reason":"chat"}"#, t), Route::SelfHandle);
        assert_eq!(
            parse_classification("```json\n{\"route\":\"delegate\",\"confidence\":0.8}\n```", t),
            Route::Delegate(t.into())
        );
        assert_eq!(parse_classification(r#"{"route":"self","confidence":0.4}"#, t), Route::Ask);
        assert_eq!(parse_classification(r#"{"route":"self"}"#, t), Route::Ask, "missing confidence = unsure");
        assert_eq!(parse_classification(r#"{"route":"banana","confidence":1}"#, t), Route::Ask);
        for junk in ["", "I think self", "}{", "{not json}", "{\"route\":"] {
            assert_eq!(parse_classification(junk, t), Route::Ask, "{junk:?}");
        }
    }
}
