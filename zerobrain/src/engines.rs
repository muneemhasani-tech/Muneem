//! Engines: every free model ZeroBrain can hand work to, the router that picks their order for each kind of
//! task, the engine ledger (one row per call, judged later), and `RoutedLlm`, the Fast Brain provider that tries
//! the engines in that order. The rules are the shared contract in docs/AUTONOMY.md (sections 2 to 5 and 7); the
//! Worker mirrors them in edge/src/engines.ts, so keep the two in step.

use crate::brain::tokens::estimate;
use crate::llm::{cold_start_of, is_quota_exhausted, ChatRequest, LlmProvider, Message, QuotaExhausted};
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

// ---------- engines.json ----------

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct Engine {
    pub id: String,
    #[serde(default)]
    pub provider: String,
    pub base_url: String,
    pub model: String,
    /// Name of the setting that holds the key ("" = needs none, e.g. the Worker's AI binding).
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub daily_requests: u32,
    #[serde(default)]
    pub tools: bool,
    #[serde(default)]
    pub vision: bool,
    #[serde(default)]
    pub strengths: Vec<String>,
    #[serde(rename = "where", default)]
    pub runs_on: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct RouterCfg {
    pub explore: f64,
    pub quota_weight: f64,
    pub slow_ms: u64,
    pub slow_penalty: f64,
    pub prior: f64,
    pub window_days: i64,
    pub quota_stop: f64,
    pub learned_kinds: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Catalog {
    pub router: RouterCfg,
    pub kinds: Vec<String>,
    pub engines: Vec<Engine>,
}

/// engines.json, read at compile time (the same file the Worker reads), so a laptop never runs without it.
pub fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| serde_json::from_str(include_str!("../engines.json")).expect("engines.json is valid"))
}

/// `GEMINI_FLASH_MODEL` for `gemini-flash`: the setting that renames an engine's model without a code change.
pub fn model_var(id: &str) -> String {
    format!("{}_MODEL", id.to_uppercase().replace('-', "_"))
}

/// Settings the engine list reads: every key name in engines.json and every `<ID>_MODEL`.
pub fn env_names() -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for e in &catalog().engines {
        if !e.key.is_empty() && !v.contains(&e.key) {
            v.push(e.key.clone());
        }
        v.push(model_var(&e.id));
    }
    v
}

/// Same model behind two names? Compared after the last `/`, so `@cf/zai-org/glm-4.7-flash` = `glm-4.7-flash`.
pub fn same_model(a: &str, b: &str) -> bool {
    let tail = |s: &str| s.trim().rsplit('/').next().unwrap_or("").to_lowercase();
    tail(a) == tail(b)
}

/// A model's family without its version numbers: `gemini-3.5-flash-lite` -> `gemini-flash-lite`,
/// `gemma-4-31b-it` -> `gemma-it`. Used only to put a model from the old settings onto the engine it replaces.
pub fn family(model: &str) -> String {
    let tail = model.trim().rsplit('/').next().unwrap_or("").to_lowercase();
    tail.split('-').filter(|p| !p.is_empty() && !p.starts_with(|c: char| c.is_ascii_digit())).collect::<Vec<_>>().join("-")
}

// ---------- kinds of task (section 2) ----------

pub const KINDS: &[&str] = &["chat", "lookup", "plan", "write", "code", "long", "vision", "bangla", "verify"];

/// A word character as JavaScript's `\b` sees it (ASCII letters, digits, `_`), so both sides split words alike.
fn word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// `needle` in `hay` with a `\b` on both sides (the Worker builds the same test as a regex).
fn has_word(hay: &str, needle: &str) -> bool {
    hay.match_indices(needle).any(|(i, m)| {
        let before = hay[..i].chars().next_back().is_none_or(|c| !word_char(c));
        let after = hay[i + m.len()..].chars().next().is_none_or(|c| !word_char(c));
        before && after
    })
}

/// `.rs` (etc.) followed by a `\b`, as the Worker's `\.(?:rs|ts|py|js)\b`.
fn has_ext(hay: &str, ext: &str) -> bool {
    hay.match_indices(ext).any(|(i, m)| hay[i + m.len()..].chars().next().is_none_or(|c| !word_char(c)))
}

const CODE_WORDS: &[&str] = &["code", "bug", "function", "python", "javascript", "regex", "sql", "api"];
const PLAN_WORDS: &[&str] = &["plan", "steps", "strategy", "roadmap", "schedule for", "break down", "how should i"];
const WRITE_WORDS: &[&str] = &["write", "draft", "email to", "post", "caption", "script for", "reply to", "rewrite"];
const LOOKUP_WORDS: &[&str] = &["what is", "who is", "when", "where", "how much", "how many", "price of", "define"];

/// Share of letters in Bangla script (U+0980 to U+09FF). Bangla vowel signs count as letters too.
pub fn bangla_share(text: &str) -> f64 {
    let bangla = |c: char| ('\u{0980}'..='\u{09FF}').contains(&c);
    let (mut b, mut all) = (0usize, 0usize);
    for c in text.chars() {
        if bangla(c) {
            b += 1;
            all += 1;
        } else if c.is_alphabetic() {
            all += 1;
        }
    }
    if all == 0 {
        0.0
    } else {
        b as f64 / all as f64
    }
}

/// The kind of task, by rules only (no model call), first match wins (docs/AUTONOMY.md section 2), exactly as
/// the Worker's kindOf: words match whole (`api` is not found in `capital`). A reel script is writing, so
/// `script` alone is not a code word; `python` and `javascript` are.
pub fn kind_of(text: &str, has_image: bool) -> &'static str {
    if has_image {
        return "vision";
    }
    if bangla_share(text) > 0.30 {
        return "bangla";
    }
    let l = text.to_lowercase();
    let code = CODE_WORDS.iter().any(|w| has_word(&l, w))
        || l.match_indices("error:").any(|(i, _)| l[..i].chars().next_back().is_none_or(|c| !word_char(c)))
        || l.contains("```")
        || [".rs", ".ts", ".py", ".js"].iter().any(|x| has_ext(&l, x));
    if code {
        return "code";
    }
    if text.chars().count() > 6000 {
        return "long";
    }
    if PLAN_WORDS.iter().any(|w| has_word(&l, w)) {
        return "plan";
    }
    if WRITE_WORDS.iter().any(|w| has_word(&l, w)) {
        return "write";
    }
    if LOOKUP_WORDS.iter().any(|w| has_word(&l, w)) {
        return "lookup";
    }
    "chat"
}

// ---------- the router (section 4) ----------

/// What the router knows about one engine for one kind of task (the Worker's simulation uses the same shape).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EngineStat {
    /// judged rows of (engine, kind) in the last window_days with verdict 1 / 0
    pub pass: u32,
    pub fail: u32,
    /// calls of the engine today (any kind, ok or not)
    pub calls_today: u32,
    /// median ms of the engine's last 20 ok calls (None until it has one)
    pub median_ms: Option<f64>,
    /// an `err = quota` row in the last hour
    pub quota_last_hour: bool,
    /// its last 2 calls in the last BUSY_PAUSE_MS were both busy (5xx) or hung (timeout): skipped for a while
    /// (the Worker's `busyRecent`, edge/src/engines.ts)
    pub busy_recent: bool,
}

/// How long an engine that keeps coming back busy or hung is skipped. Google's free models answer 503 "high
/// demand" or hang for hours at a time (measured 29 Dec 2026); one bad call alone never pauses an engine.
pub const BUSY_PAUSE_MS: i64 = 15 * 60_000;

pub fn score(e: &Engine, kind: &str, s: &EngineStat, n_all: u32, r: &RouterCfg) -> f64 {
    let prior = if e.strengths.iter().any(|k| k == kind) { r.prior } else { 0.0 };
    let (pass, fail) = (s.pass as f64, s.fail as f64);
    let mean = (pass + prior + 1.0) / (pass + fail + prior + 2.0);
    let n = pass + fail;
    let bonus = r.explore * ((n_all as f64 + 1.0).ln() / (n + 1.0)).sqrt();
    let slow = if s.median_ms.is_some_and(|m| m > r.slow_ms as f64) { r.slow_penalty } else { 0.0 };
    mean + bonus - r.quota_weight * used(e, s) - slow
}

/// Share of today's free requests used (an engine with no known limit never counts as used up).
fn used(e: &Engine, s: &EngineStat) -> f64 {
    if e.daily_requests == 0 {
        0.0
    } else {
        s.calls_today as f64 / e.daily_requests as f64
    }
}

/// Engine ids in the order to try them for `kind`, best first. `engines` are the usable ones, in engines.json
/// order. Engines at quota_stop or with a quota error in the last hour are dropped. Only `learned_kinds` are
/// ordered by score; the rest keep engines.json order (the simulation showed the fixed order is as good there).
/// A vision task drops the engines that can't see here too (as the Worker's routeOrder does); the tool
/// capability is the caller's to check, since only it knows whether the call carries tools.
pub fn route_order(engines: &[Engine], kind: &str, stats: &HashMap<String, EngineStat>, r: &RouterCfg) -> Vec<String> {
    let none = EngineStat::default();
    let st = |e: &Engine| stats.get(&e.id).unwrap_or(&none);
    let able: Vec<(usize, &Engine)> = engines.iter().enumerate().filter(|(_, e)| capable(e, kind, false)).collect();
    let n_all: u32 = able.iter().map(|(_, e)| st(e).pass + st(e).fail).sum();
    let mut kept: Vec<(usize, &Engine, f64)> = able
        .into_iter()
        .filter(|(_, e)| used(e, st(e)) < r.quota_stop && !st(e).quota_last_hour && !st(e).busy_recent)
        .map(|(i, e)| (i, e, score(e, kind, st(e), n_all, r)))
        .collect();
    if r.learned_kinds.iter().any(|k| k == kind) {
        kept.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    }
    kept.into_iter().map(|(_, e, _)| e.id.clone()).collect()
}

/// Can this engine take this kind of call? Pictures need `vision`, a tool loop needs `tools`.
pub fn capable(e: &Engine, kind: &str, need_tools: bool) -> bool {
    (!need_tools || e.tools) && (kind != "vision" || e.vision)
}

// ---------- which engines this laptop can use ----------

/// One engine set up on this laptop: its entry (model possibly renamed by a setting) and its key.
#[derive(Debug, Clone)]
pub struct Usable {
    pub engine: Engine,
    pub api_key: String,
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub usable: Vec<Usable>,
    /// engines that could run here but have no key set (for /engines)
    pub missing: Vec<String>,
}

fn norm_url(u: &str) -> String {
    u.trim().trim_end_matches('/').to_lowercase()
}

fn slug(model: &str) -> String {
    model.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().trim_matches('-').to_string()
}

/// The engines this laptop can use, from its settings (`env`: LLM_BASE_URL, LLM_API_KEY, LLM_MODEL,
/// LLM_MODEL_LIGHT, BACKUP_LLM_*, the keys engines.json names and any `<ID>_MODEL`).
///
/// Backward compatible with the settings from before engines.json: an engine whose key is LLM_API_KEY (or
/// BACKUP_LLM_API_KEY) counts only when LLM_BASE_URL (or the backup's address) is that engine's address, since
/// the key belongs to whatever provider those point at. Each model in LLM_MODEL / LLM_MODEL_LIGHT (and the
/// backup's models) is put onto the engine of the same family (`gemini-3.5-flash` onto `gemini-flash`), as the
/// model known to work for him; a model with no such engine is added as an engine of its own at the end, so a
/// laptop with today's .env keeps every model its chain had, in the same order of last resort.
pub fn plan(cat: &Catalog, env: &HashMap<String, String>) -> Plan {
    let get = |k: &str| env.get(k).map(|s| s.trim()).filter(|s| !s.is_empty()).map(String::from);
    let main_base = get("LLM_BASE_URL").map(|u| norm_url(&u));
    let backup_key = get("BACKUP_LLM_API_KEY");
    let backup_base = backup_key.as_ref().map(|_| norm_url(&get("BACKUP_LLM_BASE_URL").unwrap_or_else(|| crate::config::ZAI_BASE_URL.into())));
    let mut out = Plan::default();
    // (index in usable, set by an <ID>_MODEL or already given a model from the old settings)
    let mut pinned: Vec<bool> = Vec::new();
    for e in &cat.engines {
        if !e.runs_on.iter().any(|w| w == "laptop") || e.base_url.starts_with("binding:") {
            continue;
        }
        let base = norm_url(&e.base_url);
        let key = match e.key.as_str() {
            "" => Some(String::new()),
            "LLM_API_KEY" if main_base.as_deref() != Some(base.as_str()) => None,
            "BACKUP_LLM_API_KEY" if backup_base.as_deref() != Some(base.as_str()) => None,
            k => get(k),
        };
        let Some(api_key) = key else {
            out.missing.push(e.id.clone());
            continue;
        };
        let mut engine = e.clone();
        let renamed = get(&model_var(&e.id));
        if let Some(m) = &renamed {
            engine.model = m.clone();
        }
        pinned.push(renamed.is_some());
        out.usable.push(Usable { engine, api_key });
    }
    // the old settings' models, in the order the old chain tried them
    let list = |k: &str| crate::llm::chain::parse_models(&get(k).unwrap_or_default());
    let (heavy, light) = (list("LLM_MODEL"), list("LLM_MODEL_LIGHT"));
    let mut main_models: Vec<String> = Vec::new();
    for m in heavy.iter().take(1).chain(light.iter()).chain(heavy.iter().skip(1)) {
        if !main_models.contains(m) {
            main_models.push(m.clone());
        }
    }
    let backup_models = if backup_key.is_some() { list("BACKUP_LLM_MODEL") } else { vec![] };
    let backup_models = if backup_key.is_some() && backup_models.is_empty() { vec![crate::config::ZAI_FREE_MODEL.to_string()] } else { backup_models };
    let groups = [
        (main_models, main_base, get("LLM_API_KEY").unwrap_or_default(), "LLM_API_KEY", "env"),
        (backup_models, backup_base, backup_key.unwrap_or_default(), "BACKUP_LLM_API_KEY", "backup"),
    ];
    for (models, base, key, key_name, prefix) in groups {
        let Some(base) = base else { continue };
        for m in models {
            let same_place = |u: &Usable| u.engine.key == key_name && norm_url(&u.engine.base_url) == base;
            if let Some(i) = out.usable.iter().position(|u| same_place(u) && u.engine.model == m) {
                pinned[i] = true;
                continue;
            }
            let fam = family(&m);
            if let Some(i) = (0..out.usable.len()).find(|&i| !pinned[i] && same_place(&out.usable[i]) && family(&out.usable[i].engine.model) == fam) {
                out.usable[i].engine.model = m;
                pinned[i] = true;
                continue;
            }
            let id = format!("{prefix}-{}", slug(&m));
            if out.usable.iter().any(|u| u.engine.id == id) {
                continue;
            }
            out.usable.push(Usable {
                engine: Engine {
                    id,
                    provider: prefix.into(),
                    base_url: base.clone(),
                    model: m,
                    key: key_name.into(),
                    daily_requests: 0,
                    tools: true,
                    vision: false,
                    strengths: vec![],
                    runs_on: vec!["laptop".into()],
                },
                api_key: key.clone(),
            });
            pinned.push(true);
        }
    }
    out
}

/// The same, from the daemon's configuration.
pub fn plan_from_config(cfg: &crate::config::Config) -> Plan {
    let mut env = cfg.engine_env.clone();
    env.insert("LLM_BASE_URL".into(), cfg.llm_base_url.clone());
    env.insert("LLM_API_KEY".into(), cfg.llm_api_key.clone());
    env.insert("LLM_MODEL".into(), cfg.llm_model.clone());
    env.insert("LLM_MODEL_LIGHT".into(), cfg.llm_model_light.clone());
    env.remove("BACKUP_LLM_API_KEY");
    if let Some(b) = &cfg.backup_llm {
        env.insert("BACKUP_LLM_API_KEY".into(), b.api_key.clone());
        env.insert("BACKUP_LLM_BASE_URL".into(), b.base_url.clone());
        env.insert("BACKUP_LLM_MODEL".into(), b.models.clone());
    }
    plan(catalog(), &env)
}

/// The engine id a test run of `model` at `base_url` counts against (zb-eval), from the same plan.
pub fn id_for_model(p: &Plan, model: &str) -> String {
    p.usable.iter().find(|u| u.engine.model == model).map(|u| u.engine.id.clone()).unwrap_or_else(|| format!("env-{}", slug(model)))
}

// ---------- the engine ledger (section 3) ----------

/// One engine call. A verdict is set later by a separate line (see `VerdictLine`): the files are only ever
/// appended to, like the token ledger, so concurrent writers never clash.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Row {
    pub at: i64,
    pub engine: String,
    pub kind: String,
    pub in_tok: u64,
    pub out_tok: u64,
    pub est: u8,
    pub ms: u64,
    pub ok: u8,
    #[serde(default)]
    pub err: String,
    #[serde(default)]
    pub verdict: Option<u8>,
    #[serde(default)]
    pub why: String,
    #[serde(rename = "ref", default)]
    pub reference: String,
}

/// "the answer with this ref was right / wrong". `engine` narrows it to that engine's rows (a verifier judges
/// one engine's attempt; a person judges the final answer).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VerdictLine {
    pub set: bool,
    pub at: i64,
    #[serde(rename = "ref")]
    pub reference: String,
    #[serde(default)]
    pub engine: Option<String>,
    pub verdict: u8,
    pub why: String,
}

/// 👍/👎 and /fix are a person's word; `test` and `verify` are machines'.
pub fn is_human(why: &str) -> bool {
    matches!(why, "thumb" | "fix")
}

/// May a new verdict replace the one a row has? Anything replaces nothing; a person's verdict replaces
/// anything; a machine's verdict never replaces a person's (docs/AUTONOMY.md section 3).
pub fn may_replace(existing_why: Option<&str>, new_why: &str) -> bool {
    match existing_why {
        None => true,
        Some(old) => is_human(new_why) || !is_human(old),
    }
}

/// Put verdict lines onto rows, in the order they were written. Each lands on the last answered, non-verify
/// row with its ref (and engine, when given): the call whose words became the answer.
pub fn fold(rows: &mut [Row], verdicts: &[VerdictLine]) {
    for v in verdicts {
        let hit = rows
            .iter_mut()
            .rev()
            .find(|r| r.reference == v.reference && !r.reference.is_empty() && r.ok == 1 && r.kind != "verify" && v.engine.as_ref().is_none_or(|e| *e == r.engine));
        if let Some(r) = hit {
            let old = r.verdict.map(|_| r.why.as_str());
            if may_replace(old, &v.why) {
                r.verdict = Some(v.verdict.min(1));
                r.why = v.why.clone();
            }
        }
    }
}

fn median(mut v: Vec<u64>) -> Option<f64> {
    if v.is_empty() {
        return None;
    }
    v.sort_unstable();
    let n = v.len();
    Some(if n % 2 == 1 { v[n / 2] as f64 } else { (v[n / 2 - 1] + v[n / 2]) as f64 / 2.0 })
}

/// Router stats for `kind` from folded rows (pure: the ledger feeds it what it read).
pub fn stats_from(rows: &[Row], kind: &str, now_ms: i64, today_start_ms: i64) -> HashMap<String, EngineStat> {
    let mut m: HashMap<String, EngineStat> = HashMap::new();
    let mut ok_ms: HashMap<String, Vec<(i64, u64)>> = HashMap::new();
    // each engine's calls in the last BUSY_PAUSE_MS: (at, busy or hung)
    let mut recent: HashMap<String, Vec<(i64, bool)>> = HashMap::new();
    for r in rows {
        if r.at >= now_ms - BUSY_PAUSE_MS {
            recent.entry(r.engine.clone()).or_default().push((r.at, r.ok == 0 && (r.err == "http5xx" || r.err == "timeout")));
        }
        let s = m.entry(r.engine.clone()).or_default();
        if r.kind == kind {
            match r.verdict {
                Some(1) => s.pass += 1,
                Some(_) => s.fail += 1,
                None => {}
            }
        }
        if r.at >= today_start_ms {
            s.calls_today += 1;
        }
        if r.err == "quota" && r.at >= now_ms - 3_600_000 {
            s.quota_last_hour = true;
        }
        if r.ok == 1 {
            ok_ms.entry(r.engine.clone()).or_default().push((r.at, r.ms));
        }
    }
    for (e, mut v) in ok_ms {
        v.sort_by_key(|x| x.0);
        let last: Vec<u64> = v.iter().rev().take(20).map(|x| x.1).collect();
        m.entry(e).or_default().median_ms = median(last);
    }
    for (e, mut v) in recent {
        v.sort_by_key(|x| x.0);
        let last2: Vec<bool> = v.iter().rev().take(2).map(|x| x.1).collect();
        if last2.len() == 2 && last2.iter().all(|b| *b) {
            m.entry(e).or_default().busy_recent = true;
        }
    }
    m
}

/// Today's line for one engine in /engines.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DayLine {
    pub calls: u32,
    pub tokens: u64,
    pub failures: u32,
    pub right: u32,
    pub wrong: u32,
}

pub struct EngineLedger {
    dir: PathBuf,
    tz_min: i32,
    /// Parsed files of past days. Only today's file is ever written (a later verdict goes into today's file
    /// too), so a past day's file never changes once read.
    cache: Mutex<HashMap<NaiveDate, Arc<(Vec<Row>, Vec<VerdictLine>)>>>,
}

impl EngineLedger {
    pub fn open(data_dir: &std::path::Path, tz_min: i32) -> EngineLedger {
        EngineLedger { dir: data_dir.join("ledger").join("engines"), tz_min, cache: Mutex::new(HashMap::new()) }
    }

    pub fn day_of(&self, ts: DateTime<Utc>) -> NaiveDate {
        (ts + Duration::minutes(self.tz_min as i64)).date_naive()
    }

    fn file(&self, day: NaiveDate) -> PathBuf {
        self.dir.join(format!("{day}.jsonl"))
    }

    fn day_start_ms(&self, day: NaiveDate) -> i64 {
        day.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp_millis() - self.tz_min as i64 * 60_000
    }

    fn append(&self, at: DateTime<Utc>, line: &impl Serialize) {
        let Ok(text) = serde_json::to_string(line) else { return };
        if std::fs::create_dir_all(&self.dir).is_err() {
            return;
        }
        // one small O_APPEND write per line: concurrent callers cannot interleave inside a line
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.file(self.day_of(at))) {
            let _ = f.write_all(format!("{text}\n").as_bytes());
        }
    }

    pub fn record(&self, row: &Row) {
        let at = DateTime::from_timestamp_millis(row.at).unwrap_or_else(Utc::now);
        self.append(at, row)
    }

    /// Judge the answer with this ref (see `fold` for which row it lands on).
    pub fn set_verdict(&self, reference: &str, engine: Option<&str>, right: bool, why: &str) {
        self.set_verdict_at(Utc::now(), reference, engine, right, why)
    }

    pub fn set_verdict_at(&self, now: DateTime<Utc>, reference: &str, engine: Option<&str>, right: bool, why: &str) {
        if reference.is_empty() {
            return;
        }
        let v = VerdictLine { set: true, at: now.timestamp_millis(), reference: reference.into(), engine: engine.map(String::from), verdict: right as u8, why: why.into() };
        self.append(now, &v)
    }

    fn parse(text: &str) -> (Vec<Row>, Vec<VerdictLine>) {
        let (mut rows, mut verdicts) = (Vec::new(), Vec::new());
        for line in text.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            if v.get("set").is_some() {
                if let Ok(x) = serde_json::from_value::<VerdictLine>(v) {
                    verdicts.push(x);
                }
            } else if let Ok(r) = serde_json::from_value::<Row>(v) {
                rows.push(r);
            }
        }
        (rows, verdicts)
    }

    fn day(&self, day: NaiveDate, today: NaiveDate) -> Arc<(Vec<Row>, Vec<VerdictLine>)> {
        if day < today {
            if let Some(c) = self.cache.lock().unwrap().get(&day) {
                return c.clone();
            }
        }
        let parsed = Arc::new(std::fs::read_to_string(self.file(day)).map(|t| Self::parse(&t)).unwrap_or_default());
        if day < today {
            self.cache.lock().unwrap().insert(day, parsed.clone());
        }
        parsed
    }

    /// Every row of the last `days` local days (today included), verdicts applied.
    pub fn rows_at(&self, now: DateTime<Utc>, days: i64) -> Vec<Row> {
        let today = self.day_of(now);
        let (mut rows, mut verdicts) = (Vec::new(), Vec::new());
        for back in (0..days.max(1)).rev() {
            let d = self.day(today - Duration::days(back), today);
            rows.extend(d.0.iter().cloned());
            verdicts.extend(d.1.iter().cloned());
        }
        fold(&mut rows, &verdicts);
        rows
    }

    /// What the router needs for `kind` now (judged rows in window_days, today's calls, last-hour quota, speed).
    pub fn stats_at(&self, now: DateTime<Utc>, kind: &str, r: &RouterCfg) -> HashMap<String, EngineStat> {
        let rows = self.rows_at(now, r.window_days);
        stats_from(&rows, kind, now.timestamp_millis(), self.day_start_ms(self.day_of(now)))
    }

    pub fn stats(&self, kind: &str, r: &RouterCfg) -> HashMap<String, EngineStat> {
        self.stats_at(Utc::now(), kind, r)
    }

    /// Today's table: calls, tokens, failures and judged right / wrong per engine.
    pub fn today_at(&self, now: DateTime<Utc>) -> HashMap<String, DayLine> {
        let start = self.day_start_ms(self.day_of(now));
        // a verdict given today may judge a row from yesterday: read two days, count today's rows
        let mut m: HashMap<String, DayLine> = HashMap::new();
        for r in self.rows_at(now, 2).into_iter().filter(|r| r.at >= start) {
            let d = m.entry(r.engine.clone()).or_default();
            d.calls += 1;
            d.tokens += r.in_tok + r.out_tok;
            d.failures += (r.ok == 0) as u32;
            match r.verdict {
                Some(1) => d.right += 1,
                Some(_) => d.wrong += 1,
                None => {}
            }
        }
        m
    }

    /// (pass, fail) per (engine, kind) over the window: what the teacher hears about.
    pub fn judged_at(&self, now: DateTime<Utc>, window_days: i64) -> HashMap<(String, String), (u32, u32)> {
        let mut m: HashMap<(String, String), (u32, u32)> = HashMap::new();
        for r in self.rows_at(now, window_days) {
            if let Some(v) = r.verdict {
                let e = m.entry((r.engine, r.kind)).or_default();
                if v == 1 {
                    e.0 += 1
                } else {
                    e.1 += 1
                }
            }
        }
        m
    }
}

/// Each engine's weakest kind: the lowest router mean among kinds with at least 3 judged rows, only when it got
/// some wrong. Plain lines for the teacher, worst first: "glm-flash is weakest at write (2 of 5 right)".
pub fn weak_kinds(judged: &HashMap<(String, String), (u32, u32)>, cat: &Catalog) -> Vec<String> {
    let mut by_engine: HashMap<&str, (f64, &str, u32, u32)> = HashMap::new();
    for ((e, k), (p, f)) in judged {
        if p + f < 3 || *f == 0 || k == "verify" {
            continue;
        }
        let strong = cat.engines.iter().any(|x| x.id == *e && x.strengths.contains(k));
        let prior = if strong { cat.router.prior } else { 0.0 };
        let mean = (*p as f64 + prior + 1.0) / ((p + f) as f64 + prior + 2.0);
        let cur = by_engine.entry(e.as_str()).or_insert((f64::MAX, "", 0, 0));
        if mean < cur.0 || (mean == cur.0 && k.as_str() < cur.1) {
            *cur = (mean, k.as_str(), *p, *f);
        }
    }
    let mut v: Vec<(&str, (f64, &str, u32, u32))> = by_engine.into_iter().collect();
    v.sort_by(|a, b| a.1 .0.partial_cmp(&b.1 .0).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(b.0)));
    v.into_iter().map(|(e, (_, k, p, f))| format!("{e} is weakest at {k} ({p} of {} right)", p + f)).collect()
}

// ---------- the kind of each turn ----------

/// What the owner's message says about the calls it causes. Set once per turn with `with_turn`; every model call
/// made inside that future (the whole tool loop) sees it, and nothing outside it does, so two turns running at
/// once never see each other's kind.
#[derive(Clone, Default, Debug)]
pub struct TurnTag {
    /// None = work it out from the request's last user message
    pub kind: Option<String>,
    /// the turn id (CallLog's), so a later /wrong or 👍 finds the rows
    pub reference: String,
    /// engines not to use in this turn (the engine worker's retry skips the engine that just failed)
    pub exclude: Vec<String>,
    /// the engine that answered this turn's last call: later calls in the turn stay on it while it works
    pub answered: Arc<Mutex<Option<String>>>,
    /// What data the turn carries (src/privacy.rs): lead, seller, customer and applicant never reach a free engine.
    pub data_class: Option<String>,
    /// Exact names from the request's structured fields, scrubbed to [NAME] before a free engine sees them.
    pub names: Vec<String>,
}

impl TurnTag {
    pub fn new(kind: &str, reference: &str) -> TurnTag {
        TurnTag { kind: Some(kind.into()), reference: reference.into(), ..Default::default() }
    }
    pub fn answered_by(&self) -> Option<String> {
        self.answered.lock().unwrap().clone()
    }
}

tokio::task_local! {
    static TURN: TurnTag;
}

pub async fn with_turn<F: std::future::Future>(tag: TurnTag, f: F) -> F::Output {
    TURN.scope(tag, f).await
}

pub fn current_turn() -> Option<TurnTag> {
    TURN.try_with(|t| t.clone()).ok()
}

// ---------- the privacy filter (src/privacy.rs) ----------

/// engines.json's `free` flag. An engine that is not in the catalog counts as free (the filter fails closed).
pub fn is_free(id: &str) -> bool {
    static FREE: OnceLock<HashMap<String, bool>> = OnceLock::new();
    let m = FREE.get_or_init(|| {
        let v: Value = serde_json::from_str(include_str!("../engines.json")).unwrap_or(Value::Null);
        v["engines"].as_array().map(|a| a.iter().filter_map(|e| Some((e["id"].as_str()?.to_string(), e["free"].as_bool().unwrap_or(true)))).collect()).unwrap_or_default()
    });
    m.get(id).copied().unwrap_or(true)
}

/// PRIVATE_ENGINES (comma list, empty by default): engines the owner allows to see protected data.
pub fn private_engine(id: &str) -> bool {
    std::env::var("PRIVATE_ENGINES").unwrap_or_default().split([',', ' ']).any(|x| !x.trim().is_empty() && x.trim() == id)
}

/// Refuse a blocked data class, scrub every message, refuse what still looks like a phone list. Counts only go to
/// the log.
pub fn privacy_filter(req: &mut ChatRequest, class: Option<&str>, names: &[String]) -> std::result::Result<crate::privacy::Hits, crate::privacy::Blocked> {
    crate::privacy::check_class(class)?;
    let mut total = crate::privacy::Hits::default();
    for m in req.messages.iter_mut() {
        let (clean, h) = crate::privacy::scrub(&m.content, names);
        crate::privacy::leftover_check(&clean)?;
        if h.total() > 0 {
            m.content = clean;
            total.phone += h.phone;
            total.contact += h.contact;
            total.email += h.email;
            total.name += h.name;
        }
    }
    if total.total() > 0 {
        eprintln!("privacy: scrubbed {} phone, {} contact, {} email, {} name before a free engine", total.phone, total.contact, total.email, total.name);
    }
    Ok(total)
}

/// The same filter in front of a plain model chain (LLM_MODEL / LLM_MODEL_LIGHT and the backup provider are free
/// engines too), so posts and chat with one engine set up are covered as well as the router.
pub struct Private {
    inner: Arc<dyn LlmProvider>,
}
impl Private {
    pub fn new(inner: Arc<dyn LlmProvider>) -> Arc<dyn LlmProvider> {
        Arc::new(Private { inner })
    }
}
#[async_trait]
impl LlmProvider for Private {
    fn last_model(&self) -> Option<String> {
        self.inner.last_model()
    }
    async fn chat(&self, mut req: ChatRequest) -> Result<Message> {
        let tag = current_turn().unwrap_or_default();
        privacy_filter(&mut req, crate::privacy::call_class(tag.data_class.as_deref()), &tag.names).map_err(anyhow::Error::new)?;
        self.inner.chat(req).await
    }
}

// ---------- the routed provider ----------

/// Short error class for the ledger.
pub fn err_class(e: &anyhow::Error) -> &'static str {
    if is_quota_exhausted(e) {
        return "quota";
    }
    if cold_start_of(e).is_some() {
        return "http5xx";
    }
    let t = format!("{e:#}").to_lowercase();
    let has = |w: &[&str]| w.iter().any(|x| t.contains(x));
    if has(&["timed out", "timeout", "deadline"]) {
        "timeout"
    } else if has(&["(5", "error 5", " 500", " 502", " 503", " 504", "server error"]) {
        "http5xx"
    } else if has(&["(4", "error 4", " 429", " 401", " 403", " 404", " 400"]) {
        "http4xx"
    } else {
        "network"
    }
}

fn msg_tokens(m: &Message) -> u64 {
    estimate(&m.content) + m.tool_calls.iter().map(|c| estimate(&c.name) + estimate(&c.arguments)).sum::<u64>()
}

fn request_tokens(req: &ChatRequest) -> u64 {
    req.messages.iter().map(msg_tokens).sum::<u64>() + req.tools.iter().map(|t| estimate(&t.description) + estimate(&t.parameters.to_string())).sum::<u64>()
}

pub struct Link {
    pub engine: Engine,
    pub llm: Arc<dyn LlmProvider>,
}

/// The Fast Brain provider when more than one engine is set up: each call tries the usable engines in the
/// router's order for the turn's kind, falling through on errors as ModelChain does (a cold start goes back to
/// the caller; a used-up quota is written to the ledger, which drops the engine for an hour). Every attempt is
/// one ledger row.
pub struct RoutedLlm {
    links: Vec<Link>,
    router: RouterCfg,
    ledger: Arc<EngineLedger>,
    last: Mutex<Option<String>>,
}

/// A verifier's word on an answer.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    Pass,
    Fail(String),
    /// no verifier could answer (or none with another model): the answer stands unchecked
    Unchecked,
}

pub const VERIFY_PROMPT: &str = "You check another assistant's answer for its owner. Read the owner's request and the answer. \
Reply with exactly PASS if the answer does what the request asks, is correct as far as you can tell, and leaves nothing important out. \
Otherwise reply with FAIL: and the main problem in under 20 words. Reply with nothing else.";

/// `PASS` / `FAIL: reason` -> Check. Anything else counts as no verdict.
pub fn parse_check(reply: &str) -> Check {
    let t = crate::agent_guard::strip_thinking(reply);
    let first = t.trim().trim_matches(|c: char| c == '*' || c == '`').trim();
    let up = first.to_uppercase();
    if up.starts_with("PASS") {
        Check::Pass
    } else if up.starts_with("FAIL") {
        let reason = first[4..].trim_start_matches([':', '-', ' ']).lines().next().unwrap_or("").trim();
        Check::Fail(if reason.is_empty() { "the checker found a problem".into() } else { reason.chars().take(300).collect() })
    } else {
        Check::Unchecked
    }
}

impl RoutedLlm {
    pub fn new(links: Vec<Link>, router: RouterCfg, ledger: Arc<EngineLedger>) -> RoutedLlm {
        assert!(!links.is_empty(), "a routed provider needs at least one engine");
        RoutedLlm { links, router, ledger, last: Mutex::new(None) }
    }

    /// One OpenAI-compatible client per usable engine.
    pub fn from_plan(http: &reqwest::Client, p: &Plan, ledger: Arc<EngineLedger>) -> Result<RoutedLlm> {
        use crate::llm::openai_compat::OpenAiCompat;
        let mut links = Vec::new();
        for u in &p.usable {
            let llm = OpenAiCompat::new(http.clone(), &u.engine.base_url, &u.api_key, &u.engine.model)?.with_attempts(2);
            links.push(Link { engine: u.engine.clone(), llm: Arc::new(llm) });
        }
        if links.is_empty() {
            return Err(anyhow!("no engine is set up"));
        }
        Ok(RoutedLlm::new(links, catalog().router.clone(), ledger))
    }

    pub fn engines(&self) -> Vec<&Engine> {
        self.links.iter().map(|l| &l.engine).collect()
    }

    pub fn engine(&self, id: &str) -> Option<&Engine> {
        self.links.iter().find(|l| l.engine.id == id).map(|l| &l.engine)
    }

    pub fn ledger(&self) -> &Arc<EngineLedger> {
        &self.ledger
    }

    /// The order this provider would try now for `kind` (for logs and tests).
    pub fn order_for(&self, kind: &str, need_tools: bool, exclude: &[String]) -> Vec<String> {
        let usable: Vec<Engine> = self.links.iter().map(|l| l.engine.clone()).filter(|e| capable(e, kind, need_tools) && !exclude.contains(&e.id)).collect();
        let stats = self.ledger.stats(kind, &self.router);
        let order = route_order(&usable, kind, &stats, &self.router);
        // every engine dropped for quota: try them anyway rather than fail without asking (a quota may have reset)
        if order.is_empty() {
            usable.into_iter().map(|e| e.id).collect()
        } else {
            order
        }
    }

    fn link(&self, id: &str) -> Option<&Link> {
        self.links.iter().find(|l| l.engine.id == id)
    }

    /// One call on one engine, written to the ledger. This is the one place every engine call passes, so the
    /// privacy filter runs here for every free engine (fallbacks and the checker included).
    async fn call(&self, link: &Link, kind: &str, reference: &str, mut req: ChatRequest) -> Result<Message> {
        if is_free(&link.engine.id) {
            let tag = current_turn().unwrap_or_default();
            // an engine the owner named in PRIVATE_ENGINES may see protected data (still scrubbed); none by default
            // lead text may go to a free engine (owner, 31 Dec), scrubbed; buyer/seller/customer/applicant may not
            let class = if private_engine(&link.engine.id) { None } else { crate::privacy::call_class(tag.data_class.as_deref()) };
            if let Err(b) = privacy_filter(&mut req, class, &tag.names) {
                self.ledger.record(&Row { at: Utc::now().timestamp_millis(), engine: link.engine.id.clone(), kind: kind.into(), reference: reference.into(), err: "privacy".into(), ..Default::default() });
                return Err(anyhow::Error::new(b));
            }
        }
        let input = request_tokens(&req);
        let t = std::time::Instant::now();
        let r = link.llm.chat(req).await;
        let mut row = Row {
            at: Utc::now().timestamp_millis(),
            engine: link.engine.id.clone(),
            kind: kind.into(),
            ms: t.elapsed().as_millis() as u64,
            reference: reference.into(),
            ..Default::default()
        };
        let out = match r {
            Ok(m) => {
                match m.usage {
                    Some((i, o)) => (row.in_tok, row.out_tok, row.est) = (i, o, 0),
                    None => (row.in_tok, row.out_tok, row.est) = (input, msg_tokens(&m), 1),
                }
                if m.content.trim().is_empty() && m.tool_calls.is_empty() {
                    row.err = "empty".into();
                } else {
                    row.ok = 1;
                }
                Ok(m)
            }
            Err(e) => {
                (row.in_tok, row.est) = (input, 1);
                row.err = err_class(&e).into();
                Err(e)
            }
        };
        self.ledger.record(&row);
        out
    }

    /// A second engine checks an answer: the first `verify`-ordered engine whose model is not the answering
    /// engine's model. Its word becomes the verdict on the answering engine's row (until the owner's replaces it).
    pub async fn verify(&self, request: &str, answer: &str, answered_by: &str, reference: &str) -> Check {
        let model = self.engine(answered_by).map(|e| e.model.clone()).unwrap_or_default();
        let order = self.order_for("verify", false, &[]);
        let req = ChatRequest {
            messages: vec![
                Message::new("system", VERIFY_PROMPT),
                Message::new("user", &format!("REQUEST:\n{}\n\nANSWER:\n{}", request.chars().take(6000).collect::<String>(), answer.chars().take(12000).collect::<String>())),
            ],
            tools: vec![],
            json_mode: false,
        };
        for id in order {
            let Some(link) = self.link(&id) else { continue };
            if link.engine.id == answered_by || same_model(&link.engine.model, &model) {
                continue;
            }
            match self.call(link, "verify", reference, req.clone()).await {
                Ok(m) => match parse_check(&m.content) {
                    Check::Unchecked => continue,
                    c => {
                        self.ledger.set_verdict(reference, Some(answered_by), c == Check::Pass, "verify");
                        return c;
                    }
                },
                Err(e) if cold_start_of(&e).is_some() => return Check::Unchecked,
                Err(_) => continue,
            }
        }
        Check::Unchecked
    }
}

#[async_trait]
impl LlmProvider for RoutedLlm {
    fn last_model(&self) -> Option<String> {
        self.last.lock().unwrap().clone()
    }

    async fn chat(&self, req: ChatRequest) -> Result<Message> {
        let tag = current_turn().unwrap_or_default();
        // triage asks in JSON mode: it is a quick chat-sized call whatever the message
        let kind = if req.json_mode {
            "chat".to_string()
        } else {
            tag.kind.clone().unwrap_or_else(|| {
                let q = req.messages.iter().rev().find(|m| m.role == "user").map(|m| m.content.as_str()).unwrap_or("");
                kind_of(q, false).to_string()
            })
        };
        let mut order = self.order_for(&kind, !req.tools.is_empty(), &tag.exclude);
        // stay on the engine that answered this turn's last call: a tool loop that changes engines midway sends
        // one provider's tool-call data to another
        if let Some(sticky) = tag.answered_by() {
            if let Some(i) = order.iter().position(|id| *id == sticky) {
                let id = order.remove(i);
                order.insert(0, id);
            }
        }
        let mut errors: Vec<String> = Vec::new();
        let mut all_quota = true;
        let mut empty: Option<Message> = None;
        for id in order {
            let Some(link) = self.link(&id) else { continue };
            match self.call(link, &kind, &tag.reference, req.clone()).await {
                Ok(m) if m.content.trim().is_empty() && m.tool_calls.is_empty() => {
                    // an empty answer is a failure in the ledger; the next engine may do better
                    all_quota = false;
                    errors.push(format!("{id}: empty answer"));
                    empty.get_or_insert(m);
                }
                Ok(m) => {
                    *tag.answered.lock().unwrap() = Some(id.clone());
                    *self.last.lock().unwrap() = Some(link.engine.model.clone());
                    return Ok(m);
                }
                // a loading local model is not a failure to route around: the caller says "warming up"
                Err(e) if cold_start_of(&e).is_some() => return Err(e),
                // refused by the privacy filter: every free engine would refuse it too
                Err(e) if e.downcast_ref::<crate::privacy::Blocked>().is_some() => return Err(e),
                Err(e) => {
                    if is_quota_exhausted(&e) {
                        eprintln!("engines: {id} daily quota used up; the router drops it for an hour");
                    } else {
                        all_quota = false;
                    }
                    errors.push(format!("{id}: {e}"));
                }
            }
        }
        if let Some(m) = empty {
            return Ok(m); // every engine was empty: the agent's own nudges handle an empty answer
        }
        let e = anyhow!("no engine answered ({})", errors.join("; "));
        // keep "the free limit is used up" visible to plain_error when that is all that happened
        Err(if all_quota && !errors.is_empty() { anyhow::Error::new(QuotaExhausted).context(e.to_string()) } else { e })
    }
}

// ---------- /engines ----------

/// Today's per-engine table for Telegram.
pub fn engines_report(p: &Plan, today: &HashMap<String, DayLine>) -> String {
    let mut s = String::from("⚙️ Engines today\n");
    if p.usable.is_empty() {
        s.push_str("No engine is set up.\n");
    }
    for u in &p.usable {
        let d = today.get(&u.engine.id).cloned().unwrap_or_default();
        let quota = if u.engine.daily_requests > 0 { format!(", {}% of free quota", (d.calls as u64 * 100 / u.engine.daily_requests as u64).min(999)) } else { String::new() };
        s.push_str(&format!(
            "{} ({}): {} call{}, {} tokens, {} failed, judged {} right / {} wrong{quota}\n",
            u.engine.id,
            u.engine.model,
            d.calls,
            if d.calls == 1 { "" } else { "s" },
            d.tokens,
            d.failures,
            d.right,
            d.wrong
        ));
    }
    // engines in the ledger that are no longer set up (a key removed today)
    let mut gone: Vec<&String> = today.keys().filter(|k| !p.usable.iter().any(|u| &u.engine.id == *k)).collect();
    gone.sort();
    for g in gone {
        let d = &today[g];
        s.push_str(&format!("{g} (not set up now): {} calls, {} tokens, {} failed\n", d.calls, d.tokens, d.failures));
    }
    if !p.missing.is_empty() {
        s.push_str(&format!("No key here: {}. Free keys: docs/ENGINES.md", p.missing.join(", ")));
    }
    s.trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn eng(id: &str, daily: u32, strengths: &[&str]) -> Engine {
        Engine {
            id: id.into(),
            provider: "t".into(),
            base_url: "http://x".into(),
            model: format!("{id}-model"),
            key: "K".into(),
            daily_requests: daily,
            tools: true,
            vision: false,
            strengths: strengths.iter().map(|s| s.to_string()).collect(),
            runs_on: vec!["laptop".into()],
        }
    }
    fn cfg() -> RouterCfg {
        catalog().router.clone()
    }
    fn st(pass: u32, fail: u32, calls: u32) -> EngineStat {
        EngineStat { pass, fail, calls_today: calls, ..Default::default() }
    }

    #[test]
    fn the_catalog_parses_and_has_the_contract_kinds() {
        let c = catalog();
        assert_eq!(c.kinds, KINDS);
        assert!(c.engines.iter().any(|e| e.id == "gemini-flash-lite"));
        assert_eq!(model_var("gemini-flash-lite"), "GEMINI_FLASH_LITE_MODEL");
        assert!(env_names().contains(&"GROQ_API_KEY".to_string()));
    }

    #[test]
    fn kinds_follow_the_rules_in_order() {
        assert_eq!(kind_of("what's this?", true), "vision");
        assert_eq!(kind_of("আমার জন্য একটা পোস্ট লিখে দাও", false), "bangla");
        assert_eq!(kind_of("ঢাকায় ফ্ল্যাটের দাম কত? price please", false), "bangla");
        assert_eq!(kind_of("write a post about ঢাকা for friday", false), "write", "a few Bangla words in English stay English");
        assert_eq!(kind_of("there's a bug in main.rs", false), "code");
        assert_eq!(kind_of("why does app.py crash", false), "code");
        assert_eq!(kind_of("Error: undefined is not a function", false), "code");
        assert_eq!(kind_of("```\nlet x = 1;\n```", false), "code");
        assert_eq!(kind_of("what is the capital of Japan", false), "lookup", "`api` is not found inside `capital`");
        assert_eq!(kind_of("write a reel script for the Gulshan flat", false), "write", "a reel script is writing");
        assert_eq!(kind_of("fix this python function", false), "code");
        assert_eq!(kind_of("the description of the plot", false), "chat");
        assert_eq!(kind_of("planning is hard", false), "chat");
        assert_eq!(kind_of("see the .ts files", false), "code");
        assert_eq!(kind_of("my_api is down", false), "chat", "`_` is a word character, as in JavaScript");
        assert_eq!(kind_of("Please check this dalil for me: দলিল", false), "chat");
        assert_eq!(kind_of("১২৩ 123 !!!", false), "bangla", "Bangla digits are in the block");
        assert_eq!(kind_of("আগামীকাল আমার মিটিং কখন?", false), "bangla");
        assert_eq!(kind_of(&"word ".repeat(1300), false), "long");
        assert_eq!(kind_of("make a plan for the launch week", false), "plan");
        assert_eq!(kind_of("how should I price the Banani listing?", false), "plan");
        assert_eq!(kind_of("draft an email to the buyer", false), "write");
        assert_eq!(kind_of("how much is stamp duty", false), "lookup");
        assert_eq!(kind_of("thanks, that was great", false), "chat");
        assert_eq!(kind_of("the planet is warm", false), "chat", "whole words only");
    }

    #[test]
    fn same_model_compares_after_the_last_slash() {
        assert!(same_model("@cf/zai-org/glm-4.7-flash", "glm-4.7-flash"));
        assert!(same_model("GLM-4.7-Flash", "glm-4.7-flash"));
        assert!(!same_model("openai/gpt-oss-120b", "glm-4.7-flash"));
        assert_eq!(family("gemini-3.5-flash-lite"), "gemini-flash-lite");
        assert_eq!(family("gemma-4-31b-it"), "gemma-it");
    }

    #[test]
    fn fixed_kinds_keep_engines_json_order_and_learned_kinds_go_by_score() {
        let es = vec![eng("a", 100, &["chat"]), eng("b", 100, &["plan"]), eng("c", 100, &[])];
        let mut s = HashMap::new();
        // b is wrong a lot on chat, c is right a lot on chat: chat is not learned, so the order stays
        s.insert("b".to_string(), st(0, 9, 0));
        s.insert("c".to_string(), st(20, 0, 0));
        assert_eq!(route_order(&es, "chat", &s, &cfg()), vec!["a", "b", "c"]);
        // plan is learned: with no judged rows the prior puts b (strong at plan) first, the rest by json order
        assert_eq!(route_order(&es, "plan", &HashMap::new(), &cfg()), vec!["b", "a", "c"]);
        // judged rows move c up: (20+1)/(20+2) beats b's (0+4+1)/(9+4+2)
        assert_eq!(route_order(&es, "plan", &s, &cfg()), vec!["c", "a", "b"]);
    }

    #[test]
    fn quota_drops_engines_whatever_the_kind() {
        let es = vec![eng("a", 20, &["plan"]), eng("b", 100, &[]), eng("c", 100, &[])];
        let mut s = HashMap::new();
        s.insert("a".to_string(), st(0, 0, 19)); // 95% used = quota_stop
        s.insert("c".to_string(), EngineStat { quota_last_hour: true, ..Default::default() });
        assert_eq!(route_order(&es, "plan", &s, &cfg()), vec!["b"]);
        assert_eq!(route_order(&es, "chat", &s, &cfg()), vec!["b"]);
        // below the stop, use lowers the score: a at 90% (score 0.833-0.18) still beats b (0.5)
        s.insert("a".to_string(), st(0, 0, 18));
        assert_eq!(route_order(&es, "plan", &s, &cfg()), vec!["a", "b"]);
    }

    #[test]
    fn slow_engines_pay_a_penalty_and_ties_keep_json_order() {
        let es = vec![eng("a", 100, &[]), eng("b", 100, &[])];
        let mut s = HashMap::new();
        assert_eq!(route_order(&es, "write", &s, &cfg()), vec!["a", "b"], "a tie keeps json order");
        s.insert("a".to_string(), EngineStat { median_ms: Some(15_000.0), ..Default::default() });
        assert_eq!(route_order(&es, "write", &s, &cfg()), vec!["b", "a"]);
        s.insert("a".to_string(), EngineStat { median_ms: Some(12_000.0), ..Default::default() });
        assert_eq!(route_order(&es, "write", &s, &cfg()), vec!["a", "b"], "only over slow_ms counts");
    }

    #[test]
    fn the_prior_counts_only_for_strengths_and_fades_with_evidence() {
        let r = cfg();
        let e = eng("a", 0, &["write"]);
        let none = EngineStat::default();
        assert!((score(&e, "write", &none, 0, &r) - 5.0 / 6.0).abs() < 1e-9);
        assert!((score(&e, "plan", &none, 0, &r) - 0.5).abs() < 1e-9);
        assert!(score(&e, "write", &st(0, 30, 0), 30, &r) < 0.2);
    }

    #[test]
    fn verdicts_land_on_the_answer_row_and_people_outrank_machines() {
        assert!(may_replace(None, "verify"));
        assert!(may_replace(Some("verify"), "thumb"));
        assert!(may_replace(Some("test"), "fix"));
        assert!(may_replace(Some("thumb"), "fix"), "a later human word replaces an earlier one");
        assert!(!may_replace(Some("fix"), "verify"));
        assert!(!may_replace(Some("thumb"), "test"));
        assert!(may_replace(Some("verify"), "test"));
        let row = |e: &str, ok: u8, kind: &str| Row { engine: e.into(), ok, kind: kind.into(), reference: "t1".into(), ..Default::default() };
        // a tool loop on a, then the retry on b, then b's verifier call: the answer row is b's last ok row
        let mut rows = vec![row("a", 1, "plan"), row("a", 1, "plan"), row("b", 0, "plan"), row("b", 1, "plan"), row("c", 1, "verify")];
        let v = |e: Option<&str>, verdict: u8, why: &str| VerdictLine { set: true, at: 0, reference: "t1".into(), engine: e.map(String::from), verdict, why: why.into() };
        fold(&mut rows, &[v(Some("a"), 0, "verify"), v(None, 1, "thumb"), v(None, 0, "verify")]);
        assert_eq!((rows[1].verdict, rows[1].why.as_str()), (Some(0), "verify"), "the verifier judged a's attempt");
        assert_eq!(rows[0].verdict, None, "one verdict per answer, not per call");
        assert_eq!((rows[3].verdict, rows[3].why.as_str()), (Some(1), "thumb"), "the owner's 👍 stands over a later machine FAIL");
        assert_eq!(rows[4].verdict, None, "a verifier's own call is never the answer");
    }

    #[test]
    fn the_ledger_writes_by_local_day_and_gives_router_stats() {
        let d = tempfile::tempdir().unwrap();
        let l = EngineLedger::open(d.path(), 360);
        let now = Utc.with_ymd_and_hms(2026, 12, 19, 10, 0, 0).unwrap(); // 16:00 in Dhaka
        let ms = now.timestamp_millis();
        let row = |e: &str, at: i64, ok: u8, err: &str, r: &str, ms: u64| Row { at, engine: e.into(), kind: "plan".into(), ok, err: err.into(), reference: r.into(), ms, ..Default::default() };
        l.record(&row("a", ms - 2 * 86_400_000, 1, "", "old", 100)); // two days back: judged but not today
        l.set_verdict_at(now, "old", None, false, "fix");
        l.record(&row("a", ms - 60_000, 1, "", "t1", 300));
        l.set_verdict_at(now, "t1", None, true, "thumb");
        l.record(&row("b", ms - 30 * 60_000, 0, "quota", "t2", 0));
        l.record(&row("b", ms - 2 * 3_600_000, 1, "", "t3", 900));
        let s = l.stats_at(now, "plan", &cfg());
        assert_eq!((s["a"].pass, s["a"].fail, s["a"].calls_today), (1, 1, 1));
        assert_eq!(s["a"].median_ms, Some(200.0));
        assert!(s["b"].quota_last_hour && s["b"].calls_today == 2);
        assert!(!l.stats_at(now + Duration::hours(2), "plan", &cfg())["b"].quota_last_hour, "an hour later it is back");
        assert_eq!(l.stats_at(now, "write", &cfg())["a"].pass, 0, "judged counts are per kind");
        let t = l.today_at(now);
        assert_eq!(t["a"], DayLine { calls: 1, tokens: 0, failures: 0, right: 1, wrong: 0 });
        assert_eq!(t["b"].failures, 1);
        assert!(d.path().join("ledger/engines/2026-12-19.jsonl").exists());
    }

    #[test]
    fn an_engine_busy_or_hung_twice_in_a_row_is_skipped_for_15_minutes() {
        assert_eq!(BUSY_PAUSE_MS, 15 * 60_000);
        let now = 1_800_000_000_000_i64;
        let min = 60_000;
        let row = |e: &str, at: i64, ok: u8, err: &str| Row { at, engine: e.into(), kind: "plan".into(), ok, err: err.into(), ..Default::default() };
        let rows = vec![
            row("gemini-flash", now - 5 * min, 0, "http5xx"), // a 503 then a hang: paused
            row("gemini-flash", now - 2 * min, 0, "timeout"),
            row("gemini-flash-lite", now - 4 * min, 0, "timeout"), // a hang, then it answered: not paused
            row("gemini-flash-lite", now - 3 * min, 1, ""),
            row("gemma", now - min, 0, "http5xx"), // one 503 alone: not paused
            row("glm-flash", now - 40 * min, 0, "timeout"), // two hangs long ago: not paused any more
            row("glm-flash", now - 30 * min, 0, "timeout"),
            row("groq-qwen", now - 2 * min, 0, "http4xx"), // refused, not busy: not this pause
            row("groq-qwen", now - min, 0, "http4xx"),
        ];
        let s = stats_from(&rows, "plan", now, now - 86_400_000);
        assert!(s["gemini-flash"].busy_recent);
        for id in ["gemini-flash-lite", "gemma", "glm-flash", "groq-qwen"] {
            assert!(!s[id].busy_recent, "{id}");
        }
        let es = vec![eng("gemini-flash", 20, &["plan"]), eng("gemini-flash-lite", 500, &[])];
        assert_eq!(route_order(&es, "plan", &s, &cfg()), vec!["gemini-flash-lite"]);
        assert!(!stats_from(&rows, "plan", now + 14 * min, now - 86_400_000)["gemini-flash"].busy_recent, "15 minutes on it is tried again");
        // every engine busy: route_order is empty, and order_for then tries them all (see order_for)
        let all = vec![row("a", now - 2 * min, 0, "timeout"), row("a", now - min, 0, "http5xx")];
        assert!(route_order(&[eng("a", 100, &[])], "chat", &stats_from(&all, "chat", now, now - 86_400_000), &cfg()).is_empty());
    }

    #[test]
    fn weak_kinds_need_three_judged_rows_and_a_mistake() {
        let mut j = HashMap::new();
        j.insert(("glm-flash".to_string(), "write".to_string()), (2, 3));
        j.insert(("glm-flash".to_string(), "code".to_string()), (4, 1));
        j.insert(("gemma".to_string(), "chat".to_string()), (1, 1)); // too few
        j.insert(("groq-qwen".to_string(), "chat".to_string()), (5, 0)); // never wrong
        assert_eq!(weak_kinds(&j, catalog()), vec!["glm-flash is weakest at write (2 of 5 right)"]);
    }

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }
    const GEMINI: &str = "https://generativelanguage.googleapis.com/v1beta/openai";

    #[test]
    fn todays_env_keeps_every_model_it_had() {
        let p = plan(
            catalog(),
            &env(&[
                ("LLM_BASE_URL", GEMINI),
                ("LLM_API_KEY", "g-key"),
                ("LLM_MODEL", "gemini-3.5-flash,gemini-3.5-flash-lite"),
                ("LLM_MODEL_LIGHT", "gemini-3.5-flash-lite,gemini-3.1-flash-lite,gemini-2.5-flash-lite"),
                ("BACKUP_LLM_API_KEY", "z-key"),
            ]),
        );
        let ids: Vec<(&str, &str)> = p.usable.iter().map(|u| (u.engine.id.as_str(), u.engine.model.as_str())).collect();
        assert_eq!(
            ids,
            vec![
                ("gemini-flash-lite", "gemini-3.5-flash-lite"),
                ("gemini-flash", "gemini-3.5-flash"),
                ("glm-flash", "glm-4.7-flash"),
                ("gemma", "gemma-4-31b-it"),
                ("env-gemini-3-1-flash-lite", "gemini-3.1-flash-lite"),
                ("env-gemini-2-5-flash-lite", "gemini-2.5-flash-lite"),
            ]
        );
        assert_eq!(p.usable[2].api_key, "z-key");
        assert!(p.missing.contains(&"groq-gpt-oss".to_string()) && !p.missing.contains(&"workers-ai-llama".to_string()));
    }

    #[test]
    fn a_key_for_another_provider_never_reaches_gemini_and_settings_rename_models() {
        // LLM_* point at a local model router: the Gemini engines must not get that key
        let p = plan(catalog(), &env(&[("LLM_BASE_URL", "http://127.0.0.1:8080/v1"), ("LLM_API_KEY", "local"), ("LLM_MODEL", "qwen2.5:7b"), ("GROQ_API_KEY", "gq"), ("GROQ_QWEN_MODEL", "qwen/qwen4")]));
        let ids: Vec<&str> = p.usable.iter().map(|u| u.engine.id.as_str()).collect();
        assert_eq!(ids, vec!["groq-gpt-oss", "groq-qwen", "env-qwen2-5-7b"]);
        assert_eq!(p.usable[1].engine.model, "qwen/qwen4");
        assert_eq!(p.usable[2].engine.base_url, "http://127.0.0.1:8080/v1");
        assert!(p.missing.contains(&"gemini-flash-lite".to_string()));
        // a rename beats the old settings' model
        let p = plan(catalog(), &env(&[("LLM_BASE_URL", GEMINI), ("LLM_API_KEY", "g"), ("LLM_MODEL", "gemini-3.5-flash-lite"), ("GEMINI_FLASH_LITE_MODEL", "gemini-9-flash-lite")]));
        assert_eq!(p.usable[0].engine.model, "gemini-9-flash-lite");
        assert_eq!(p.usable.last().unwrap().engine.model, "gemini-3.5-flash-lite", "kept as an engine of its own");
    }

    #[test]
    fn checker_replies_parse() {
        assert_eq!(parse_check("PASS"), Check::Pass);
        assert_eq!(parse_check("**PASS**"), Check::Pass);
        assert_eq!(parse_check("FAIL: misses the dates"), Check::Fail("misses the dates".into()));
        assert_eq!(parse_check("fail"), Check::Fail("the checker found a problem".into()));
        assert_eq!(parse_check("Looks fine to me"), Check::Unchecked);
    }

    #[test]
    fn errors_get_a_short_class() {
        assert_eq!(err_class(&anyhow::Error::new(QuotaExhausted)), "quota");
        assert_eq!(err_class(&anyhow!("LLM throttled/unavailable (503 Service Unavailable) after retries")), "http5xx");
        assert_eq!(err_class(&anyhow!("LLM error 401 Unauthorized: x")), "http4xx");
        assert_eq!(err_class(&anyhow!("operation timed out")), "timeout");
        assert_eq!(err_class(&anyhow!("error sending request: connection refused")), "network");
    }

    struct Fake {
        replies: Mutex<std::collections::VecDeque<Result<&'static str, &'static str>>>,
        calls: Mutex<usize>,
    }
    impl Fake {
        fn new(r: Vec<Result<&'static str, &'static str>>) -> Arc<Fake> {
            Arc::new(Fake { replies: Mutex::new(r.into()), calls: Mutex::new(0) })
        }
    }
    #[async_trait]
    impl LlmProvider for Fake {
        async fn chat(&self, _r: ChatRequest) -> Result<Message> {
            *self.calls.lock().unwrap() += 1;
            match self.replies.lock().unwrap().pop_front().unwrap_or(Ok("(done)")) {
                Ok(t) => Ok(Message { usage: (t == "real").then_some((50, 5)), ..Message::new("assistant", t) }),
                Err("quota") => Err(anyhow::Error::new(QuotaExhausted)),
                Err("cold") => Err(anyhow::Error::new(crate::llm::ColdStart { retry_after_secs: 5 })),
                Err(e) => Err(anyhow!("LLM throttled/unavailable ({e}) after retries")),
            }
        }
    }

    fn routed(dir: &std::path::Path, fakes: &[(&str, &[&str], Arc<Fake>)]) -> RoutedLlm {
        let links = fakes.iter().map(|(id, s, f)| Link { engine: eng(id, 100, s), llm: f.clone() as Arc<dyn LlmProvider> }).collect();
        RoutedLlm::new(links, cfg(), Arc::new(EngineLedger::open(dir, 0)))
    }

    #[tokio::test]
    async fn routed_calls_fall_through_and_write_a_row_each() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (Fake::new(vec![Err("503 Service Unavailable")]), Fake::new(vec![Err("quota")]), Fake::new(vec![Ok("real")]));
        let r = routed(d.path(), &[("a", &[], a.clone()), ("b", &[], b.clone()), ("c", &[], c.clone())]);
        let tag = TurnTag::new("chat", "t9");
        let m = with_turn(tag.clone(), r.chat(ChatRequest { messages: vec![Message::new("user", "hello there")], ..Default::default() })).await.unwrap();
        assert_eq!(m.content, "real");
        assert_eq!(tag.answered_by().as_deref(), Some("c"));
        assert_eq!(r.last_model().as_deref(), Some("c-model"));
        let rows = r.ledger().rows_at(Utc::now(), 1);
        let got: Vec<(&str, u8, &str, &str)> = rows.iter().map(|x| (x.engine.as_str(), x.ok, x.err.as_str(), x.reference.as_str())).collect();
        assert_eq!(got, vec![("a", 0, "http5xx", "t9"), ("b", 0, "quota", "t9"), ("c", 1, "", "t9")]);
        assert_eq!((rows[2].in_tok, rows[2].out_tok, rows[2].est), (50, 5, 0), "real usage when given");
        assert_eq!(rows[0].est, 1);
        // b had a quota error in the last hour: the next call skips it without asking
        let calls_b = *b.calls.lock().unwrap();
        with_turn(TurnTag::new("chat", "t10"), r.chat(ChatRequest { messages: vec![Message::new("user", "again")], ..Default::default() })).await.unwrap();
        assert_eq!(*b.calls.lock().unwrap(), calls_b);
    }

    #[tokio::test]
    async fn cold_start_passes_through_and_all_quota_stays_a_quota_error() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (Fake::new(vec![Err("cold")]), Fake::new(vec![Ok("b")]));
        let r = routed(d.path(), &[("a", &[], a), ("b", &[], b.clone())]);
        let e = r.chat(ChatRequest { messages: vec![Message::new("user", "hi")], ..Default::default() }).await.unwrap_err();
        assert!(cold_start_of(&e).is_some());
        assert_eq!(*b.calls.lock().unwrap(), 0);
        let d2 = tempfile::tempdir().unwrap();
        let r = routed(d2.path(), &[("a", &[], Fake::new(vec![Err("quota")])), ("b", &[], Fake::new(vec![Err("quota")]))]);
        let e = r.chat(ChatRequest::default()).await.unwrap_err();
        assert!(is_quota_exhausted(&e), "{e:#}");
    }

    #[tokio::test]
    async fn the_kind_picks_the_order_and_a_turn_stays_on_its_engine() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (Fake::new(vec![]), Fake::new(vec![]));
        let r = routed(d.path(), &[("a", &["chat"], a.clone()), ("b", &["plan"], b.clone())]);
        let req = |t: &str| ChatRequest { messages: vec![Message::new("user", t)], ..Default::default() };
        // no tag: the kind comes from the message itself (plan -> b is strong)
        r.chat(req("make a plan for next week")).await.unwrap();
        assert_eq!((*a.calls.lock().unwrap(), *b.calls.lock().unwrap()), (0, 1));
        // JSON mode (triage) is always chat
        r.chat(ChatRequest { json_mode: true, ..req("make a plan") }).await.unwrap();
        assert_eq!(*a.calls.lock().unwrap(), 1);
        // excluded engines are skipped; a sticky engine comes first
        let tag = TurnTag { exclude: vec!["b".into()], ..TurnTag::new("plan", "t1") };
        with_turn(tag, r.chat(req("x"))).await.unwrap();
        assert_eq!(*a.calls.lock().unwrap(), 2);
        let tag = TurnTag::new("plan", "t2");
        *tag.answered.lock().unwrap() = Some("a".into());
        with_turn(tag, r.chat(req("x"))).await.unwrap();
        assert_eq!(*a.calls.lock().unwrap(), 3);
    }

    #[tokio::test]
    async fn the_verifier_uses_another_model_and_judges_the_answering_row() {
        let d = tempfile::tempdir().unwrap();
        let (a, b, c) = (Fake::new(vec![Ok("the plan")]), Fake::new(vec![]), Fake::new(vec![Ok("FAIL: no dates")]));
        let mut r = routed(d.path(), &[("a", &["plan"], a), ("b", &[], b.clone()), ("c", &[], c)]);
        r.links[1].engine.model = "A-MODEL".into(); // b runs a's model under another name: not a fair checker
        let tag = TurnTag::new("plan", "t5");
        with_turn(tag.clone(), r.chat(ChatRequest { messages: vec![Message::new("user", "plan it")], ..Default::default() })).await.unwrap();
        assert_eq!(r.verify("plan it", "the plan", "a", "t5").await, Check::Fail("no dates".into()));
        assert_eq!(*b.calls.lock().unwrap(), 0);
        let rows = r.ledger().rows_at(Utc::now(), 1);
        let a_row = rows.iter().find(|x| x.engine == "a").unwrap();
        assert_eq!((a_row.verdict, a_row.why.as_str()), (Some(0), "verify"));
        assert!(rows.iter().any(|x| x.engine == "c" && x.kind == "verify"));
        // the owner's 👍 replaces the verifier's word
        r.ledger().set_verdict("t5", None, true, "thumb");
        let rows = r.ledger().rows_at(Utc::now(), 1);
        assert_eq!(rows.iter().find(|x| x.engine == "a").unwrap().verdict, Some(1));
    }

    #[test]
    fn the_report_lists_usage_quota_and_missing_keys() {
        let p = Plan { usable: vec![Usable { engine: eng("a", 20, &[]), api_key: "k".into() }], missing: vec!["groq-qwen".into()] };
        let mut t = HashMap::new();
        t.insert("a".to_string(), DayLine { calls: 5, tokens: 1200, failures: 1, right: 2, wrong: 1 });
        let s = engines_report(&p, &t);
        assert!(s.contains("a (a-model): 5 calls, 1200 tokens, 1 failed, judged 2 right / 1 wrong, 25% of free quota"), "{s}");
        assert!(s.contains("No key here: groq-qwen"));
        assert!(!s.contains('—'));
    }
}
