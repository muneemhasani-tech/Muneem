# zerobrain — Fast Brain daemon + Claude Code Heavy Brain

A ~2.6 MB Rust daemon (idle RSS ≈ 4–5 MB) that is your 24/7 Telegram gateway and scheduler. Casual chat, system
checks and reminders are handled by a free-tier OpenAI-compatible LLM; coding work is delegated to Claude Code
through one shared file, `AGENT_MEMORY.md`.

> **Cost honesty:** only the *Fast Brain* is $0 (free-tier Gemini/Groq/local Ollama). Claude Code runs on your own
> Claude subscription/API quota. Free tiers also rate-limit (the daemon backs off and tells you) and may use your data.

## Quick start
```bash
cp .env.example .env      # fill in token, your numeric user id, LLM endpoint, paths
cargo build --release
./target/release/zerobrain
```
Memory file, data dir and workspaces must be **separate directories** when `ENABLE_HEADLESS_CLAUDE=true`
(the daemon refuses to start otherwise, so a Claude with Bash can never reach `.env`/`state.json`).

## How it flows
```
Telegram ─► triage (rules → LLM JSON → ask you) ─► self: chat/tools        ─► Telegram
                         └─► delegate: PENDING_CLAUDE block (your verbatim text)
AGENT_MEMORY.md ◄──► Claude Code (interactive, or headless `claude -p` when ENABLE_HEADLESS_CLAUDE=true)
COMPLETED/FAILED ─► daemon notifies you once.   PENDING_DAEMON from Claude ─► closed action set.
```
Big headless jobs run as a lead with sub-agents that save their work to files and send back short gists, and the chat brain recalls older memory only when it needs it (`SWARM`, `RECALL_ON_DEMAND`). What this was learned from and the token simulation behind it: [docs/AGENT_PATTERNS.md](docs/AGENT_PATTERNS.md).

Telegram commands: `/code <task>`, `/status`, `/tasks`, `/jobs`, `/cancel <job>`, `/approve <id>`, `/deny <id>`, `/here`, `/claude`.

## Safety model (what the stress test forced)
* Only your private chat id is answered; forwarded messages are chat-only (never delegated).
* Loop safety = idempotent `(task, status)` dispatcher + persisted `state.json`, not event suppression.
* Headless runs only for tasks the daemon itself created from your Telegram message; any other `PENDING_CLAUDE` block needs `/approve`.
* Headless mode is refused at startup unless Claude runs as another user (`CLAUDE_RUNS_AS_OTHER_USER=true` + a `sudo -u` wrapper in `CLAUDE_BIN`) or you set `CLAUDE_CAN_READ_DAEMON_SECRETS=true`: a same-user Claude can read `.env` with any tool.
* Approvals show the whole block (workspace, action, args, directive) and are bound to its content hash; an edited block is re-prompted, never run.
* Claude gets: workspace allowlist, timeout (process group killed), spawn rate limit, no bot/LLM secrets in its env, one task per run.
* Reverse delegation executes only `notify | schedule | watch_file | watch_cmd_exit`; anything else waits for `/approve`.
* Fast Brain shell = allowlisted argv, no shell, no secrets paths; outputs redacted (known secrets + token shapes).

## Tests
`cargo test` (unit + e2e with a stub `claude`, mock Telegram/LLM), `cargo clippy --all-targets -- -D warnings`.

## Manual live checklist (needs real tokens; not covered offline)
1. Message the bot from your account → reply; from another account → silence.
2. `/code add a hello file` with headless **off** → open Claude Code in the daemon dir, let it complete the block → Telegram result.
3. Same with headless **on** → daemon runs `claude -p`, result arrives.
4. Ask Claude (interactive) to append a `PENDING_DAEMON notify` block → Telegram message arrives.
5. `/status`, a reminder via chat ("remind me in 1h…" → `every`/cron job), restart daemon, confirm it persists.
