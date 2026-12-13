//! Shared-memory client against a fake cloud: what is pushed, what is never pushed, offline queueing, no echo loops.
mod common;
use common::*;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zerobrain::brain::shared::SharedMemory;

#[derive(Default)]
struct Fake {
    requests: Vec<Value>,
    replies: Vec<(u16, Value)>, // consumed in order; empty = a plain "nothing new"
}

async fn serve() -> (String, Arc<Mutex<Fake>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let fake = Arc::new(Mutex::new(Fake::default()));
    let f = fake.clone();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            let f = f.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 8192];
                let body = loop {
                    let n = s.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    let t = String::from_utf8_lossy(&buf).to_string();
                    if let Some((head, rest)) = t.split_once("\r\n\r\n") {
                        assert!(head.to_lowercase().contains("x-edge-key: 0123456789abcdef"), "key header missing");
                        let len: usize = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap())).unwrap_or(0);
                        if rest.len() >= len {
                            break rest[..len].to_string();
                        }
                    }
                };
                let (code, reply) = {
                    let mut g = f.lock().unwrap();
                    g.requests.push(serde_json::from_str(&body).unwrap());
                    if g.replies.is_empty() { (200, json!({ "ok": true, "rev": 0, "turn": 0, "more": false, "facts": [], "turns": [] })) } else { g.replies.remove(0) }
                };
                let b = reply.to_string();
                let _ = s.write_all(format!("HTTP/1.1 {code} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{b}", b.len()).as_bytes()).await;
            });
        }
    });
    (url, fake)
}

fn client(e: &Env, url: &str) -> Arc<SharedMemory> {
    SharedMemory::new(reqwest::Client::new(), url, "0123456789abcdef", e.daemon.store.clone(), e.daemon.agent.clone(), &e.daemon.cfg.data_dir, e.daemon.cfg.secrets())
}
fn env() -> Env {
    env_with(|_| {})
}
fn facts_of(r: &Value) -> Vec<String> {
    r["facts"].as_array().unwrap().iter().map(|f| f["slug"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn facts_go_up_once_and_a_delete_goes_up_as_a_tombstone() {
    let e = env();
    let (url, fake) = serve().await;
    let sm = client(&e, &url);
    e.daemon.store.remember(Some("rent"), &["home".into()], "Rent is 5000").unwrap();
    sm.sync().await.unwrap();
    sm.sync().await.unwrap();
    {
        let g = fake.lock().unwrap();
        assert_eq!(facts_of(&g.requests[0]), vec!["rent"]);
        assert_eq!(g.requests[0]["facts"][0]["text"], "Rent is 5000");
        assert!(g.requests[1]["facts"].as_array().unwrap().is_empty(), "unchanged facts are not re-sent");
        assert_eq!(g.requests[0]["device"], "laptop");
    }
    e.daemon.store.forget("rent").unwrap();
    sm.sync().await.unwrap();
    sm.sync().await.unwrap();
    let g = fake.lock().unwrap();
    assert_eq!(g.requests[2]["facts"][0], json!({ "slug": "rent", "deleted": true }));
    assert!(g.requests[3]["facts"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn cloud_facts_are_applied_deleted_and_never_echoed_back() {
    let e = env();
    let (url, fake) = serve().await;
    let sm = client(&e, &url);
    fake.lock().unwrap().replies.push((200, json!({ "ok": true, "rev": 5, "turn": 0, "more": false, "turns": [],
        "facts": [
          { "slug": "insectech-price", "text": "Larvae sell at 40 per kg", "tags": "insectech,venture", "deleted": 0, "rev": 4 },
          { "slug": "Bad Name", "text": "must be ignored", "tags": "", "deleted": 0, "rev": 5 }
        ] })));
    sm.sync().await.unwrap();
    let f = e.daemon.store.list_facts();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].slug, "insectech-price");
    assert_eq!(f[0].tags, vec!["insectech", "venture"]);
    sm.sync().await.unwrap();
    {
        let g = fake.lock().unwrap();
        assert_eq!(g.requests[1]["rev"], 5, "cursor advanced");
        assert!(g.requests[1]["facts"].as_array().unwrap().is_empty(), "a fact from the cloud is not sent straight back");
    }
    fake.lock().unwrap().replies.push((200, json!({ "ok": true, "rev": 6, "turn": 0, "more": false, "turns": [],
        "facts": [{ "slug": "insectech-price", "text": "", "tags": "", "deleted": 1, "rev": 6 }] })));
    sm.sync().await.unwrap();
    assert!(e.daemon.store.list_facts().is_empty());
    sm.sync().await.unwrap();
    assert!(fake.lock().unwrap().requests.last().unwrap()["facts"].as_array().unwrap().is_empty(), "no tombstone echo");
}

#[tokio::test]
async fn turns_queue_while_offline_survive_a_restart_and_are_redacted() {
    let e = env();
    let sm = client(&e, "http://127.0.0.1:1"); // nothing listens
    sm.push_turn("what is rent? my key is 1234567890:TOKEN-SECRET", "5000");
    assert!(sm.sync().await.is_err());
    assert!(!sm.active());
    drop(sm);
    let (url, fake) = serve().await;
    let sm = client(&e, &url); // a restarted bot, same data dir
    sm.sync().await.unwrap();
    assert!(sm.active());
    let g = fake.lock().unwrap();
    let turns = g.requests[0]["turns"].as_array().unwrap();
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0]["role"], "user");
    assert_eq!(turns[1]["text"], "5000");
    assert!(!g.requests[0].to_string().contains("TOKEN-SECRET"), "secrets never leave the laptop");
    drop(g);
    sm.sync().await.unwrap();
    assert!(fake.lock().unwrap().requests[1]["turns"].as_array().unwrap().is_empty(), "delivered once");
}

#[tokio::test]
async fn pulled_turns_are_logged_for_memory_and_not_pushed_back() {
    let e = env();
    let (url, fake) = serve().await;
    let sm = client(&e, &url);
    fake.lock().unwrap().replies.push((200, json!({ "ok": true, "rev": 0, "turn": 9, "more": false, "facts": [],
        "turns": [{ "id": 8, "source": "cloud", "role": "user", "text": "Zebra marker question" }, { "id": 9, "source": "cloud", "role": "assistant", "text": "Zebra marker answer" }] })));
    sm.sync().await.unwrap();
    sm.sync().await.unwrap();
    let g = fake.lock().unwrap();
    assert_eq!(g.requests[1]["turn"], 9);
    assert!(g.requests[1]["turns"].as_array().unwrap().is_empty(), "cloud turns are not echoed");
    drop(g);
    assert!(e.daemon.store.recent_episodic_at(chrono::Utc::now(), 2000).contains("Zebra marker"));
}

#[tokio::test]
async fn an_old_worker_switches_sync_off_and_a_refused_fact_is_not_retried() {
    let e = env();
    let (url, fake) = serve().await;
    let sm = client(&e, &url);
    fake.lock().unwrap().replies.push((404, json!({})));
    let err = sm.sync().await.unwrap_err().to_string();
    assert!(err.contains("no shared-memory endpoint"), "{err}");
    assert!(!sm.active());
    e.daemon.store.remember(Some("a"), &[], "fact a").unwrap();
    fake.lock().unwrap().replies.push((200, json!({ "ok": true, "rev": 1, "turn": 0, "more": false, "facts": [], "turns": [], "rejected": [{ "slug": "a", "why": "memory is full" }] })));
    sm.sync().await.unwrap();
    sm.sync().await.unwrap();
    assert!(fake.lock().unwrap().requests.last().unwrap()["facts"].as_array().unwrap().is_empty());
}
