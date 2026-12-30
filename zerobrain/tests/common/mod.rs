#![allow(dead_code)]
//! Shared helpers for the conformance and stress suites.

use anyhow::Result;
use async_trait::async_trait;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use zerobrain::agent::Agent;
use zerobrain::config::Config;
use zerobrain::daemon::Daemon;
use zerobrain::llm::{ChatRequest, LlmProvider, Message};
use zerobrain::memory::fs_bridge::FsBridge;
use zerobrain::notify::Notifier;
use zerobrain::scheduler::Scheduler;
use zerobrain::state::State;

/// Scripted model: pops replies, then repeats `fallback`. Records every request.
pub struct Scripted {
    pub replies: Mutex<VecDeque<String>>,
    pub fallback: String,
    pub requests: Mutex<Vec<ChatRequest>>,
    pub delay_ms: u64,
}
impl Scripted {
    pub fn new(r: Vec<String>, fallback: &str) -> Arc<Scripted> {
        Arc::new(Scripted { replies: Mutex::new(r.into()), fallback: fallback.into(), requests: Mutex::new(vec![]), delay_ms: 0 })
    }
    pub fn slow(fallback: &str, delay_ms: u64) -> Arc<Scripted> {
        Arc::new(Scripted { replies: Mutex::new(VecDeque::new()), fallback: fallback.into(), requests: Mutex::new(vec![]), delay_ms })
    }
    pub fn calls(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
    pub fn prompts(&self) -> Vec<String> {
        self.requests.lock().unwrap().iter().map(|r| r.messages.iter().map(|m| m.content.clone()).collect::<Vec<_>>().join("\n")).collect()
    }
}
#[async_trait]
impl LlmProvider for Scripted {
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        self.requests.lock().unwrap().push(req);
        if self.delay_ms > 0 {
            tokio::time::sleep(std::time::Duration::from_millis(self.delay_ms)).await;
        }
        let r = self.replies.lock().unwrap().pop_front().unwrap_or_else(|| self.fallback.clone());
        Ok(Message::new("assistant", &r))
    }
}

pub struct Failing;
#[async_trait]
impl LlmProvider for Failing {
    async fn chat(&self, _: ChatRequest) -> Result<Message> {
        anyhow::bail!("429 rate limited")
    }
}

pub fn x_post_s(salt: &str, i: usize) -> String {
    format!("alpha{salt}{i} bravo{salt}{i} charlie{salt}{i} delta{salt}{i} echo{salt}{i} foxtrot{salt}{i}.\nmrarealestatebd.com")
}
pub fn threads_post_s(salt: &str, i: usize) -> String {
    format!("hook{salt}{i} one{salt}{i} two{salt}{i} three{salt}{i}.\n\nblock{salt}{i} four{salt}{i} five{salt}{i} six{salt}{i} seven{salt}{i}.\n\nfinal{salt}{i} eight{salt}{i} niner{salt}{i} ten{salt}{i} eleven{salt}{i}.\n\nmrarealestatebd.com")
}
pub fn linkedin_post_s(salt: &str, i: usize) -> String {
    format!("open{salt}{i} sharp{salt}{i} line{salt}{i} here{salt}{i}.\n\npara{salt}{i} about{salt}{i} zeta{salt}{i} detail{salt}{i} more{salt}{i}.\n\nanother{salt}{i} paragraph{salt}{i} on{salt}{i} eta{salt}{i} lesson{salt}{i}.\n\nmrarealestatebd.com\n\n#dhaka #property #mra")
}
pub fn x_post(i: usize) -> String {
    x_post_s("", i)
}
pub fn threads_post(i: usize) -> String {
    threads_post_s("", i)
}
pub fn linkedin_post(i: usize) -> String {
    linkedin_post_s("", i)
}
/// A full valid day. `salt` makes every word unique so different days never count as repeats.
pub fn good_json_salted(salt: &str) -> String {
    let arr = |f: &dyn Fn(&str, usize) -> String, n: usize| (0..n).map(|i| serde_json::json!({"topic": format!("topic {salt} {i}"), "text": f(salt, i)})).collect::<Vec<_>>();
    serde_json::json!({"x": arr(&x_post_s, 5), "threads": arr(&threads_post_s, 5), "linkedin": arr(&linkedin_post_s, 3)}).to_string()
}
pub fn good_json() -> String {
    good_json_salted("")
}

/// Every message sent (`.0`), and the ones that came with buttons, with their keyboard (`.1`).
#[derive(Default)]
pub struct Sink(pub Mutex<Vec<String>>, pub Mutex<Vec<(String, serde_json::Value)>>);
#[async_trait]
impl Notifier for Sink {
    async fn send(&self, text: &str) -> Result<()> {
        self.0.lock().unwrap().push(text.to_string());
        Ok(())
    }
    async fn send_with_buttons(&self, text: &str, keyboard: &serde_json::Value) -> Result<()> {
        self.0.lock().unwrap().push(text.to_string());
        self.1.lock().unwrap().push((text.to_string(), keyboard.clone()));
        Ok(())
    }
}

pub struct Env {
    pub _dir: tempfile::TempDir,
    pub daemon: Arc<Daemon>,
    pub sink: Arc<Sink>,
    pub bridge: Arc<FsBridge>,
    pub skills_dir: PathBuf,
    pub ws: PathBuf,
    pub llm: Arc<dyn LlmProvider>,
}
impl Env {
    pub fn said(&self) -> Vec<String> {
        self.sink.0.lock().unwrap().clone()
    }
    pub fn last(&self) -> String {
        self.said().last().cloned().unwrap_or_default()
    }
    /// The last message's buttons as (label, callback data), or empty when it had none.
    pub fn last_buttons(&self) -> Vec<(String, String)> {
        let said = self.said();
        let kb = self.sink.1.lock().unwrap();
        match kb.last() {
            Some((t, k)) if Some(t) == said.last() => k["inline_keyboard"]
                .as_array()
                .map(|rows| rows.iter().flat_map(|r| r.as_array().cloned().unwrap_or_default()).map(|b| (b["text"].as_str().unwrap_or("").to_string(), b["callback_data"].as_str().unwrap_or("").to_string())).collect())
                .unwrap_or_default(),
            _ => vec![],
        }
    }
    pub fn tasks(&self) -> Vec<(String, String)> {
        use zerobrain::memory::MemoryBridge;
        self.bridge.load().unwrap().tasks().map(|t| (t.id.clone(), t.directive.clone())).collect()
    }
}

pub fn env_full(prep: impl FnOnce(&Path), extra: &[(&str, &str)], llm: Arc<dyn LlmProvider>) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let ws = root.join("ws");
    let mem = root.join("mem").join("AGENT_MEMORY.md");
    let data = root.join("data");
    for p in [&ws, mem.parent().unwrap(), &data] {
        std::fs::create_dir_all(p).unwrap();
    }
    let skills_dir = data.join("skills");
    std::fs::create_dir_all(&skills_dir).unwrap();
    prep(&skills_dir);
    let mut m: HashMap<String, String> = HashMap::new();
    for (k, v) in [("TELEGRAM_BOT_TOKEN", "1234567890:TOKEN-SECRET"), ("TELEGRAM_USER_ID", "42"), ("LLM_BASE_URL", "http://127.0.0.1:1"), ("LLM_API_KEY", "llm-secret-key"), ("LLM_MODEL", "m")] {
        m.insert(k.into(), v.into());
    }
    m.insert("AGENT_MEMORY_PATH".into(), mem.display().to_string());
    m.insert("DATA_DIR".into(), data.display().to_string());
    m.insert("ENABLE_HEADLESS_CLAUDE".into(), "false".into());
    m.insert("DEFAULT_WORKSPACE".into(), ws.display().to_string());
    // the browser memory check reads a fake meminfo, so tests don't depend on the machine's free memory
    let meminfo = root.join("meminfo");
    std::fs::write(&meminfo, "MemAvailable: 4096000 kB\nSwapFree: 2048000 kB\n").unwrap();
    m.insert("ZB_MEMINFO".into(), meminfo.display().to_string());
    m.insert("CLAUDE_WORKSPACE_ALLOWLIST".into(), ws.display().to_string());
    for (k, v) in extra {
        m.insert((*k).into(), (*v).into());
    }
    let cfg = Arc::new(Config::from_map(&m).unwrap());
    let bridge = Arc::new(FsBridge::new(&mem).unwrap());
    let sched = Arc::new(Scheduler::load(&data, 0, 10).unwrap());
    let state = Arc::new(Mutex::new(State::in_memory()));
    let sink = Arc::new(Sink::default());
    let agent = Arc::new(Agent::new(llm.clone(), vec![], cfg.secrets()));
    let daemon = Daemon::new(cfg, bridge.clone(), llm.clone(), agent, sink.clone(), sched, state);
    Env { _dir: dir, daemon, sink, bridge, skills_dir, ws, llm }
}
pub fn env_with(prep: impl FnOnce(&Path)) -> Env {
    env_full(prep, &[], Scripted::new(vec![], &good_json()))
}

pub fn write_skill(dir: &Path, name: &str, json: serde_json::Value) {
    std::fs::create_dir_all(dir.join(name)).unwrap();
    std::fs::write(dir.join(name).join("skill.json"), json.to_string()).unwrap();
    std::fs::write(dir.join(name).join("SKILL.md"), format!("# {name}\nbody")).unwrap();
}

pub fn png(path: &Path, w: u32, h: u32) {
    let mut b = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, b'I', b'H', b'D', b'R'];
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.extend([8, 2, 0, 0, 0, 0, 0, 0, 0]);
    std::fs::write(path, b).unwrap();
}

pub fn day(s: &str) -> chrono::NaiveDate {
    s.parse().unwrap()
}

/// Tiny deterministic PRNG so fuzz runs are reproducible without a new dependency.
pub struct Rng(pub u64);
impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}
