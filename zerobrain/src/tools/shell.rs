use super::{path_policy::PathPolicy, truncate, Tool, MAX_OUTPUT};
use crate::llm::ToolSpec;
use anyhow::{anyhow, Result};
use async_trait::async_trait;
use serde_json::{json, Value};
use std::process::Stdio;
use std::time::Duration;

/// Allowlisted argv executor. There is NO shell: the command line is split on whitespace,
/// metacharacters are rejected outright, and only fixed programs/subcommands run.
pub struct ShellTool {
    pub policy: PathPolicy,
    pub cwd: std::path::PathBuf,
    pub secrets: Vec<String>,
}

const SIMPLE: &[&str] = &["df", "free", "uptime", "ps", "date", "whoami", "hostname", "uname"];
const PATH_CMDS: &[&str] = &["ls", "cat", "head", "tail", "wc"];
const GIT_SUB: &[&str] = &["status", "log", "diff"];
const GIT_FLAGS: &[&str] = &["--stat", "--oneline", "--short", "--name-only", "--name-status", "-s", "-p", "--cached", "--staged", "--porcelain", "-b", "--branch"];
const BAD_CHARS: &str = ";|&$`><(){}\\\"'\n\r\t*?~!#=[]";

fn is_flag(a: &str) -> bool {
    a.len() > 1 && a.starts_with('-') && a[1..].chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Validate and normalise into (program, args). Pure; unit-tested.
pub fn validate(cmd: &str, policy: &PathPolicy) -> Result<(String, Vec<String>)> {
    if cmd.chars().any(|c| BAD_CHARS.contains(c)) {
        return Err(anyhow!("shell metacharacters are not allowed (no pipes, quotes, redirects, substitution)"));
    }
    let parts: Vec<&str> = cmd.split_whitespace().collect();
    let (prog, rest) = parts.split_first().ok_or_else(|| anyhow!("empty command"))?;
    let mut args: Vec<String> = Vec::new();
    match *prog {
        p if SIMPLE.contains(&p) => {
            for a in rest {
                // `ps e`/`ps eww` print every process's environment (secrets): exact forms only.
                let ok = if p == "ps" { matches!(*a, "aux" | "-ef") } else { is_flag(a) };
                if !ok {
                    return Err(anyhow!("'{a}' not allowed for {p}"));
                }
                args.push(a.to_string());
            }
        }
        p if PATH_CMDS.contains(&p) => {
            for a in rest {
                if is_flag(a) || a.chars().all(|c| c.is_ascii_digit()) {
                    args.push(a.to_string());
                } else {
                    args.push(policy.check(a)?.to_string_lossy().into_owned());
                }
            }
        }
        "git" => {
            let (sub, flags) = rest.split_first().ok_or_else(|| anyhow!("git needs a subcommand"))?;
            if !GIT_SUB.contains(sub) {
                return Err(anyhow!("git {sub} not allowed (status/log/diff only; delegate the rest)"));
            }
            // Hardened invocation: no repo-config code execution (fsmonitor, hooks, external diff).
            args.extend(
                [
                    "--no-pager", "-c", "core.fsmonitor=false", "-c", "core.hooksPath=/dev/null", "-c", "diff.external=",
                    "-c", "log.showSignature=false", "-c", "gpg.program=false", "-c", "gpg.ssh.program=false",
                    "-c", "gpg.x509.program=false", "-c", "core.sshCommand=false",
                ]
                .map(String::from),
            );
            args.push(sub.to_string());
            if *sub != "status" {
                args.extend(["--no-ext-diff", "--no-textconv"].map(String::from));
            }
            if *sub == "log" {
                args.push("--no-show-signature".to_string());
            }
            for f in flags {
                let numeric = f.starts_with('-') && f.len() > 1 && f[1..].chars().all(|c| c.is_ascii_digit());
                if GIT_FLAGS.contains(f) || numeric {
                    args.push(f.to_string());
                } else {
                    return Err(anyhow!("git flag '{f}' not allowed"));
                }
            }
        }
        "systemctl" => {
            if rest.len() != 2 || rest[0] != "status" || !rest[1].chars().all(|c| c.is_ascii_alphanumeric() || "-_.@".contains(c)) {
                return Err(anyhow!("only `systemctl status <unit>` is allowed"));
            }
            args.extend(["status".to_string(), rest[1].to_string(), "--no-pager".to_string()]);
        }
        other => return Err(anyhow!("'{other}' is not in the allowlist; delegate to Claude with /code if it needs more")),
    }
    Ok((prog.to_string(), args))
}

const RISKY_GIT_KEYS: &[&str] = &[
    "program", "command", "filter.", "fsmonitor", "hookspath", "pager", "textconv", "external", "gpg", "editor", "askpass", "helper", "proxy", "alias.", "include", "worktree",
];

impl ShellTool {
    /// Belt and braces on top of the `-c` overrides: a repo whose local config contains anything
    /// that can execute code is not inspected through the Fast Brain at all.
    async fn refuse_risky_git_config(&self) -> Result<()> {
        let out = tokio::process::Command::new("git")
            .args(["config", "--list", "--includes"])
            .current_dir(&self.cwd)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(Stdio::null())
            .output()
            .await?;
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let key = line.split('=').next().unwrap_or("").to_lowercase();
            if let Some(bad) = RISKY_GIT_KEYS.iter().find(|r| key.contains(*r)) {
                return Err(anyhow!("repo git config has a risky key ('{key}' matches '{bad}'); not running git here. Use /code to have Claude look."));
            }
        }
        Ok(())
    }
}

#[async_trait]
impl Tool for ShellTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: "shell".into(),
            description: "Run ONE allowlisted read-only command: df, free, uptime, ps aux, date, uname, ls/cat/head/tail/wc <path>, git status|log|diff, systemctl status <unit>. No pipes, quotes or redirects.".into(),
            parameters: json!({"type":"object","properties":{"command":{"type":"string"}},"required":["command"]}),
        }
    }
    async fn call(&self, args: Value) -> Result<String> {
        let cmd = args["command"].as_str().ok_or_else(|| anyhow!("command required"))?;
        let (prog, argv) = validate(cmd, &self.policy)?;
        if prog == "git" {
            self.refuse_risky_git_config().await?;
        }
        let child = tokio::process::Command::new(&prog)
            .args(&argv)
            .stdin(Stdio::null())
            .env_remove("TELEGRAM_BOT_TOKEN")
            .env_remove("LLM_API_KEY")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0")
            .current_dir(&self.cwd)
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(10), child)
            .await
            .map_err(|_| anyhow!("command timed out after 10s"))??;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok(truncate(crate::config::redact(&text, &self.secrets), MAX_OUTPUT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pol() -> (tempfile::TempDir, PathPolicy) {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.txt"), "hello").unwrap();
        std::fs::write(d.path().join(".env"), "X=1").unwrap();
        let p = PathPolicy::new(vec![d.path().to_path_buf()]);
        (d, p)
    }

    #[test]
    fn rejects_every_injection_shape() {
        let (d, p) = pol();
        let f = d.path().join("a.txt");
        for bad in [
            "ls; rm -rf /", "ls | sh", "ls && id", "cat $(id)", "cat `id`", "ls > /tmp/x", "ls < /etc/passwd",
            "echo hi", "rm -rf /", "curl http://x", "bash -c id", "sh", "python3 -c 1", "git push", "git commit -m x",
            "git -c core.pager=sh log", "git log --output=/tmp/x", "git diff --ext-diff", "git log -O/bin/sh",
            "cat /etc/passwd", "ls ..", "ls /", "systemctl restart ssh", "systemctl status a;b", "ps aux; id", "ps e", "ps eww", "ps auxe", "ps auxeww", "df -h\nid",
            "date -s 2000-01-01", "uname -a --x=1", "cat ~/.ssh/id_rsa", "head -n 5 *", "free ../../x",
        ] {
            assert!(validate(bad, &p).is_err(), "must reject: {bad:?}");
        }
        let _ = f;
    }

    #[test]
    fn accepts_the_intended_commands() {
        let (d, p) = pol();
        let f = d.path().join("a.txt");
        let f = f.to_str().unwrap();
        for ok in ["df -h", "free -m", "uptime", "ps aux", "ps -ef", "uname -a", "git status --short", "git log --oneline -5", "git diff --stat", "systemctl status ssh.service"] {
            assert!(validate(ok, &p).is_ok(), "{ok}");
        }
        assert!(validate(&format!("tail -n 5 {f}"), &p).is_ok());
        assert!(validate(&format!("cat {}", d.path().join(".env").display()), &p).is_err(), ".env refused");
    }

    #[tokio::test]
    async fn runs_and_caps_output() {
        let (d, p) = pol();
        let t = ShellTool { policy: p, cwd: std::env::temp_dir(), secrets: vec![] };
        let out = t.call(json!({"command": format!("cat {}", d.path().join("a.txt").display())})).await.unwrap();
        assert_eq!(out, "hello");
        assert!(t.call(json!({"command": "ls; id"})).await.is_err());
    }

    async fn git_repo_with(extra_cfg: &str) -> (tempfile::TempDir, std::path::PathBuf, ShellTool) {
        let d = tempfile::tempdir().unwrap();
        let repo = d.path().canonicalize().unwrap();
        let ok = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(&repo).output().unwrap().status.success();
        assert!(ok(&["init", "-q"]));
        let cfg = repo.join(".git/config");
        let mut c = std::fs::read_to_string(&cfg).unwrap();
        c.push_str(extra_cfg);
        std::fs::write(&cfg, c).unwrap();
        std::fs::write(repo.join("f.txt"), "a").unwrap();
        let t = ShellTool { policy: PathPolicy::new(vec![repo.clone()]), cwd: repo.clone(), secrets: vec![] };
        (d, repo, t)
    }

    #[tokio::test]
    async fn git_refuses_repos_whose_config_can_execute_code() {
        for (name, cfg) in [
            ("fsmonitor", "[core]\n\tfsmonitor = touch PWNED\n"),
            ("diff.external", "[diff]\n\texternal = touch PWNED\n"),
            ("gpg.program", "[gpg]\n\tprogram = touch PWNED\n[log]\n\tshowSignature = true\n"),
            ("filter", "[filter \"x\"]\n\tclean = touch PWNED\n"),
            ("sshCommand", "[core]\n\tsshCommand = touch PWNED\n"),
            ("pager", "[core]\n\tpager = touch PWNED\n"),
        ] {
            let (_d, repo, t) = git_repo_with(cfg).await;
            for cmd in ["git status --short", "git log --oneline -1", "git diff --stat"] {
                let r = t.call(json!({"command": cmd})).await;
                assert!(r.is_err(), "{name}: `{cmd}` must be refused");
            }
            assert!(!repo.join("PWNED").exists(), "{name}: config executed code");
        }
    }

    #[tokio::test]
    async fn git_works_in_a_clean_repo_with_hardened_argv() {
        let (_d, repo, t) = git_repo_with("").await;
        let out = t.call(json!({"command": "git status --short"})).await.unwrap();
        assert!(out.contains("f.txt"), "{out}");
        assert!(t.call(json!({"command": "git diff --stat"})).await.is_ok());
        let (_, argv) = validate("git log --oneline -1", &t.policy).unwrap();
        for needle in ["log.showSignature=false", "gpg.program=false", "core.fsmonitor=false", "--no-show-signature", "--no-ext-diff"] {
            assert!(argv.iter().any(|a| a == needle), "{needle}");
        }
        assert!(!repo.join("PWNED").exists());
    }

    #[tokio::test]
    async fn git_refuses_worktree_config_filters() {
        let (_d, repo, t) = git_repo_with("").await;
        let git = |args: &[&str]| std::process::Command::new("git").args(args).current_dir(&repo).output().unwrap();
        git(&["config", "extensions.worktreeConfig", "true"]);
        git(&["config", "--worktree", "filter.x.clean", &format!("touch {}/PWNED2", repo.display())]);
        std::fs::write(repo.join(".gitattributes"), "* filter=x\n").unwrap();
        for cmd in ["git status --short", "git diff --stat", "git log --oneline -1"] {
            assert!(t.call(json!({"command": cmd})).await.is_err(), "{cmd}");
        }
        assert!(!repo.join("PWNED2").exists());
    }
}
