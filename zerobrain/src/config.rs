use anyhow::{anyhow, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Config {
    pub bot_token: String,
    pub user_id: i64,
    pub llm_base_url: String,
    pub llm_api_key: String,
    /// Comma-separated model chain for heavy work (daily posts, visual briefs); first that answers wins.
    pub llm_model: String,
    /// Comma-separated model chain for chat and tools (cheap, high-quota models). Empty = same as llm_model.
    pub llm_model_light: String,
    /// Local meaning search (optional): embeddings endpoint, "http" | "wincurl", model name, prefix style, similarity floor.
    pub embed_base: String,
    pub embed_transport: String,
    pub embed_model: String,
    pub embed_style: String,
    pub embed_floor: f32,
    pub embed_margin: f32,
    pub memory_path: PathBuf,
    pub data_dir: PathBuf,
    pub headless: bool,
    pub claude_bin: String,
    pub default_workspace: PathBuf,
    pub workspace_allowlist: Vec<PathBuf>,
    pub allowed_tools: String,
    pub claude_timeout_secs: u64,
    /// Optional `--max-budget-usd` cap for headless runs (this CLI has no --max-turns).
    pub claude_max_budget_usd: Option<String>,
    pub passive_stale_minutes: i64,
    pub max_spawns_per_hour: usize,
    pub tz_offset_minutes: i32,
    pub catchup_minutes: i64,
    pub archive_after_days: i64,
    /// Heavy Brain daily limits (0 / unset = unlimited).
    pub heavy_daily_token_budget: u64,
    pub heavy_daily_usd_budget: Option<f64>,
    /// SMTP identity for `email_send`; `None` = the email tools are not installed.
    pub email: Option<EmailConfig>,
    /// IMAP identity for `email_read`; `None` = the tool is not installed.
    pub imap: Option<ImapConfig>,
    /// `computer_run` settings; `None` = the tool is not installed.
    pub computer_run: Option<ComputerRunConfig>,
    /// Domains `browser_read` may fetch (exact or subdomain). Empty = the tool is not installed.
    pub browser_domains: Vec<String>,
    /// ZeroBrain's own browser (`browser_open` / `browser_act`); `None` unless BROWSER_ACT_DOMAINS lists sites.
    pub browser_act: Option<crate::tools::browser_act::BrowserConfig>,
    /// `notebook_ask` settings (NOTEBOOKLM_BIN and friends); `None` = the tool is not installed.
    pub notebooklm: Option<crate::tools::notebook::NotebookConfig>,
    /// Where skill folders live (default `<data dir>/skills`).
    pub skills_dir: PathBuf,
    /// Receive Telegram messages from the zerobrain-edge Worker instead of Telegram itself
    /// (the Worker holds the webhook, so it also answers while the laptop is off). Sending stays direct.
    pub edge: Option<EdgeConfig>,
    /// Share facts and chat turns with the Worker's D1 memory (needs `edge`; default on when `edge` is set).
    pub shared_memory: bool,
    /// Local time Claude Code teaches the bot each day (TEACH_AT, default 21:00; "off" turns it off). Needs the Worker and headless.
    pub teach_at: Option<chrono::NaiveTime>,
    /// Spending cap for one teaching run (TEACH_MAX_BUDGET_USD, default 0.50; falls back to CLAUDE_MAX_BUDGET_USD when empty).
    pub teach_max_budget_usd: Option<String>,
    pub teach_timeout_secs: u64,
    /// TEACH_CATCHUP_FROM (YYYY-MM-DD, unset = none): one teaching run that reaches back to that day, for days a
    /// broken run marked done without reading them (needs the matching Worker). Runs once, then stays done.
    pub teach_catchup_from: Option<chrono::NaiveDate>,
    /// SKILLS_FREE_DIR (default ~/zb/skills-free): private folder of the free skills' SKILL.md files, one folder
    /// each, outside the public repo. A free skill runs only when its folder is inside CLAUDE_WORKSPACE_ALLOWLIST.
    pub skills_free_dir: PathBuf,
    /// How headless Claude Code splits big jobs across sub-agents (SWARM: on | cheap | off, default on).
    pub swarm: crate::swarm::SwarmMode,
    /// Most sub-agents one headless run may have working at once (SWARM_MAX_AGENTS, 1..=8, default 5).
    pub swarm_max_agents: usize,
    /// Which engine runs headless jobs and the nightly teacher (CODE_ENGINE: claude | opencode | claude-then-opencode,
    /// default claude). OpenCode is the free second engine; see src/opencode.rs.
    pub code_engine: crate::opencode::CodeEngine,
    /// OPENCODE_BIN (default `opencode`): may be a wrapper that runs it as another user, like CLAUDE_BIN.
    pub opencode_bin: String,
    /// RUNNER_REAP_BIN (unset = off): when jobs run as another user (CLAUDE_BIN / OPENCODE_BIN wrappers), a command
    /// that ends what a job left running as that user, given the job's first pid and its ZB_JOB tag (deploy/zb-runner-kill).
    /// Needed because sudo cannot pass a KILL on: without it a stopped or timed-out job keeps running.
    pub runner_reap_bin: Option<String>,
    /// The free brains OpenCode may use, from the keys set (CF_ACCOUNT_ID + CF_AI_TOKEN, a Z.ai key, OPENCODE_ZEN_FREE, Gemini).
    pub opencode_brains: Vec<crate::opencode::Brain>,
    /// Folders of public code (OPENCODE_PUBLIC_DIRS, comma-separated): the only jobs Gemini's free tier may see.
    pub opencode_public_dirs: Vec<PathBuf>,
    /// ZeroBrain's own code folders (CLAUDE_ONLY_DIRS, comma-separated): with CODE_ENGINE=claude-for-self, only jobs
    /// in these folders may use Claude Code.
    pub claude_only_dirs: Vec<PathBuf>,
    /// Most model steps one OpenCode run may take (OPENCODE_MAX_STEPS, default 60).
    pub opencode_max_steps: u32,
    /// Python with NVIDIA's Kumo package (KUMO_PYTHON, e.g. ~/kumo-test/venv/bin/python): /fairprice and /sold are off without it.
    pub kumo_python: Option<String>,
    /// The fair-price script (KUMO_SCRIPT, default edge/sandbox/kumo/fair_price.py next to the daemon's folder).
    pub kumo_script: PathBuf,
    /// Code map for Claude Code jobs (CodeGraph, MIT): off unless CODEGRAPH=on. See src/codemap.rs.
    pub codemap: Option<crate::codemap::CodeMap>,
    /// Fast Brain loads a small memory preload and looks up the rest with `memory_recall` (RECALL_ON_DEMAND, default true).
    pub recall_on_demand: bool,
    /// A second free provider tried after every LLM_MODEL / LLM_MODEL_LIGHT model fails or runs out of quota
    /// (BACKUP_LLM_BASE_URL + BACKUP_LLM_API_KEY + BACKUP_LLM_MODEL, e.g. Z.ai's free glm-4.7-flash). `None` = no backup.
    pub backup_llm: Option<BackupLlm>,
    /// The other settings engines.json names: each engine's key (GROQ_API_KEY, OPENROUTER_API_KEY, ...) and
    /// each `<ID>_MODEL` rename. Only non-empty values. See src/engines.rs and docs/ENGINES.md.
    pub engine_env: HashMap<String, String>,
    /// Meeting notes: recordings folder, transcriber and summary settings (src/meetings.rs).
    pub meetings: crate::meetings::MeetingsConfig,
    /// The daily manager's switches (src/manager.rs).
    pub manager: crate::manager::ManagerCfg,
    /// One browser at a time (src/browserlock.rs).
    pub browser_lock: crate::browserlock::Settings,
}

#[derive(Clone)]
pub struct BackupLlm {
    /// https base of an OpenAI-compatible API, no trailing slash (Z.ai: https://api.z.ai/api/paas/v4)
    pub base_url: String,
    pub api_key: String,
    /// Comma-separated models tried in order after the main chain.
    pub models: String,
}

pub const ZAI_BASE_URL: &str = "https://api.z.ai/api/paas/v4";
pub const ZAI_FREE_MODEL: &str = "glm-4.7-flash";

#[derive(Clone)]
pub struct EdgeConfig {
    /// e.g. https://zerobrain-edge.example.workers.dev (no trailing slash)
    pub url: String,
    pub key: String,
}

#[derive(Clone)]
pub struct ComputerRunConfig {
    pub allow_shell: bool,
    pub max_per_hour: usize,
    /// COMPUTER_RUN_ONLY_DIR: only the CLI-Anything programs in this folder may run (see tools/computer.rs)
    pub only_dir: Option<PathBuf>,
}

#[derive(Clone)]
pub struct ImapConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
}

#[derive(Clone)]
pub struct EmailConfig {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub from: String,
    pub daily_limit: usize,
}

impl Config {
    pub fn from_env() -> Result<Config> {
        let vars: HashMap<String, String> = std::env::vars().collect();
        Config::from_map(&vars)
    }

    pub fn from_map(v: &HashMap<String, String>) -> Result<Config> {
        let req = |k: &str| v.get(k).filter(|s| !s.is_empty()).cloned().ok_or_else(|| anyhow!("missing {k}"));
        let opt = |k: &str, d: &str| v.get(k).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| d.to_string());
        let memory_path = PathBuf::from(opt("AGENT_MEMORY_PATH", "./AGENT_MEMORY.md"));
        let memory_path = std::path::absolute(&memory_path).unwrap_or(memory_path);
        let data_dir = match v.get("DATA_DIR").filter(|s| !s.is_empty()) {
            Some(d) => PathBuf::from(d),
            None => memory_path.parent().map(PathBuf::from).unwrap_or_else(|| PathBuf::from(".")),
        };
        let default_workspace = PathBuf::from(opt("DEFAULT_WORKSPACE", "."));
        let mut allow: Vec<PathBuf> = opt("CLAUDE_WORKSPACE_ALLOWLIST", "")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
        if allow.is_empty() {
            allow.push(default_workspace.clone());
        }
        let num = |k: &str, d: &str| -> Result<i64> {
            opt(k, d).parse::<i64>().with_context(|| format!("{k} must be an integer"))
        };
        let headless = opt("ENABLE_HEADLESS_CLAUDE", "false").eq_ignore_ascii_case("true");
        if headless {
            validate_headless(v, &memory_path, &data_dir, &default_workspace, &allow)?;
        }
        let smtp_keys = ["SMTP_HOST", "SMTP_USER", "SMTP_PASSWORD", "EMAIL_FROM"];
        let set: Vec<&str> = smtp_keys.iter().copied().filter(|k| v.get(*k).is_some_and(|s| !s.is_empty())).collect();
        let email = match set.len() {
            0 => None,
            4 => Some(EmailConfig {
                host: opt("SMTP_HOST", ""),
                port: num("SMTP_PORT", "587")? as u16,
                user: opt("SMTP_USER", ""),
                password: opt("SMTP_PASSWORD", ""),
                from: opt("EMAIL_FROM", ""),
                daily_limit: num("EMAIL_DAILY_LIMIT", "20")? as usize,
            }),
            _ => return Err(anyhow!("email needs all of {} (got only {})", smtp_keys.join(", "), set.join(", "))),
        };
        let imap = match v.get("IMAP_HOST").filter(|s| !s.is_empty()) {
            None => None,
            Some(host) => {
                // Same mailbox usually means the same app password; allow reuse of the SMTP identity.
                let user = Some(opt("IMAP_USER", "")).filter(|s| !s.is_empty()).or_else(|| email.as_ref().map(|e| e.user.clone()));
                let password = Some(opt("IMAP_PASSWORD", "")).filter(|s| !s.is_empty()).or_else(|| email.as_ref().map(|e| e.password.clone()));
                match (user, password) {
                    (Some(user), Some(password)) => Some(ImapConfig { host: host.clone(), port: num("IMAP_PORT", "993")? as u16, user, password }),
                    _ => return Err(anyhow!("IMAP_HOST is set but there is no IMAP_USER/IMAP_PASSWORD (or SMTP_USER/SMTP_PASSWORD to reuse)")),
                }
            }
        };
        let flag = |k: &str| opt(k, "false").eq_ignore_ascii_case("true");
        let computer_run = if flag("COMPUTER_RUN_ENABLED") {
            if !flag("COMPUTER_RUN_ACK_SAME_USER") {
                return Err(anyhow!(
                    "COMPUTER_RUN_ENABLED needs COMPUTER_RUN_ACK_SAME_USER=true: approved commands run as the same user as this daemon and can read its secrets"
                ));
            }
            let only_dir = match opt("COMPUTER_RUN_ONLY_DIR", "").trim() {
                "" => None,
                d if !Path::new(d).is_absolute() => return Err(anyhow!("COMPUTER_RUN_ONLY_DIR must be an absolute folder path")),
                d => Some(PathBuf::from(d)),
            };
            if only_dir.is_some() && flag("COMPUTER_RUN_ALLOW_SHELL") {
                return Err(anyhow!("COMPUTER_RUN_ONLY_DIR and COMPUTER_RUN_ALLOW_SHELL can't both be on"));
            }
            Some(ComputerRunConfig { allow_shell: flag("COMPUTER_RUN_ALLOW_SHELL"), max_per_hour: num("COMPUTER_RUN_MAX_PER_HOUR", "10")? as usize, only_dir })
        } else {
            None
        };
        let notebooklm = match opt("NOTEBOOKLM_BIN", "").trim() {
            "" => None,
            bin => Some(crate::tools::notebook::NotebookConfig {
                bin: bin.to_string(),
                notebooks: opt("NOTEBOOKLM_NOTEBOOKS", ""),
                tags: opt("NOTEBOOKLM_TAGS", "mra-facts"),
                timeout_s: opt("NOTEBOOKLM_TIMEOUT_S", "150").trim().parse::<u64>().unwrap_or(150).clamp(10, 300),
                inbox: Some(crate::kb::inbox_path(&data_dir)),
            }),
        };
        let browser_domains = opt("BROWSER_ALLOWED_DOMAINS", "")
            .split(',')
            .map(|d| d.trim().trim_start_matches('.').to_lowercase())
            .filter(|d| !d.is_empty())
            .collect();
        let browser_act = {
            let domains: Vec<String> = opt("BROWSER_ACT_DOMAINS", "")
                .split(',')
                .map(|d| d.trim().trim_start_matches('.').trim_end_matches('.').to_lowercase())
                .filter(|d| !d.is_empty())
                .collect();
            if domains.is_empty() {
                None
            } else {
                if domains.iter().any(|d| !d.contains('.') || d.contains('/') || d.contains('*')) {
                    return Err(anyhow!("BROWSER_ACT_DOMAINS takes site names like example.com (no wildcards, paths or bare suffixes)"));
                }
                let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
                Some(crate::tools::browser_act::BrowserConfig {
                    domains,
                    python: PathBuf::from(opt("BROWSER_ACT_PYTHON", &format!("{home}/zb-browser/bin/python"))),
                    helper: PathBuf::from(opt("BROWSER_ACT_HELPER", concat!(env!("CARGO_MANIFEST_DIR"), "/deploy/browser_helper.py"))),
                    dir: PathBuf::new(), // set below, under the data dir
                    browsers: Some(PathBuf::from(opt("BROWSER_ACT_BROWSERS", &format!("{home}/zb-browser/browsers")))),
                    max_per_hour: num("BROWSER_ACT_MAX_PER_HOUR", "20")? as usize,
                })
            }
        };
        let edge = match (v.get("EDGE_URL").filter(|s| !s.trim().is_empty()), v.get("EDGE_KEY").filter(|s| !s.trim().is_empty())) {
            (None, None) => None,
            (Some(url), Some(key)) => {
                let url = url.trim().trim_end_matches('/').to_string();
                if !url.starts_with("https://") && !url.starts_with("http://127.0.0.1") && !url.starts_with("http://localhost") {
                    return Err(anyhow!("EDGE_URL must be https:// (or a local http://127.0.0.1 test address)"));
                }
                let key = key.trim().to_string();
                if key.len() < 16 {
                    return Err(anyhow!("EDGE_KEY must be at least 16 characters"));
                }
                Some(EdgeConfig { url, key })
            }
            _ => return Err(anyhow!("EDGE_URL and EDGE_KEY must be set together (or both left empty)")),
        };
        // Backup provider: the key turns it on; base and model default to Z.ai's free GLM-4.7-Flash.
        let backup_llm = match v.get("BACKUP_LLM_API_KEY").map(|k| k.trim()).filter(|k| !k.is_empty()) {
            None => {
                if v.get("BACKUP_LLM_BASE_URL").is_some_and(|s| !s.trim().is_empty()) || v.get("BACKUP_LLM_MODEL").is_some_and(|s| !s.trim().is_empty()) {
                    return Err(anyhow!("BACKUP_LLM_BASE_URL / BACKUP_LLM_MODEL are set but BACKUP_LLM_API_KEY is empty"));
                }
                None
            }
            Some(key) => {
                let base_url = opt("BACKUP_LLM_BASE_URL", ZAI_BASE_URL).trim().trim_end_matches('/').to_string();
                let base_url = if base_url.is_empty() { ZAI_BASE_URL.to_string() } else { base_url };
                if !base_url.starts_with("https://") && !base_url.starts_with("http://127.0.0.1") && !base_url.starts_with("http://localhost") {
                    return Err(anyhow!("BACKUP_LLM_BASE_URL must be https:// (or a local http://127.0.0.1 test address)"));
                }
                let models = opt("BACKUP_LLM_MODEL", ZAI_FREE_MODEL);
                let models = if crate::llm::chain::parse_models(&models).is_empty() { ZAI_FREE_MODEL.to_string() } else { models };
                Some(BackupLlm { base_url, api_key: key.to_string(), models })
            }
        };
        let shared_memory = edge.is_some() && !matches!(opt("SHARED_MEMORY", "true").to_lowercase().as_str(), "false" | "0" | "off" | "no");
        let engine_env: HashMap<String, String> = crate::engines::env_names()
            .into_iter()
            .filter_map(|k| v.get(&k).map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).map(|x| (k, x)))
            .collect();
        let meetings = crate::meetings::MeetingsConfig::from_map(v, &data_dir, &engine_env);
        let data_dir_for_lock = data_dir.clone();
        let skills_dir = v.get("SKILLS_DIR").filter(|s| !s.trim().is_empty()).map(PathBuf::from).unwrap_or_else(|| data_dir.join("skills"));
        Ok(Config {
            bot_token: req("TELEGRAM_BOT_TOKEN")?,
            user_id: req("TELEGRAM_USER_ID")?.parse().context("TELEGRAM_USER_ID must be numeric")?,
            llm_base_url: req("LLM_BASE_URL")?.trim_end_matches('/').to_string(),
            llm_api_key: opt("LLM_API_KEY", ""),
            llm_model: req("LLM_MODEL")?,
            llm_model_light: opt("LLM_MODEL_LIGHT", ""),
            embed_base: opt("EMBED_BASE", ""),
            embed_transport: opt("EMBED_TRANSPORT", "http"),
            embed_model: opt("EMBED_MODEL", "embeddinggemma"),
            embed_style: opt("EMBED_STYLE", "gemma"),
            embed_floor: opt("EMBED_FLOOR", "0.25").parse().context("EMBED_FLOOR must be a number")?,
            embed_margin: opt("EMBED_MARGIN", "0.13").parse().context("EMBED_MARGIN must be a number")?,
            memory_path,
            data_dir,
            headless,
            claude_bin: opt("CLAUDE_BIN", "claude"),
            default_workspace,
            workspace_allowlist: allow,
            skills_dir,
            allowed_tools: opt("CLAUDE_ALLOWED_TOOLS", "Edit,Write,Bash,Read"),
            claude_timeout_secs: num("CLAUDE_TIMEOUT_SECS", "1800")? as u64,
            claude_max_budget_usd: Some(opt("CLAUDE_MAX_BUDGET_USD", "")).filter(|s| !s.is_empty()),
            passive_stale_minutes: num("PASSIVE_STALE_MINUTES", "30")?,
            max_spawns_per_hour: num("MAX_SPAWNS_PER_HOUR", "10")? as usize,
            tz_offset_minutes: num("TZ_OFFSET_MINUTES", "0")? as i32,
            catchup_minutes: num("CATCHUP_MINUTES", "10")?,
            archive_after_days: num("ARCHIVE_AFTER_DAYS", "14")?,
            heavy_daily_token_budget: num("HEAVY_DAILY_TOKEN_BUDGET", "500000")?.max(0) as u64,
            heavy_daily_usd_budget: match opt("HEAVY_DAILY_USD_BUDGET", "").as_str() {
                "" => None,
                x => Some(x.parse::<f64>().ok().filter(|f| f.is_finite() && *f >= 0.0).ok_or_else(|| anyhow!("HEAVY_DAILY_USD_BUDGET must be a non-negative number"))?),
            },
            email,
            imap,
            computer_run,
            browser_domains,
            browser_act,
            notebooklm,
            edge,
            shared_memory,
            teach_at: match opt("TEACH_AT", "21:00").trim().to_lowercase().as_str() {
                "" | "off" | "no" | "false" | "0" => None,
                t => Some(chrono::NaiveTime::parse_from_str(t, "%H:%M").map_err(|_| anyhow!("TEACH_AT must be HH:MM (24-hour) or off"))?),
            },
            teach_max_budget_usd: Some(opt("TEACH_MAX_BUDGET_USD", "0.50")).filter(|s| !s.trim().is_empty()),
            teach_timeout_secs: num("TEACH_TIMEOUT_SECS", "900")?.max(60) as u64,
            teach_catchup_from: chrono::NaiveDate::parse_from_str(opt("TEACH_CATCHUP_FROM", "").trim(), "%Y-%m-%d").ok(),
            skills_free_dir: PathBuf::from(opt("SKILLS_FREE_DIR", &format!("{}/zb/skills-free", std::env::var("HOME").unwrap_or_else(|_| ".".into())))),
            swarm: crate::swarm::SwarmMode::parse(&opt("SWARM", "on"))?,
            swarm_max_agents: num("SWARM_MAX_AGENTS", "5")?.clamp(1, 8) as usize,
            code_engine: crate::opencode::CodeEngine::parse(&opt("CODE_ENGINE", "claude"))?,
            opencode_bin: opt("OPENCODE_BIN", "opencode"),
            runner_reap_bin: Some(opt("RUNNER_REAP_BIN", "")).filter(|s| !s.trim().is_empty()),
            opencode_brains: crate::opencode::brains(v),
            opencode_public_dirs: opt("OPENCODE_PUBLIC_DIRS", "").split(',').map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).collect(),
            claude_only_dirs: opt("CLAUDE_ONLY_DIRS", "").split(',').map(str::trim).filter(|s| !s.is_empty()).map(PathBuf::from).collect(),
            opencode_max_steps: num("OPENCODE_MAX_STEPS", "60")?.clamp(5, 400) as u32,
            kumo_python: Some(opt("KUMO_PYTHON", "")).filter(|s| !s.trim().is_empty()),
            kumo_script: PathBuf::from(opt("KUMO_SCRIPT", "edge/sandbox/kumo/fair_price.py")),
            codemap: crate::codemap::CodeMap::from_settings(&opt("CODEGRAPH", "off"), &opt("CODEGRAPH_BIN", "codegraph"))?,
            recall_on_demand: !matches!(opt("RECALL_ON_DEMAND", "true").trim().to_lowercase().as_str(), "false" | "0" | "no" | "off"),
            backup_llm,
            engine_env,
            meetings,
            manager: crate::manager::ManagerCfg::from_map(v),
            browser_lock: crate::browserlock::Settings::from_map(v, &data_dir_for_lock),
        })
    }

    /// Names of the settings that hold engine keys (kept out of child processes; see main.rs).
    pub fn engine_key_names() -> Vec<String> {
        crate::engines::catalog().engines.iter().map(|e| e.key.clone()).filter(|k| !k.is_empty()).fold(Vec::new(), |mut v, k| {
            if !v.contains(&k) {
                v.push(k);
            }
            v
        })
    }

    /// Secret values that must never reach the LLM, Telegram or logs.
    pub fn secrets(&self) -> Vec<String> {
        let mut v: Vec<&String> = vec![&self.bot_token, &self.llm_api_key];
        if let Some(e) = &self.edge {
            v.push(&e.key);
        }
        if let Some(b) = &self.backup_llm {
            v.push(&b.api_key);
        }
        for k in Config::engine_key_names() {
            if let Some(x) = self.engine_env.get(&k) {
                v.push(x);
            }
        }
        for b in &self.opencode_brains {
            if let Some(k) = &b.key {
                v.push(k);
            }
        }
        if let Some(e) = &self.email {
            v.push(&e.password);
        }
        if let Some(i) = &self.imap {
            v.push(&i.password);
        }
        v.into_iter().filter(|s| s.len() >= 8).cloned().collect()
    }
}

const TOKEN_PREFIXES: &[&str] = &["sk-", "ghp_", "gho_", "ghs_", "github_pat_", "xoxb-", "xoxp-", "AKIA", "AIza", "glpat-"];

/// Remove the known secret values AND anything shaped like a credential (API keys, PEM blocks):
/// text from Claude/files/tools may carry secrets we never loaded ourselves.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_string();
    for s in secrets {
        out = out.replace(s.as_str(), "[REDACTED]");
    }
    let mut res = String::with_capacity(out.len());
    let mut in_pem = false;
    for line in out.split_inclusive('\n') {
        if line.contains("-----BEGIN") {
            in_pem = true;
        }
        if in_pem {
            if line.contains("-----END") {
                in_pem = false;
                res.push_str("[REDACTED KEY]\n");
            }
            continue;
        }
        let mut first = true;
        for word in line.split_inclusive(char::is_whitespace) {
            let core = word.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'));
            let secretish = core.len() >= 12 && TOKEN_PREFIXES.iter().any(|p| core.starts_with(p));
            if secretish {
                res.push_str(&word.replace(core, "[REDACTED]"));
            } else {
                res.push_str(word);
            }
            first = false;
        }
        let _ = first;
    }
    if in_pem {
        res.push_str("[REDACTED KEY]");
    }
    res
}

impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Config")
            .field("user_id", &self.user_id)
            .field("llm_base_url", &self.llm_base_url)
            .field("llm_model", &self.llm_model)
            .field("backup_llm", &self.backup_llm.as_ref().map(|b| format!("{} {}", b.base_url, b.models)))
            .field("memory_path", &self.memory_path)
            .field("headless", &self.headless)
            .field("secrets", &"[REDACTED]")
            .finish_non_exhaustive()
    }
}

/// Headless Claude has Bash. It must never be able to reach the daemon's secrets
/// (`.env`, `state.json`): refuse to start otherwise.
fn validate_headless(
    v: &HashMap<String, String>,
    memory_path: &std::path::Path,
    data_dir: &std::path::Path,
    default_ws: &std::path::Path,
    allow: &[PathBuf],
) -> Result<()> {
    if v.get("DEFAULT_WORKSPACE").is_none_or(|s| s.is_empty()) || !default_ws.is_absolute() {
        return Err(anyhow!("headless mode needs an explicit absolute DEFAULT_WORKSPACE"));
    }
    // Whatever tools are allowed (Bash, but also Read, `Bash(git:*)`, cargo/npm scripts...), a Claude
    // running as the SAME Unix user can read the daemon's `.env` (your bot token) by absolute path, and
    // tool-list parsing/patterns cannot be made airtight. Only running Claude as a different user truly
    // protects it, so headless mode always needs one explicit choice.
    let truthy = |k: &str| v.get(k).is_some_and(|s| s.eq_ignore_ascii_case("true"));
    if !truthy("CLAUDE_RUNS_AS_OTHER_USER") && !truthy("CLAUDE_CAN_READ_DAEMON_SECRETS") {
        return Err(anyhow!(
            "headless mode: Claude would run as the same user as this daemon and could read .env (your bot token). \
             Recommended: set CLAUDE_BIN to a wrapper that runs claude as another user (e.g. `sudo -u claude-runner claude \"$@\"`) \
             and CLAUDE_RUNS_AS_OTHER_USER=true. Otherwise knowingly accept the risk with CLAUDE_CAN_READ_DAEMON_SECRETS=true"
        ));
    }
    let canon = |p: &std::path::Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let mem_dir = canon(memory_path.parent().unwrap_or(std::path::Path::new(".")));
    let data = canon(data_dir);
    if mem_dir == data || mem_dir.join(".env").exists() {
        return Err(anyhow!(
            "headless mode: put AGENT_MEMORY_PATH in its own directory (it is shared with Claude via --add-dir) and set DATA_DIR elsewhere; \
             the memory directory must not hold .env or state.json"
        ));
    }
    let cwd = std::env::current_dir().map(|c| canon(&c)).unwrap_or_default();
    for root in allow.iter().map(|a| canon(a)) {
        if data.starts_with(&root) || mem_dir.starts_with(&root) && mem_dir.join(".env").exists() || (cwd.join(".env").exists() && cwd.starts_with(&root)) {
            return Err(anyhow!(
                "CLAUDE_WORKSPACE_ALLOWLIST root {} contains the daemon's data/.env; choose roots that do not",
                root.display()
            ));
        }
    }
    Ok(())
}

/// True if `ws` is inside one of the allowlisted roots (after resolving symlinks and `..`).
pub fn workspace_allowed(ws: &std::path::Path, allow: &[PathBuf]) -> bool {
    let Ok(ws) = ws.canonicalize() else { return false };
    allow.iter().filter_map(|a| a.canonicalize().ok()).any(|a| ws.starts_with(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_allowlist_blocks_escape() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("root");
        std::fs::create_dir_all(root.join("app")).unwrap();
        std::fs::create_dir_all(d.path().join("other")).unwrap();
        let allow = vec![root.clone()];
        assert!(workspace_allowed(&root.join("app"), &allow));
        assert!(!workspace_allowed(&d.path().join("other"), &allow));
        assert!(!workspace_allowed(&root.join("app/../../other"), &allow));
        assert!(!workspace_allowed(&root.join("missing"), &allow));
    }

    #[test]
    fn redaction() {
        assert_eq!(redact("tok=abcdefgh1", &["abcdefgh1".into()]), "tok=[REDACTED]");
    }

    fn base() -> HashMap<String, String> {
        [("TELEGRAM_BOT_TOKEN", "x"), ("TELEGRAM_USER_ID", "1"), ("LLM_BASE_URL", "http://x"), ("LLM_MODEL", "m")]
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn backup_llm_turns_on_with_its_key_defaults_to_zai_and_its_key_is_secret() {
        let with = |pairs: &[(&str, &str)]| {
            let mut m = base();
            for (k, v) in pairs {
                m.insert(k.to_string(), v.to_string());
            }
            Config::from_map(&m)
        };
        assert!(with(&[]).unwrap().backup_llm.is_none());
        assert!(with(&[("BACKUP_LLM_API_KEY", "  ")]).unwrap().backup_llm.is_none());
        // a half-set backup is a mistake, not a silent no-op
        assert!(with(&[("BACKUP_LLM_MODEL", "glm-4.7-flash")]).is_err());
        let c = with(&[("BACKUP_LLM_API_KEY", "zai-key-0123456789")]).unwrap();
        let b = c.backup_llm.as_ref().unwrap();
        assert_eq!((b.base_url.as_str(), b.models.as_str()), (ZAI_BASE_URL, ZAI_FREE_MODEL));
        assert!(c.secrets().contains(&"zai-key-0123456789".to_string()));
        assert!(!format!("{c:?}").contains("zai-key-0123456789"));
        let c = with(&[("BACKUP_LLM_API_KEY", "k-0123456789"), ("BACKUP_LLM_BASE_URL", "https://other.example/v1/"), ("BACKUP_LLM_MODEL", "a, b")]).unwrap();
        assert_eq!(c.backup_llm.unwrap().base_url, "https://other.example/v1");
        assert!(with(&[("BACKUP_LLM_API_KEY", "k-0123456789"), ("BACKUP_LLM_BASE_URL", "http://plain.example")]).is_err());
    }

    #[test]
    fn engine_keys_and_model_renames_are_read_and_keys_are_secret() {
        let mut m = base();
        m.insert("GROQ_API_KEY".into(), " gsk-0123456789abcdef ".into());
        m.insert("GEMMA_MODEL".into(), "gemma-5".into());
        m.insert("OPENROUTER_API_KEY".into(), "".into());
        m.insert("UNRELATED".into(), "x".into());
        let c = Config::from_map(&m).unwrap();
        assert_eq!(c.engine_env.get("GROQ_API_KEY").map(String::as_str), Some("gsk-0123456789abcdef"));
        assert_eq!(c.engine_env.get("GEMMA_MODEL").map(String::as_str), Some("gemma-5"));
        assert!(!c.engine_env.contains_key("OPENROUTER_API_KEY") && !c.engine_env.contains_key("UNRELATED"));
        assert!(c.secrets().contains(&"gsk-0123456789abcdef".to_string()));
        assert!(!c.secrets().contains(&"gemma-5".to_string()), "a model name is not a secret");
    }

    #[test]
    fn edge_is_both_or_neither_and_its_key_is_secret() {
        assert!(Config::from_map(&base()).unwrap().edge.is_none());
        let with = |pairs: &[(&str, &str)]| {
            let mut m = base();
            for (k, v) in pairs {
                m.insert(k.to_string(), v.to_string());
            }
            Config::from_map(&m)
        };
        assert!(with(&[("EDGE_URL", "https://e.workers.dev")]).is_err());
        assert!(with(&[("EDGE_KEY", "0123456789abcdef")]).is_err());
        assert!(with(&[("EDGE_URL", "http://e.workers.dev"), ("EDGE_KEY", "0123456789abcdef")]).is_err());
        assert!(with(&[("EDGE_URL", "https://e.workers.dev"), ("EDGE_KEY", "short")]).is_err());
        let c = with(&[("EDGE_URL", " https://e.workers.dev/ "), ("EDGE_KEY", "0123456789abcdef")]).unwrap();
        let e = c.edge.as_ref().unwrap();
        assert_eq!(e.url, "https://e.workers.dev");
        assert!(c.secrets().contains(&"0123456789abcdef".to_string()));
        assert!(with(&[("EDGE_URL", "http://127.0.0.1:8787"), ("EDGE_KEY", "0123456789abcdef")]).is_ok());
    }

    #[test]
    fn headless_requires_explicit_workspace_and_separate_dirs() {
        let d = tempfile::tempdir().unwrap();
        let ws = d.path().join("ws");
        let mem = d.path().join("mem");
        let data = d.path().join("data");
        for p in [&ws, &mem, &data] {
            std::fs::create_dir_all(p).unwrap();
        }
        let mut m = base();
        m.insert("ENABLE_HEADLESS_CLAUDE".into(), "true".into());
        m.insert("AGENT_MEMORY_PATH".into(), mem.join("AGENT_MEMORY.md").display().to_string());
        assert!(Config::from_map(&m).is_err(), "no DEFAULT_WORKSPACE");
        m.insert("DEFAULT_WORKSPACE".into(), ws.display().to_string());
        assert!(Config::from_map(&m).is_err(), "DATA_DIR defaults to memory dir");
        m.insert("DATA_DIR".into(), data.display().to_string());
        m.insert("CLAUDE_CAN_READ_DAEMON_SECRETS".into(), "true".into()); // bare Bash needs the ack (tested separately)
        assert!(Config::from_map(&m).is_ok());
        // allowlist containing the data dir is rejected
        m.insert("CLAUDE_WORKSPACE_ALLOWLIST".into(), d.path().display().to_string());
        assert!(Config::from_map(&m).is_err());
        // .env in the memory dir is rejected
        m.insert("CLAUDE_WORKSPACE_ALLOWLIST".into(), ws.display().to_string());
        std::fs::write(mem.join(".env"), "T=1").unwrap();
        assert!(Config::from_map(&m).is_err());
    }

    #[test]
    fn debug_never_prints_secrets() {
        let mut m = base();
        m.insert("TELEGRAM_BOT_TOKEN".into(), "123456:SUPER-SECRET-TOKEN".into());
        m.insert("LLM_API_KEY".into(), "key-SUPER-SECRET".into());
        let c = Config::from_map(&m).unwrap();
        assert!(!format!("{c:?}").contains("SUPER-SECRET"));
    }

    #[test]
    fn generic_credentials_are_redacted() {
        let t = "key sk-abcdefghijklmnop1234 and ghp_abcdefghijklmnopqrstuv, AKIAABCDEFGHIJKLMNOP.\n-----BEGIN RSA PRIVATE KEY-----\nMIIEabc\n-----END RSA PRIVATE KEY-----\nnormal text sk-short";
        let r = redact(t, &[]);
        for leak in ["sk-abcdefghijklmnop1234", "ghp_abcdef", "AKIAABCDEF", "MIIEabc"] {
            assert!(!r.contains(leak), "{leak} leaked: {r}");
        }
        assert!(r.contains("normal text sk-short"));
    }

    fn headless_ok_base() -> (tempfile::TempDir, HashMap<String, String>) {
        let d = tempfile::tempdir().unwrap();
        let mut m = base();
        for sub in ["ws", "mem", "data"] {
            std::fs::create_dir_all(d.path().join(sub)).unwrap();
        }
        m.insert("ENABLE_HEADLESS_CLAUDE".into(), "true".into());
        m.insert("AGENT_MEMORY_PATH".into(), d.path().join("mem/AGENT_MEMORY.md").display().to_string());
        m.insert("DATA_DIR".into(), d.path().join("data").display().to_string());
        m.insert("DEFAULT_WORKSPACE".into(), d.path().join("ws").display().to_string());
        (d, m)
    }

    #[test]
    fn headless_always_needs_uid_separation_or_ack_whatever_the_tool_syntax() {
        let (_d, mut m) = headless_ok_base();
        for tools in [
            "Edit,Write,Bash,Read",
            "Edit Write Bash Read",
            "Edit,Write, Bash(*) ,Read",
            "Edit,Bash(:*)",
            "Edit,Bash(sh:*)",
            "Edit,Write,Read,Bash(git:*),Bash(cargo:*)",
            "Read", // the Read tool alone can read /abs/.env
            "bash",
        ] {
            m.insert("CLAUDE_ALLOWED_TOOLS".into(), tools.into());
            assert!(Config::from_map(&m).is_err(), "`{tools}` must need an explicit choice");
        }
        m.insert("CLAUDE_ALLOWED_TOOLS".into(), "Edit,Write,Bash,Read".into());
        m.insert("CLAUDE_CAN_READ_DAEMON_SECRETS".into(), "true".into());
        assert!(Config::from_map(&m).is_ok(), "explicit loud opt-in");
        m.remove("CLAUDE_CAN_READ_DAEMON_SECRETS");
        m.insert("CLAUDE_RUNS_AS_OTHER_USER".into(), "true".into());
        assert!(Config::from_map(&m).is_ok(), "wrapper running as another uid");
    }

    fn base_map() -> HashMap<String, String> {
        [("TELEGRAM_BOT_TOKEN", "1234567890:TOKEN-SECRET"), ("TELEGRAM_USER_ID", "42"), ("LLM_BASE_URL", "http://x"), ("LLM_MODEL", "m")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn computer_run_needs_explicit_opt_in_and_ack() {
        let mut m = base_map();
        assert!(Config::from_map(&m).unwrap().computer_run.is_none());
        m.insert("COMPUTER_RUN_ENABLED".into(), "true".into());
        assert!(Config::from_map(&m).unwrap_err().to_string().contains("COMPUTER_RUN_ACK_SAME_USER"));
        m.insert("COMPUTER_RUN_ACK_SAME_USER".into(), "true".into());
        let c = Config::from_map(&m).unwrap().computer_run.unwrap();
        assert!(!c.allow_shell && c.max_per_hour == 10 && c.only_dir.is_none());
        m.insert("COMPUTER_RUN_ONLY_DIR".into(), "relative/bin".into());
        assert!(Config::from_map(&m).is_err());
        m.insert("COMPUTER_RUN_ONLY_DIR".into(), "/home/u/cli-anything/bin".into());
        assert_eq!(Config::from_map(&m).unwrap().computer_run.unwrap().only_dir, Some(PathBuf::from("/home/u/cli-anything/bin")));
        m.insert("COMPUTER_RUN_ALLOW_SHELL".into(), "true".into());
        assert!(Config::from_map(&m).is_err());
    }

    #[test]
    fn email_and_browser_config() {
        let mut m = base_map();
        assert!(Config::from_map(&m).unwrap().email.is_none() && Config::from_map(&m).unwrap().browser_domains.is_empty());
        m.insert("SMTP_HOST".into(), "smtp.x.co".into());
        assert!(Config::from_map(&m).unwrap_err().to_string().contains("email needs all of"), "partial config must fail loudly");
        for (k, v) in [("SMTP_USER", "u@x.co"), ("SMTP_PASSWORD", "app-password-123"), ("EMAIL_FROM", "u@x.co")] {
            m.insert(k.into(), v.into());
        }
        m.insert("BROWSER_ALLOWED_DOMAINS".into(), " Example.com, .docs.rs ,".into());
        let c = Config::from_map(&m).unwrap();
        assert_eq!(c.email.as_ref().unwrap().port, 587);
        assert_eq!(c.browser_domains, vec!["example.com", "docs.rs"]);
        assert!(c.browser_act.is_none(), "ZeroBrain's own browser is off unless BROWSER_ACT_DOMAINS is set");
        m.insert("BROWSER_ACT_DOMAINS".into(), " Bikroy.com, .mrarealestatebd.com ".into());
        let b = Config::from_map(&m).unwrap().browser_act.unwrap();
        assert_eq!(b.domains, vec!["bikroy.com", "mrarealestatebd.com"]);
        assert_eq!(b.max_per_hour, 20);
        for bad in ["com", "*.example.com", "example.com/path"] {
            m.insert("BROWSER_ACT_DOMAINS".into(), bad.into());
            assert!(Config::from_map(&m).is_err(), "{bad}");
        }
        m.remove("BROWSER_ACT_DOMAINS");
        assert!(c.secrets().contains(&"app-password-123".to_string()));
        assert!(c.imap.is_none());
        m.insert("IMAP_HOST".into(), "imap.x.co".into());
        let i = Config::from_map(&m).unwrap().imap.unwrap();
        assert_eq!((i.port, i.user.as_str(), i.password.as_str()), (993, "u@x.co", "app-password-123"), "falls back to the SMTP identity");
        m.remove("SMTP_HOST");
        for k in ["SMTP_USER", "SMTP_PASSWORD", "EMAIL_FROM"] {
            m.remove(k);
        }
        assert!(Config::from_map(&m).unwrap_err().to_string().contains("IMAP_HOST is set"));
    }
}
