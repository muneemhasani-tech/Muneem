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

/// The laptop's answer when he asks it to post a video or photo (30 Dec 2026). The laptop never has the media: a
/// video he sends opens the post buttons in the cloud Worker. The laptop used to make a Claude task of it, which
/// failed and wrongly said no posting channel was connected. Never claim nothing is connected.
pub const POST_FROM_CLOUD: &str = "Videos are posted from the cloud. Tap the channels on the video message, then Next, or resend the video.";

/// Switch: POST_FROM_CLOUD_REPLY=off sends these messages on as before (default on).
pub fn post_reply_on() -> bool {
    std::env::var("POST_FROM_CLOUD_REPLY").map_or(true, |v| !v.trim().eq_ignore_ascii_case("off"))
}

/// "send" and "share" are left out: "send the deed photo to the lawyer" is not posting.
const POST_VERBS: &[&str] = &["post", "posting", "publish", "publishing", "upload", "uploading", "finish", "finished", "complete"];
const MEDIA_WORDS: &[&str] = &["photo", "photos", "picture", "pictures", "pic", "pics", "clip", "clips", "reel", "reels"];
const CHANNEL_WORDS: &[&str] = &["channel", "channels", "platform", "platforms", "socials", "everywhere", "youtube", "tiktok", "facebook", "instagram", "threads", "fb", "ig", "yt"];
/// Other jobs that mention a video or a post (drawing, editing, writing): they go on as before.
const OTHER_JOBS: &[&str] = &["make", "create", "design", "draw", "carousel", "static", "edit", "cut", "trim", "write", "script", "caption", "captions", "remind", "reminder"];
const QUESTION_STARTS: &[&str] = &["what", "how", "why", "when", "which", "who", "whose", "where", "is", "are", "was", "were", "do", "does", "did", "should"];

/// He asks the laptop to post a video or photo ("/code post the videoin all the connected channels", "Here is the
/// video", "post it on private"). Free and deterministic: checked before any Claude task or model call.
pub fn is_media_post_ask(text: &str) -> bool {
    let t = text.trim();
    let t = t.strip_prefix('\u{1F3A4}').unwrap_or(t).trim(); // a voice note's transcript starts with the microphone
    let body = strip_code_prefix(t).unwrap_or_else(|| t.to_string());
    if body.is_empty() || body.starts_with('/') || body.chars().count() > 300 {
        return false;
    }
    let l = body.to_lowercase();
    let words: Vec<&str> = l.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|w| !w.is_empty()).collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    if words.is_empty() || has(OTHER_JOBS) {
        return false;
    }
    let asks = l.starts_with("can you") || l.starts_with("could you") || l.starts_with("please");
    if !asks && (l.trim_end().ends_with('?') || QUESTION_STARTS.contains(&words[0])) {
        return false;
    }
    // "video" as a substring too: he typed "videoin"
    let media = l.contains("video") || has(MEDIA_WORDS);
    let verb = has(POST_VERBS);
    let posting = words.iter().any(|w| ["post", "publish", "upload", "share"].contains(w));
    let here = ["here is the", "here's the", "heres the", "this is the", "here is my", "here's my"].iter().any(|p| l.contains(p)) && media;
    let private = words.iter().any(|w| ["private", "privately", "unlisted"].contains(w));
    (media && verb) || here || (posting && (has(CHANNEL_WORDS) || private))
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
    fn asks_to_post_a_video_get_the_cloud_answer_without_a_task() {
        // the messages of 30 Dec 2026 that reached the laptop (it never had the video)
        for t in [
            "/code post the videoin all the connected channels",
            "Post on private",
            "This is the video file finish the task handed before",
            "Here is the video",
            "post the video on youtube and tiktok",
            "Can you upload the video?",
            "please post it on all channels",
            "\u{1F3A4} Post the video on Facebook.",
            "share this photo on instagram",
        ] {
            assert!(is_media_post_ask(t), "{t:?}");
        }
        for t in [
            "Finish this task", // nothing says posting: the task prompt covers it (agent.rs, executor.rs)
            "/code fix the parser",
            "what did we post yesterday?",
            "how many videos went out this week",
            "make a carousel on stamp duty and post it",
            "write a reel script for the Gulshan flat",
            "edit the video, cut the first 3 seconds",
            "today's posts",
            "give me posts for mra",
            "remind me at 5 to post the deed photo to the lawyer",
            "send the deed photo to the lawyer",
            "share the video with the buyer",
            "",
        ] {
            assert!(!is_media_post_ask(t), "{t:?}");
        }
        assert!(POST_FROM_CLOUD.contains("Tap the channels on the video message, then Next, or resend the video."));
        assert!(!POST_FROM_CLOUD.to_lowercase().contains("not connected"));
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
