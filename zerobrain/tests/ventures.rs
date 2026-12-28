//! The laptop bot knows all four ventures, and MRA's Data Center notes never leak into the others' answers.

mod common;
use async_trait::async_trait;
use common::*;
use std::sync::{Arc, Mutex};
use zerobrain::llm::{ChatRequest, LlmProvider, Message};

/// Records every request; answers triage with "self" and chat with a fixed line.
#[derive(Default)]
struct Spy(Mutex<Vec<ChatRequest>>);
#[async_trait]
impl LlmProvider for Spy {
    async fn chat(&self, req: ChatRequest) -> anyhow::Result<Message> {
        let j = req.json_mode;
        self.0.lock().unwrap().push(req);
        Ok(Message::new("assistant", if j { r#"{"route":"self","confidence":0.9}"# } else { "ok" }))
    }
}
impl Spy {
    fn chat_system(&self) -> Vec<String> {
        self.0.lock().unwrap().iter().filter(|r| !r.json_mode).filter_map(|r| r.messages.iter().find(|m| m.role == "system").map(|m| m.content.clone())).collect()
    }
}

const MRA_NOTES: &str = "# MRA Data Center\n\n## 1. Who MRA Is\nMRA-MARKER sells property in Dhaka. Stamp duty and registration tax notes live here.\n\n## 8. Legal and Wording Rules\nMRA-MARKER registration tax and stamp duty: verify before you pay.\n";

fn env_spy() -> (Env, Arc<Spy>) {
    let spy = Arc::new(Spy::default());
    let e = env_full(|_| {}, &[], spy.clone());
    let dir = e.skills_dir.parent().unwrap().join("reference");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("MRA_DATA_CENTER.md"), MRA_NOTES).unwrap();
    (e, spy)
}

#[tokio::test]
async fn insectech_question_gets_the_real_profile_and_no_mra_notes() {
    let (e, spy) = env_spy();
    e.daemon.handle_text("What does InsecTech do, and what is the registration tax on it?").await;
    let sys = spy.chat_system();
    assert!(!sys.is_empty(), "the chat model was called: {:?}", e.said());
    let s = &sys[0];
    assert!(s.contains("Black Soldier Fly") && s.contains("NOT a cybersecurity"), "{s}");
    assert!(s.contains("Aqualight") && s.contains("Student Consultancy") && s.contains("MRA Real Estate"), "all four ventures present");
    assert!(!s.contains("MRA-MARKER"), "MRA's Data Center must not be mixed into another venture's answer");
}

#[tokio::test]
async fn mra_question_still_gets_the_data_center() {
    let (e, spy) = env_spy();
    e.daemon.handle_text("What is the registration tax and stamp duty for an MRA flat?").await;
    let s = spy.chat_system().into_iter().next().expect("chat call");
    assert!(s.contains("MRA-MARKER"), "MRA grounding still works: {s}");
}

#[tokio::test]
async fn unnamed_question_gets_the_compact_profile_only() {
    let (e, spy) = env_spy();
    e.daemon.handle_text("hello there").await;
    let s = spy.chat_system().into_iter().next().expect("chat call");
    assert!(s.contains("Owner's ventures:") && s.contains("InsecTech"), "{s}");
    assert!(!s.contains("NOT a cybersecurity"), "the full profile loads only when a venture is named");
}

#[tokio::test]
async fn venture_notes_are_saved_tagged_and_come_back_for_that_venture_only() {
    let (e, spy) = env_spy();
    e.daemon.handle_text("/venture insectech Larvae harvest cycle is 14 days").await;
    assert!(e.last().contains("noted for InsecTech"), "{}", e.last());
    e.daemon.handle_text("/venture aqualight Pilot site is a fish farm").await;
    e.daemon.handle_text("/venture nope something").await;
    assert!(e.last().contains("Which venture?"));
    e.daemon.handle_text("how long is the insectech harvest cycle?").await;
    let s = spy.chat_system().pop().unwrap();
    let section = s.split("## Your notes on InsecTech").nth(1).and_then(|r| r.split("\n\n").next()).unwrap_or_default();
    assert!(section.contains("Larvae harvest cycle is 14 days") && !section.contains("fish farm"), "notes section: {section:?}");
    assert!(!s.contains("## Your notes on Aqualight"), "another venture's notes are not loaded");
    e.daemon.handle_text("/ventures").await;
    let l = e.last();
    assert!(l.contains("• InsecTech: Black Soldier Fly (BSF) biotech. 1 note.") && l.contains("• Aqualight: Saltwater battery cleantech. 1 note.") && l.contains("• MRA Real Estate: Dhaka property brokerage. No notes yet."), "{l}");
    assert!(!l.contains("Rule:") && !l.contains("/venture"), "no prompt rules or typed commands: {l}");
}
