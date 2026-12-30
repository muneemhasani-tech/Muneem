//! Skills with `"engine": "free"`: their task runs on OpenCode with a private-safe free brain only (never Claude
//! Code, never Gemini), reads its private SKILL.md copy, and its result is checked in code and becomes one line in
//! the morning brief instead of a message. Zero tokens: fake `claude` and `opencode` programs and a stand-in Worker.

#![cfg(unix)]

mod common;

use common::*;
use zerobrain::memory::MemoryBridge;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEY: &str = "test-edge-key-0123456789";

const GOOD_BRIEF: &str = "# Keyword Brief\n## Primary keyword\nজমি খতিয়ান যাচাই (jomi khatian jachai)\n## Long-tail / supporting variants\n- নামজারি খতিয়ান চেক করার নিয়ম\n## Difficulty note\nVolumes unknown: no volume tool.";

async fn worker() -> (String, Arc<Mutex<Vec<(String, String)>>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let hits: Arc<Mutex<Vec<(String, String)>>> = Default::default();
    let h = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { return };
            let h = h.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                loop {
                    let n = s.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_string();
                        let len: usize = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                        while buf.len() < i + 4 + len {
                            let n = s.read(&mut tmp).await.unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            buf.extend_from_slice(&tmp[..n]);
                        }
                        let path = head.lines().next().unwrap_or("").split_whitespace().nth(1).unwrap_or("").to_string();
                        h.lock().unwrap().push((path, String::from_utf8_lossy(&buf[i + 4..]).to_string()));
                        break;
                    }
                }
                let text = "{\"ok\":true}";
                let _ = s.write_all(format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len()).as_bytes()).await;
            });
        }
    });
    (url, hits)
}

fn script(dir: &Path, name: &str, body: &str) -> String {
    let p = dir.join(name);
    std::fs::write(&p, body).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.display().to_string()
}

/// A fake `opencode run`: logs its arguments, finishes the task block with `result`, prints OpenCode's JSON events.
fn fake_opencode(dir: &Path, result: &str) -> String {
    std::fs::write(dir.join("result.txt"), result).unwrap();
    let body = format!(
        "#!/usr/bin/env python3\nimport os, re, sys, json\nopen(os.path.join({dir:?}, 'opencode.args'), 'a').write(json.dumps(sys.argv[1:]) + '\\n')\np = os.environ['AGENT_MEMORY_PATH']\nt = open(p, encoding='utf-8').read()\nres = open(os.path.join({dir:?}, 'result.txt'), encoding='utf-8').read()\nt = t.replace('Status: IN_PROGRESS', 'Status: COMPLETED', 1)\nt = re.sub(r'- \\*\\*Result:\\*\\* -', lambda m: '- **Result:** brief written', t, count=1)\nopen(p, 'w', encoding='utf-8').write(t)\nprint(json.dumps({{'type':'text','part':{{'text':res}}}}))\nprint(json.dumps({{'type':'step_finish','part':{{'tokens':{{'input':1,'output':1}}}}}}))\n",
        dir = dir.display().to_string()
    );
    script(dir, "opencode", &body)
}

struct Setup {
    e: Env,
    bins: tempfile::TempDir,
    hits: Arc<Mutex<Vec<(String, String)>>>,
}

async fn setup(result: &str, with_skill_md: bool) -> Setup {
    let bins = tempfile::tempdir().unwrap();
    let claude = script(bins.path(), "claude", &format!("#!/bin/sh\ntouch {}/claude-ran\necho '{{\"result\":\"ok\"}}'\n", bins.path().display()));
    let opencode = fake_opencode(bins.path(), result);
    let (url, hits) = worker().await;
    // the private folder holds the skill's SKILL.md; the workspace allowlist covers it
    let free = bins.path().join("skills-free");
    std::fs::create_dir_all(free.join("mra-keywords")).unwrap();
    if with_skill_md {
        std::fs::write(free.join("mra-keywords").join("SKILL.md"), "Research topics and keywords. Write the brief with the three sections.").unwrap();
    }
    let free_s = free.display().to_string();
    // the workspace and the private folder both sit under one allowed root
    let root = bins.path().canonicalize().unwrap();
    std::fs::create_dir_all(root.join("ws")).unwrap();
    let ws_s = root.join("ws").display().to_string();
    let root_s = root.display().to_string();
    let e = env_full(
        |d| {
            write_skill(
                d,
                "mra-keywords",
                serde_json::json!({"name":"mra-keywords","desc":"Keyword research. Free brains only.","kind":"claude","engine":"free",
                    "required_sections":["## Primary keyword","## Long-tail","## Difficulty note"],"figures":"none","brief_from":"## Primary keyword"}),
            )
        },
        &[
            ("ENABLE_HEADLESS_CLAUDE", "true"),
            ("CLAUDE_CAN_READ_DAEMON_SECRETS", "true"),
            ("CLAUDE_BIN", &claude),
            ("OPENCODE_BIN", &opencode),
            ("CODE_ENGINE", "claude"),
            // Gemini is set up too, and must still never be used for a free skill
            ("LLM_BASE_URL", "https://generativelanguage.googleapis.com/v1beta/openai"),
            ("SKILLS_FREE_DIR", &free_s),
            ("EDGE_URL", &url),
            ("EDGE_KEY", KEY),
            ("DEFAULT_WORKSPACE", &ws_s),
            ("CLAUDE_WORKSPACE_ALLOWLIST", &root_s),
        ],
        Scripted::new(vec![], "hi"),
    );
    Setup { e, bins, hits }
}

#[tokio::test]
async fn a_free_skill_runs_on_a_private_free_brain_never_claude_and_lands_as_one_brief_line() {
    let s = setup(GOOD_BRIEF, true).await;
    let e = &s.e;
    e.daemon.handle_text("/skill mra-keywords").await;
    let t = e.bridge.load().unwrap().tasks().last().unwrap().clone();
    assert!(t.directive.starts_with("FREE ENGINE ONLY (skill mra-keywords)"), "{}", t.directive);
    assert!(t.directive.contains("skills-free/mra-keywords/SKILL.md and follow it"));
    e.daemon.process().await.unwrap();
    for _ in 0..300 {
        if e.bridge.load().unwrap().get(&t.id).is_some_and(|x| x.status.is_terminal()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(!s.bins.path().join("claude-ran").exists(), "Claude Code never runs a free skill");
    let args = std::fs::read_to_string(s.bins.path().join("opencode.args")).unwrap_or_else(|_| {
        let t = e.bridge.load().unwrap().get(&t.id).cloned().unwrap();
        panic!("OpenCode never ran: {:?} {}", t.status, t.result)
    });
    assert!(args.contains("opencode/") && !args.contains("zb-gemini"), "a private-safe free brain, never Gemini: {args}");
    // the finished task: checked, one brief line, no message
    let before = e.said().len();
    e.daemon.process().await.unwrap();
    for _ in 0..200 {
        if s.hits.lock().unwrap().iter().any(|(p, _)| p == "/edge/brief/line") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let lines: Vec<serde_json::Value> = s.hits.lock().unwrap().iter().filter(|(p, _)| p == "/edge/brief/line").map(|(_, b)| serde_json::from_str(b).unwrap()).collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["key"], "free:mra-keywords");
    assert_eq!(lines[0]["line"], "🆓 Keyword research: জমি খতিয়ান যাচাই (jomi khatian jachai)");
    assert!(e.said().len() == before || e.said()[before..].iter().all(|m| !m.contains(&t.id)), "no message about the run: {:?}", &e.said()[before..]);
}

#[tokio::test]
async fn a_result_with_made_up_volumes_is_not_shown() {
    let s = setup(&format!("{GOOD_BRIEF}\nIt gets 2,400 searches a month."), true).await;
    let e = &s.e;
    e.daemon.handle_text("/skill mra-keywords").await;
    let id = e.bridge.load().unwrap().tasks().last().unwrap().id.clone();
    e.daemon.process().await.unwrap();
    for _ in 0..300 {
        if e.bridge.load().unwrap().get(&id).is_some_and(|x| x.status.is_terminal()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    e.daemon.process().await.unwrap();
    for _ in 0..200 {
        if s.hits.lock().unwrap().iter().any(|(p, _)| p == "/edge/brief/line") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let line: serde_json::Value = serde_json::from_str(&s.hits.lock().unwrap().iter().find(|(p, _)| p == "/edge/brief/line").unwrap().1).unwrap();
    let l = line["line"].as_str().unwrap();
    assert!(l.contains("didn't pass its check") && !l.contains("2,400") && !l.contains("জমি"), "{l}");
    let log = std::fs::read_to_string(e.daemon.cfg.data_dir.join("freeskill").join("runs.jsonl")).unwrap();
    assert!(log.contains("\"ok\":false") && log.contains("made up"));
}

#[tokio::test]
async fn a_free_skill_without_its_private_skill_md_queues_nothing() {
    let s = setup(GOOD_BRIEF, false).await;
    let e = &s.e;
    e.daemon.handle_text("/skill mra-keywords").await;
    assert!(e.bridge.load().unwrap().tasks().next().is_none());
    assert!(e.said().last().unwrap().contains("SKILL.md is missing"), "{:?}", e.said().last());
}

#[test]
fn engine_free_is_only_for_claude_skills() {
    let d = tempfile::tempdir().unwrap();
    write_skill(d.path(), "x-free", serde_json::json!({"name":"x-free","desc":"d","kind":"laptop","engine":"free"}));
    write_skill(d.path(), "y-free", serde_json::json!({"name":"y-free","desc":"d","kind":"claude","engine":"turbo"}));
    write_skill(d.path(), "z-free", serde_json::json!({"name":"z-free","desc":"d","kind":"claude","engine":"free"}));
    let reg = zerobrain::skills::Registry::load(d.path());
    assert!(reg.get("x-free").is_none() && reg.get("y-free").is_none());
    assert!(reg.get("z-free").is_some_and(|s| s.meta.is_free()));
}

#[test]
fn the_three_drafts_are_valid_free_skills_and_none_is_bundled() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("deploy/skills-free-drafts");
    let reg = zerobrain::skills::Registry::load(&dir);
    for n in ["mra-free-keywords", "mra-free-performance", "mra-free-calendar"] {
        let s = reg.get(n).unwrap_or_else(|| panic!("{n} did not load"));
        assert!(s.meta.is_free() && s.meta.schedule.is_some() && !s.meta.required_sections.is_empty(), "{n}");
        assert!(!Path::new(env!("CARGO_MANIFEST_DIR")).join("skills").join(n).exists(), "{n} must not be bundled");
    }
    assert_eq!(reg.get("mra-free-keywords").unwrap().meta.schedule.as_ref().unwrap().time, "22:30");
}
