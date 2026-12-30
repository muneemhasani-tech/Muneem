//! The privacy filter (src/privacy.rs): the cases shared with the Worker (edge/test/privacy-vectors.json), and the
//! one choke point in the router, so a fallback engine after a failed first engine is scrubbed too (P15).

use anyhow::Result;
use async_trait::async_trait;
use std::sync::{Arc, Mutex};
use zerobrain::engines::{with_turn, Engine, EngineLedger, Link, RoutedLlm, TurnTag};
use zerobrain::llm::{ChatRequest, LlmProvider, Message};

#[test]
fn shared_vectors_match_the_worker() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("edge/test/privacy-vectors.json");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let cases = v["cases"].as_array().unwrap();
    assert!(cases.len() >= 14);
    for c in cases {
        let id = c["id"].as_str().unwrap();
        let input = c["in"].as_str().unwrap();
        let r = zerobrain::privacy::filter_texts(c["class"].as_str(), &[], &[input]);
        if c["blocked"].as_bool() == Some(true) {
            assert!(r.is_err(), "{id} should be refused, got {r:?}");
        } else {
            let (out, _) = r.unwrap_or_else(|e| panic!("{id} refused: {e}"));
            assert_eq!(out[0], c["out"].as_str().unwrap(), "{id}");
        }
    }
}

struct Seen {
    fail: std::sync::atomic::AtomicBool,
    seen: Mutex<Vec<String>>,
}
#[async_trait]
impl LlmProvider for Seen {
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        self.seen.lock().unwrap().push(req.messages.iter().map(|m| m.content.clone()).collect::<Vec<_>>().join("\n"));
        if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
            anyhow::bail!("HTTP 503 server error");
        }
        Ok(Message::new("assistant", "ok"))
    }
}

fn engine(id: &str) -> Engine {
    Engine { id: id.into(), provider: "test".into(), base_url: "http://127.0.0.1:1".into(), model: format!("{id}-model"), key: String::new(), daily_requests: 1000, tools: true, vision: false, strengths: vec!["chat".into()], runs_on: vec!["laptop".into()] }
}

#[tokio::test]
async fn p15_the_fallback_engine_sees_the_scrubbed_text_and_a_seller_turn_reaches_no_engine() {
    let d = tempfile::tempdir().unwrap();
    let a = Arc::new(Seen { fail: false.into(), seen: Mutex::new(vec![]) });
    let b = Arc::new(Seen { fail: false.into(), seen: Mutex::new(vec![]) });
    let links = vec![Link { engine: engine("a"), llm: a.clone() }, Link { engine: engine("b"), llm: b.clone() }];
    let r = RoutedLlm::new(links, zerobrain::engines::catalog().router.clone(), Arc::new(EngineLedger::open(d.path(), 0)));
    // the engine the router tries first fails, so the second one answers
    let first = r.order_for("chat", false, &[])[0].clone();
    if first == "a" { &a } else { &b }.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    let req = ChatRequest { messages: vec![Message::new("user", "call 01700000001 about the 1450 sqft flat")], ..Default::default() };
    let m = r.chat(req.clone()).await.unwrap();
    assert_eq!(m.content, "ok");
    let all: Vec<String> = a.seen.lock().unwrap().iter().chain(b.seen.lock().unwrap().iter()).cloned().collect();
    assert_eq!(all.len(), 2, "first engine failed, the second answered");
    for s in &all {
        assert!(s.contains("[PHONE]") && !s.contains("01700000001") && s.contains("1450 sqft"), "{s}");
    }
    let tag = TurnTag { data_class: Some("seller".into()), ..TurnTag::new("chat", "t-seller") };
    let e = with_turn(tag, r.chat(req)).await.unwrap_err();
    assert!(format!("{e:#}").contains("privacy_block"), "{e:#}");
    assert_eq!(a.seen.lock().unwrap().len() + b.seen.lock().unwrap().len(), 2, "no engine saw the seller turn");
}

#[tokio::test]
async fn a_lead_turn_reaches_a_free_engine_with_phones_hidden_but_customer_and_seller_turns_do_not() {
    // the owner's decision (31 Dec): lead data stays on the free models; phones stay scrubbed
    let d = tempfile::tempdir().unwrap();
    let f = Arc::new(Seen { fail: false.into(), seen: Mutex::new(vec![]) });
    let r = RoutedLlm::new(vec![Link { engine: engine("free1"), llm: f.clone() }], zerobrain::engines::catalog().router.clone(), Arc::new(EngineLedger::open(d.path(), 0)));
    let req = ChatRequest { messages: vec![Message::new("user", "lead @test_user commented 'price?' on the 1450 sqft flat, call 01700000001")], ..Default::default() };
    let tag = TurnTag { data_class: Some("lead".into()), ..TurnTag::new("chat", "t-lead") };
    assert_eq!(with_turn(tag, r.chat(req.clone())).await.unwrap().content, "ok");
    let s = f.seen.lock().unwrap()[0].clone();
    assert!(s.contains("@test_user") && s.contains("price?") && s.contains("1450 sqft") && s.contains("[PHONE]") && !s.contains("01700000001"), "{s}");
    for c in ["customer", "seller"] {
        let tag = TurnTag { data_class: Some(c.into()), ..TurnTag::new("chat", "t-x") };
        let e = with_turn(tag, r.chat(req.clone())).await.unwrap_err();
        assert!(format!("{e:#}").contains("privacy_block"), "{c}: {e:#}");
    }
    assert_eq!(f.seen.lock().unwrap().len(), 1, "only the lead turn reached the engine");
}

#[tokio::test]
async fn the_plain_chain_wrapper_scrubs_too() {
    let inner = Arc::new(Seen { fail: false.into(), seen: Mutex::new(vec![]) });
    let p = zerobrain::engines::Private::new(inner.clone());
    p.chat(ChatRequest { messages: vec![Message::new("user", "mail x@example.com, dag 3381")], ..Default::default() }).await.unwrap();
    assert_eq!(inner.seen.lock().unwrap()[0], "mail [EMAIL], dag 3381");
}

#[tokio::test]
async fn an_engine_named_in_private_engines_may_take_a_lead_turn_but_still_sees_scrubbed_text() {
    // only this test uses engine "pv", so setting the variable can't change the others
    std::env::set_var("PRIVATE_ENGINES", "pv");
    let d = tempfile::tempdir().unwrap();
    let pv = Arc::new(Seen { fail: false.into(), seen: Mutex::new(vec![]) });
    let r = RoutedLlm::new(vec![Link { engine: engine("pv"), llm: pv.clone() }], zerobrain::engines::catalog().router.clone(), Arc::new(EngineLedger::open(d.path(), 0)));
    let tag = TurnTag { data_class: Some("lead".into()), ..TurnTag::new("chat", "t-pv") };
    let req = ChatRequest { messages: vec![Message::new("user", "lead wants 5 katha, call 01700000001")], ..Default::default() };
    let m = with_turn(tag, r.chat(req)).await.unwrap();
    assert_eq!(m.content, "ok");
    let s = pv.seen.lock().unwrap()[0].clone();
    assert!(s.contains("[PHONE]") && s.contains("5 katha") && !s.contains("01700000001"), "{s}");
}
