//! Small persisted daemon state: Telegram offset + the set of already-acted-on `(task, status)`
//! keys. This set is what makes the dispatcher idempotent (loop prevention).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub update_offset: i64,
    #[serde(default)]
    pub handled: BTreeSet<String>,
    /// Tasks the daemon spawned headless Claude for (to fail them if we crash mid-run).
    #[serde(default)]
    pub spawned: BTreeSet<String>,
    /// PENDING_DAEMON tasks waiting for the owner's /approve.
    #[serde(default)]
    pub awaiting_approval: BTreeSet<String>,
    /// Task ids the daemon itself created from the owner's Telegram messages. Only these are
    /// auto-spawned headless; any other PENDING_CLAUDE block (written by Claude, a file, another
    /// process) must be /approve'd. Author fields are self-declared and prove nothing.
    #[serde(default)]
    pub created: BTreeSet<String>,
    /// Unix timestamps of recent headless spawns (rate limit).
    #[serde(default)]
    pub spawn_times: Vec<i64>,
    /// False until the first run has baselined pre-existing terminal tasks.
    #[serde(default)]
    pub baselined: bool,
    #[serde(skip)]
    path: PathBuf,
}

impl State {
    pub fn load(dir: &Path) -> State {
        let path = dir.join("state.json");
        let mut s: State = std::fs::read_to_string(&path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        s.path = path;
        s
    }

    pub fn in_memory() -> State {
        State::default()
    }

    pub fn save(&self) -> Result<()> {
        if self.path.as_os_str().is_empty() {
            return Ok(());
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    /// Claim a key. True if it was new (caller should act), false if already handled.
    pub fn claim(&mut self, key: &str) -> bool {
        self.handled.insert(key.to_string())
    }
    pub fn unclaim(&mut self, key: &str) {
        self.handled.remove(key);
    }

    /// Rate limit for headless runs: at most `max` per rolling hour.
    pub fn allow_spawn(&mut self, now_ts: i64, max: usize) -> bool {
        self.spawn_times.retain(|t| now_ts - *t < 3600);
        if self.spawn_times.len() >= max {
            return false;
        }
        self.spawn_times.push(now_ts);
        true
    }

    /// Forget bookkeeping for archived tasks so the state file doesn't grow forever.
    pub fn prune(&mut self, ids: &[String]) {
        for id in ids {
            let prefix = format!("{id}|");
            self.handled.retain(|k| !k.starts_with(&prefix));
            self.created.remove(id);
            self.spawned.remove(id);
            self.awaiting_approval.remove(id);
        }
    }

    /// Boot recovery for the claim-then-crash window: nothing is running at boot, so any
    /// spawn/run key whose task is *still* in that pending status was claimed but never carried
    /// out. Release it so the work happens.
    pub fn release_stale(&mut self, doc: &crate::memory::markdown::Document) {
        let stale: Vec<String> = self
            .handled
            .iter()
            .filter(|k| {
                let mut p = k.splitn(3, '|');
                let (id, st, kind) = (p.next().unwrap_or(""), p.next().unwrap_or(""), p.next().unwrap_or(""));
                (kind == "spawn" || kind == "run")
                    && !self.awaiting_approval.contains(id)
                    && doc.get(id).is_some_and(|t| t.status.as_str() == st)
            })
            .cloned()
            .collect();
        for k in stale {
            self.handled.remove(&k);
        }
    }
}
