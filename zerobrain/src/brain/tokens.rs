//! Token ledger + Heavy Brain budget. Fast Brain numbers are the provider's real `usage` when it sends one and
//! ESTIMATES (chars/4) otherwise; Heavy Brain numbers come from `claude -p --output-format json` when present.
//! The per-engine ledger (src/engines.rs) is kept alongside this one, not instead of it.

use crate::llm::{ChatRequest, LlmProvider, Message};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;

/// Conservative charge when a headless run gives no usage numbers (timeout, crash, unparsable output).
pub const FALLBACK_HEAVY_TOKENS: u64 = 20_000;

pub fn estimate(s: &str) -> u64 {
    (s.chars().count() as u64).div_ceil(4)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BrainKind {
    Fast,
    Heavy,
}

impl BrainKind {
    fn as_str(self) -> &'static str {
        match self {
            BrainKind::Fast => "fast",
            BrainKind::Heavy => "heavy",
        }
    }
}

#[derive(Serialize, Deserialize, Debug, Clone)]
pub struct Entry {
    pub ts: i64,
    pub brain: String,
    pub class: String,
    pub input: u64,
    pub output: u64,
    pub usd: f64,
    pub estimated: bool,
}

#[derive(Default, Debug, Clone, PartialEq)]
pub struct Totals {
    pub fast_calls: u64,
    pub fast_tokens: u64,
    pub heavy_runs: u64,
    pub heavy_tokens: u64,
    pub heavy_usd: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// 0 = unlimited.
    pub heavy_tokens: u64,
    pub heavy_usd: Option<f64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum HeavyDecision {
    Run,
    Defer(String),
    /// the owner's own job may start, but it may pass the day's budget: he gets this plain warning
    Warn(String),
}

pub struct Ledger {
    dir: PathBuf,
    tz_min: i32,
    /// Headless runs still in progress: id -> tokens set aside for each until it reports (then released).
    reserved: std::sync::Mutex<std::collections::HashMap<u64, u64>>,
    next_id: std::sync::atomic::AtomicU64,
}

/// Tokens set aside for one running headless job; released when it drops (its real usage is in the ledger by then).
pub struct Reservation {
    ledger: Arc<Ledger>,
    id: u64,
}
impl Drop for Reservation {
    fn drop(&mut self) {
        self.ledger.reserved.lock().unwrap().remove(&self.id);
    }
}

impl Ledger {
    pub fn open(data_dir: &std::path::Path, tz_min: i32) -> Ledger {
        Ledger { dir: data_dir.join("ledger").join("tokens"), tz_min, reserved: Default::default(), next_id: Default::default() }
    }

    pub fn day_of(&self, ts: DateTime<Utc>) -> NaiveDate {
        (ts + Duration::minutes(self.tz_min as i64)).date_naive()
    }

    fn file(&self, day: NaiveDate) -> PathBuf {
        self.dir.join(format!("{day}.jsonl"))
    }

    pub fn record(&self, brain: BrainKind, class: &str, input: u64, output: u64, usd: f64, estimated: bool) {
        self.record_at(Utc::now(), brain, class, input, output, usd, estimated)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_at(&self, now: DateTime<Utc>, brain: BrainKind, class: &str, input: u64, output: u64, usd: f64, estimated: bool) {
        let e = Entry {
            ts: now.timestamp(),
            brain: brain.as_str().into(),
            class: class.chars().take(32).collect(),
            input,
            output,
            usd: if usd.is_finite() && usd >= 0.0 { usd } else { 0.0 },
            estimated,
        };
        let Ok(line) = serde_json::to_string(&e) else { return };
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        // One small O_APPEND write per entry: concurrent callers cannot interleave inside a line.
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.file(self.day_of(now))) {
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }

    pub fn totals_on(&self, day: NaiveDate) -> Totals {
        let mut t = Totals::default();
        let Ok(text) = std::fs::read_to_string(self.file(day)) else { return t };
        for e in text.lines().filter_map(|l| serde_json::from_str::<Entry>(l).ok()) {
            if e.brain == "heavy" {
                t.heavy_runs += 1;
                t.heavy_tokens += e.input + e.output;
                t.heavy_usd += e.usd;
            } else {
                t.fast_calls += 1;
                t.fast_tokens += e.input + e.output;
            }
        }
        t
    }

    pub fn today(&self) -> Totals {
        self.totals_on(self.day_of(Utc::now()))
    }

    /// Set aside `tokens` for a headless job that is starting.
    pub fn reserve(self: &Arc<Self>, tokens: u64) -> Reservation {
        let id = self.next_id.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.reserved.lock().unwrap().insert(id, tokens);
        Reservation { ledger: self.clone(), id }
    }

    /// (jobs running, tokens set aside for them)
    pub fn reserved(&self) -> (usize, u64) {
        let r = self.reserved.lock().unwrap();
        (r.len(), r.values().sum())
    }

    /// Before a new headless run: today's use plus what running jobs may still use plus this run's estimate. Past
    /// the token cap a scheduled run is deferred; the owner's own run starts with a warning.
    pub fn decide_heavy_planned(&self, limits: &Limits, estimate: u64, scheduled: bool) -> HeavyDecision {
        self.decide_heavy_planned_at(Utc::now(), limits, estimate, scheduled)
    }

    pub fn decide_heavy_planned_at(&self, now: DateTime<Utc>, limits: &Limits, estimate: u64, scheduled: bool) -> HeavyDecision {
        if let d @ HeavyDecision::Defer(_) = self.decide_heavy_at(now, limits) {
            return d;
        }
        if limits.heavy_tokens == 0 {
            return HeavyDecision::Run;
        }
        let used = self.totals_on(self.day_of(now)).heavy_tokens;
        let (running, held) = self.reserved();
        if used + held + estimate <= limits.heavy_tokens {
            return HeavyDecision::Run;
        }
        let why = format!(
            "it could pass today's Claude budget (used {used}, {running} job{} still running with about {held} set aside, this one about {estimate}; the limit is {})",
            if running == 1 { "" } else { "s" },
            limits.heavy_tokens
        );
        if scheduled {
            HeavyDecision::Defer(why)
        } else {
            HeavyDecision::Warn(why)
        }
    }

    pub fn decide_heavy(&self, limits: &Limits) -> HeavyDecision {
        self.decide_heavy_at(Utc::now(), limits)
    }

    /// Defer when today's heavy usage has reached a limit. A single run may overshoot; `CLAUDE_MAX_BUDGET_USD`
    /// and the wall-clock timeout bound that.
    pub fn decide_heavy_at(&self, now: DateTime<Utc>, limits: &Limits) -> HeavyDecision {
        let t = self.totals_on(self.day_of(now));
        if limits.heavy_tokens > 0 && t.heavy_tokens >= limits.heavy_tokens {
            return HeavyDecision::Defer(format!("heavy token budget used up today ({} of {})", t.heavy_tokens, limits.heavy_tokens));
        }
        if let Some(max) = limits.heavy_usd {
            if t.heavy_usd >= max {
                return HeavyDecision::Defer(format!("heavy spend limit reached today (${:.2} of ${max:.2})", t.heavy_usd));
            }
        }
        HeavyDecision::Run
    }

    /// Record a finished headless run from Claude's `--output-format json` object (cache reads are not counted).
    pub fn record_heavy_json(&self, class: &str, v: Option<&serde_json::Value>) {
        let u = v.map(|v| &v["usage"]);
        let get = |k: &str| u.and_then(|u| u[k].as_u64());
        match (get("input_tokens"), get("output_tokens")) {
            (None, None) => self.record(BrainKind::Heavy, class, FALLBACK_HEAVY_TOKENS, 0, v.and_then(|v| v["total_cost_usd"].as_f64()).unwrap_or(0.0), true),
            (i, o) => self.record(
                BrainKind::Heavy,
                class,
                i.unwrap_or(0) + get("cache_creation_input_tokens").unwrap_or(0),
                o.unwrap_or(0),
                v.and_then(|v| v["total_cost_usd"].as_f64()).unwrap_or(0.0),
                false,
            ),
        }
    }
}

/// Wraps the Fast Brain provider and records an estimated token count for every call.
pub struct MeteredLlm {
    inner: Arc<dyn LlmProvider>,
    ledger: Arc<Ledger>,
}

impl MeteredLlm {
    pub fn new(inner: Arc<dyn LlmProvider>, ledger: Arc<Ledger>) -> Self {
        Self { inner, ledger }
    }
}

fn msg_tokens(m: &Message) -> u64 {
    estimate(&m.content) + m.tool_calls.iter().map(|c| estimate(&c.name) + estimate(&c.arguments)).sum::<u64>()
}

#[async_trait]
impl LlmProvider for MeteredLlm {
    fn last_model(&self) -> Option<String> {
        self.inner.last_model()
    }
    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        let input: u64 = req.messages.iter().map(msg_tokens).sum::<u64>() + req.tools.iter().map(|t| estimate(&t.description) + estimate(&t.parameters.to_string())).sum::<u64>();
        let class = if req.json_mode { "triage" } else { "chat" };
        let r = self.inner.chat(req).await;
        match r.as_ref().ok().and_then(|m| m.usage) {
            Some((i, o)) => self.ledger.record(BrainKind::Fast, class, i, o, 0.0, false),
            None => self.ledger.record(BrainKind::Fast, class, input, r.as_ref().map(msg_tokens).unwrap_or(0), 0.0, true),
        }
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(h: u32, d: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, d, h, 0, 0).unwrap()
    }

    #[test]
    fn estimate_is_chars_over_four_rounded_up() {
        assert_eq!((estimate(""), estimate("abcd"), estimate("abcde")), (0, 1, 2));
        assert_eq!(estimate("日本語日本語日本語日本"), 3);
    }

    #[test]
    fn totals_split_fast_and_heavy_and_days_follow_the_timezone() {
        let d = tempfile::tempdir().unwrap();
        let l = Ledger::open(d.path(), 240); // UTC+4: 21:00Z on the 7th is already the 8th locally
        l.record_at(at(21, 7), BrainKind::Heavy, "code", 1000, 500, 0.25, false);
        l.record_at(at(10, 8), BrainKind::Fast, "chat", 300, 100, 0.0, true);
        l.record_at(at(10, 8), BrainKind::Heavy, "code", 10, 5, 0.5, false);
        let day8 = NaiveDate::from_ymd_opt(2026, 12, 8).unwrap();
        assert_eq!(l.totals_on(day8), Totals { fast_calls: 1, fast_tokens: 400, heavy_runs: 2, heavy_tokens: 1515, heavy_usd: 0.75 });
        assert_eq!(l.totals_on(NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()), Totals::default());
    }

    #[test]
    fn heavy_budget_defers_at_the_limit_resets_next_day_and_zero_means_unlimited() {
        let d = tempfile::tempdir().unwrap();
        let l = Ledger::open(d.path(), 0);
        let lim = Limits { heavy_tokens: 1000, heavy_usd: None };
        assert_eq!(l.decide_heavy_at(at(9, 10), &lim), HeavyDecision::Run);
        l.record_at(at(9, 10), BrainKind::Heavy, "code", 900, 100, 0.0, false);
        assert!(matches!(l.decide_heavy_at(at(15, 10), &lim), HeavyDecision::Defer(m) if m.contains("1000 of 1000")));
        assert_eq!(l.decide_heavy_at(at(1, 11), &lim), HeavyDecision::Run, "next day resets");
        assert_eq!(l.decide_heavy_at(at(15, 10), &Limits { heavy_tokens: 0, heavy_usd: None }), HeavyDecision::Run);
        assert!(matches!(l.decide_heavy_at(at(15, 10), &Limits { heavy_tokens: 0, heavy_usd: Some(0.0) }), HeavyDecision::Defer(_)));
        // fast usage never consumes the heavy budget
        l.record_at(at(9, 12), BrainKind::Fast, "chat", 999_999, 0, 0.0, true);
        assert_eq!(l.decide_heavy_at(at(9, 12), &lim), HeavyDecision::Run);
    }

    #[test]
    fn running_jobs_count_against_the_budget_until_they_end() {
        let d = tempfile::tempdir().unwrap();
        let l = Arc::new(Ledger::open(d.path(), 0));
        let lim = Limits { heavy_tokens: 150_000, heavy_usd: None };
        l.record_at(at(9, 10), BrainKind::Heavy, "code", 50_000, 0, 0.0, false);
        assert_eq!(l.decide_heavy_planned_at(at(10, 10), &lim, 45_000, true), HeavyDecision::Run);
        let r1 = l.reserve(45_000);
        let r2 = l.reserve(45_000);
        assert_eq!(l.reserved(), (2, 90_000));
        // 50k used + 90k running + 45k new > 150k: a scheduled run waits, the owner's own run starts with a warning
        assert!(matches!(l.decide_heavy_planned_at(at(10, 10), &lim, 45_000, true), HeavyDecision::Defer(m) if m.contains("2 jobs still running")));
        assert!(matches!(l.decide_heavy_planned_at(at(10, 10), &lim, 45_000, false), HeavyDecision::Warn(_)));
        drop(r1);
        l.record_at(at(10, 10), BrainKind::Heavy, "headless", 10_000, 0, 0.0, false);
        // 60k used + 45k running + 45k new = 150k: fits exactly
        assert_eq!(l.decide_heavy_planned_at(at(10, 10), &lim, 45_000, true), HeavyDecision::Run);
        drop(r2);
        assert_eq!(l.reserved(), (0, 0));
        // used up: everyone waits, as before
        l.record_at(at(11, 10), BrainKind::Heavy, "code", 90_000, 0, 0.0, false);
        assert!(matches!(l.decide_heavy_planned_at(at(11, 10), &lim, 45_000, false), HeavyDecision::Defer(_)));
        assert_eq!(l.decide_heavy_planned_at(at(11, 10), &Limits { heavy_tokens: 0, heavy_usd: None }, 45_000, true), HeavyDecision::Run);
    }

    #[test]
    fn corrupt_lines_and_bad_numbers_are_tolerated() {
        let d = tempfile::tempdir().unwrap();
        let l = Ledger::open(d.path(), 0);
        l.record_at(at(9, 10), BrainKind::Heavy, "code", 10, 10, f64::NAN, false);
        let f = d.path().join("ledger/tokens/2026-12-10.jsonl");
        std::fs::write(&f, format!("garbage\n{}{{not json\n", std::fs::read_to_string(&f).unwrap())).unwrap();
        let t = l.totals_on(NaiveDate::from_ymd_opt(2026, 12, 10).unwrap());
        assert_eq!((t.heavy_runs, t.heavy_tokens, t.heavy_usd), (1, 20, 0.0));
    }

    #[test]
    fn heavy_json_usage_is_parsed_and_missing_usage_is_charged_conservatively() {
        let d = tempfile::tempdir().unwrap();
        let l = Ledger::open(d.path(), 0);
        let v = serde_json::json!({"result":"ok","total_cost_usd":0.42,"usage":{"input_tokens":100,"output_tokens":50,"cache_creation_input_tokens":25,"cache_read_input_tokens":99999}});
        l.record_heavy_json("code", Some(&v));
        l.record_heavy_json("code", None);
        let t = l.today();
        assert_eq!(t.heavy_tokens, 175 + FALLBACK_HEAVY_TOKENS, "cache reads excluded; unknown usage charged the fallback");
        assert!((t.heavy_usd - 0.42).abs() < 1e-9);
    }

    #[tokio::test]
    async fn metered_llm_counts_every_call_even_failures() {
        struct Echo;
        #[async_trait]
        impl LlmProvider for Echo {
            async fn chat(&self, req: ChatRequest) -> Result<Message> {
                if req.messages.is_empty() { anyhow::bail!("boom") }
                Ok(Message::new("assistant", "12345678"))
            }
        }
        let d = tempfile::tempdir().unwrap();
        let l = Arc::new(Ledger::open(d.path(), 0));
        let m = MeteredLlm::new(Arc::new(Echo), l.clone());
        m.chat(ChatRequest { messages: vec![Message::new("user", "abcdefgh")], ..Default::default() }).await.unwrap();
        assert!(m.chat(ChatRequest::default()).await.is_err());
        let t = l.today();
        assert_eq!((t.fast_calls, t.fast_tokens), (2, 2 + 2));
    }
}
