//! Heavy Brain execution: spawn headless `claude -p` for a PENDING_CLAUDE task, with a
//! workspace allowlist, wall-clock timeout (kills the whole process group), secret-free
//! environment, and FAILED-on-silence semantics.

use crate::brain::tokens::Ledger;
use crate::config::{redact, workspace_allowed, Config};
use crate::memory::fs_bridge::is_retryable;
use crate::memory::markdown::{Author, Document, Status};
use crate::memory::MemoryBridge;
use crate::state::State;
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

const PROTOCOL: &str = include_str!("../CLAUDE.md");

/// `bridge.update` with backoff on torn reads (Claude's in-place edits are not atomic).
pub async fn update_retry(bridge: &dyn MemoryBridge, f: &mut (dyn FnMut(&mut Document) -> Result<()> + Send)) -> Result<bool> {
    let mut delay = 100u64;
    for attempt in 0..5 {
        match bridge.update(f) {
            Ok(w) => return Ok(w),
            Err(e) if is_retryable(&e) && attempt < 4 => {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                delay *= 2;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

pub async fn load_retry(bridge: &dyn MemoryBridge) -> Result<Document> {
    let mut delay = 100u64;
    for attempt in 0..5 {
        match bridge.load() {
            Ok(d) => return Ok(d),
            Err(e) if is_retryable(&e) && attempt < 4 => {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                delay *= 2;
            }
            Err(e) => return Err(e),
        }
    }
    unreachable!()
}

pub struct Executor {
    pub cfg: Arc<Config>,
    pub bridge: Arc<dyn MemoryBridge>,
    pub state: Arc<Mutex<State>>,
    pub ledger: Arc<Ledger>,
    /// Only one Claude job at a time (cost, file contention, predictability).
    pub gate: tokio::sync::Semaphore,
    /// Process group of the Claude Code run in progress, so /stop can end it.
    running: Mutex<Option<u32>>,
    halted: std::sync::atomic::AtomicBool,
}

fn kill_group(pid: u32) {
    let _ = std::process::Command::new("kill").args(["-KILL", "--", &format!("-{pid}")]).output();
}

fn tail(s: &str, n: usize) -> String {
    let t = s.trim();
    let skip = t.chars().count().saturating_sub(n);
    t.chars().skip(skip).collect()
}

impl Executor {
    pub fn new(cfg: Arc<Config>, bridge: Arc<dyn MemoryBridge>, state: Arc<Mutex<State>>, ledger: Arc<Ledger>) -> Executor {
        Executor { cfg, bridge, state, ledger, gate: tokio::sync::Semaphore::new(1), running: Mutex::new(None), halted: std::sync::atomic::AtomicBool::new(false) }
    }

    async fn fail(&self, id: &str, why: &str) -> Result<()> {
        let why = redact(why, &self.cfg.secrets());
        update_retry(&*self.bridge, &mut |d| {
            // Only fail tasks that are still open; never touch a task Claude already finished.
            match d.get(id).map(|t| t.status) {
                Some(s) if s.can_transition_to(Status::Failed) => {
                    d.transition(id, Status::Failed, Author::ZeroclawDaemon, Some(&why))?;
                }
                _ => {}
            }
            Ok(())
        })
        .await?;
        Ok(())
    }

    pub async fn run_claude(&self, id: &str) -> Result<()> {
        let _permit = self.gate.acquire().await?;
        let doc = load_retry(&*self.bridge).await?;
        let Some(task) = doc.get(id).cloned() else { return Err(anyhow!("task {id} vanished")) };
        if task.status != Status::PendingClaude {
            return Ok(()); // Claude (interactive) got there first
        }
        let ws = if task.workspace_path().is_empty() {
            self.cfg.default_workspace.clone()
        } else {
            task.workspace_path().into()
        };
        if !workspace_allowed(&ws, &self.cfg.workspace_allowlist) {
            return self.fail(id, &format!("workspace '{}' is not under CLAUDE_WORKSPACE_ALLOWLIST (or does not exist)", ws.display())).await;
        }

        // Only run content the owner created or approved, exactly as it is now.
        let fp_ok = self.state.lock().unwrap().created.get(id) == Some(&crate::dispatch::task_fp(&task));
        if !fp_ok {
            return self.fail(id, "task content is not what was created/approved (edited or unknown); re-send it from Telegram").await;
        }
        let ws = ws.canonicalize()?; // run in the path that was checked (no symlink swap)

        // Claim it: PENDING_CLAUDE -> IN_PROGRESS (daemon). Remember we own the run.
        let claimed = update_retry(&*self.bridge, &mut |d| {
            if d.get(id).map(|t| t.status) == Some(Status::PendingClaude) {
                d.transition(id, Status::InProgress, Author::ZeroclawDaemon, Some("running headless Claude Code…"))?;
            }
            Ok(())
        })
        .await?;
        if !claimed {
            return Ok(());
        }
        {
            let mut s = self.state.lock().unwrap();
            s.spawned.insert(id.to_string());
            s.save().ok();
        }

        let mem = self.cfg.memory_path.display().to_string();
        let prompt = format!(
            "You were invoked for {id} ONLY. Do not read, execute or modify any other task block. \
             Execute {id} from the shared memory file {mem}, following the protocol in your system prompt. \
             When done, set that block to COMPLETED (or FAILED) with a concise Result.\n\nDirective (verbatim from the owner):\n{}",
            task.directive
        );
        let mem_dir = self.cfg.memory_path.parent().map(|p| p.display().to_string()).unwrap_or_else(|| ".".into());
        // Swarm: sub-agents save their full findings here; only a gist and a file name come back to the lead.
        let artifacts = self.cfg.data_dir.join("artifacts").join(id);
        let swarm = self.cfg.swarm;
        let agents = crate::swarm::agents_json(swarm);
        if agents.is_some() {
            std::fs::create_dir_all(artifacts.join("routines"))?;
        }
        // code map (CodeGraph) when it is on and this folder was indexed: fewer files read for the same job
        let map = self.cfg.codemap.as_ref().filter(|_| crate::codemap::CodeMap::indexed(&ws));
        if let Some(m) = map {
            if let Err(e) = m.sync(&ws).await {
                eprintln!("code map not refreshed: {e}");
            }
        }
        let system = format!("{PROTOCOL}{}{}", crate::swarm::playbook(swarm, self.cfg.swarm_max_agents), if map.is_some() { crate::codemap::MAP_NOTE } else { "" });
        let tools = if agents.is_some() { format!("{},Agent", self.cfg.allowed_tools) } else { self.cfg.allowed_tools.clone() };
        let tools = if map.is_some() { crate::codemap::CodeMap::tools(&tools) } else { tools };
        let mut cmd = tokio::process::Command::new(&self.cfg.claude_bin);
        cmd.arg("-p").arg(&prompt)
            .arg("--append-system-prompt").arg(&system)
            .arg("--allowedTools").arg(&tools)
            .arg("--add-dir").arg(&mem_dir)
            .arg("--output-format").arg("json");
        if let Some(a) = &agents {
            cmd.arg("--agents").arg(a)
                .arg("--add-dir").arg(&artifacts)
                .env("AGENT_ARTIFACT_DIR", &artifacts)
                // only the lead coordinates: sub-agents cannot start their own sub-agents
                .env("CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH", "1")
                .env("CLAUDE_CODE_MAX_CONCURRENT_SUBAGENTS", self.cfg.swarm_max_agents.to_string());
        }
        if let Some(m) = map {
            cmd.arg("--mcp-config").arg(m.mcp_config(&ws));
        }
        if let Some(b) = &self.cfg.claude_max_budget_usd {
            cmd.arg("--max-budget-usd").arg(b);
        }
        cmd.current_dir(&ws)
            .env("AGENT_MEMORY_PATH", &mem)
            // Claude's Bash tool must not be able to read the bot token / LLM key.
            .env_remove("TELEGRAM_BOT_TOKEN")
            .env_remove("LLM_API_KEY")
            .env_remove("EDGE_KEY")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .process_group(0);

        let outcome = match cmd.spawn() {
            Err(e) => Err(format!("could not start '{}': {e}", self.cfg.claude_bin)),
            Ok(mut child) => {
                let pid = child.id().unwrap_or(0);
                *self.running.lock().unwrap() = Some(pid);
                // Read the pipes in tasks and wait for the *process* (not pipe EOF): a background
                // child that inherited stdout would otherwise hold us until it exits.
                let mut so = child.stdout.take();
                let mut se = child.stderr.take();
                let out_task = tokio::spawn(async move {
                    let mut b = Vec::new();
                    if let Some(h) = so.as_mut() {
                        let _ = tokio::io::AsyncReadExt::read_to_end(h, &mut b).await;
                    }
                    b
                });
                let err_task = tokio::spawn(async move {
                    let mut b = Vec::new();
                    if let Some(h) = se.as_mut() {
                        let _ = tokio::io::AsyncReadExt::read_to_end(h, &mut b).await;
                    }
                    b
                });
                let waited = tokio::time::timeout(Duration::from_secs(self.cfg.claude_timeout_secs), child.wait()).await;
                // Whatever happened, nothing in Claude's process group may outlive the task.
                if pid != 0 {
                    kill_group(pid);
                }
                *self.running.lock().unwrap() = None;
                let stopped = self.halted.swap(false, std::sync::atomic::Ordering::SeqCst);
                match waited {
                    _ if stopped => Err("stopped by you (/stop)".to_string()),
                    Err(_) => Err(format!("timed out after {}s (process group killed)", self.cfg.claude_timeout_secs)),
                    Ok(Err(e)) => Err(format!("wait failed: {e}")),
                    Ok(Ok(status)) => {
                        let grab = |t: tokio::task::JoinHandle<Vec<u8>>| async move {
                            tokio::time::timeout(Duration::from_secs(2), t).await.ok().and_then(|r| r.ok()).unwrap_or_default()
                        };
                        Ok(std::process::Output { status, stdout: grab(out_task).await, stderr: grab(err_task).await })
                    }
                }
            }
        };

        // Every headless run is charged to the ledger (real usage if Claude reported it, a conservative estimate if not).
        self.ledger.record_heavy_json(
            "headless",
            outcome.as_ref().ok().and_then(|o| serde_json::from_str::<Value>(String::from_utf8_lossy(&o.stdout).trim()).ok()).as_ref(),
        );

        // Authoritative completion signal is process exit; the file says what Claude reported.
        let (why, stdout_result) = match &outcome {
            Err(msg) => (Some(msg.clone()), String::new()),
            Ok(out) => {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let result = serde_json::from_str::<Value>(stdout.trim())
                    .ok()
                    .and_then(|v| v["result"].as_str().map(String::from))
                    .unwrap_or_default();
                if !out.status.success() {
                    (Some(format!("claude exited with {}: {}", out.status, tail(&String::from_utf8_lossy(&out.stderr), 400))), result)
                } else {
                    (None, result)
                }
            }
        };
        let doc = load_retry(&*self.bridge).await?;
        let status = doc.get(id).map(|t| t.status);
        let r = match (status, why) {
            (Some(s), _) if s.is_terminal() => Ok(()), // Claude reported; respect it
            (_, Some(w)) => self.fail(id, &w).await,
            (_, None) => {
                self.fail(
                    id,
                    &format!("Claude exited 0 without updating the block. Its output: {}", tail(&stdout_result, 500)),
                )
                .await
            }
        };
        {
            let mut s = self.state.lock().unwrap();
            s.spawned.remove(id);
            s.save().ok();
        }
        r
    }

    /// Crash recovery: tasks we were running when the daemon died become FAILED.
    /// /stop: end the Claude Code run in progress (its whole process group). True if one was running.
    pub fn stop_running(&self) -> bool {
        let pid = *self.running.lock().unwrap();
        match pid {
            Some(p) if p != 0 => {
                self.halted.store(true, std::sync::atomic::Ordering::SeqCst);
                kill_group(p);
                true
            }
            _ => false,
        }
    }

    pub async fn recover(&self) -> Result<Vec<String>> {
        let ids: Vec<String> = self.state.lock().unwrap().spawned.iter().cloned().collect();
        let mut failed = Vec::new();
        for id in ids {
            let doc = load_retry(&*self.bridge).await?;
            if doc.get(&id).map(|t| t.status) == Some(Status::InProgress) {
                self.fail(&id, "daemon restarted while this task was running; re-send it to retry").await?;
                failed.push(id.clone());
            }
            let mut s = self.state.lock().unwrap();
            s.spawned.remove(&id);
            s.save().ok();
        }
        Ok(failed)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn protocol_pins_headless_runs_to_one_task() {
        assert!(super::PROTOCOL.contains("ONLY that task"));
    }
}
