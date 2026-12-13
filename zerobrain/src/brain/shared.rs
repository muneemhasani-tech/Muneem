//! Shared memory: the owner's facts and recent chat turns live in the cloud Worker's D1 database, and this client keeps
//! the laptop's copy in step, so the bot remembers a conversation whether it happened here or in the cloud.
//!
//! - Facts: last write wins by the server's revision counter (no clock comparison). Unchanged facts are never re-sent.
//!   A fact deleted here is sent as a tombstone; one deleted in the cloud is deleted here.
//! - Turns: only finished owner chat exchanges answered by the Fast Brain are pushed (never commands, forwarded or fetched
//!   text, skill output). Turns pulled from the cloud are logged and seeded into the agent's history, never pushed back.
//! - Offline is normal: the outbox and cursors persist in `<data dir>/shared/sync.json`; a failed sync just retries.
//! - An older Worker without `/edge/mem/sync` answers 404: sync switches itself off and the old edge_log path keeps working.

use crate::agent::Agent;
use crate::brain::store::{clean, slugify, MemoryStore, Origin, MAX_FACT_CHARS};
use crate::config::redact;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const MAX_OUTBOX: usize = 200;
const PUSH_FACTS: usize = 50;
const PUSH_TURNS: usize = 40;
const MAX_TURN_CHARS: usize = 4000;
const MAX_ROUNDS: usize = 5;

#[derive(Default, Serialize, Deserialize)]
struct SyncState {
    rev: i64,
    turn: i64,
    /// (role, text) waiting to go to the cloud, oldest first
    outbox: Vec<(String, String)>,
    /// slug -> fingerprint of what the cloud has from us (or sent us)
    pushed: BTreeMap<String, String>,
}

pub struct SharedMemory {
    http: reqwest::Client,
    url: String,
    key: String,
    store: Arc<MemoryStore>,
    agent: Arc<Agent>,
    path: PathBuf,
    secrets: Vec<String>,
    st: Mutex<SyncState>,
    wake: tokio::sync::Notify,
    /// Some(true) = last sync worked, Some(false) = Worker has no memory endpoint (404), None = unknown/failing
    working: Mutex<Option<bool>>,
}

/// Stable (across Rust versions) fingerprint of a fact.
fn fp(tags: &[String], text: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in tags.join(",").bytes().chain([0u8]).chain(text.bytes()) {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

impl SharedMemory {
    pub fn new(http: reqwest::Client, edge_url: &str, key: &str, store: Arc<MemoryStore>, agent: Arc<Agent>, data_dir: &std::path::Path, secrets: Vec<String>) -> Arc<SharedMemory> {
        let path = data_dir.join("shared").join("sync.json");
        let st = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Arc::new(SharedMemory {
            http,
            url: format!("{}/edge/mem/sync", edge_url.trim_end_matches('/')),
            key: key.to_string(),
            store,
            agent,
            path,
            secrets,
            st: Mutex::new(st),
            wake: tokio::sync::Notify::new(),
            working: Mutex::new(None),
        })
    }

    /// True while sync is working, so the heartbeat path need not also log the cloud's replies (that would double them).
    pub fn active(&self) -> bool {
        *self.working.lock().unwrap() == Some(true)
    }

    /// Ask the loop to sync now (a fact changed).
    pub fn nudge(&self) {
        self.wake.notify_one();
    }

    /// Queue one finished owner exchange for the cloud.
    pub fn push_turn(&self, q: &str, a: &str) {
        let prep = |t: &str| clean(&redact(t, &self.secrets), MAX_TURN_CHARS);
        let (q, a) = (prep(q), prep(a));
        if q.is_empty() || a.is_empty() {
            return;
        }
        {
            let mut s = self.st.lock().unwrap();
            s.outbox.push(("user".into(), q));
            s.outbox.push(("assistant".into(), a));
            let n = s.outbox.len();
            if n > MAX_OUTBOX {
                s.outbox.drain(..n - MAX_OUTBOX);
            }
            self.save(&s);
        }
        self.nudge();
    }

    fn save(&self, s: &SyncState) {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let tmp = self.path.with_extension("tmp");
        if let Ok(t) = serde_json::to_string(s) {
            if std::fs::write(&tmp, t).is_ok() {
                let _ = std::fs::rename(&tmp, &self.path);
            }
        }
    }

    /// Runs forever: sync every 30 s, or at once when nudged.
    pub async fn run(self: Arc<Self>) {
        loop {
            if let Err(e) = self.sync().await {
                eprintln!("shared memory: {e}");
            }
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_secs(30)) => {}
                _ = self.wake.notified() => { tokio::time::sleep(Duration::from_millis(800)).await }
            }
        }
    }

    /// One sync: push what changed here, pull what changed elsewhere (repeats while the cloud says there is more).
    pub async fn sync(&self) -> Result<()> {
        for _ in 0..MAX_ROUNDS {
            match self.round().await {
                Ok(more) => {
                    *self.working.lock().unwrap() = Some(true);
                    if !more {
                        return Ok(());
                    }
                }
                Err(e) => {
                    let unavailable = e.to_string().contains("HTTP 404");
                    *self.working.lock().unwrap() = if unavailable { Some(false) } else { None };
                    return Err(if unavailable { anyhow!("the Worker has no shared-memory endpoint yet (deploy the new Worker); sync is off") } else { e });
                }
            }
        }
        Ok(())
    }

    async fn round(&self) -> Result<bool> {
        // 1. what changed here
        let local = self.store.try_list_facts();
        let mut push = Vec::new(); // (slug, json, Some(fingerprint) | None for tombstone)
        let (rev, turn, turns) = {
            let s = self.st.lock().unwrap();
            if let Some(local) = &local {
                for f in local {
                    let print = fp(&f.tags, &f.text);
                    if s.pushed.get(&f.slug) != Some(&print) && push.len() < PUSH_FACTS {
                        push.push((f.slug.clone(), json!({ "slug": f.slug, "text": f.text, "tags": f.tags }), Some(print)));
                    }
                }
                for slug in s.pushed.keys() {
                    if !local.iter().any(|f| &f.slug == slug) && push.len() < PUSH_FACTS {
                        push.push((slug.clone(), json!({ "slug": slug, "deleted": true }), None));
                    }
                }
            }
            (s.rev, s.turn, s.outbox.iter().take(PUSH_TURNS).cloned().collect::<Vec<_>>())
        };
        let body = json!({
            "rev": rev, "turn": turn, "device": "laptop",
            "facts": push.iter().map(|p| p.1.clone()).collect::<Vec<_>>(),
            "turns": turns.iter().map(|(r, t)| json!({ "role": r, "text": t })).collect::<Vec<_>>(),
        });
        let resp = self
            .http
            .post(&self.url)
            .header("x-edge-key", &self.key)
            .timeout(Duration::from_secs(20))
            .json(&body)
            .send()
            .await
            .map_err(|e| anyhow!("sync failed: {}", e.without_url()))?;
        if !resp.status().is_success() {
            return Err(anyhow!("sync refused: HTTP {}", resp.status().as_u16()));
        }
        let v: Value = resp.json().await.map_err(|e| anyhow!("sync bad body: {}", e.without_url()))?;
        if v["ok"] != true {
            return Err(anyhow!("sync refused: {}", v["description"].as_str().unwrap_or("not ok")));
        }

        // 2. the cloud has what we sent: remember that (a fact the cloud refused is logged, not retried forever)
        for r in v["rejected"].as_array().into_iter().flatten() {
            eprintln!("shared memory: cloud refused '{}': {}", r["slug"].as_str().unwrap_or("?"), r["why"].as_str().unwrap_or("?"));
        }
        {
            let mut s = self.st.lock().unwrap();
            for (slug, _, print) in &push {
                match print {
                    Some(p) => {
                        s.pushed.insert(slug.clone(), p.clone());
                    }
                    None => {
                        s.pushed.remove(slug);
                    }
                }
            }
            let sent = turns.len().min(s.outbox.len());
            s.outbox.drain(..sent);
            self.save(&s);
        }

        // 3. what changed elsewhere
        let mut pulled_turns: Vec<(String, String)> = Vec::new();
        for f in v["facts"].as_array().into_iter().flatten() {
            self.apply_fact(f);
        }
        for t in v["turns"].as_array().into_iter().flatten() {
            let (role, text) = (t["role"].as_str().unwrap_or(""), clean(&redact(t["text"].as_str().unwrap_or(""), &self.secrets), MAX_TURN_CHARS));
            if text.is_empty() {
                continue;
            }
            if role == "assistant" {
                self.store.log("cloud_reply", Origin::System, &text, false);
            } else {
                self.store.log("cloud_question", Origin::Owner, &text, false);
            }
            pulled_turns.push((role.to_string(), text));
        }
        if !pulled_turns.is_empty() {
            self.agent.absorb_turns(&pulled_turns);
        }
        let mut s = self.st.lock().unwrap();
        s.rev = v["rev"].as_i64().unwrap_or(s.rev).max(s.rev);
        s.turn = v["turn"].as_i64().unwrap_or(s.turn).max(s.turn);
        self.save(&s);
        Ok(v["more"] == true)
    }

    /// Apply one fact the cloud sent. The name must already be a clean slug; the text goes through the same limits as
    /// anything the owner types here. Its fingerprint is recorded as stored so it is not sent straight back.
    fn apply_fact(&self, f: &Value) {
        let Some(slug) = f["slug"].as_str() else { return };
        if slug.is_empty() || slug != slugify(slug) {
            return;
        }
        if f["deleted"].as_i64().unwrap_or(0) != 0 || f["deleted"] == true {
            if self.store.forget(slug).is_ok() {
                self.st.lock().unwrap().pushed.remove(slug);
            }
            return;
        }
        let text = f["text"].as_str().unwrap_or("");
        if text.trim().is_empty() || text.chars().count() > MAX_FACT_CHARS {
            return;
        }
        let tags: Vec<String> = f["tags"].as_str().unwrap_or("").split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect();
        let same = self.store.list_facts().iter().any(|x| x.slug == slug && x.text == text && x.tags == tags);
        if !same && self.store.remember(Some(slug), &tags, text).is_err() {
            return;
        }
        if let Some(x) = self.store.list_facts().into_iter().find(|x| x.slug == slug) {
            self.st.lock().unwrap().pushed.insert(slug.to_string(), fp(&x.tags, &x.text));
        }
    }
}
