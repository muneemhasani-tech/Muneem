use anyhow::{anyhow, Context, Result};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone)]
pub struct Config {
    pub bot_token: String,
    pub user_id: i64,
    pub llm_base_url: String,
    pub llm_api_key: String,
    pub llm_model: String,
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
        Ok(Config {
            bot_token: req("TELEGRAM_BOT_TOKEN")?,
            user_id: req("TELEGRAM_USER_ID")?.parse().context("TELEGRAM_USER_ID must be numeric")?,
            llm_base_url: req("LLM_BASE_URL")?.trim_end_matches('/').to_string(),
            llm_api_key: opt("LLM_API_KEY", ""),
            llm_model: req("LLM_MODEL")?,
            memory_path,
            data_dir,
            headless,
            claude_bin: opt("CLAUDE_BIN", "claude"),
            default_workspace,
            workspace_allowlist: allow,
            allowed_tools: opt("CLAUDE_ALLOWED_TOOLS", "Edit,Write,Bash,Read"),
            claude_timeout_secs: num("CLAUDE_TIMEOUT_SECS", "1800")? as u64,
            claude_max_budget_usd: Some(opt("CLAUDE_MAX_BUDGET_USD", "")).filter(|s| !s.is_empty()),
            passive_stale_minutes: num("PASSIVE_STALE_MINUTES", "30")?,
            max_spawns_per_hour: num("MAX_SPAWNS_PER_HOUR", "10")? as usize,
            tz_offset_minutes: num("TZ_OFFSET_MINUTES", "0")? as i32,
            catchup_minutes: num("CATCHUP_MINUTES", "10")?,
            archive_after_days: num("ARCHIVE_AFTER_DAYS", "14")?,
        })
    }

    /// Secret values that must never reach the LLM, Telegram or logs.
    pub fn secrets(&self) -> Vec<String> {
        [&self.bot_token, &self.llm_api_key].into_iter().filter(|s| s.len() >= 8).cloned().collect()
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
    // Unrestricted `Bash` runs as this same Unix user, so `--add-dir`/workspace confinement does not
    // stop `cat /abs/path/.env`. Refuse unless Claude runs as a different user (CLAUDE_BIN wrapper) or
    // the owner loudly accepts the risk. `Bash(git:*)`-style patterns are fine.
    let tools = v.get("CLAUDE_ALLOWED_TOOLS").filter(|s| !s.is_empty()).map_or("Edit,Write,Bash,Read", |s| s.as_str());
    let bare_bash = tools.split(',').any(|t| t.trim() == "Bash");
    let truthy = |k: &str| v.get(k).is_some_and(|s| s.eq_ignore_ascii_case("true"));
    if bare_bash && !truthy("CLAUDE_RUNS_AS_OTHER_USER") && !truthy("CLAUDE_CAN_READ_DAEMON_SECRETS") {
        return Err(anyhow!(
            "headless mode with unrestricted `Bash`: Claude runs as the same user and can read .env (your bot token). \
             Either run it as another user (set CLAUDE_BIN to a wrapper such as `sudo -u claude-runner claude \"$@\"` and \
             CLAUDE_RUNS_AS_OTHER_USER=true), restrict CLAUDE_ALLOWED_TOOLS to patterns like `Bash(git:*)`, \
             or knowingly accept the risk with CLAUDE_CAN_READ_DAEMON_SECRETS=true"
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
    fn headless_bash_refused_without_uid_separation_or_ack() {
        let (_d, mut m) = headless_ok_base();
        assert!(Config::from_map(&m).is_err(), "default tools include bare Bash");
        m.insert("CLAUDE_ALLOWED_TOOLS".into(), "Edit,Write,Bash,Read".into());
        assert!(Config::from_map(&m).is_err());
        m.insert("CLAUDE_CAN_READ_DAEMON_SECRETS".into(), "true".into());
        assert!(Config::from_map(&m).is_ok(), "explicit loud opt-in");
        m.remove("CLAUDE_CAN_READ_DAEMON_SECRETS");
        m.insert("CLAUDE_RUNS_AS_OTHER_USER".into(), "true".into());
        assert!(Config::from_map(&m).is_ok(), "wrapper running as another uid");
    }

    #[test]
    fn headless_bash_pattern_tools_allowed() {
        let (_d, mut m) = headless_ok_base();
        m.insert("CLAUDE_ALLOWED_TOOLS".into(), "Edit,Write,Read,Bash(git:*),Bash(cargo:*)".into());
        assert!(Config::from_map(&m).is_ok());
    }
}
