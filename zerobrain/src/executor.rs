//! Heavy Brain execution: spawn headless `claude -p` for a PENDING_CLAUDE task, with a
//! workspace allowlist, wall-clock timeout (kills the whole process group), secret-free
//! environment, and FAILED-on-silence semantics.

use crate::brain::tokens::Ledger;
use crate::config::{redact, workspace_allowed, Config};
use crate::memory::fs_bridge::is_retryable;
use crate::memory::markdown::{Author, Document, Status};
use crate::memory::MemoryBridge;
use crate::opencode::CodeEngine;
use crate::state::State;
use anyhow::{anyhow, Result};
use serde_json::Value;
use std::path::PathBuf;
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
    running: Mutex<Option<(u32, String)>>,
    halted: std::sync::atomic::AtomicBool,
}

/// Did Claude Code fail before doing any work (could not start, or gave up on its first turn, as when it is out
/// of usage)? Only then may the free engine take the job over. A timeout or /stop never counts.
pub fn claude_gave_up_early(o: &Result<std::process::Output, String>) -> bool {
    match o {
        Err(e) => e.starts_with("could not start"),
        Ok(out) => {
            let env = serde_json::from_str::<Value>(String::from_utf8_lossy(&out.stdout).trim()).ok();
            let is_error = !out.status.success() || env.as_ref().is_some_and(|v| v["is_error"] == true);
            let turns = env.as_ref().and_then(|v| v["num_turns"].as_u64()).unwrap_or(0);
            is_error && turns <= 1
        }
    }
}

/// A tag every process of one job inherits (the sudo rules keep ZB_JOB), so what the job left behind is found
/// even after it detached into its own session or lost its parent.
pub fn job_tag() -> String {
    // the counter makes it unique even for jobs started in the same clock tick (the time alone was not)
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{}-{nanos}-{n}", std::process::id())
}

/// End a job: first what it runs as another user (RUNNER_REAP_BIN, while its process tree is still there),
/// then its own process group.
pub fn reap_job(pid: u32, tag: &str, reap_bin: Option<&str>) {
    if let Some(b) = reap_bin {
        let _ = std::process::Command::new(b).arg(pid.to_string()).arg(tag).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    if pid != 0 {
        kill_group(pid);
    }
}

/// Run a command in its own process group with a wall-clock limit, wait for the process (not pipe EOF), and
/// leave nothing of it running afterwards. Err is "could not start: …" or "took longer than N s".
pub async fn output_reaped(cmd: tokio::process::Command, secs: u64, reap_bin: Option<&str>) -> Result<std::process::Output, String> {
    output_reaped_input(cmd, None, secs, reap_bin).await
}

/// The same, with `input` written to the child's stdin (then closed).
pub async fn output_reaped_input(mut cmd: tokio::process::Command, input: Option<Vec<u8>>, secs: u64, reap_bin: Option<&str>) -> Result<std::process::Output, String> {
    let tag = job_tag();
    cmd.env("ZB_JOB", &tag).stdin(if input.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).process_group(0);
    let mut child = cmd.spawn().map_err(|e| format!("could not start: {e}"))?;
    if let (Some(bytes), Some(mut w)) = (input, child.stdin.take()) {
        // written in the background so a child that never reads can't block us; dropping it closes stdin
        tokio::spawn(async move {
            let _ = tokio::io::AsyncWriteExt::write_all(&mut w, &bytes).await;
        });
    }
    let pid = child.id().unwrap_or(0);
    let (mut so, mut se) = (child.stdout.take(), child.stderr.take());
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
    let waited = tokio::time::timeout(Duration::from_secs(secs), child.wait()).await;
    reap_job(pid, &tag, reap_bin);
    let grab = |t: tokio::task::JoinHandle<Vec<u8>>| async move { tokio::time::timeout(Duration::from_secs(2), t).await.ok().and_then(|r| r.ok()).unwrap_or_default() };
    match waited {
        Err(_) => Err(format!("took longer than {secs} s")),
        Ok(Err(e)) => Err(format!("could not start: {e}")),
        Ok(Ok(status)) => Ok(std::process::Output { status, stdout: grab(out_task).await, stderr: grab(err_task).await }),
    }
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
        // a free skill's task: OpenCode with the private-safe free brains only, never Claude Code (src/freeskill.rs);
        // otherwise CODE_ENGINE=claude-for-self gives Claude Code only to jobs in ZeroBrain's own code folders
        let free = crate::freeskill::skill_of(&task.directive);
        let engine = if free.is_some() { CodeEngine::OpenCode } else { self.cfg.code_engine.for_job(&ws, &self.cfg.claude_only_dirs) };
        let mut claude_out: Option<Result<std::process::Output, String>> = None;
        if engine != CodeEngine::OpenCode {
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
                .env_remove("EDGE_KEY");
            let outcome = self.spawn_wait(cmd).await;
            // Every headless run is charged to the ledger (real usage if Claude reported it, a conservative estimate if not).
            self.ledger.record_heavy_json(
                "headless",
                outcome.as_ref().ok().and_then(|o| serde_json::from_str::<Value>(String::from_utf8_lossy(&o.stdout).trim()).ok()).as_ref(),
            );
            claude_out = Some(outcome);
        }

        // The free second engine: always with CODE_ENGINE=opencode; with claude-then-opencode only when Claude Code
        // could not start or gave up before doing any work (e.g. out of usage) and the block is still ours.
        let still_ours = load_retry(&*self.bridge).await?.get(id).map(|t| t.status) == Some(Status::InProgress);
        let use_opencode = match (engine, &claude_out) {
            (CodeEngine::OpenCode, _) => true,
            (CodeEngine::ClaudeThenOpenCode, Some(o)) => still_ours && claude_gave_up_early(o),
            _ => false,
        };
        let mut ran: Option<crate::opencode::Ran> = None;
        let (why, stdout_result) = if use_opencode {
            let mut extra = vec![PathBuf::from(&mem_dir)];
            if let Some(n) = &free {
                extra.push(crate::freeskill::dir_for(&self.cfg.skills_free_dir, n));
            }
            let mut env = vec![("AGENT_MEMORY_PATH".to_string(), mem.clone())];
            if agents.is_some() {
                extra.push(artifacts.clone());
                env.push(("AGENT_ARTIFACT_DIR".into(), artifacts.display().to_string()));
            }
            let job = crate::opencode::Job {
                reference: id.to_string(),
                prompt: prompt.clone(),
                system: system.clone(),
                ws: ws.clone(),
                extra_dirs: extra,
                allowed_tools: tools.clone(),
                agents: agents.clone(),
                mcp: map.map(|m| m.mcp_config(&ws)),
                instructions: {
                    // what Claude Code would have read: the folder's CLAUDE.md files, the code lessons, and
                    // worked examples from finished jobs like this one (handoff.rs)
                    let mut v = crate::handoff::role_files(&ws);
                    v.push(crate::opencode::lessons_path(&self.cfg.data_dir));
                    if let Some(book) = crate::handoff::casebook(doc.tasks(), &task.directive, id) {
                        let p = artifacts.join("casebook.md");
                        if std::fs::create_dir_all(&artifacts).is_ok() && std::fs::write(&p, redact(&book, &self.cfg.secrets())).is_ok() {
                            v.push(p);
                        }
                    }
                    v
                },
                // free skills always count as private: never Gemini's free tier
                private: free.is_some() || !crate::opencode::is_public(&ws, &self.cfg.opencode_public_dirs),
                max_steps: self.cfg.opencode_max_steps,
                env,
            };
            let eng = crate::engines::EngineLedger::open(&self.cfg.data_dir, self.cfg.tz_offset_minutes);
            let router = &crate::engines::catalog().router;
            let brains = crate::opencode::order(&self.cfg.opencode_brains, job.private, &eng.stats("code", router), router);
            match crate::opencode::run_with(&self.cfg.opencode_bin, &brains, &job, &eng, Some(&reqwest::Client::new()), |cmd| self.spawn_wait(cmd)).await {
                Err(e) => (Some(e.to_string()), String::new()),
                Ok(r) => {
                    let why = (!r.ok).then(|| {
                        let tried: Vec<String> = r.tried.iter().map(|(b, w)| format!("{b}: {}", tail(w, 200))).collect();
                        format!("OpenCode could not finish it ({})", tried.join("; "))
                    });
                    let text = r.outcome.text.clone();
                    ran = Some(r);
                    (why, text)
                }
            }
        } else {
            // Authoritative completion signal is process exit; the file says what Claude reported.
            match claude_out.as_ref().expect("Claude ran") {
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
                    &format!(
                        "{} exited 0 without updating the block. Its output: {}",
                        if ran.is_some() { "OpenCode" } else { "Claude" },
                        tail(&stdout_result, 500)
                    ),
                )
                .await
            }
        };
        if let (Some(ran), Some(_)) = (&ran, &free) {
            // a free skill's full answer is OpenCode's last message; the brief check reads it (the block holds a summary)
            let _ = crate::freeskill::save_output(&self.cfg.data_dir, id, &ran.outcome.text);
        }
        if let Some(ran) = &ran {
            self.learn_from(id, &task.directive, ran).await;
        }
        {
            let mut s = self.state.lock().unwrap();
            s.spawned.remove(id);
            s.save().ok();
        }
        r
    }

    /// The learning loop for OpenCode runs: how the block ended is a machine verdict on the brain that ran it
    /// (the owner's /good or /bad TASK-… overrides it), and a note for the nightly teacher.
    async fn learn_from(&self, id: &str, directive: &str, ran: &crate::opencode::Ran) {
        let ended = load_retry(&*self.bridge).await.ok().and_then(|d| d.get(id).map(|t| t.status));
        let eng = crate::engines::EngineLedger::open(&self.cfg.data_dir, self.cfg.tz_offset_minutes);
        match ended {
            Some(Status::Completed) => eng.set_verdict(id, Some(&ran.brain), true, "test"),
            Some(Status::Failed) => eng.set_verdict(id, Some(&ran.brain), false, "test"),
            _ => {}
        }
        let secrets = self.cfg.secrets();
        crate::opencode::note_run(
            &self.cfg.data_dir,
            &crate::opencode::RunNote {
                at: chrono::Utc::now().timestamp_millis(),
                reference: id.to_string(),
                brain: ran.brain.clone(),
                asked: redact(&directive.chars().take(160).collect::<String>(), &secrets),
                ok: ran.ok,
                ended: ended.map(|s| format!("{s:?}")).unwrap_or_default(),
                said: redact(&tail(&ran.outcome.text, 200), &secrets),
            },
        );
    }

    /// Start a headless run and wait for the process (not pipe EOF), with the wall-clock timeout, /stop, and
    /// nothing in its process group outliving it.
    async fn spawn_wait(&self, mut cmd: tokio::process::Command) -> Result<std::process::Output, String> {
        let tag = job_tag();
        cmd.env("ZB_JOB", &tag).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).process_group(0);
        let bin = cmd.as_std().get_program().to_string_lossy().to_string();
        match cmd.spawn() {
            Err(e) => Err(format!("could not start '{bin}': {e}")),
            Ok(mut child) => {
                let pid = child.id().unwrap_or(0);
                *self.running.lock().unwrap() = Some((pid, tag.clone()));
                // Read the pipes in tasks and wait for the *process*: a background child that inherited stdout
                // would otherwise hold us until it exits.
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
                reap_job(pid, &tag, self.cfg.runner_reap_bin.as_deref());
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
        }
    }

    /// Crash recovery: tasks we were running when the daemon died become FAILED.
    /// /stop: end the Claude Code run in progress (its whole process group). True if one was running.
    pub fn stop_running(&self) -> bool {
        let running = self.running.lock().unwrap().clone();
        match running {
            Some((p, tag)) if p != 0 => {
                self.halted.store(true, std::sync::atomic::Ordering::SeqCst);
                reap_job(p, &tag, self.cfg.runner_reap_bin.as_deref());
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
