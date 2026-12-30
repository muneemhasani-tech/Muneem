//! The laptop's calls to the cloud Worker for the daily manager (all with the laptop's x-edge-key header, never
//! a key in the address). Contracts (the Worker side is built on the safety, manager and Lead Desk branches):
//! - POST <worker>/edge/ctl {"op":"stop"|"resume","at":<ms>}: /stop and /resume on the laptop pause the cloud too.
//! - GET  <worker>/edge/ctl -> {"stopped":bool,"at":<ms>}: the cloud's own stop, checked once at start-up.
//! - POST <worker>/edge/manager/runs {"rows":[{day, job, where, started, ended, ok, checks_passed, checks_total,
//!   failed_check, calls}]} (≤ 50 rows, counts and slugs only; an upsert, so sending a row again is harmless).
//! - POST <worker>/edge/manager/health {"mem_avail_mb":N}
//! - GET  <worker>/edge/manager/day?date=YYYY-MM-DD -> {"posts":{...}|null}: posts != null = today's written posts
//!   are done (by the cloud or the laptop); the laptop must not make or send them again.
//! - POST <worker>/edge/manager/drafts {"date":"YYYY-MM-DD","posts":[{"platform","topic","text"}]} (409 = done already)
//! - GET  <worker>/edge/leads/land -> {"checks":[{"ref":12,"area","road","type","mouza","dag","plot_no",...}]}
//! - POST <worker>/edge/leads/land {"results":[{"ref":12,"result":"found|not_found|no_match"}]}
//! Paths are in one place below.

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

pub const CTL_PATH: &str = "/edge/ctl";
pub const RUNS_PATH: &str = "/edge/manager/runs";
pub const HEALTH_PATH: &str = "/edge/manager/health";
pub const DAY_PATH: &str = "/edge/manager/day";
pub const DRAFTS_PATH: &str = "/edge/manager/drafts";
pub const LAND_PATH: &str = "/edge/leads/land";

#[derive(Clone)]
pub struct Cloud {
    http: reqwest::Client,
    url: String,
    key: String,
}

fn shared_http() -> reqwest::Client {
    static H: OnceLock<reqwest::Client> = OnceLock::new();
    H.get_or_init(reqwest::Client::new).clone()
}

/// One lead the Worker wants a land check for (no names, no phones: the leads contract carries none).
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq)]
pub struct LandItem {
    #[serde(rename = "ref")]
    pub id: i64,
    #[serde(default)]
    pub area: Option<String>,
    #[serde(default)]
    pub road: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub dag: Option<String>,
    #[serde(default)]
    pub mouza: Option<String>,
    #[serde(default)]
    pub plot_no: Option<String>,
}

impl Cloud {
    pub fn new(url: &str, key: &str) -> Cloud {
        Cloud { http: shared_http(), url: url.trim_end_matches('/').to_string(), key: key.to_string() }
    }
    pub fn from_cfg(cfg: &crate::config::Config) -> Option<Cloud> {
        cfg.edge.as_ref().map(|e| Cloud::new(&e.url, &e.key))
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Value> {
        self.post_status(path, body).await.and_then(|(code, v)| if (200..300).contains(&code) { Ok(v) } else { Err(anyhow!("cloud {path} refused: HTTP {code}")) })
    }

    async fn post_status(&self, path: &str, body: &Value) -> Result<(u16, Value)> {
        let r = self.http.post(format!("{}{path}", self.url)).header("x-edge-key", &self.key).timeout(Duration::from_secs(20)).json(body).send().await.map_err(|e| anyhow!("cloud {path} failed: {}", e.without_url()))?;
        let code = r.status().as_u16();
        Ok((code, r.json().await.unwrap_or(Value::Null)))
    }

    #[allow(dead_code)]
    async fn post_checked(&self, path: &str, body: &Value) -> Result<Value> {
        let r = self.http.post(format!("{}{path}", self.url)).header("x-edge-key", &self.key).timeout(Duration::from_secs(20)).json(body).send().await.map_err(|e| anyhow!("cloud {path} failed: {}", e.without_url()))?;
        if !r.status().is_success() {
            return Err(anyhow!("cloud {path} refused: HTTP {}", r.status().as_u16()));
        }
        Ok(r.json().await.unwrap_or(Value::Null))
    }

    async fn get(&self, path_and_query: &str) -> Result<Value> {
        let r = self.http.get(format!("{}{path_and_query}", self.url)).header("x-edge-key", &self.key).timeout(Duration::from_secs(20)).send().await.map_err(|e| anyhow!("cloud {path_and_query} failed: {}", e.without_url()))?;
        if !r.status().is_success() {
            return Err(anyhow!("cloud {path_and_query} refused: HTTP {}", r.status().as_u16()));
        }
        r.json().await.map_err(|_| anyhow!("cloud {path_and_query}: no readable answer"))
    }

    /// /stop or /resume, with the time the owner sent it (the Worker ignores an older one).
    pub async fn set_paused(&self, paused: bool, at_ms: i64) -> Result<()> {
        self.post(CTL_PATH, &serde_json::json!({ "op": if paused { "stop" } else { "resume" }, "at": at_ms })).await.map(|_| ())
    }

    /// The cloud's own /stop state: (stopped, when it was set, ms). Read once at start-up (the heartbeat brings it after).
    pub async fn pause_state(&self) -> Result<(bool, i64)> {
        let v = self.get(CTL_PATH).await?;
        let stopped = v["stopped"].as_bool().ok_or_else(|| anyhow!("cloud {CTL_PATH}: no stopped field"))?;
        Ok((stopped, v["at"].as_i64().unwrap_or(0)))
    }

    /// Runs rows in the manager's shape (≤ 50 a call).
    pub async fn push_runs(&self, rows: &[Value]) -> Result<()> {
        for chunk in rows.chunks(50) {
            self.post(RUNS_PATH, &serde_json::json!({ "rows": chunk })).await?;
        }
        Ok(())
    }

    pub async fn push_health(&self, mem_avail_mb: u64) -> Result<()> {
        self.post(HEALTH_PATH, &serde_json::json!({ "mem_avail_mb": mem_avail_mb })).await.map(|_| ())
    }

    /// Are this day's written posts already done (the marker is not null)? An error means "can't tell".
    pub async fn posts_done(&self, day: &str) -> Result<bool> {
        let v = self.get(&format!("{DAY_PATH}?date={day}")).await?;
        if v.get("posts").is_none() {
            return Err(anyhow!("cloud day marker: no posts field"));
        }
        Ok(!v["posts"].is_null())
    }

    /// Hand the laptop's checked posts to the approve pack (this also sets the day's marker). Ok(false) = the day
    /// was done already (409).
    pub async fn post_drafts(&self, day: &str, posts: &[Value]) -> Result<bool> {
        let (code, _) = self.post_status(DRAFTS_PATH, &serde_json::json!({ "date": day, "posts": posts })).await?;
        match code {
            200..=299 => Ok(true),
            409 => Ok(false),
            c => Err(anyhow!("cloud drafts refused: HTTP {c}")),
        }
    }

    pub async fn land_queue(&self) -> Result<Vec<LandItem>> {
        let v = self.get(LAND_PATH).await?;
        let list = if v.is_array() { v } else { v["checks"].clone() };
        if list.is_null() {
            return Ok(vec![]);
        }
        serde_json::from_value::<Vec<LandItem>>(list).map_err(|_| anyhow!("cloud land queue: unreadable list"))
    }

    pub async fn land_result(&self, id: i64, result: &str) -> Result<()> {
        self.post(LAND_PATH, &serde_json::json!({ "results": [{ "ref": id, "result": result }] })).await.map(|_| ())
    }
}

// ---------- /stop and /resume reach the cloud ----------

/// The pause the cloud still has to hear about (survives a restart). Holds "true" or "false".
pub fn pause_file(data_dir: &Path) -> PathBuf {
    data_dir.join("cloud_pause.pending")
}

/// Remember the latest wish with when he sent it; the newest one always wins (a /resume replaces an unsent /stop).
pub fn want_paused(data_dir: &Path, paused: bool) {
    let at = chrono::Utc::now().timestamp_millis();
    let _ = std::fs::write(pause_file(data_dir), format!("{} {at}", if paused { "true" } else { "false" }));
}

fn pending_full(data_dir: &Path) -> Option<(bool, i64)> {
    let t = std::fs::read_to_string(pause_file(data_dir)).ok()?;
    let mut it = t.split_whitespace();
    let p = match it.next()? {
        "true" => true,
        "false" => false,
        _ => return None,
    };
    Some((p, it.next().and_then(|x| x.parse().ok()).unwrap_or(0)))
}

pub fn pending_pause(data_dir: &Path) -> Option<bool> {
    pending_full(data_dir).map(|(p, _)| p)
}

/// One try at telling the cloud. Ok(true) = it heard (and the pending file is cleared unless a newer wish came).
/// Tries never overlap, so a quick /stop then /resume reach the cloud in that order.
pub async fn flush_pause(cloud: &Cloud, data_dir: &Path) -> Result<bool> {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let Some((p, at)) = pending_full(data_dir) else { return Ok(false) };
    cloud.set_paused(p, if at > 0 { at } else { chrono::Utc::now().timestamp_millis() }).await?;
    if pending_full(data_dir) == Some((p, at)) {
        let _ = std::fs::remove_file(pause_file(data_dir));
    }
    Ok(true)
}

/// Tries in a row the cloud may miss at one /stop or /resume before he hears about it (about a minute).
pub const TELL_AFTER_FAILS: u32 = 3;

/// The one line he gets when the cloud stays out of reach (no error details: they go to the log).
pub fn unreachable_line(paused: bool) -> &'static str {
    if paused {
        "I'm stopped on the laptop, but I can't reach the cloud to stop it too, so approved posts may still go out there. I'll keep trying."
    } else {
        "I'm running again on the laptop, but I can't reach the cloud to start it too. I'll keep trying."
    }
}

/// Counts failed tries at the latest wish, so he is told once, not every 30 s.
#[derive(Debug, Default)]
pub struct PauseRetry {
    wish: Option<(bool, i64)>,
    fails: u32,
    told: bool,
}

impl PauseRetry {
    /// One try at telling the cloud the latest /stop or /resume. Returns the line for him when the cloud has missed
    /// TELL_AFTER_FAILS tries in a row at this wish (once per wish; a success or a newer wish starts again).
    pub async fn step(&mut self, cloud: &Cloud, data_dir: &Path) -> Option<String> {
        let Some(wish) = pending_full(data_dir) else {
            *self = PauseRetry::default();
            return None;
        };
        if self.wish != Some(wish) {
            *self = PauseRetry { wish: Some(wish), fails: 0, told: false };
        }
        match flush_pause(cloud, data_dir).await {
            Ok(_) => {
                *self = PauseRetry::default();
                None
            }
            Err(e) => {
                eprintln!("{e} (will retry in 30 s)");
                self.fails += 1;
                if self.fails >= TELL_AFTER_FAILS && !self.told {
                    self.told = true;
                    Some(unreachable_line(wish.0).to_string())
                } else {
                    None
                }
            }
        }
    }
}
