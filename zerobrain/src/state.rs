//! Small persisted daemon state: Telegram offset + the set of already-acted-on `(task, status)`
//! keys. This set is what makes the dispatcher idempotent (loop prevention).

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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
    /// Tasks waiting for the owner's /approve, with the content fingerprint the owner was shown.
    #[serde(default)]
    pub awaiting_approval: BTreeMap<String, String>,
    /// Task ids (with a fingerprint of their directive+workspace) the daemon itself created from the owner's Telegram messages. Only these are
    /// auto-spawned headless; any other PENDING_CLAUDE block (written by Claude, a file, another
    /// process) must be /approve'd. Author fields are self-declared and prove nothing.
    #[serde(default)]
    pub created: BTreeMap<String, String>,
    /// How many approval prompts each task id has caused (capped), and recent prompt times (global cap).
    #[serde(default)]
    pub hold_counts: BTreeMap<String, u32>,
    #[serde(default)]
    pub hold_times: Vec<i64>,
    /// Last cloud-reply log id (zerobrain-edge) copied into memory.
    #[serde(default)]
    pub edge_log_after: i64,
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

    /// Forget hold/run claims for a task so the dispatcher re-evaluates it (e.g. block edited after prompt).
    pub fn unclaim_task_gates(&mut self, id: &str) {
        let p = format!("{id}|");
        self.handled.retain(|k| !(k.starts_with(&p) && (k.contains("|hold:") || k.ends_with("|run") || k.ends_with("|spawn"))));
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
            self.hold_counts.remove(id);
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
                // A task that already finished once (a COMPLETED/FAILED key exists) and was flipped
                // back to pending by a file writer must NOT be silently re-run at boot.
                let finished_before = self
                    .handled
                    .iter()
                    .any(|h| h.starts_with(&format!("{id}|COMPLETED|")) || h.starts_with(&format!("{id}|FAILED|")));
                (kind == "spawn" || kind == "run")
                    && !self.awaiting_approval.contains_key(id)
                    && !finished_before
                    && doc.get(id).is_some_and(|t| t.status.as_str() == st)
            })
            .cloned()
            .collect();
        for k in stale {
            self.handled.remove(&k);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory::markdown::{Author, Document, Status, Task};

    #[test]
    fn release_stale_never_reopens_finished_task() {
        let id = "TASK-20260101-000001";
        let mut d = Document::parse("## Resonance Order Queue\n\n").unwrap();
        d.append_task(Task::new(id.into(), Status::PendingClaude, Author::TelegramUser, "/w", "x"));
        let mut s = State::in_memory();
        s.handled.insert(format!("{id}|PENDING_CLAUDE|spawn"));
        s.handled.insert(format!("{id}|COMPLETED|notify")); // it finished earlier; a writer flipped it back
        s.release_stale(&d);
        assert!(s.handled.contains(&format!("{id}|PENDING_CLAUDE|spawn")), "must stay claimed");
    }
}
