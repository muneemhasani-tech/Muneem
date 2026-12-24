# The free second engine (OpenCode) and fair prices (NVIDIA Kumo)

**Sandbox.** Built and tested on 24 Dec 2026; nothing changes on the laptop until the owner says so. With the
settings as they are today (`CODE_ENGINE` unset), ZeroBrain runs exactly as before: Claude Code does every job.

## What it does

Claude Code does four jobs for ZeroBrain: it runs the jobs queued from Telegram, leads sub-agents on big
jobs, teaches the bot every night at 21:00, and reads the code map. OpenCode (MIT, opencode.ai) can do the
same four, with free models ("brains"), so the work goes on when Claude Code is out of usage, or with no Claude
Code at all.

| `CODE_ENGINE` | Jobs and the nightly teacher |
|---|---|
| `claude` (default) | Claude Code only, as today |
| `claude-then-opencode` | Claude Code first; OpenCode only when Claude Code can't start, or gives up on its first turn (out of usage) and hasn't touched the job |
| `opencode` | OpenCode only |

Every OpenCode run gets the same rules as a Claude Code run: the same protocol, the same tool list
(`CLAUDE_ALLOWED_TOOLS`, turned into OpenCode permissions with no "ask"), the same folders, the same three
sub-agents (researcher, gatherer, checker, one level deep), the code map when it is on, the same timeout and
`/stop`. The config travels in an environment variable, so a folder's own opencode.json can't widen it. The
bot token, the Worker key and every other key are removed from its environment; only the key of the brain in
use goes in.

## The brains, and who may see what

The owner's rule: applicant data, meeting transcripts and MRA prices never go to a free tier that trains on
what it is sent.

| Brain | Setting | Private work | Why |
|---|---|---|---|
| Cloudflare GLM-4.7-Flash | `CF_ACCOUNT_ID`, `CF_AI_TOKEN` (an API token with Workers AI read) | yes, first | Cloudflare doesn't keep or train on prompts; 10,000 free Neurons a day ≈ 50 to 100 agent steps |
| Z.ai GLM-4.7-Flash | the Z.ai key ZeroBrain already has | yes | no training by default |
| DeepSeek V4.1 Flash, free in OpenCode | none (`OPENCODE_ZEN_FREE=off` to turn off) | yes | zero retention, no training; OpenCode says "free for a limited time" |
| Gemini Flash-Lite | the Gemini key ZeroBrain already has | **no** | Google trains on free-tier prompts: only jobs in a folder listed in `OPENCODE_PUBLIC_DIRS` |

The nightly teacher reads his chats and notes, so it always counts as private.

If a brain is out of free uses, has a bad key or is down, and has not yet changed anything, the job goes to
the next brain. Once a brain has edited a file, the job is never handed on (two brains never edit the same
files).

## Getting better over time

This is the loop the chat engines already use (docs/ENGINES.md), extended to coding:

1. Every run is a row in the engine ledger (kind `code`): which brain, tokens, time, how it ended.
2. A job that ends done or failed is a machine verdict on that brain. The owner's 👍 / 👎 under the
   finished job (or `/good TASK-…`, `/bad TASK-…`) is a person's verdict and overrides it.
3. Before every job the brains are re-scored from those verdicts (the same scoring as the chat router), so
   the brain that does his coding jobs best goes first.
4. Each run is noted in `code_runs.jsonl`. The nightly teacher (Claude Code, or the free teacher with
   `CODE_ENGINE=opencode`) reads the week's runs and, when the same kind of mistake repeats, writes up to 4
   short CODE LESSONS into `code_lessons.md`. Every later OpenCode run reads them first. Lessons about
   approvals, money, secrets, sending, deleting, installing or links are refused, and same-topic lessons
   replace old ones (12 kept).

## Fair prices with NVIDIA Kumo

`/fairprice gulshan 2500 3.5cr` gives a fair price for the flat from the flats MRA has seen, its likely range,
and whether the asking price is above or below it. `/sold gulshan 2500 3.2 crore` adds a real price to the
private flats file, so the next answer learns from it, and checks how far the last estimate for that flat
was off; `/fairprice` then shows the typical miss of the last 10 checks, so it's plain whether Kumo is worth
keeping. Without the Kumo package it still answers, from the area average, and says so.

Kumo Tabular (open weights, OpenMDW-1.1) runs on the laptop's CPU; the flats file stays in the daemon's data
folder and never goes to the repo or any model API. Off until `KUMO_PYTHON` is set, and worth switching on
only if the laptop test (edge/sandbox/kumo/test_price.py) shows Kumo beats the area average.

## Switching it on (on the laptop, when the owner says so)

1. `npm install -g opencode-ai` (about 220 MB), then `opencode --version`.
2. Add `CF_ACCOUNT_ID` and `CF_AI_TOKEN` to `.env` (Cloudflare dashboard, My Profile, API Tokens, a token
   with Workers AI read). The Z.ai and Gemini keys are already there.
3. Set `CODE_ENGINE=claude-then-opencode` first. Use `OPENCODE_PUBLIC_DIRS` only for public code.
4. For Kumo: a venv with `pip install structured-data-models pandas pyarrow`, then `KUMO_PYTHON` pointing at
   its python, and the flats file at `<DATA_DIR>/kumo/flats.txt`.
5. Restart the daemon.

## Running it as claude-runner

The bot's keys are taken out of OpenCode's environment, but OpenCode started as the bot's own user could still
read `.env` from disk. Run it as `claude-runner`, the user Claude Code already runs as (set up on 24 Dec 2026):

1. A wrapper, `~/zb/bin/opencode-as-runner`:
   ```sh
   #!/bin/sh
   exec sudo -n -u claude-runner -H /usr/local/bin/opencode "$@"
   ```
2. `/etc/sudoers.d/zerobrain-opencode` (mode 440; check with `visudo -c`). sudo drops the environment, so only
   what OpenCode needs is kept:
   ```
   Defaults!/usr/local/bin/opencode env_keep += "OPENCODE_CONFIG_CONTENT OPENCODE_DISABLE_AUTOUPDATE OPENCODE_DISABLE_PROJECT_CONFIG ZB_OC_KEY PWD AGENT_MEMORY_PATH AGENT_ARTIFACT_DIR"
   <you> ALL=(claude-runner) NOPASSWD: /usr/local/bin/opencode
   ```
3. Access for `claude-runner`: the job folders, memory and artifacts it already has for Claude Code; read on
   `<DATA_DIR>/code_lessons.md` (create it first, so the teacher's later writes keep the access) and read on
   `<DATA_DIR>/teach` with a default entry (`setfacl -m` and `setfacl -d -m u:claude-runner:rx`) for the free
   teacher. Nothing else in the data folder.
4. `OPENCODE_BIN=/home/<you>/zb/bin/opencode-as-runner` in `.env`, then restart.

Checked on the laptop with pretend brains: a job writes its files as claude-runner, `env` inside a job shows no
bot token, Worker key or LLM key (only the brain key in use), reading `.env` is refused, and a run in the
teacher's folder finishes.

## What it gives up

Free models solve about half as many hard coding tasks as Claude on public tests (Terminal-Bench 4.0:
Claude Sonnet 5.5 70.6%, DeepSeek V4.1 Flash 31.2%; SWE-bench Verified: GLM-4.7-Flash 59.2). Small edits and
scripts are fine; large changes across many files need more checking. Free limits can change without notice.

## Tests

- `cargo test --lib opencode` and `cargo test --lib kumo`: the rules above, with no network.
- `ZB_OPENCODE_BIN=$(command -v opencode) cargo test --test opencode_live`: the real OpenCode with two pretend
  brains: the first is out of free uses, the second writes a file; checks the hand-on, the key, the rules
  reaching the model, the web staying off and the ledger rows.
