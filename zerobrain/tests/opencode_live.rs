//! The free engine end to end, with the real OpenCode program and pretend brains (tests/fixtures/oc_mock.mjs).
//! Opt-in: runs only when ZB_OPENCODE_BIN points at an `opencode` binary and `node` is installed, e.g.
//!   ZB_OPENCODE_BIN=$(command -v opencode) cargo test --test opencode_live
use std::path::PathBuf;
use std::process::Stdio;
use zerobrain::engines::EngineLedger;
use zerobrain::opencode::{run_with, Brain, Job};

fn brain(id: &str, port: u16) -> Brain {
    Brain {
        id: id.into(),
        label: id.into(),
        provider: format!("zb-{id}"),
        model: "glm".into(),
        base_url: Some(format!("http://127.0.0.1:{port}/v1")),
        key: Some(format!("key-of-{id}")),
        private_ok: true,
        daily_runs: 0,
    }
}

fn mock(port: u16, fail: bool, ws: &std::path::Path, log: &std::path::Path) -> std::process::Child {
    let c = std::process::Command::new("node")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/oc_mock.mjs"))
        .env("PORT", port.to_string())
        .env("FAIL", if fail { "429" } else { "" })
        .env("WS", ws)
        .stderr(std::fs::File::create(log).unwrap())
        .spawn()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(800));
    c
}

#[tokio::test]
async fn a_busy_brain_hands_on_and_the_next_one_does_the_job() {
    let Ok(bin) = std::env::var("ZB_OPENCODE_BIN") else {
        eprintln!("skipped: set ZB_OPENCODE_BIN to run the free engine end to end");
        return;
    };
    let d = tempfile::tempdir().unwrap();
    let ws = d.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.canonicalize().unwrap();
    let (l1, l2) = (d.path().join("busy.log"), d.path().join("good.log"));
    let mut busy = mock(8793, true, &ws, &l1);
    let mut good = mock(8794, false, &ws, &l2);
    let ledger = EngineLedger::open(d.path(), 0);
    let job = Job {
        reference: "TASK-20261224-120000".into(),
        prompt: "Write hello.txt".into(),
        system: "You are ZeroBrain's coding engine. LESSON-CHECK".into(),
        ws: ws.clone(),
        extra_dirs: vec![PathBuf::from(d.path())],
        allowed_tools: "Edit,Write,Read,Bash(git status:*)".into(),
        agents: zerobrain::swarm::agents_json(zerobrain::swarm::SwarmMode::On),
        mcp: None,
        instructions: vec![],
        private: true,
        max_steps: 10,
        env: vec![],
    };
    let home = d.path().join("home");
    let ran = run_with(&bin, &[brain("busy", 8793), brain("good", 8794)], &job, &ledger, Some(&reqwest::Client::new()), |mut cmd| {
        let home = home.clone();
        async move {
            cmd.env("HOME", &home).env("XDG_CONFIG_HOME", home.join(".config")).env("XDG_DATA_HOME", home.join(".data"));
            // the pretend brains need no model list from the internet
            cmd.env("OPENCODE_DISABLE_MODELS_FETCH", "1");
            cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
            tokio::time::timeout(std::time::Duration::from_secs(180), cmd.output()).await.map_err(|_| "timed out".to_string())?.map_err(|e| e.to_string())
        }
    })
    .await
    .unwrap();
    let _ = busy.kill();
    let _ = good.kill();
    let good_log = std::fs::read_to_string(&l2).unwrap();
    assert!(ran.ok, "tried: {:?}", ran.tried);
    assert_eq!(ran.brain, "good");
    assert_eq!(ran.tried[0].0, "busy");
    assert!(ran.tried[0].1.starts_with("quota: HTTP 429 before starting"), "the busy brain is skipped before OpenCode starts: {:?}", ran.tried);
    assert_eq!(ran.outcome.text, "Done: wrote hello.txt.");
    assert!(ran.outcome.tools >= 1);
    assert_eq!(std::fs::read_to_string(ws.join("hello.txt")).unwrap(), "hi from the pretend brain\n");
    // its key reached its own brain, the rules reached the model, and bash and the web were not offered freely
    assert!(good_log.contains("Bearer key-o"), "{good_log}");
    assert!(good_log.contains("LESSON-CHECK"), "the system prompt reaches the model");
    assert!(!good_log.contains("webfetch"), "the web is off when the tool list has no WebFetch");
    let rows = ledger.rows_at(chrono::Utc::now(), 1);
    assert_eq!(rows.iter().map(|r| (r.engine.as_str(), r.ok)).collect::<Vec<_>>(), vec![("busy", 0), ("good", 1)]);
}
