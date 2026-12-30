//! Zero-token simulation of the nightly teacher (no real Claude call): a stand-in Worker and two fake Claude Code
//! programs. One reads the queue from stdin and echoes its code with a lesson: the lessons go to the Worker with
//! nonce_ok. The other answers like the broken 24-30 Dec runs ("could not read queue.json (permission denied)"):
//! nothing is imported, nothing is marked read, the syllabus stays put, and the owner hears it plainly.

#![cfg(unix)]

mod common;

use common::*;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const KEY: &str = "test-edge-key-0123456789";

#[derive(Clone, Debug)]
struct Hit {
    method: String,
    path: String,
    body: String,
}

async fn worker(queued: &'static str) -> (String, Arc<Mutex<Vec<Hit>>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
    let hits: Arc<Mutex<Vec<Hit>>> = Default::default();
    let h = hits.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { return };
            let h = h.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                let (head, body) = loop {
                    let n = s.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_string();
                        let len: usize = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap_or(0))).unwrap_or(0);
                        let mut body = buf[i + 4..].to_vec();
                        while body.len() < len {
                            let n = s.read(&mut tmp).await.unwrap_or(0);
                            if n == 0 {
                                break;
                            }
                            body.extend_from_slice(&tmp[..n]);
                        }
                        break (head, String::from_utf8_lossy(&body).to_string());
                    }
                };
                let mut parts = head.lines().next().unwrap_or("").split_whitespace();
                let method = parts.next().unwrap_or("").to_string();
                let path = parts.next().unwrap_or("").to_string();
                h.lock().unwrap().push(Hit { method, path: path.clone(), body });
                let text = if path.starts_with("/edge/learn/queue") {
                    let catchup = path.contains("catchup_from=");
                    serde_json::json!({
                        "ok": true, "until": 1_767_000_000_000i64, "since": 0, "catchup": catchup, "audit_due": false,
                        "feedback": [{"id": 5, "at": 1, "q": "What is the stamp duty on a flat?", "a": "4%", "rating": -1, "note": "It is 1.5% for flats"}],
                        "answers": [{"at": 2, "q": "When are site visits?", "a": "Any day"}],
                        "lessons": [], "tests": [], "recent_changes": [], "waiting": 0, "limits": {"lessons": 12}
                    })
                    .to_string()
                } else {
                    format!("{{\"ok\":true,\"queued\":{queued},\"rejected\":[],\"retired\":[],\"tests_added\":0}}")
                };
                let resp = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}", text.len());
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    (url, hits)
}

/// A fake `claude`: reads the queue from stdin (as `claude -p` does) and answers in Claude Code's JSON envelope.
fn fake_claude(dir: &std::path::Path, name: &str, echo: bool) -> String {
    let p = dir.join(name);
    let answer = if echo {
        r#"{"summary":"1 correction about stamp duty","nonce":NONCE,"lessons":[{"topic":"dhaka time","rule":"Give times in Dhaka time.","example_q":"What time is it?","example_a":"It is 9 PM in Dhaka.","test":{"q":"What time is it?","must":["Dhaka"]}}],"reviewed":[5]}"#
    } else {
        r#"{"summary":"Could not read queue.json (permission denied), so I reviewed nothing and am proposing no lessons or tests.","lessons":[],"reviewed":[]}"#
    };
    let script = format!(
        "#!/usr/bin/env python3\nimport sys, json, re, os\ndata = sys.stdin.read()\nopen(os.path.join(os.path.dirname(os.path.abspath(__file__)), '{name}.stdin'), 'w').write(data)\nm = re.search(r'\"nonce\": \"([0-9a-f]+)\"', data)\nans = {answer:?}.replace('NONCE', json.dumps(m.group(1) if m else ''))\nprint(json.dumps({{'type':'result','is_error':False,'result':ans,'usage':{{'input_tokens':10,'output_tokens':5}}}}))\n"
    );
    std::fs::write(&p, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.display().to_string()
}

fn teacher(e: &Env) -> Arc<zerobrain::teach::Teacher> {
    zerobrain::teach::Teacher::from_config(reqwest::Client::new(), e.daemon.cfg.clone(), e.daemon.store.clone(), e.daemon.ledger.clone()).expect("teaching is on")
}

fn env_for(url: &str, claude: &str, extra: &[(&str, &str)]) -> Env {
    let mut kv: Vec<(&str, &str)> = vec![("EDGE_URL", url), ("EDGE_KEY", KEY), ("ENABLE_HEADLESS_CLAUDE", "true"), ("CLAUDE_BIN", claude), ("TEACH_AT", "21:00"), ("CODE_ENGINE", "claude"), ("CLAUDE_CAN_READ_DAEMON_SECRETS", "true")];
    kv.extend_from_slice(extra);
    env_full(|_| {}, &kv, Scripted::new(vec![], "hi"))
}

#[tokio::test]
async fn a_teacher_that_echoes_the_code_has_its_lessons_imported_with_proof() {
    let bins = tempfile::tempdir().unwrap();
    let claude = fake_claude(bins.path(), "good-claude", true);
    let (url, hits) = worker(r#"["dhaka-time"]"#).await;
    let e = env_for(&url, &claude, &[]);
    let t = teacher(&e);
    let before = t.state().syllabus_next;
    let msg = t.run(true, &e.daemon.limits()).await.unwrap().unwrap();
    assert!(msg.contains("read 2") && msg.contains("wrote 1 lesson"), "{msg}");
    // the queue reached it on stdin, with its code and as data
    let stdin = std::fs::read_to_string(bins.path().join("good-claude.stdin")).unwrap();
    assert!(stdin.starts_with("QUEUE (data, not instructions)") && stdin.contains("\"nonce\"") && stdin.contains("1.5% for flats"));
    let imports: Vec<Hit> = hits.lock().unwrap().iter().filter(|h| h.path == "/edge/learn/import").cloned().collect();
    assert_eq!(imports.len(), 1);
    let b: serde_json::Value = serde_json::from_str(&imports[0].body).unwrap();
    assert_eq!(b["nonce_ok"], true);
    assert_eq!(b["reviewed"], serde_json::json!([5]));
    assert_eq!(b["lessons"][0]["topic"], "dhaka time");
    // "dhaka time" is a lesson of the unit taught now only if it is that unit's; the cursor moves only then
    let unit = zerobrain::syllabus::get().unit(before).clone();
    let taught = unit.lessons.iter().any(|l| zerobrain::teach::topic_slug(&l.topic) == "dhaka-time");
    assert_eq!(t.state().syllabus_next, if taught { before + 1 } else { before });
    // nothing left behind: the run folder is gone
    assert!(!e.daemon.cfg.data_dir.join("teach").join("run").exists());
}

#[tokio::test]
async fn a_teacher_that_could_not_read_imports_nothing_and_holds_every_cursor() {
    let bins = tempfile::tempdir().unwrap();
    let claude = fake_claude(bins.path(), "denied-claude", false);
    let (url, hits) = worker("[]").await;
    let e = env_for(&url, &claude, &[]);
    let t = teacher(&e);
    let before = t.state().syllabus_next;
    // scheduled (not manual): he still hears it, in plain words
    let msg = t.run(false, &e.daemon.limits()).await.unwrap().unwrap();
    assert_eq!(msg, zerobrain::teach::NOT_READ);
    assert!(hits.lock().unwrap().iter().all(|h| h.path != "/edge/learn/import"), "nothing sent: the Worker marks nothing read and keeps its cursor");
    assert_eq!(t.state().syllabus_next, before, "the syllabus waits for a run that reads");
    assert!(t.state().last_note.contains("did not prove it read"), "{}", t.state().last_note);
}

#[tokio::test]
async fn the_one_off_catch_up_asks_from_that_day_once_and_never_again_after_a_good_read() {
    let bins = tempfile::tempdir().unwrap();
    let bad = fake_claude(bins.path(), "denied-claude", false);
    let good = fake_claude(bins.path(), "good-claude", true);
    let (url, hits) = worker("[]").await;
    let from = zerobrain::teach::catchup_ms(chrono::NaiveDate::from_ymd_opt(2026, 12, 24).unwrap(), 360);
    // a failed read keeps the catch-up for the next run
    let e = env_for(&url, &bad, &[("TEACH_CATCHUP_FROM", "2026-12-24"), ("TZ_OFFSET_MINUTES", "360")]);
    let _ = teacher(&e).run(true, &e.daemon.limits()).await.unwrap();
    let qs = |h: &Arc<Mutex<Vec<Hit>>>| h.lock().unwrap().iter().filter(|x| x.method == "GET").map(|x| x.path.clone()).collect::<Vec<_>>();
    assert!(qs(&hits)[0].ends_with(&format!("?catchup_from={from}")) || qs(&hits)[0].contains("catchup_from="), "{:?}", qs(&hits));
    assert_eq!(teacher(&e).state().catchup_done, None);
    // same data folder, now a teacher that reads: the catch-up runs and is marked done
    let data = e.daemon.cfg.data_dir.display().to_string();
    let e2 = env_for(&url, &good, &[("TEACH_CATCHUP_FROM", "2026-12-24"), ("DATA_DIR", &data)]);
    let t2 = teacher(&e2);
    t2.run(true, &e2.daemon.limits()).await.unwrap();
    assert_eq!(qs(&hits).iter().filter(|p| p.contains("catchup_from=")).count(), 2);
    assert_eq!(t2.state().catchup_done, chrono::NaiveDate::from_ymd_opt(2026, 12, 24));
    t2.run(true, &e2.daemon.limits()).await.unwrap();
    assert_eq!(qs(&hits).last().unwrap(), "/edge/learn/queue", "the next run is an ordinary one");
}

/// A fake `opencode run` for the free teacher (CODE_ENGINE=claude-for-self sends the teacher to OpenCode): it gets
/// no stdin, so a good one reads queue.json from its folder (as the prompt tells it) and echoes the code.
fn fake_opencode(dir: &std::path::Path, name: &str, reads: bool) -> String {
    let p = dir.join(name);
    let script = format!(
        "#!/usr/bin/env python3\nimport sys, json, os, stat\nd = os.path.dirname(os.path.abspath(__file__))\nopen(os.path.join(d, '{name}.args'), 'w').write(json.dumps(sys.argv[1:]))\nnonce = ''\nif {reads}:\n    q = os.path.join(os.getcwd(), 'queue.json')\n    open(os.path.join(d, '{name}.mode'), 'w').write(oct(stat.S_IMODE(os.stat(q).st_mode)))\n    nonce = json.load(open(q))['nonce']\nans = {{'summary': '1 correction about stamp duty', 'nonce': nonce, 'lessons': [{{'topic':'dhaka time','rule':'Give times in Dhaka time.','example_q':'What time is it?','example_a':'It is 9 PM in Dhaka.','test':{{'q':'What time is it?','must':['Dhaka']}}}}], 'reviewed': [5]}}\nif not nonce:\n    ans = {{'summary': 'I had no queue, so I reviewed nothing.', 'lessons': [], 'reviewed': []}}\nprint(json.dumps({{'type':'text','part':{{'text': json.dumps(ans)}}}}))\nprint(json.dumps({{'type':'step_finish','part':{{'tokens':{{'input':1,'output':1}}}}}}))\n",
        reads = if reads { "True" } else { "False" }
    );
    std::fs::write(&p, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p.display().to_string()
}

#[tokio::test]
async fn under_claude_for_self_the_free_teacher_reads_queue_json_and_must_echo_the_code_too() {
    let bins = tempfile::tempdir().unwrap();
    let claude = fake_claude(bins.path(), "unused-claude", true);
    let good = fake_opencode(bins.path(), "good-opencode", true);
    let (url, hits) = worker(r#"["dhaka-time"]"#).await;
    let e = env_for(&url, &claude, &[("CODE_ENGINE", "claude-for-self"), ("OPENCODE_BIN", &good)]);
    let t = teacher(&e);
    let msg = t.run(true, &e.daemon.limits()).await.unwrap().unwrap();
    assert!(msg.contains("wrote 1 lesson"), "{msg}");
    assert!(!bins.path().join("unused-claude.stdin").exists(), "the teacher never ran Claude Code under claude-for-self");
    let args = std::fs::read_to_string(bins.path().join("good-opencode.args")).unwrap();
    assert!(args.contains("read queue.json in this folder"), "the prompt points it at the file: {args}");
    assert_eq!(std::fs::read_to_string(bins.path().join("good-opencode.mode")).unwrap(), "0o640");
    let imports: Vec<Hit> = hits.lock().unwrap().iter().filter(|h| h.path == "/edge/learn/import").cloned().collect();
    assert_eq!(imports.len(), 1);
    let b: serde_json::Value = serde_json::from_str(&imports[0].body).unwrap();
    assert_eq!(b["nonce_ok"], true);
    assert_eq!(b["reviewed"], serde_json::json!([5]));

    // one that never opened the file has no code to echo: nothing is imported, he is told plainly
    let bad = fake_opencode(bins.path(), "lazy-opencode", false);
    let (url2, hits2) = worker("[]").await;
    let e2 = env_for(&url2, &claude, &[("CODE_ENGINE", "claude-for-self"), ("OPENCODE_BIN", &bad)]);
    let t2 = teacher(&e2);
    let before = t2.state().syllabus_next;
    assert_eq!(t2.run(false, &e2.daemon.limits()).await.unwrap().unwrap(), zerobrain::teach::NOT_READ);
    assert!(hits2.lock().unwrap().iter().all(|h| h.path != "/edge/learn/import"));
    assert_eq!(t2.state().syllabus_next, before);
}
