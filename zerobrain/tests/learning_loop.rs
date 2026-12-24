//! The test-and-learn loop on the laptop, run end to end with the real zb-eval binary against a stand-in model:
//!   1. the syllabus report card runs; every test fails while the bot has no lessons;
//!   2. `--learn on` writes each failure into the call log as a correction, which the evening teaching run
//!      reads (teach::laptop_corrections) and so re-teaches;
//!   3. once the lessons arrive (as cloud sync delivers them), the same report card passes, because each
//!      question now carries its lesson, and nothing more is written for the teacher.
//! The stand-in model answers right only when the question's own lesson is in front of it.

use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use zerobrain::router::http;

async fn stand_in_model() -> String {
    // question -> (a phrase of its lesson's rule, the right answer)
    let mut by_q: HashMap<String, (String, String)> = HashMap::new();
    for l in zerobrain::syllabus::get().units.iter().flat_map(|u| &u.lessons) {
        by_q.insert(l.test.q.clone(), (l.rule.chars().take(40).collect(), l.test.ideal.clone()));
    }
    let by_q = Arc::new(by_q);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(http::serve(l, Arc::new(move |req: http::Request| {
        let by_q = by_q.clone();
        async move {
            let body: Value = serde_json::from_slice(&req.body).unwrap();
            let msgs = body["messages"].as_array().cloned().unwrap_or_default();
            let all: String = msgs.iter().map(|m| m["content"].as_str().unwrap_or("")).collect::<Vec<_>>().join("\n");
            let q = msgs.iter().rev().find(|m| m["role"] == "user").and_then(|m| m["content"].as_str()).unwrap_or("");
            let answer = match by_q.iter().find(|(k, _)| q.contains(k.as_str())) {
                Some((_, (rule, ideal))) if all.contains(rule.as_str()) => ideal.clone(),
                _ => "I'm not sure, let me check and come back to you.".to_string(),
            };
            http::Response::json(200, &json!({"choices": [{"index": 0, "message": {"role": "assistant", "content": answer}, "finish_reason": "stop"}]}))
        }
    })));
    format!("http://{addr}")
}

async fn zb_eval(env: &std::path::Path, data: &std::path::Path) -> String {
    let (env, data) = (env.to_path_buf(), data.to_path_buf());
    let out = tokio::task::spawn_blocking(move || std::process::Command::new(env!("CARGO_BIN_EXE_zb-eval"))
        .args(["--env", env.to_str().unwrap(), "--questions", "syllabus", "--models", "stand-in", "--mode", "baseline"])
        .args(["--data-dir", data.to_str().unwrap(), "--learn", "on", "--delay", "0"])
        .output()
        .unwrap())
    .await
    .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).to_string()
}

#[tokio::test]
async fn failed_syllabus_tests_reach_the_teacher_and_pass_once_taught() {
    let base = stand_in_model().await;
    let dir = tempfile::tempdir().unwrap();
    let env = dir.path().join("eval.env");
    std::fs::write(&env, format!("LLM_BASE_URL={base}\nLLM_API_KEY=test\n")).unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let lessons: Vec<_> = zerobrain::syllabus::get().units.iter().flat_map(|u| u.lessons.clone()).collect();
    let n = lessons.len();

    // 1 and 2: nothing learned yet, so every test fails and each failure is written for the teacher
    let first = zb_eval(&env, &data).await;
    assert!(first.contains(&format!("0/{n} pass")), "{first}");
    assert!(first.contains(&format!("learning: {n} failed syllabus tests")), "{first}");
    let fixes = zerobrain::teach::laptop_corrections(&data, 360, chrono::Utc::now(), 1);
    assert_eq!(fixes.len(), n);
    assert!(fixes.iter().all(|f| f["correction"].as_str().unwrap().starts_with("Syllabus test failed") && !f["q"].as_str().unwrap().is_empty()));

    // 3: the teacher's lessons arrive as lesson- facts (the cloud sync's shape), and the report card passes
    let store = zerobrain::brain::store::MemoryStore::open(&data, 360, vec![]);
    for l in &lessons {
        // the Worker's lessonText format, which the laptop receives as-is
        let text = format!("{} | e.g. Q: {} → A: {}", l.rule, l.example_q, l.example_a);
        store.remember(Some(&format!("lesson-{}", zerobrain::syllabus::topic_slug(&l.topic))), &["lesson".into()], &text).unwrap();
    }
    let second = zb_eval(&env, &data).await;
    let missed: Vec<&str> = second.lines().filter(|l| l.contains(" FAIL")).collect();
    assert!(missed.is_empty(), "lessons the laptop did not put in front of their own test question:\n{}", missed.join("\n"));
    assert!(second.contains(&format!("{n}/{n} pass")) && second.contains("learning: 0 failed"), "{second}");

    // the engine ledger saw both runs: every tested answer is a judged row (why=test) of the model's engine,
    // first all wrong, then all right, so the router learns which engine passes which kind of task
    let rows = zerobrain::engines::EngineLedger::open(&data, 360).rows_at(chrono::Utc::now(), 1);
    let judged: Vec<_> = rows.iter().filter(|r| r.verdict.is_some()).collect();
    assert_eq!(judged.len(), 2 * n, "{rows:?}");
    assert!(judged.iter().all(|r| r.why == "test" && r.engine == "env-stand-in"));
    assert_eq!(judged.iter().filter(|r| r.verdict == Some(1)).count(), n);
}
