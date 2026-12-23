//! The laptop's mirror in the cloud: what ZeroBrain can still show and do while the laptop is off
//! (docs/inhouse/laptop-off.md). Every few minutes, and right after a posts run, the laptop sends the cloud
//! the replies to its read-only commands (/usage, /syllabus, /tasks, /jobs, /skills, /meetings, /recording, /notes)
//! and its posts kit (prompt, rules, allowed figures, recent posts, last batch). The cloud answers from it, saying
//! when it was taken. Sent only when something changed; nothing secret goes in (replies are redacted first).

use anyhow::{anyhow, Result};
use serde_json::Value;
use std::sync::Mutex;
use std::time::Duration;

pub struct Mirror {
    http: reqwest::Client,
    url: String,
    key: String,
    last: Mutex<u64>,
    pub wake: tokio::sync::Notify,
}

/// Stable fingerprint of a payload, so an unchanged mirror is not sent again.
pub fn fingerprint(v: &Value) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in v.to_string().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

impl Mirror {
    pub fn new(http: reqwest::Client, edge_url: &str, key: &str) -> Mirror {
        Mirror { http, url: format!("{}/edge/mirror", edge_url.trim_end_matches('/')), key: key.to_string(), last: Mutex::new(0), wake: tokio::sync::Notify::new() }
    }

    /// Sends the payload if it changed since the last send. Ok(true) = sent.
    pub async fn push(&self, payload: &Value) -> Result<bool> {
        let fp = fingerprint(payload);
        if *self.last.lock().unwrap() == fp {
            return Ok(false);
        }
        let r = self.http.post(&self.url).header("x-edge-key", &self.key).timeout(Duration::from_secs(30)).json(payload).send().await
            .map_err(|e| anyhow!("mirror failed: {}", e.without_url()))?;
        if !r.status().is_success() {
            return Err(anyhow!("mirror refused: HTTP {}", r.status().as_u16()));
        }
        *self.last.lock().unwrap() = fp;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fingerprint_changes_with_content() {
        let a = serde_json::json!({"texts": {"/tasks": "no tasks"}});
        let b = serde_json::json!({"texts": {"/tasks": "TASK-1 COMPLETED"}});
        assert_eq!(fingerprint(&a), fingerprint(&a.clone()));
        assert_ne!(fingerprint(&a), fingerprint(&b));
    }
}
