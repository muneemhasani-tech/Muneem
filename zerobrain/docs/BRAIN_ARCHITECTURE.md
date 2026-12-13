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
- Not built yet: skills (teach → propose → eval → approve), venture-agent registry/digests, LLM-written summaries.

### Tools added on top of the broker
- `email_draft` (Auto; also allowed from untrusted content): saves `DATA_DIR/outbox/drafts/DRAFT-*.json`, never sends.
- `email_send` (Approve): SMTP via `lettre`; installed only when `SMTP_*` + `EMAIL_FROM` are all set. Recipients ≤5, single-line subject, body ≤1200 chars so the whole message fits in the approval prompt (the broker refuses, rather than truncates, anything it cannot show in full). Daily cap `EMAIL_DAILY_LIMIT` (in-memory, resets on restart).
- `browser_read` (Auto, owner only): https-only text fetch for `BROWSER_ALLOWED_DOMAINS`; redirects re-checked, private/LAN addresses refused with the resolved IP pinned, 512 KB / 15 s / 3-redirect caps, output labelled untrusted.
- `email_read` (Auto, owner only): read-only IMAP (EXAMINE + BODY.PEEK, never SELECT/STORE/EXPUNGE), INBOX only; list ≤20, read one message (≤1 MB, text only, attachments listed but never opened); installed only when `IMAP_HOST` is set.
- **Taint rule:** `browser_read` and `email_read` return attacker-controlled text (`Tool::returns_untrusted`). Once one runs, the rest of that turn is evaluated as untrusted: only `status`/`email_draft`/`memory_write` remain, so a malicious email or page cannot trigger shell, scheduling, or even queue an `email_send`. The owner sends a fresh message for the follow-up action; the taint does not persist to the next turn.
- `computer_run` (Approve): one program, `argv` array run directly (no shell/expansion), cwd must be in the workspace allowlist, env cleared to PATH/HOME/LANG, 1–600 s timeout that kills the process group, 8 KB output, ≤10 runs/hour, one at a time. Shells/`sudo`/`su` refused unless `COMPUTER_RUN_ALLOW_SHELL`. Arguments naming secret files or the daemon's data dir are refused (best effort). Installed only with `COMPUTER_RUN_ENABLED=true` **and** `COMPUTER_RUN_ACK_SAME_USER=true`. Its output is untrusted and taints the turn.
- Limit: the approved program runs as the daemon's user; the argument guard cannot stop it reading secrets (e.g. via an interpreter). The approval prompt is the control, so read the command.
- Not built: `browser_act` (needs a real browser engine; stays Approve-tier and uninstalled), replying in-thread, attachments.

### Memory tiers, context budgets and token ledger (`src/brain/`)
- Layout under `DATA_DIR`: `memory/semantic/*.md` (owner facts), `memory/episodic/YYYY/MM/DD.jsonl`, `memory/summaries/{daily,weekly}/`, `memory/archive/` (raw days, never loaded), `ledger/tokens/<day>.jsonl`.
- **Owner-only writes:** `/remember [name:] <fact>`, `/forget`, `/memory`, and the `memory_write` tool (denied after untrusted content was read). Forwarded/untrusted messages are logged by size only, task results by id only, so no attacker text is ever persisted into prompts.
- **Context assembly** (`context_for(query)` → system prompt): persistent context (800 tok) → retrieved facts + important past events (800) → last 3 daily summaries (300) → recent activity (400), total cap 2500; stable sections first, later ones clipped or dropped. Retrieval is keyword/tag overlap (no embeddings).
- **Compaction** (boot + daily, deterministic, idempotent, no LLM): past day → daily summary (counts + important events) and raw file archived; past ISO weeks → weekly summary; dailies pruned after 28 days. Verified over a simulated 30 days: context stays flat while naive replay grows >10×, and a "needle" fact stays retrievable.
- **Ledger:** every Fast Brain call is recorded (ESTIMATED: chars/4, since the provider's real usage isn't exposed); every headless run is recorded from Claude's JSON usage/cost. `/usage` shows today's numbers, budget and memory stats.
- **Heavy budget:** `HEAVY_DAILY_TOKEN_BUDGET` (default 500k, 0 = unlimited) and optional `HEAVY_DAILY_USD_BUDGET`. When reached, new tasks stay `PENDING_CLAUDE`, the owner is told once per day, and they start automatically after the local-midnight reset. A single run can overshoot; `CLAUDE_MAX_BUDGET_USD` and the timeout bound it.
- Differences from the simulation: summaries are rule-based rather than model-written; the owner's per-section budgets are fixed constants; there is no skills tier yet.

## Skills: `src/skills/`, `src/skillrun.rs`, `skills/`

A skill is a folder: `skill.json` (name, kind, phrases, optional schedule, params), `SKILL.md` (the instructions), and
`lessons.jsonl` (what the skill has learned). Bundled skills are copied into `SKILLS_DIR` once and never overwritten.

| kind | what runs | who enforces the rules |
|---|---|---|
| `native:posts` | Fast Brain drafts X / Threads / LinkedIn posts, no tools | code: dashes, length, banned words, hedges, invented numbers, per-platform shape, repeats; failing drafts are replaced (max 2 rounds), shortfalls are reported |
| `native:visual` | brief → approve → master prompt → revision prompts → image checks | code: brief format and grounding, approve-before-prompt, brand size (MRA 1080x1350), slide count, folder inside workspace roots |
| `claude` | queued as a normal Claude Code task in `$workspace_env`, shared MRA rules appended | the executor (allowlist, budget, timeout) |
| `laptop` | a Telegram reminder only | n/a |

Commands: `/skills`, `/skill <name> [args]`, `/skill show|enable|disable <name>`, `/skill lessons|lesson|drop <name> …`,
`/skill mra-written-posts log <id> likes=N replies=N …` and `weekly`. Phrase triggers run before triage; slash commands never
phrase-match. Schedules carry their own UTC offset, a `not_before` floor and a catch-up window, fire once per local day (the day
is marked before the run), and are opt-in. Each native run records one finding (what went wrong) and one lesson (what to do
differently) that feed the next run's prompt; the owner can add or drop lessons by number.

Not exercised against real services: the live model's draft quality, ChatGPT image generation (done by hand), and Claude Code
reviewing real images.

## Ventures and shared memory (`ventures.json`, `src/brain/ventures.rs`, `src/brain/shared.rs`, `edge/`)

**One venture profile.** `ventures.json` names the four ventures (MRA Real Estate, Student Consultancy, InsecTech, Aqualight)
with what each is and, where the name misleads, what it is NOT. The laptop compiles it in; the Worker imports the same file,
so both brains describe the ventures identically. A message that names a venture gets the full profile (plus up to 5 owner
notes tagged with that venture); any other message gets a one-line-per-venture compact profile (about 100 tokens). The MRA Data
Center is only attached when the message is about MRA or no venture is named. The profile carries a no-guessing rule: a detail
that is not in the notes is reported as "not in my notes". Add detail with `/venture <key> <note>`; `/ventures` shows the profile
and note counts.

**One memory.** The cloud database (D1) holds `mem_facts` (name, text, tags, server revision, tombstone) and `mem_turns`
(recent owner chat, 30 days). Both brains read and write it:

| | Laptop on | Laptop off |
|---|---|---|
| Chat | Fast Brain answers, then queues the exchange for the cloud | Worker answers with the shared facts and the last ~12 turns, records the exchange |
| `/remember` `/forget` `/venture` | local file, synced within seconds | written to D1 directly |
| Catch-up | pulls what the cloud did while away | n/a |

`POST /edge/mem/sync` (same `x-edge-key` as polling) takes `{rev, turn, facts, turns, device}` and returns what changed since those
cursors. Facts are last-write-wins by server revision (no clock comparison); unchanged facts are never re-sent or revision-bumped;
a delete is a tombstone. The laptop keeps its outbox and cursors in `<data dir>/shared/sync.json`, so offline periods and restarts lose nothing.
A device never receives its own turns back, and pulled turns are never pushed again.

Safety: only finished owner chat answered by the Fast Brain is shared. Commands, forwarded messages, fetched or Claude-authored text and
skill output never are. Configured secrets are redacted on both sides before storage. Facts and past turns are labeled data, not
instructions, in every prompt. Limits: 500 facts of 500 chars, turns of 4000 chars, 50 facts / 40 turns pushed per request, 2000-row cap.
`SHARED_MEMORY=false` turns the laptop side off; an older Worker (404) switches it off by itself and the old `edge_log` path still works.
Cost: chat is stored in your Cloudflare D1 for 30 days; a free Gemini tier may use prompts for training, as before.
