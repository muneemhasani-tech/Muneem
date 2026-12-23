# Code map for Claude Code jobs ("Planner CG")

**What it is:** Google released SpannerCG on 19 Dec 2026: a code map that coding agents (Claude Code, Codex,
Antigravity) query instead of searching and reading whole files. Google's own tests: up to 50% fewer tokens and
65% fewer tool calls (not independently checked).

**Why not SpannerCG itself:** it keeps the map in Google Cloud Spanner Enterprise (about $1.23 an hour per node,
roughly $886 a month), or in Spanner Omni Developer Edition, which is free but not for commercial use.
SpannerCG is built on **CodeGraph** (MIT licence, npm `@colbymchenry/codegraph`), which keeps the same map in a
local file. ZeroBrain uses CodeGraph: free, on the laptop, nothing sent anywhere, telemetry off.

**Where it helps:** only Claude Code jobs that read code (`/code` tasks on the ZeroBrain or other repositories).
ZeroBrain's own answers, posts, property tools and the nightly teaching do not read code, so they gain nothing.

## Measured on ZeroBrain's own code (23 Dec 2026, CodeGraph 1.6.7)

Index: 149 files (Rust, TypeScript, Python, JavaScript), 5,638 symbols, 21,525 links, built in 4.1 s.
Each row compares one map answer with reading the files an agent would open for the same job. Every map answer
held the functions the job needs, as current source.

| Job | Map answer | Reading the files | Less to read |
|---|---|---|---|
| How the cloud sends a Telegram message in the new look | 11 KB | 93 KB | 8.4x |
| How /cost goes from Telegram to the answer | 17 KB | 139 KB | 8.0x |
| How the laptop formats and sends replies | 16 KB | 43 KB | 2.7x |
| How reminders fire and snooze | 15 KB | 127 KB | 8.2x |

This measures reading only, not a whole Claude Code run (Claude Code can't sign in on the test computer), so real
savings per job will be lower than these ratios: Claude still writes code and runs tests.

## How it is wired

- `CODEGRAPH=on` (default off) and the job's folder has `.codegraph/` (made by `codegraph init`).
- Before each `/code` job: `codegraph sync` (at most a minute), then Claude Code gets CodeGraph's MCP server
  (`codegraph serve --mcp --no-watch --no-telemetry`), the `mcp__codegraph` tool, and one line telling it to ask
  the map first. A folder without an index runs exactly as before.
- Code: `src/codemap.rs`, `src/executor.rs`. Tests: `src/codemap.rs`, `tests/e2e.rs`.
- Turn on: `bash deploy/codemap-setup.sh`, then restart the zerobrain service.
