# Brain architecture (token · memory · context)

## Layers (top = always loaded, bottom = on demand)
| layer | path | loaded | budget (tok) | writer |
|---|---|---|---|---|
| identity | core/identity.md | always (stable prefix) | 250 | owner only |
| policies | core/policies.md | always (stable prefix) | 300 | owner only |
| capabilities | core/capabilities.json | always (stable prefix) | 350 | owner only |
| skill index | skills/*/meta.json | always (stable prefix) | 400 | agent via proposal |
| skills | skills/<n>/SKILL.md | only if triggered | 1500 | owner-approved promotion |
| semantic memory | memory/semantic/** | top-k retrieved | 800 | agent (promoted facts) |
| episodic | memory/episodic/YYYY/MM/DD.jsonl | last day(s) | 400 | agent (append-only) |
| working | memory/working | current task | 800 | agent |
| agents digest | agents/*/status.json | on request | 450 | venture agents (report only) |
| task | — | per call | 600 | owner |
Caps: Fast brain 6,000 tokens/call; Heavy brain 40,000.

## Rules
- Stable prefix first, volatile last → prompt-cache friendly.
- Compaction: day → summary (important events kept) → week → archive (cold, never loaded); durable facts promoted to semantic.
- Routing: Fast (free) by default; Heavy only for coding/long reasoning, daily cap 150k tokens, excess is deferred, not run.
- Broker: every action is auto / approve / forbidden. Approvals bind to sha256 of exact payload. Untrusted content (email, web, agent output) may only yield drafts/notes.
- Skills: teach → propose (skills/_proposed) → policy lint → held-out eval → owner approve → version bump + CHANGELOG; prior version in skills/_archive for rollback.
- Secrets live outside brain/ and are never in any context section; the daemon (not the model) holds credentials.

## Implemented in the daemon: `src/broker.rs`
- Every Fast Brain tool call goes through `Broker::check` before it runs (`src/agent.rs`).
- Tiers: Auto runs · Approve is parked and the owner gets `/approve CAP-n` | `/deny CAP-n` · Forbidden never runs. Unknown tool = denied.
- Owner text is trusted. Forwarded messages and Claude-authored free-text tasks are untrusted and may only use `untrusted_ok` capabilities (currently `status`).
- An approval runs the exact stored call (never re-derived), once, within 15 min; at most 10 pending; in-memory, so a restart drops them.
- Reserved names so future tools are gated from day one: `email_send`, `browser_act`, `computer_run` (Approve), `computer_purchase` (Forbidden), `email_draft`, `browser_read` (Auto).
- Not built yet: memory tiers, skills, the token ledger (the tools: email, browser, computer_run are below).

### Tools added on top of the broker
- `email_draft` (Auto; also allowed from untrusted content): saves `DATA_DIR/outbox/drafts/DRAFT-*.json`, never sends.
- `email_send` (Approve): SMTP via `lettre`; installed only when `SMTP_*` + `EMAIL_FROM` are all set. Recipients ≤5, single-line subject, body ≤1200 chars so the whole message fits in the approval prompt (the broker refuses, rather than truncates, anything it cannot show in full). Daily cap `EMAIL_DAILY_LIMIT` (in-memory, resets on restart).
- `browser_read` (Auto, owner only): https-only text fetch for `BROWSER_ALLOWED_DOMAINS`; redirects re-checked, private/LAN addresses refused with the resolved IP pinned, 512 KB / 15 s / 3-redirect caps, output labelled untrusted.
- `email_read` (Auto, owner only): read-only IMAP (EXAMINE + BODY.PEEK, never SELECT/STORE/EXPUNGE), INBOX only; list ≤20, read one message (≤1 MB, text only, attachments listed but never opened); installed only when `IMAP_HOST` is set.
- **Taint rule:** `browser_read` and `email_read` return attacker-controlled text (`Tool::returns_untrusted`). Once one runs, the rest of that turn is evaluated as untrusted: only `status`/`email_draft`/`memory_write` remain, so a malicious email or page cannot trigger shell, scheduling, or even queue an `email_send`. The owner sends a fresh message for the follow-up action; the taint does not persist to the next turn.
- `computer_run` (Approve): one program, `argv` array run directly (no shell/expansion), cwd must be in the workspace allowlist, env cleared to PATH/HOME/LANG, 1–600 s timeout that kills the process group, 8 KB output, ≤10 runs/hour, one at a time. Shells/`sudo`/`su` refused unless `COMPUTER_RUN_ALLOW_SHELL`. Arguments naming secret files or the daemon's data dir are refused (best effort). Installed only with `COMPUTER_RUN_ENABLED=true` **and** `COMPUTER_RUN_ACK_SAME_USER=true`. Its output is untrusted and taints the turn.
- Limit: the approved program runs as the daemon's user; the argument guard cannot stop it reading secrets (e.g. via an interpreter). The approval prompt is the control, so read the command.
- Not built: `browser_act` (needs a real browser engine; stays Approve-tier and uninstalled), replying in-thread, attachments.
