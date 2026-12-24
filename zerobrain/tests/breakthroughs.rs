//! Sentient's breakthroughs that ZeroBrain lacked, rebuilt in our own code (Sentient is AGPL; nothing copied):
//! adding to a running answer (steering), a stop switch in code, the "said it would but didn't" nudge, and a
//! guard so a model rewrite of a memory cannot silently drop a name, place or number.

use async_trait::async_trait;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};
use zerobrain::agent::{Agent, Turn};
use zerobrain::agent_guard as g;
use zerobrain::broker::{Broker, Tier};
use zerobrain::llm::{ChatRequest, LlmProvider, Message, ToolCall, ToolSpec};
use zerobrain::tools::Tool;

type Hook = Box<dyn Fn(&Agent) + Send + Sync>;

/// Plays back one reply per call; an optional hook runs on a given call (to send a message mid-answer).
struct Script {
    replies: Mutex<VecDeque<Message>>,
    seen: Mutex<Vec<ChatRequest>>,
    agent: Arc<OnceLock<Arc<Agent>>>,
    hook_at: usize,
    hook: Option<Hook>,
}
#[async_trait]
impl LlmProvider for Script {
    async fn chat(&self, req: ChatRequest) -> anyhow::Result<Message> {
        let n = {
            let mut s = self.seen.lock().unwrap();
            s.push(req);
            s.len()
        };
        if n == self.hook_at {
            if let (Some(h), Some(a)) = (&self.hook, self.agent.get()) {
                h(a);
            }
        }
        Ok(self.replies.lock().unwrap().pop_front().unwrap_or_else(|| Message::new("assistant", "")))
    }
}

/// A tool that can run a hook on the agent while it works (the owner typing during a tool step).
struct Step {
    agent: Arc<OnceLock<Arc<Agent>>>,
    hook: Option<Hook>,
    ran: Arc<Mutex<usize>>,
}
#[async_trait]
impl Tool for Step {
    fn spec(&self) -> ToolSpec {
        ToolSpec { name: "echo".into(), description: "echo".into(), parameters: json!({"type":"object","properties":{"x":{"type":"integer"}}}) }
    }
    async fn call(&self, a: Value) -> anyhow::Result<String> {
        *self.ran.lock().unwrap() += 1;
        if let (Some(h), Some(ag)) = (&self.hook, self.agent.get()) {
            h(ag);
        }
        Ok(format!("echo:{}", a["x"]))
    }
}

fn say(t: &str) -> Message {
    Message::new("assistant", t)
}
fn call(name: &str, args: &str) -> Message {
    Message { role: "assistant".into(), tool_calls: vec![ToolCall { id: "c1".into(), name: name.into(), arguments: args.into(), extra: None }], ..Default::default() }
}

struct Built {
    agent: Arc<Agent>,
    llm: Arc<Script>,
    ran: Arc<Mutex<usize>>,
}
fn build(replies: Vec<Message>, llm_hook: Option<(usize, Hook)>, tool_hook: Option<Hook>) -> Built {
    let cell: Arc<OnceLock<Arc<Agent>>> = Arc::new(OnceLock::new());
    let (hook_at, hook) = match llm_hook {
        Some((n, h)) => (n, Some(h)),
        None => (0, None),
    };
    let llm = Arc::new(Script { replies: Mutex::new(replies.into()), seen: Mutex::new(vec![]), agent: cell.clone(), hook_at, hook });
    let ran = Arc::new(Mutex::new(0));
    let tool: Arc<dyn Tool> = Arc::new(Step { agent: cell.clone(), hook: tool_hook, ran: ran.clone() });
    let broker = Arc::new(Broker::empty().rule("echo", Tier::Auto, false).rule("memory_write", Tier::Auto, false));
    let agent = Arc::new(Agent::with_broker(llm.clone(), vec![tool], vec![], broker));
    let _ = cell.set(agent.clone());
    Built { agent, llm, ran }
}
fn answer(t: Turn) -> String {
    match t {
        Turn::Answer(a) => a,
        Turn::Delegate => panic!("delegated"),
    }
}

// ---------------------------------------------------------------- steering

#[tokio::test]
async fn a_message_sent_during_a_tool_step_joins_the_running_answer() {
    let b = build(
        vec![call("echo", r#"{"x":1}"#), say("Price is 50 lakh, about 41,000 USD.")],
        None,
        Some(Box::new(|a: &Agent| assert!(a.try_steer("also give it in dollars")))),
    );
    let out = answer(b.agent.respond_or_delegate("price of the Purbachal plot?", "").await.unwrap());
    assert_eq!(out, "Price is 50 lakh, about 41,000 USD.");
    let seen = b.llm.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    let last = seen[1].messages.iter().map(|m| m.content.clone()).collect::<Vec<_>>().join("\n");
    assert!(last.contains(g::STEER_PREFIX) && last.contains("also give it in dollars"), "{last}");
    assert!(b.agent.take_late_steer().is_empty());
}

#[tokio::test]
async fn a_message_sent_while_the_final_answer_is_written_is_answered_too() {
    let b = build(
        vec![say("Purbachal: 50 lakh."), say("Purbachal: 50 lakh. Bashundhara: 80 lakh.")],
        Some((1, Box::new(|a: &Agent| assert!(a.try_steer("and Bashundhara?"))))),
        None,
    );
    let out = answer(b.agent.respond_or_delegate("price in Purbachal?", "").await.unwrap());
    assert_eq!(out, "Purbachal: 50 lakh. Bashundhara: 80 lakh.");
    assert_eq!(b.llm.seen.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn steering_is_refused_when_no_answer_is_running_and_untrusted_runs_never_take_it() {
    let b = build(vec![say("ok")], None, None);
    assert!(!b.agent.try_steer("hello"), "no turn running: the message is handled on its own");
    // a run over text the owner did not write never picks up owner messages
    let b = build(
        vec![call("echo", r#"{"x":1}"#), say("done")],
        None,
        Some(Box::new(|a: &Agent| {
            let _ = a.try_steer("owner text");
        })),
    );
    b.agent.respond_once("forwarded text", "").await.unwrap();
    let all = b.llm.seen.lock().unwrap().iter().flat_map(|r| r.messages.iter().map(|m| m.content.clone())).collect::<Vec<_>>().join("\n");
    assert!(!all.contains("owner text"));
}

// ---------------------------------------------------------------- stop switch

#[tokio::test]
async fn stop_ends_a_running_answer_at_its_next_step_and_nothing_runs_until_resume() {
    let b = build(
        vec![call("echo", r#"{"x":1}"#), say("back on")],
        None,
        Some(Box::new(|a: &Agent| a.stop())),
    );
    let out = answer(b.agent.respond_or_delegate("do two steps", "").await.unwrap());
    assert!(out.starts_with("⏹ Stopped"), "{out}");
    assert_eq!(*b.ran.lock().unwrap(), 1);
    assert_eq!(b.llm.seen.lock().unwrap().len(), 1, "no model call after the stop");
    // while stopped, no model call at all
    let again = answer(b.agent.respond_or_delegate("hi", "").await.unwrap());
    assert!(again.starts_with("⏹ Stopped"));
    assert_eq!(b.llm.seen.lock().unwrap().len(), 1);
    b.agent.resume();
    let back = answer(b.agent.respond_or_delegate("hi", "").await.unwrap());
    assert_eq!(back, "back on", "after /resume it answers again");
}

// ---------------------------------------------------------------- announce-only nudge

#[tokio::test]
async fn a_reply_that_only_promises_to_check_is_nudged_into_doing_it() {
    let b = build(vec![say("Let me check that for you now."), call("echo", r#"{"x":7}"#), say("It is 7.")], None, None);
    let out = answer(b.agent.respond_or_delegate("what is x?", "").await.unwrap());
    assert_eq!(out, "It is 7.");
    assert_eq!(*b.ran.lock().unwrap(), 1);
    let seen = b.llm.seen.lock().unwrap();
    assert!(seen[1].messages.iter().any(|m| m.content == g::ANNOUNCE_NUDGE));
}

#[tokio::test]
async fn the_promise_nudge_is_said_once() {
    let b = build(vec![say("Let me check that."), say("Let me check that.")], None, None);
    let out = answer(b.agent.respond_or_delegate("what is x?", "").await.unwrap());
    assert_eq!(out, "Let me check that.");
    assert_eq!(b.llm.seen.lock().unwrap().len(), 2);
}

// ---------------------------------------------------------------- memory guard

#[tokio::test]
async fn a_model_rewrite_of_a_memory_cannot_silently_drop_a_place_or_number() {
    use zerobrain::brain::store::MemoryStore;
    use zerobrain::tools::memory_write::MemoryWriteTool;
    let dir = tempfile::tempdir().unwrap();
    let store = Arc::new(MemoryStore::open(dir.path(), 360, vec![]));
    store.remember(Some("rahim"), &[], "Rahim lives in Banani, phone 01711000000").unwrap();
    let t = MemoryWriteTool { store: store.clone() };
    let out = t.call(json!({"op":"remember","name":"rahim","text":"Rahim lives in Gulshan"})).await.unwrap();
    assert!(out.starts_with("not saved") && out.contains("01711000000") && out.contains("banani"), "{out}");
    assert!(g::is_failure(&out), "the agent must not think it saved");
    assert_eq!(store.list_facts()[0].text, "Rahim lives in Banani, phone 01711000000");
    // keeping the details is fine, and so is replacing after the owner agreed
    t.call(json!({"op":"remember","name":"rahim","text":"Rahim lives in Banani, Road 11, phone 01711000000"})).await.unwrap();
    assert!(store.list_facts()[0].text.contains("Road 11"));
    t.call(json!({"op":"remember","name":"rahim","text":"Rahim lives in Gulshan","replace":true})).await.unwrap();
    assert_eq!(store.list_facts()[0].text, "Rahim lives in Gulshan");
}

// ---------------------------------------------------------------- read-only calls side by side

struct Slow {
    name: &'static str,
    untrusted: bool,
    read_only: bool,
}
#[async_trait]
impl Tool for Slow {
    fn spec(&self) -> ToolSpec {
        ToolSpec { name: self.name.into(), description: "slow read".into(), parameters: json!({"type":"object","properties":{"x":{"type":"integer"}}}) }
    }
    fn returns_untrusted(&self) -> bool {
        self.untrusted
    }
    fn read_only(&self) -> bool {
        self.read_only
    }
    async fn call(&self, a: Value) -> anyhow::Result<String> {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        Ok(format!("{}:{}", self.name, a["x"]))
    }
}
fn calls(list: &[(&str, &str)]) -> Message {
    Message {
        role: "assistant".into(),
        tool_calls: list.iter().enumerate().map(|(i, (n, a))| ToolCall { id: format!("c{i}"), name: (*n).into(), arguments: (*a).into(), extra: None }).collect(),
        ..Default::default()
    }
}

#[tokio::test]
async fn several_read_only_calls_run_side_by_side_and_come_back_in_order() {
    let llm = Arc::new(Script { replies: Mutex::new(vec![calls(&[("read_a", r#"{"x":1}"#), ("read_b", r#"{"x":2}"#), ("read_a", r#"{"x":3}"#)]), say("done")].into()), seen: Mutex::new(vec![]), agent: Default::default(), hook_at: 0, hook: None });
    let b = Arc::new(Broker::empty().rule("read_a", Tier::Auto, true).rule("read_b", Tier::Auto, true));
    let tools: Vec<Arc<dyn Tool>> = vec![Arc::new(Slow { name: "read_a", untrusted: false, read_only: true }), Arc::new(Slow { name: "read_b", untrusted: false, read_only: true })];
    let a = Agent::with_broker(llm.clone(), tools, vec![], b);
    let t = std::time::Instant::now();
    assert_eq!(a.respond("read all three", "").await.unwrap(), "done");
    assert!(t.elapsed() < std::time::Duration::from_millis(800), "three 300 ms reads took {:?}", t.elapsed());
    let seen = llm.seen.lock().unwrap();
    let outs: Vec<String> = seen[1].messages.iter().filter(|m| m.role == "tool").map(|m| m.content.clone()).collect();
    assert_eq!(outs, vec!["read_a:1", "read_b:2", "read_a:3"]);
}

#[tokio::test]
async fn a_page_read_alongside_a_send_still_blocks_the_send() {
    let llm = Arc::new(Script { replies: Mutex::new(vec![calls(&[("web_a", r#"{"x":1}"#), ("web_b", r#"{"x":2}"#), ("email_send", r#"{"x":3}"#)]), say("ok")].into()), seen: Mutex::new(vec![]), agent: Default::default(), hook_at: 0, hook: None });
    let b = Arc::new(Broker::empty().rule("web_a", Tier::Auto, true).rule("web_b", Tier::Auto, true).rule("email_send", Tier::Auto, false));
    let tools: Vec<Arc<dyn Tool>> = vec![Arc::new(Slow { name: "web_a", untrusted: true, read_only: true }), Arc::new(Slow { name: "web_b", untrusted: true, read_only: true }), Arc::new(Slow { name: "email_send", untrusted: false, read_only: false })];
    let a = Agent::with_broker(llm.clone(), tools, vec![], b);
    a.respond("read these", "").await.unwrap();
    let seen = llm.seen.lock().unwrap();
    let outs: Vec<String> = seen[1].messages.iter().filter(|m| m.role == "tool").map(|m| m.content.clone()).collect();
    assert!(outs[0].contains("web_a:1") && outs[1].contains("web_b:2"), "{outs:?}");
    assert!(outs[2].starts_with("denied by policy"), "the send after a page read must be refused: {outs:?}");
}
