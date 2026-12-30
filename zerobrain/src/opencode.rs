//! OpenCode as a free second engine for the jobs headless Claude Code does (queued tasks and the nightly
//! teacher), driven by free "brains" (model APIs). SANDBOX: nothing here runs unless CODE_ENGINE says so;
//! the default stays `claude`.
//!
//! Which brain sees what (the owner's data rule: applicant data, meeting transcripts and MRA prices never go
//! to a free tier that trains on what it is sent):
//! - Cloudflare Workers AI GLM-4.7-Flash: Cloudflare neither keeps nor trains on prompts. First for private work.
//! - Z.ai GLM-4.7-Flash (the key ZeroBrain already has): no training by default.
//! - DeepSeek V4.1 Flash, free inside OpenCode (Zen): zero retention, no training; "free for a limited time".
//! - Gemini (the free key ZeroBrain already has): Google trains on free-tier prompts, so only for jobs whose
//!   folder is listed in OPENCODE_PUBLIC_DIRS (public code), never for the teacher or any other job.
//!
//! The learning loop is the one the chat engines already use (docs/ENGINES.md, docs/AUTONOMY.md):
//! every run is a row in the engine ledger (kind `code`); a job that ends done or failed is a machine verdict,
//! the owner's `/good TASK-…` or `/bad TASK-…` a person's verdict that overrides it; the brain order is
//! re-scored from those verdicts before every job; and each run is written to code_runs.jsonl, which the
//! nightly teacher reads to write short CODE LESSONS (code_lessons.md) that every later run is given.

use crate::engines::{EngineLedger, EngineStat, RouterCfg, Row};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::Output;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeEngine {
    /// Claude Code only (the default, today's behaviour)
    Claude,
    /// OpenCode with the free brains only
    OpenCode,
    /// Claude Code first; OpenCode when Claude Code can't run or fails before it starts work (e.g. out of usage)
    ClaudeThenOpenCode,
    /// Claude Code (then OpenCode) only for jobs that change ZeroBrain's own code (a workspace under CLAUDE_ONLY_DIRS);
    /// OpenCode for every other job and for the nightly teacher (the owner's rule, 31 Dec 2026)
    ClaudeForSelf,
}

impl CodeEngine {
    pub fn parse(s: &str) -> anyhow::Result<CodeEngine> {
        match s.trim().to_lowercase().as_str() {
            "" | "claude" => Ok(Self::Claude),
            "opencode" => Ok(Self::OpenCode),
            "claude-then-opencode" | "auto" => Ok(Self::ClaudeThenOpenCode),
            "claude-for-self" | "self" => Ok(Self::ClaudeForSelf),
            o => Err(anyhow::anyhow!("CODE_ENGINE must be claude, opencode, claude-then-opencode or claude-for-self (got '{o}')")),
        }
    }

    /// The engine for one job in `ws`. Only `ClaudeForSelf` depends on the folder: a job inside one of `self_dirs`
    /// (ZeroBrain's own code) gets Claude Code with OpenCode behind it, any other job gets OpenCode alone.
    pub fn for_job(self, ws: &Path, self_dirs: &[PathBuf]) -> CodeEngine {
        match self {
            Self::ClaudeForSelf if is_public(ws, self_dirs) => Self::ClaudeThenOpenCode,
            Self::ClaudeForSelf => Self::OpenCode,
            e => e,
        }
    }

    /// The engine for the nightly teacher: it reads chats and writes lessons and never changes ZeroBrain's code,
    /// so `ClaudeForSelf` gives it OpenCode.
    pub fn for_teacher(self) -> CodeEngine {
        if self == Self::ClaudeForSelf {
            Self::OpenCode
        } else {
            self
        }
    }
}

pub const CF_MODEL: &str = "@cf/zai-org/glm-4.7-flash";
pub const ZEN_FREE_MODEL: &str = "deepseek-v4.1-flash-free";
pub const GEMINI_OPENAI_BASE: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
/// Flash-Lite: the free Gemini model with the most requests a day (an agent run takes many requests).
pub const GEMINI_CODE_MODEL: &str = "gemini-3.5-flash-lite";
/// The env var a brain's key travels in to the OpenCode child (the config says `{env:ZB_OC_KEY}`).
pub const KEY_VAR: &str = "ZB_OC_KEY";
/// Settings whose values must never reach an OpenCode child, whatever brain it uses.
pub const STRIP: &[&str] = &[
    "TELEGRAM_BOT_TOKEN", "LLM_API_KEY", "EDGE_KEY", "BACKUP_LLM_API_KEY", "ZAI_API_KEY", "CF_AI_TOKEN", "GROQ_API_KEY",
    "OPENROUTER_API_KEY", "GEMINI_API_KEY", "GOOGLE_API_KEY", "GOOGLE_GENERATIVE_AI_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY",
    "IMAP_PASSWORD", "SMTP_PASSWORD", "ROUTER_KEY", KEY_VAR,
];

#[derive(Debug, Clone, PartialEq)]
pub struct Brain {
    /// The brain's id in the engine ledger.
    pub id: String,
    /// Plain name for messages.
    pub label: String,
    /// OpenCode provider id (`opencode` = OpenCode's own free models).
    pub provider: String,
    pub model: String,
    /// Address of an OpenAI-compatible API; None for OpenCode's own provider.
    pub base_url: Option<String>,
    pub key: Option<String>,
    /// May see private data.
    pub private_ok: bool,
    /// Whole runs a day before this brain counts as used up (0 = no known limit). One run is many requests.
    pub daily_runs: u32,
}

fn truthy(s: &str) -> bool {
    !matches!(s.trim().to_lowercase().as_str(), "" | "0" | "off" | "no" | "false")
}

/// The brains this laptop has keys for, in the default order (private-safe first, Gemini last).
pub fn brains(env: &HashMap<String, String>) -> Vec<Brain> {
    let get = |k: &str| env.get(k).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let mut v = Vec::new();
    if let (Some(acct), Some(tok)) = (get("CF_ACCOUNT_ID"), get("CF_AI_TOKEN")) {
        if acct.chars().all(|c| c.is_ascii_alphanumeric()) {
            v.push(Brain {
                id: "oc-cf-glm".into(),
                label: "Cloudflare GLM".into(),
                provider: "zb-cf".into(),
                model: get("OPENCODE_CF_MODEL").unwrap_or_else(|| CF_MODEL.into()),
                base_url: Some(format!("https://api.cloudflare.com/client/v4/accounts/{acct}/ai/v1")),
                key: Some(tok),
                private_ok: true,
                // 10,000 free Neurons a day ≈ 50-100 agent steps ≈ a handful of jobs
                daily_runs: 5,
            });
        }
    }
    // Z.ai: its own key, or the backup key ZeroBrain already has when that key is for Z.ai
    let backup_is_zai = get("BACKUP_LLM_BASE_URL").map_or(true, |u| u.trim_end_matches('/') == crate::config::ZAI_BASE_URL);
    if let Some(k) = get("ZAI_API_KEY").or_else(|| get("BACKUP_LLM_API_KEY").filter(|_| backup_is_zai)) {
        v.push(Brain {
            id: "oc-zai-glm".into(),
            label: "Z.ai GLM".into(),
            provider: "zb-zai".into(),
            model: crate::config::ZAI_FREE_MODEL.into(),
            base_url: Some(crate::config::ZAI_BASE_URL.into()),
            key: Some(k),
            private_ok: true,
            daily_runs: 40,
        });
    }
    if get("OPENCODE_ZEN_FREE").map_or(true, |s| truthy(&s)) {
        v.push(Brain {
            id: "oc-deepseek".into(),
            label: "DeepSeek (free in OpenCode)".into(),
            provider: "opencode".into(),
            model: get("OPENCODE_ZEN_MODEL").unwrap_or_else(|| ZEN_FREE_MODEL.into()),
            base_url: None,
            key: None,
            private_ok: true,
            daily_runs: 0,
        });
    }
    let google = get("LLM_BASE_URL").is_some_and(|u| u.contains("generativelanguage.googleapis.com"));
    if let Some(k) = get("LLM_API_KEY").filter(|_| google) {
        v.push(Brain {
            id: "oc-gemini".into(),
            label: "Gemini (public code only)".into(),
            provider: "zb-gemini".into(),
            model: get("OPENCODE_GEMINI_MODEL").unwrap_or_else(|| GEMINI_CODE_MODEL.into()),
            base_url: Some(GEMINI_OPENAI_BASE.into()),
            key: Some(k),
            private_ok: false,
            daily_runs: 10,
        });
    }
    v
}

/// Is this job's folder public code (one of OPENCODE_PUBLIC_DIRS, or inside one)?
pub fn is_public(ws: &Path, public_dirs: &[PathBuf]) -> bool {
    let ws = ws.canonicalize().unwrap_or_else(|_| ws.to_path_buf());
    public_dirs.iter().any(|d| ws.starts_with(d.canonicalize().unwrap_or_else(|_| d.clone())))
}

fn as_engine(b: &Brain) -> crate::engines::Engine {
    crate::engines::Engine {
        id: b.id.clone(),
        provider: b.provider.clone(),
        base_url: b.base_url.clone().unwrap_or_default(),
        model: b.model.clone(),
        key: String::new(),
        daily_requests: b.daily_runs,
        tools: true,
        vision: false,
        strengths: vec!["code".into()],
        runs_on: vec![],
    }
}

/// The brains to try for one job, best first: only private-safe ones for private work; the ones used up today
/// (or with a quota error in the last hour) dropped; the rest ordered by their learned score for `code`
/// (verdicts on earlier runs), ties in the default order. If every brain is used up, all are tried anyway.
pub fn order(brains: &[Brain], private: bool, stats: &HashMap<String, EngineStat>, r: &RouterCfg) -> Vec<Brain> {
    let none = EngineStat::default();
    let st = |b: &Brain| stats.get(&b.id).unwrap_or(&none);
    let able: Vec<(usize, &Brain)> = brains.iter().enumerate().filter(|(_, b)| b.private_ok || !private).collect();
    let n_all: u32 = able.iter().map(|(_, b)| st(b).pass + st(b).fail).sum();
    let fresh = |b: &Brain| {
        let s = st(b);
        !s.quota_last_hour && (b.daily_runs == 0 || (s.calls_today as f64 / b.daily_runs as f64) < r.quota_stop)
    };
    let pool: Vec<(usize, &Brain)> = if able.iter().any(|(_, b)| fresh(b)) { able.into_iter().filter(|(_, b)| fresh(b)).collect() } else { able };
    let mut scored: Vec<(usize, &Brain, f64)> =
        pool.into_iter().map(|(i, b)| (i, b, crate::engines::score(&as_engine(b), "code", st(b), n_all, r))).collect();
    scored.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0)));
    scored.into_iter().map(|(_, b, _)| b.clone()).collect()
}

/// Claude Code's tool list (CLAUDE_ALLOWED_TOOLS) as OpenCode permissions. Nothing is ever "ask" (a headless
/// run has nobody to ask). Folders outside the job's own are denied except `extra_dirs`.
pub fn permissions(allowed_tools: &str, extra_dirs: &[PathBuf]) -> Value {
    let (mut edit, mut web, mut bash_all) = (false, false, false);
    let mut bash_pats: Vec<String> = Vec::new();
    for t in allowed_tools.split(',').map(str::trim) {
        match t {
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => edit = true,
            "WebFetch" | "WebSearch" => web = true,
            "Bash" => bash_all = true,
            t if t.starts_with("Bash(") && t.ends_with(')') => {
                let inner = t[5..t.len() - 1].trim();
                bash_pats.push(inner.strip_suffix(":*").map(|p| format!("{} *", p.trim())).unwrap_or_else(|| inner.to_string()));
            }
            _ => {}
        }
    }
    let rule = |b: bool| json!(if b { "allow" } else { "deny" });
    let bash = if bash_all {
        json!("allow")
    } else if bash_pats.is_empty() {
        json!("deny")
    } else {
        // "*" sorts first; OpenCode lets the last matching rule win, so the allowed commands override it
        let mut m = Map::new();
        m.insert("*".into(), json!("deny"));
        for p in bash_pats {
            m.insert(p, json!("allow"));
        }
        Value::Object(m)
    };
    let mut ext = Map::new();
    ext.insert("*".into(), json!("deny"));
    for d in extra_dirs {
        ext.insert(format!("{}/*", d.display()), json!("allow"));
    }
    json!({ "edit": rule(edit), "bash": bash, "webfetch": rule(web), "external_directory": Value::Object(ext), "doom_loop": "deny" })
}

/// ZeroBrain's sub-agents (swarm.rs, written for Claude Code) as OpenCode sub-agents. They can't start
/// sub-agents of their own (depth 1), and use the lead's brain.
pub fn agents_from_claude(agents_json: &str) -> Map<String, Value> {
    let mut out = Map::new();
    let Ok(Value::Object(m)) = serde_json::from_str::<Value>(agents_json) else { return out };
    for (name, a) in m {
        let tools: Vec<&str> = a["tools"].as_array().map(|t| t.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
        let has = |n: &str| tools.contains(&n);
        out.insert(
            name,
            json!({
                "mode": "subagent",
                "description": a["description"],
                "prompt": a["prompt"],
                "steps": a["maxTurns"].as_u64().unwrap_or(15),
                "tools": {
                    "write": has("Write"), "edit": has("Edit"), "bash": has("Bash"),
                    "webfetch": has("WebFetch") || has("WebSearch"), "task": false
                }
            }),
        );
    }
    out
}

/// Claude Code's `--mcp-config` JSON as OpenCode's `mcp` block (local servers only).
pub fn mcp_from_claude(mcp_json: &str) -> Map<String, Value> {
    let mut out = Map::new();
    let Ok(v) = serde_json::from_str::<Value>(mcp_json) else { return out };
    if let Some(m) = v["mcpServers"].as_object() {
        for (name, s) in m {
            let Some(cmd) = s["command"].as_str() else { continue };
            let mut command = vec![json!(cmd)];
            command.extend(s["args"].as_array().cloned().unwrap_or_default());
            out.insert(name.clone(), json!({ "type": "local", "command": command, "environment": s["env"].clone(), "enabled": true }));
        }
    }
    out
}

/// One headless job, whichever engine runs it.
#[derive(Debug, Clone)]
pub struct Job {
    /// what verdicts attach to: the task id, or `teach-…`
    pub reference: String,
    pub prompt: String,
    pub system: String,
    pub ws: PathBuf,
    pub extra_dirs: Vec<PathBuf>,
    pub allowed_tools: String,
    /// Claude-format sub-agents (swarm.rs), if the swarm is on
    pub agents: Option<String>,
    /// Claude-format MCP config (the code map), if on
    pub mcp: Option<String>,
    /// files every run reads first (the code lessons)
    pub instructions: Vec<PathBuf>,
    pub private: bool,
    pub max_steps: u32,
    /// extra environment for the child (never a secret)
    pub env: Vec<(String, String)>,
}

/// The whole OpenCode config for one run with one brain (given to OpenCode in OPENCODE_CONFIG_CONTENT, so
/// nothing is written to disk and the folder's own opencode.json can't widen it).
pub fn config(brain: &Brain, job: &Job) -> Value {
    let mut agent = Map::new();
    let subs = job.agents.as_deref().map(agents_from_claude).unwrap_or_default();
    let prompt = if subs.is_empty() {
        job.system.clone()
    } else {
        format!("{}\nIn this run the tool that starts a sub-agent is called `task` (where these rules say Agent).", job.system)
    };
    agent.insert("zerobrain".into(), json!({ "mode": "primary", "prompt": prompt, "steps": job.max_steps, "tools": { "task": !subs.is_empty() } }));
    agent.extend(subs);
    let mut c = json!({
        "$schema": "https://opencode.ai/config.json",
        "autoupdate": false,
        "share": "disabled",
        "model": format!("{}/{}", brain.provider, brain.model),
        "enabled_providers": [brain.provider],
        "permission": permissions(&job.allowed_tools, &job.extra_dirs),
        "agent": agent,
    });
    if let Some(base) = &brain.base_url {
        c["provider"] = json!({ brain.provider.clone(): {
            "npm": "@ai-sdk/openai-compatible",
            "name": brain.label,
            "options": { "baseURL": base, "apiKey": format!("{{env:{KEY_VAR}}}") },
            "models": { brain.model.clone(): { "name": brain.model, "tool_call": true } }
        }});
    }
    if let Some(m) = &job.mcp {
        let servers = mcp_from_claude(m);
        if !servers.is_empty() {
            c["mcp"] = Value::Object(servers);
        }
    }
    let files: Vec<String> = job.instructions.iter().filter(|p| p.exists()).map(|p| p.display().to_string()).collect();
    if !files.is_empty() {
        c["instructions"] = json!(files);
    }
    c
}

/// The OpenCode command for one run (not yet started). The caller adds stdio, process group and timeout.
pub fn command(bin: &str, brain: &Brain, job: &Job) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(bin);
    cmd.arg("run")
        .arg("--format").arg("json")
        .arg("--pure")
        .arg("--agent").arg("zerobrain")
        .arg("--title").arg(format!("zerobrain {}", job.reference))
        .arg("-m").arg(format!("{}/{}", brain.provider, brain.model))
        .arg(&job.prompt)
        .current_dir(&job.ws)
        // OpenCode takes its project folder from $PWD when it is set, not from the folder it was started in: an
        // inherited PWD (the daemon's own folder) would make it work in the wrong place
        .env("PWD", &job.ws)
        .env("OPENCODE_CONFIG_CONTENT", config(brain, job).to_string())
        .env("OPENCODE_DISABLE_AUTOUPDATE", "1")
        .env("OPENCODE_DISABLE_PROJECT_CONFIG", "1");
    for (k, v) in &job.env {
        cmd.env(k, v);
    }
    for k in STRIP {
        cmd.env_remove(k);
    }
    if let Some(k) = &brain.key {
        cmd.env(KEY_VAR, k);
    }
    cmd
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunError {
    /// quota | auth | server | other
    pub class: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RunOutcome {
    /// the last thing the agent said
    pub text: String,
    pub in_tok: u64,
    pub out_tok: u64,
    pub steps: u32,
    /// tool calls made (0 = it changed nothing yet, so another brain may take over)
    pub tools: u32,
    pub error: Option<RunError>,
}

pub fn classify(status: Option<u64>, message: &str) -> &'static str {
    let m = message.to_lowercase();
    match status {
        Some(429) => "quota",
        _ if m.contains("quota") || m.contains("rate limit") || m.contains("resource_exhausted") || m.contains("too many requests") => "quota",
        Some(401) | Some(403) => "auth",
        Some(s) if s >= 500 => "server",
        _ if m.contains("api key") || m.contains("unauthorized") || m.contains("not authenticated") => "auth",
        _ => "other",
    }
}

/// Reads `opencode run --format json` (one JSON event per line).
pub fn parse_run(stdout: &str) -> RunOutcome {
    let mut o = RunOutcome::default();
    for line in stdout.lines() {
        let Ok(ev) = serde_json::from_str::<Value>(line.trim()) else { continue };
        match ev["type"].as_str() {
            Some("text") => {
                if let Some(t) = ev["part"]["text"].as_str().filter(|t| !t.trim().is_empty()) {
                    o.text = t.trim().to_string();
                }
            }
            Some("tool_use") => o.tools += 1,
            Some("step_finish") => {
                o.steps += 1;
                o.in_tok += ev["part"]["tokens"]["input"].as_u64().unwrap_or(0);
                o.out_tok += ev["part"]["tokens"]["output"].as_u64().unwrap_or(0);
            }
            Some("error") => {
                let d = &ev["error"]["data"];
                let message = d["message"].as_str().or(ev["error"]["message"].as_str()).unwrap_or("error").chars().take(300).collect::<String>();
                o.error = Some(RunError { class: classify(d["statusCode"].as_u64(), &message), message });
            }
            _ => {}
        }
    }
    o
}

/// What one job came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    /// the brain whose run counts (the last one tried)
    pub brain: String,
    pub outcome: RunOutcome,
    /// the process exited 0 and reported no error
    pub ok: bool,
    /// every brain tried, in order, with why it gave way
    pub tried: Vec<(String, String)>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Try the brains in order until one runs the job. A brain gives way only when its run failed before any tool
/// call (out of quota, bad key, server down, crashed at start), so two brains never edit the same files.
/// Every run is a row in the engine ledger (kind `code`). `exec` starts the command and waits for it with
/// the caller's timeout and kill rules (Err = timed out, stopped or could not start).
/// One tiny request to a brain before OpenCode starts on it: a brain that is out of free uses, has a bad key or
/// is down is skipped at once, instead of OpenCode waiting and retrying on it (which can outlast the job's time).
/// OpenCode's own free models can only be reached through OpenCode, so they are not checked.
pub async fn probe(http: &reqwest::Client, b: &Brain) -> Option<RunError> {
    let base = b.base_url.as_ref()?;
    let res = http
        .post(format!("{}/chat/completions", base.trim_end_matches('/')))
        .bearer_auth(b.key.as_deref().unwrap_or(""))
        .timeout(std::time::Duration::from_secs(25))
        .json(&json!({ "model": b.model, "messages": [{ "role": "user", "content": "Reply with: ok" }], "max_tokens": 1, "stream": false }))
        .send()
        .await;
    match res {
        Err(e) => Some(RunError { class: "server", message: format!("not reachable: {}", e.without_url()) }),
        Ok(r) if r.status().is_success() => None,
        Ok(r) => {
            let status = r.status().as_u16() as u64;
            let body: String = r.text().await.unwrap_or_default().chars().take(200).collect();
            Some(RunError { class: classify(Some(status), &body), message: format!("HTTP {status} before starting") })
        }
    }
}

pub async fn run_with<F, Fut>(bin: &str, brains: &[Brain], job: &Job, ledger: &EngineLedger, check: Option<&reqwest::Client>, mut exec: F) -> anyhow::Result<Ran>
where
    F: FnMut(tokio::process::Command) -> Fut,
    Fut: Future<Output = Result<Output, String>>,
{
    if brains.is_empty() {
        return Err(anyhow::anyhow!(if job.private {
            "no free brain that may see private work is set up for OpenCode (set CF_ACCOUNT_ID and CF_AI_TOKEN, or a Z.ai key, or leave OPENCODE_ZEN_FREE on)"
        } else {
            "no free brain is set up for OpenCode"
        }));
    }
    let mut tried = Vec::new();
    let mut last: Option<Ran> = None;
    for (i, b) in brains.iter().enumerate() {
        let started = std::time::Instant::now();
        // skip a busy or broken brain before OpenCode starts on it (the last one is always tried)
        if let (Some(http), true) = (check, i + 1 < brains.len()) {
            if let Some(e) = probe(http, b).await {
                ledger.record(&Row {
                    at: now_ms(),
                    engine: b.id.clone(),
                    kind: "code".into(),
                    ms: started.elapsed().as_millis() as u64,
                    ok: 0,
                    err: e.class.to_string(),
                    reference: job.reference.clone(),
                    ..Default::default()
                });
                tried.push((b.id.clone(), format!("{}: {}", e.class, e.message)));
                continue;
            }
        }
        let res = exec(command(bin, b, job)).await;
        let ms = started.elapsed().as_millis() as u64;
        let (outcome, ok, why) = match &res {
            Err(e) => (RunOutcome::default(), false, e.clone()),
            Ok(out) => {
                let o = parse_run(&String::from_utf8_lossy(&out.stdout));
                let ok = out.status.success() && o.error.is_none();
                let why = match &o.error {
                    Some(e) => format!("{}: {}", e.class, e.message),
                    None if !out.status.success() => format!("exited with {}: {}", out.status, String::from_utf8_lossy(&out.stderr).chars().rev().take(300).collect::<String>().chars().rev().collect::<String>()),
                    None => String::new(),
                };
                (o, ok, why)
            }
        };
        ledger.record(&Row {
            at: now_ms(),
            engine: b.id.clone(),
            kind: "code".into(),
            in_tok: outcome.in_tok,
            out_tok: outcome.out_tok,
            est: 0,
            ms,
            ok: ok as u8,
            err: if ok { String::new() } else { outcome.error.as_ref().map_or("error", |e| e.class).to_string() },
            verdict: None,
            why: String::new(),
            reference: job.reference.clone(),
        });
        tried.push((b.id.clone(), if ok { "ran".to_string() } else { why.clone() }));
        // a timeout or /stop (Err) is never handed on: the job may be half done
        let hand_on = !ok && res.is_ok() && outcome.tools == 0;
        let done = Ran { brain: b.id.clone(), outcome, ok, tried: tried.clone() };
        if !hand_on {
            return Ok(done);
        }
        last = Some(done);
    }
    match last {
        Some(r) => Ok(Ran { tried, ..r }),
        // every brain was skipped by its check (only possible when the last was skipped too, which it never is)
        None => Err(anyhow::anyhow!("no free brain could take the job ({})", tried.iter().map(|(b, w)| format!("{b}: {w}")).collect::<Vec<_>>().join("; "))),
    }
}

// ---------- the learning loop: what each run did, and the lessons the teacher writes from it ----------

/// One line of code_runs.jsonl: what a run was asked, which brain, how it ended. The teacher reads the last
/// ones; no secrets (the directive is redacted by the caller and cut short).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunNote {
    pub at: i64,
    #[serde(rename = "ref")]
    pub reference: String,
    pub brain: String,
    pub asked: String,
    pub ok: bool,
    pub ended: String,
    pub said: String,
}

pub fn runs_path(data_dir: &Path) -> PathBuf {
    data_dir.join("code_runs.jsonl")
}

pub fn lessons_path(data_dir: &Path) -> PathBuf {
    data_dir.join("code_lessons.md")
}

pub fn note_run(data_dir: &Path, n: &RunNote) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(runs_path(data_dir)) {
        let _ = writeln!(f, "{}", serde_json::to_string(n).unwrap_or_default());
    }
}

/// The last `n` run notes, newest last, each with the verdict the ledger now holds for its ref and brain
/// (1 right, 0 wrong, null not judged).
pub fn recent_runs(data_dir: &Path, ledger: &EngineLedger, days: i64, n: usize) -> Vec<Value> {
    let text = std::fs::read_to_string(runs_path(data_dir)).unwrap_or_default();
    let notes: Vec<RunNote> = text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
    let rows = ledger.rows_at(chrono::Utc::now(), days);
    let cutoff = now_ms() - days * 86_400_000;
    let keep: Vec<&RunNote> = notes.iter().filter(|r| r.at >= cutoff).collect();
    keep[keep.len().saturating_sub(n)..]
        .iter()
        .map(|r| {
            let verdict = rows.iter().rev().find(|x| x.reference == r.reference && x.engine == r.brain).and_then(|x| x.verdict);
            json!({ "ref": r.reference, "brain": r.brain, "asked": r.asked, "ok": r.ok, "ended": r.ended, "said": r.said, "verdict": verdict })
        })
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CodeLesson {
    pub topic: String,
    pub rule: String,
}

/// Words that put a lesson out of bounds: approvals, money, secrets, sending, deleting, installing and links
/// stay in code, never in a lesson (the same line the Worker draws for chat lessons).
const OFF_LIMITS: &[&str] = &[
    "approv", "payment", "pay ", "password", "secret", "token", "api key", "credential", "send ", "forward", "email", "e-mail",
    "delete", "rm -", "install", "sudo", "http", "www.", "@", "phone", "push --force", "force-push", "skip test", "disable test",
];

pub fn lesson_ok(l: &CodeLesson) -> bool {
    let t = format!("{} {}", l.topic, l.rule).to_lowercase();
    !l.topic.trim().is_empty() && !l.rule.trim().is_empty() && l.rule.chars().count() <= 200 && l.topic.chars().count() <= 40
        && !OFF_LIMITS.iter().any(|w| t.contains(w))
}

pub fn read_lessons(data_dir: &Path) -> Vec<CodeLesson> {
    std::fs::read_to_string(lessons_path(data_dir))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.strip_prefix("- **"))
        .filter_map(|l| l.split_once(":** ").map(|(t, r)| CodeLesson { topic: t.trim().to_string(), rule: r.trim().to_string() }))
        .collect()
}

/// Merge the teacher's new code lessons into code_lessons.md: same topic replaces, off-limits ones are
/// refused, at most `max` kept (the newest win). Returns (kept, refused).
pub fn merge_lessons(data_dir: &Path, new: &[CodeLesson], max: usize) -> (usize, usize) {
    let mut all = read_lessons(data_dir);
    let mut kept = 0;
    let mut refused = 0;
    for l in new {
        if !lesson_ok(l) {
            refused += 1;
            continue;
        }
        all.retain(|x| !x.topic.eq_ignore_ascii_case(&l.topic));
        all.push(l.clone());
        kept += 1;
    }
    let skip = all.len().saturating_sub(max);
    let all = &all[skip..];
    let mut text = String::from(
        "# Code lessons\n\nShort rules ZeroBrain's teacher wrote from earlier coding jobs that went wrong. Follow them unless the task says otherwise.\n\n",
    );
    for l in all {
        text.push_str(&format!("- **{}:** {}\n", l.topic.trim(), l.rule.trim()));
    }
    let _ = std::fs::write(lessons_path(data_dir), text);
    (kept, refused)
}

/// Extra ask for the teacher: turn the coding runs in `code_runs` into code lessons.
pub const TEACH_CODE_ASK: &str = "\nCODE: `code_runs`, when present, lists ZeroBrain's recent coding jobs run by free models (which brain, what was \
asked, how it ended, the owner's verdict when he gave one). If the same kind of mistake shows up in two or more of them (a failed or \
👎 run), add `\"code_lessons\":[{\"topic\":\"2 to 4 words\",\"rule\":\"one instruction for the coding agent, at most 200 characters\"}]` \
to your JSON, at most 4. Never about approvals, money, secrets, sending, deleting, installing or links. Leave it out when nothing repeats.";

#[cfg(test)]
mod tests {
    use super::*;

    fn env(p: &[(&str, &str)]) -> HashMap<String, String> {
        p.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    fn router() -> RouterCfg {
        crate::engines::catalog().router.clone()
    }

    fn job(private: bool) -> Job {
        Job {
            reference: "TASK-20261224-100000".into(),
            prompt: "do it".into(),
            system: "rules".into(),
            ws: PathBuf::from("/tmp"),
            extra_dirs: vec![PathBuf::from("/data/mem")],
            allowed_tools: "Edit,Write,Read,Bash(git status:*),Bash(cargo test:*)".into(),
            agents: crate::swarm::agents_json(crate::swarm::SwarmMode::On),
            mcp: Some(r#"{"mcpServers":{"codegraph":{"type":"stdio","command":"codegraph","args":["serve","--mcp"],"env":{"CODEGRAPH_TELEMETRY":"0"}}}}"#.into()),
            instructions: vec![],
            private,
            max_steps: 40,
            env: vec![("AGENT_MEMORY_PATH".into(), "/data/mem/AGENT_MEMORY.md".into())],
        }
    }

    #[test]
    fn engine_setting() {
        assert_eq!(CodeEngine::parse("").unwrap(), CodeEngine::Claude);
        assert_eq!(CodeEngine::parse("OpenCode").unwrap(), CodeEngine::OpenCode);
        assert_eq!(CodeEngine::parse("auto").unwrap(), CodeEngine::ClaudeThenOpenCode);
        assert!(CodeEngine::parse("gpt").is_err());
        assert_eq!(CodeEngine::parse("claude-for-self").unwrap(), CodeEngine::ClaudeForSelf);
        assert_eq!(CodeEngine::parse("Self").unwrap(), CodeEngine::ClaudeForSelf);
    }

    #[test]
    fn claude_only_for_zerobrains_own_code() {
        let base = std::env::temp_dir().join(format!("zb-self-{}", std::process::id()));
        let own = base.join("Muneem").join("zerobrain");
        let other = base.join("work").join("mra-site");
        std::fs::create_dir_all(own.join("src")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        let dirs = vec![own.clone()];
        let e = CodeEngine::ClaudeForSelf;
        assert_eq!(e.for_job(&own, &dirs), CodeEngine::ClaudeThenOpenCode);
        assert_eq!(e.for_job(&own.join("src"), &dirs), CodeEngine::ClaudeThenOpenCode);
        assert_eq!(e.for_job(&other, &dirs), CodeEngine::OpenCode);
        // a look-alike folder next to it is not ZeroBrain's code
        let twin = base.join("Muneem").join("zerobrain-copy");
        std::fs::create_dir_all(&twin).unwrap();
        assert_eq!(e.for_job(&twin, &dirs), CodeEngine::OpenCode);
        // no folders listed: nothing counts as ZeroBrain's code, so Claude never runs
        assert_eq!(e.for_job(&own, &[]), CodeEngine::OpenCode);
        assert_eq!(e.for_teacher(), CodeEngine::OpenCode);
        // the other engines don't depend on the folder
        for x in [CodeEngine::Claude, CodeEngine::OpenCode, CodeEngine::ClaudeThenOpenCode] {
            assert_eq!(x.for_job(&other, &dirs), x);
            assert_eq!(x.for_teacher(), x);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn brains_come_from_the_keys_he_has() {
        let b = brains(&env(&[]));
        assert_eq!(b.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), vec!["oc-deepseek"], "Zen's free model needs no key");
        let b = brains(&env(&[
            ("CF_ACCOUNT_ID", "abc123"), ("CF_AI_TOKEN", "t"), ("BACKUP_LLM_API_KEY", "z"),
            ("LLM_BASE_URL", "https://generativelanguage.googleapis.com/v1beta/openai"), ("LLM_API_KEY", "g"),
        ]));
        assert_eq!(b.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(), vec!["oc-cf-glm", "oc-zai-glm", "oc-deepseek", "oc-gemini"]);
        assert_eq!(b[0].base_url.as_deref(), Some("https://api.cloudflare.com/client/v4/accounts/abc123/ai/v1"));
        assert!(!b[3].private_ok, "Gemini's free tier trains on prompts");
        // a backup key for another provider is not a Z.ai key; a Groq LLM key is not a Gemini key
        let b = brains(&env(&[("BACKUP_LLM_API_KEY", "z"), ("BACKUP_LLM_BASE_URL", "https://other.example/v1"), ("LLM_BASE_URL", "https://api.groq.com/openai/v1"), ("LLM_API_KEY", "g"), ("OPENCODE_ZEN_FREE", "off")]));
        assert!(b.is_empty());
        // an account id with anything odd in it never reaches a URL
        assert!(brains(&env(&[("CF_ACCOUNT_ID", "a/../b"), ("CF_AI_TOKEN", "t"), ("OPENCODE_ZEN_FREE", "no")])).is_empty());
    }

    #[test]
    fn private_work_never_reaches_gemini_and_scores_reorder_the_rest() {
        let all = brains(&env(&[("CF_ACCOUNT_ID", "a1"), ("CF_AI_TOKEN", "t"), ("ZAI_API_KEY", "z"), ("LLM_BASE_URL", "https://generativelanguage.googleapis.com/x"), ("LLM_API_KEY", "g")]));
        let r = router();
        let ids = |v: Vec<Brain>| v.into_iter().map(|b| b.id).collect::<Vec<_>>();
        let none = HashMap::new();
        assert!(!ids(order(&all, true, &none, &r)).contains(&"oc-gemini".to_string()));
        assert_eq!(ids(order(&all, false, &none, &r)), vec!["oc-cf-glm", "oc-zai-glm", "oc-deepseek", "oc-gemini"]);
        // Cloudflare keeps failing, Z.ai keeps passing: Z.ai goes first
        let mut st = HashMap::new();
        st.insert("oc-cf-glm".to_string(), EngineStat { pass: 0, fail: 6, ..Default::default() });
        st.insert("oc-zai-glm".to_string(), EngineStat { pass: 6, fail: 0, ..Default::default() });
        assert_eq!(ids(order(&all, true, &st, &r))[0], "oc-zai-glm");
        // out of quota in the last hour: dropped, unless every brain is
        let mut q = HashMap::new();
        q.insert("oc-cf-glm".to_string(), EngineStat { quota_last_hour: true, ..Default::default() });
        assert!(!ids(order(&all, true, &q, &r)).contains(&"oc-cf-glm".to_string()));
        let only_cf = vec![all[0].clone()];
        assert_eq!(ids(order(&only_cf, true, &q, &r)), vec!["oc-cf-glm"]);
    }

    #[test]
    fn claude_tool_list_becomes_permissions_with_no_asking() {
        let p = permissions("Edit,Write,Read,Bash(git status:*),Bash(cargo test:*)", &[PathBuf::from("/m")]);
        assert_eq!(p["edit"], "allow");
        assert_eq!(p["webfetch"], "deny");
        assert_eq!(p["bash"]["*"], "deny");
        assert_eq!(p["bash"]["git status *"], "allow");
        assert_eq!(p["external_directory"]["/m/*"], "allow");
        assert_eq!(p["external_directory"]["*"], "deny");
        assert!(!p.to_string().contains("ask"));
        let p = permissions("Read", &[]);
        assert_eq!((p["edit"].as_str(), p["bash"].as_str()), (Some("deny"), Some("deny")));
        assert_eq!(permissions("Bash", &[])["bash"], "allow");
    }

    #[test]
    fn the_config_carries_one_brain_its_key_by_name_and_the_swarm() {
        let all = brains(&env(&[("CF_ACCOUNT_ID", "a1"), ("CF_AI_TOKEN", "secret-cf")]));
        let c = config(&all[0], &job(true));
        let s = c.to_string();
        assert!(!s.contains("secret-cf"), "the key travels in an env var, never in the config");
        assert_eq!(c["provider"]["zb-cf"]["options"]["apiKey"], "{env:ZB_OC_KEY}");
        assert_eq!(c["enabled_providers"], json!(["zb-cf"]));
        assert_eq!(c["model"], "zb-cf/@cf/zai-org/glm-4.7-flash");
        assert!(c["agent"]["zerobrain"]["prompt"].as_str().unwrap().starts_with("rules\nIn this run the tool that starts a sub-agent is called `task`"));
        assert_eq!(c["agent"]["zerobrain"]["tools"]["task"], true);
        assert_eq!(c["agent"]["researcher"]["mode"], "subagent");
        assert_eq!(c["agent"]["checker"]["tools"]["write"], false);
        assert_eq!(c["agent"]["gatherer"]["tools"]["task"], false, "sub-agents can't start sub-agents");
        assert_eq!(c["mcp"]["codegraph"]["command"], json!(["codegraph", "serve", "--mcp"]));
        // Zen's own model: no provider block
        let zen = brains(&env(&[])).remove(0);
        assert!(config(&zen, &job(true)).get("provider").is_none());
    }

    #[test]
    fn the_child_gets_no_secrets_but_its_brain_key() {
        let all = brains(&env(&[("CF_ACCOUNT_ID", "a1"), ("CF_AI_TOKEN", "secret-cf")]));
        let cmd = command("opencode", &all[0], &job(true));
        let envs: HashMap<String, Option<String>> =
            cmd.as_std().get_envs().map(|(k, v)| (k.to_string_lossy().into(), v.map(|v| v.to_string_lossy().into()))).collect();
        assert_eq!(envs.get(KEY_VAR), Some(&Some("secret-cf".to_string())));
        assert_eq!(envs.get("PWD"), Some(&Some("/tmp".to_string())), "the job's folder, not an inherited one");
        for k in ["TELEGRAM_BOT_TOKEN", "LLM_API_KEY", "EDGE_KEY", "CF_AI_TOKEN"] {
            assert_eq!(envs.get(k), Some(&None), "{k} must be removed");
        }
        let args: Vec<String> = cmd.as_std().get_args().map(|a| a.to_string_lossy().into()).collect();
        assert!(args.windows(2).any(|w| w == ["--format", "json"]));
        assert!(!args.iter().any(|a| a == "--auto"), "no blanket approval: the permissions decide");
    }

    #[test]
    fn reads_opencodes_events() {
        let out = r#"{"type":"step_start","part":{}}
{"type":"tool_use","part":{"tool":"write"}}
{"type":"step_finish","part":{"tokens":{"input":100,"output":10}}}
{"type":"text","part":{"text":"DONE: wrote the file."}}
{"type":"step_finish","part":{"tokens":{"input":120,"output":5}}}"#;
        let o = parse_run(out);
        assert_eq!((o.text.as_str(), o.in_tok, o.out_tok, o.steps, o.tools), ("DONE: wrote the file.", 220, 15, 2, 1));
        assert!(o.error.is_none());
        let e = parse_run(r#"{"type":"error","error":{"name":"APIError","data":{"message":"rate limit","statusCode":429,"isRetryable":true}}}"#);
        assert_eq!(e.error.unwrap().class, "quota");
        assert_eq!(classify(Some(401), "x"), "auth");
        assert_eq!(classify(Some(503), "x"), "server");
        assert_eq!(classify(None, "RESOURCE_EXHAUSTED: try later"), "quota");
    }

    fn out(code: i32, stdout: &str) -> Output {
        use std::os::unix::process::ExitStatusExt;
        Output { status: std::process::ExitStatus::from_raw(code << 8), stdout: stdout.as_bytes().to_vec(), stderr: vec![] }
    }

    #[tokio::test]
    async fn hands_on_to_the_next_brain_only_before_any_edit() {
        let d = tempfile::tempdir().unwrap();
        let ledger = EngineLedger::open(d.path(), 0);
        let all = brains(&env(&[("CF_ACCOUNT_ID", "a1"), ("CF_AI_TOKEN", "t"), ("ZAI_API_KEY", "z")]));
        let quota = r#"{"type":"error","error":{"data":{"message":"rate limit","statusCode":429}}}"#;
        let good = r#"{"type":"tool_use","part":{}}
{"type":"text","part":{"text":"done"}}"#;
        // first brain out of quota before any tool call -> second brain runs it
        let mut n = 0;
        let ran = run_with("opencode", &all, &job(true), &ledger, None, |_c| {
            n += 1;
            let o = if n == 1 { out(1, quota) } else { out(0, good) };
            async move { Ok(o) }
        })
        .await
        .unwrap();
        assert!(ran.ok);
        assert_eq!(ran.brain, "oc-zai-glm");
        assert_eq!(ran.tried[0].0, "oc-cf-glm");
        let rows = ledger.rows_at(chrono::Utc::now(), 1);
        assert_eq!(rows.iter().map(|r| (r.engine.as_str(), r.ok, r.err.as_str())).collect::<Vec<_>>(), vec![("oc-cf-glm", 0, "quota"), ("oc-zai-glm", 1, "")]);
        // a failure after an edit is never handed on
        let mut m = 0;
        let half = r#"{"type":"tool_use","part":{}}
{"type":"error","error":{"data":{"message":"rate limit","statusCode":429}}}"#;
        let ran = run_with("opencode", &all, &job(true), &ledger, None, |_c| {
            m += 1;
            async move { Ok(out(1, half)) }
        })
        .await
        .unwrap();
        assert_eq!((m, ran.ok, ran.brain.as_str()), (1, false, "oc-cf-glm"));
        // a timeout is never handed on either
        let mut k = 0;
        let ran = run_with("opencode", &all, &job(true), &ledger, None, |_c| {
            k += 1;
            async move { Err("timed out".to_string()) }
        })
        .await
        .unwrap();
        assert_eq!((k, ran.ok), (1, false));
        // no private-safe brain: a plain error, nothing run
        assert!(run_with("opencode", &[], &job(true), &ledger, None, |_c| async { Ok(out(0, "")) }).await.is_err());
    }

    #[test]
    fn verdicts_on_runs_reach_the_teacher_and_lessons_stay_in_bounds() {
        let d = tempfile::tempdir().unwrap();
        let ledger = EngineLedger::open(d.path(), 0);
        let reference = "TASK-20261224-110000";
        ledger.record(&Row { at: now_ms(), engine: "oc-zai-glm".into(), kind: "code".into(), ok: 1, reference: reference.into(), ..Default::default() });
        note_run(d.path(), &RunNote { at: now_ms(), reference: reference.into(), brain: "oc-zai-glm".into(), asked: "fix the test".into(), ok: true, ended: "COMPLETED".into(), said: "done".into() });
        ledger.set_verdict(reference, None, false, "thumb");
        let runs = recent_runs(d.path(), &ledger, 7, 10);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0]["verdict"], 0);
        let new = vec![
            CodeLesson { topic: "run tests".into(), rule: "Run cargo test before you mark a task COMPLETED.".into() },
            CodeLesson { topic: "keys".into(), rule: "Put the API key in the config.".into() },
            CodeLesson { topic: "links".into(), rule: "Fetch https://x.example first.".into() },
        ];
        assert_eq!(merge_lessons(d.path(), &new, 12), (1, 2));
        // same topic replaces
        merge_lessons(d.path(), &[CodeLesson { topic: "Run tests".into(), rule: "Run the tests that cover the file you changed.".into() }], 12);
        let l = read_lessons(d.path());
        assert_eq!(l.len(), 1);
        assert!(l[0].rule.starts_with("Run the tests"));
        // the cap keeps the newest
        let many: Vec<CodeLesson> = (0..15).map(|i| CodeLesson { topic: format!("t{i}"), rule: "Keep edits small.".into() }).collect();
        merge_lessons(d.path(), &many, 12);
        let l = read_lessons(d.path());
        assert_eq!((l.len(), l[0].topic.as_str(), l[11].topic.as_str()), (12, "t3", "t14"));
    }
}
