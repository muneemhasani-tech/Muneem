//! Engines before Claude Code (docs/AUTONOMY.md section 7), end to end through the daemon with stand-in engines:
//! a request the Fast Brain hands over is done by the engine worker and checked by a second engine with another
//! model; only when that fails twice, or the request changes code or files, does it become a Claude Code task.

mod common;

use anyhow::Result;
use async_trait::async_trait;
use common::*;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};
use zerobrain::engines::{Engine, EngineLedger, Link, RoutedLlm};
use zerobrain::llm::{ChatRequest, LlmProvider, Message};

/// One stand-in engine: scripted replies in order, every request kept.
struct Stand {
    replies: Mutex<VecDeque<String>>,
    seen: Mutex<Vec<ChatRequest>>,
}
impl Stand {
    fn new(r: &[&str]) -> Arc<Stand> {
        Arc::new(Stand { replies: Mutex::new(r.iter().map(|s| s.to_string()).collect()), seen: Mutex::new(vec![]) })
    }
    fn calls(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
    fn last_user(&self, i: usize) -> String {
        let seen = self.seen.lock().unwrap();
        seen[i].messages.iter().rev().find(|m| m.role == "user").map(|m| m.content.clone()).unwrap_or_default()
    }
}
#[async_trait]
impl LlmProvider for Stand {
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        self.seen.lock().unwrap().push(req);
        Ok(Message::new("assistant", &self.replies.lock().unwrap().pop_front().unwrap_or_else(|| "(script ran out)".into())))
    }
}

/// The agent is built before the daemon, the routed provider after it (its ledger lives in the daemon's data folder).
#[derive(Default)]
struct Late(OnceLock<Arc<dyn LlmProvider>>);
#[async_trait]
impl LlmProvider for Late {
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        self.0.get().expect("set").chat(req).await
    }
    fn last_model(&self) -> Option<String> {
        self.0.get().and_then(|l| l.last_model())
    }
}

fn engine(id: &str, strengths: &[&str]) -> Engine {
    Engine {
        id: id.into(),
        provider: "test".into(),
        base_url: "http://127.0.0.1:1".into(),
        model: format!("{id}-model"),
        key: String::new(),
        daily_requests: 1000,
        tools: true,
        vision: false,
        strengths: strengths.iter().map(|s| s.to_string()).collect(),
        runs_on: vec!["laptop".into()],
    }
}

/// Engine a is strong at plans (first for a plan), b is the other model (the checker for a).
fn setup(a: &Arc<Stand>, b: &Arc<Stand>) -> Env {
    let late = Arc::new(Late::default());
    let env = env_full(|_| {}, &[], late.clone());
    let ledger = Arc::new(EngineLedger::open(&env.daemon.cfg.data_dir, 0));
    let links = vec![Link { engine: engine("a", &["plan"]), llm: a.clone() }, Link { engine: engine("b", &[]), llm: b.clone() }];
    let routed = Arc::new(RoutedLlm::new(links, zerobrain::engines::catalog().router.clone(), ledger));
    let _ = late.0.set(routed.clone());
    let _ = env.daemon.router.set(routed);
    env
}

const ASK: &str = "make me a plan for the launch week";

#[tokio::test]
async fn the_engine_worker_answers_and_claude_code_is_not_called() {
    let a = Stand::new(&["DELEGATE_TO_CLAUDE", "Day 1: shoot the walkthrough. Day 2: post it."]);
    let b = Stand::new(&["PASS"]);
    let env = setup(&a, &b);
    env.daemon.handle_text(ASK).await;
    assert!(env.last().contains("Day 1: shoot"), "{:?}", env.said());
    assert!(env.tasks().is_empty(), "no Claude Code task: {:?}", env.tasks());
    assert!(!env.said().iter().any(|s| s.contains("Claude Code")), "no path line when the engines answered: {:?}", env.said());
    assert_eq!((a.calls(), b.calls()), (2, 1));
    assert!(b.last_user(0).contains("REQUEST:") && b.last_user(0).contains("Day 1: shoot"), "the checker sees the request and the answer");
    // the ledger: a's answer judged right by the checker; the owner's /wrong then overrules it
    let rows = env.daemon.engine_ledger.rows_at(chrono::Utc::now(), 1);
    let answer = rows.iter().rev().find(|r| r.engine == "a" && r.ok == 1).unwrap();
    assert_eq!((answer.kind.as_str(), answer.verdict, answer.why.as_str()), ("plan", Some(1), "verify"));
    assert!(rows.iter().any(|r| r.engine == "b" && r.kind == "verify"));
    env.daemon.handle_text("/wrong it should start with the price list").await;
    let rows = env.daemon.engine_ledger.rows_at(chrono::Utc::now(), 1);
    let answer = rows.iter().rev().find(|r| r.engine == "a" && r.ok == 1 && r.kind == "plan").unwrap();
    assert_eq!((answer.verdict, answer.why.as_str()), (Some(0), "fix"));
}

#[tokio::test]
async fn two_failed_checks_hand_the_job_to_claude_code() {
    // a answers, b's check fails it; the retry runs on b with the reason, and a's check fails that too
    let a = Stand::new(&["DELEGATE_TO_CLAUDE", "plan one", "FAIL: still no dates"]);
    let b = Stand::new(&["FAIL: no dates", "plan two"]);
    let env = setup(&a, &b);
    env.daemon.handle_text(ASK).await;
    assert!(env.said().iter().any(|s| s == zerobrain::daemon::ENGINES_FELL_BACK), "{:?}", env.said());
    assert_eq!(env.tasks().len(), 1, "one Claude Code task");
    assert_eq!(env.tasks()[0].1, ASK, "with the owner's own words");
    assert!(b.last_user(1).contains("no dates"), "the retry carries the checker's reason: {}", b.last_user(1));
    let rows = env.daemon.engine_ledger.rows_at(chrono::Utc::now(), 1);
    let judged: Vec<(&str, Option<u8>)> = rows.iter().filter(|r| r.verdict.is_some()).map(|r| (r.engine.as_str(), r.verdict)).collect();
    assert_eq!(judged, vec![("a", Some(0)), ("b", Some(0))]);
}

#[tokio::test]
async fn code_changes_still_go_straight_to_claude_code() {
    let a = Stand::new(&["DELEGATE_TO_CLAUDE"]);
    let b = Stand::new(&[]);
    let env = setup(&a, &b);
    env.daemon.handle_text("update the website files with the new Gulshan prices").await;
    assert_eq!(env.tasks().len(), 1);
    assert_eq!((a.calls(), b.calls()), (1, 0), "no engine worker, no checker");
    assert!(!env.said().iter().any(|s| s == zerobrain::daemon::ENGINES_FELL_BACK));
}

#[tokio::test]
async fn engines_command_shows_todays_table() {
    let a = Stand::new(&["hello back"]);
    let env = setup(&a, &Stand::new(&[]));
    env.daemon.handle_text("hello").await;
    env.daemon.handle_text("/engines").await;
    let t = env.last();
    assert!(t.starts_with("⚙️ Engines today"), "{t}");
    assert!(t.contains("No key here:"), "{t}");
    env.daemon.handle_text("/help").await;
    assert!(env.last().contains("/engines"));
}

/// The Worker's router (edge/src/engines.ts) and this one must give the same order for the same ledger: the
/// cases in edge/test/router-vectors.json are generated from the Worker's implementation.
#[test]
fn route_order_matches_the_workers_test_vectors() {
    use std::collections::HashMap;
    use zerobrain::engines::{catalog, route_order, EngineStat, RouterCfg};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("edge/test/router-vectors.json");
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("edge/test/router-vectors.json")).unwrap();
    let router: RouterCfg = serde_json::from_value(v["router"].clone()).unwrap();
    let cases = v["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    for c in cases {
        let name = c["name"].as_str().unwrap_or("?");
        let engines: Vec<Engine> = c["engines"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| catalog().engines.iter().find(|e| e.id == id.as_str().unwrap()).unwrap_or_else(|| panic!("{name}: unknown engine {id}")).clone())
            .collect();
        let stats: HashMap<String, EngineStat> = c["stats"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(id, s)| {
                        let st = EngineStat {
                            pass: s["pass"].as_u64().unwrap_or(0) as u32,
                            fail: s["fail"].as_u64().unwrap_or(0) as u32,
                            calls_today: s["callsToday"].as_u64().unwrap_or(0) as u32,
                            median_ms: s["medianMs"].as_f64(),
                            quota_last_hour: s["quotaErrLastHour"].as_bool().unwrap_or(false),
                            busy_recent: s["busyRecent"].as_bool().unwrap_or(false),
                        };
                        (id.clone(), st)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let expected: Vec<String> = c["expected"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
        assert_eq!(route_order(&engines, c["kind"].as_str().unwrap(), &stats, &router), expected, "{name}");
    }
}
