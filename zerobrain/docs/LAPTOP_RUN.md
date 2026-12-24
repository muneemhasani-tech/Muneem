# Deploy and stress test from the laptop with Claude Code

Everything below was already run in the cloud on 22 Dec 2026: all unit tests (laptop 469 passing, Worker 297),
the 104-check end-to-end simulation of the Worker with a stand-in Telegram, and a stress burst of 500 messages, 50
at once (all answered exactly once, no errors, replies drained in about 2 seconds). What only the laptop can do:
build with its real settings, run the tokenizer tests, put the update live and try it in Telegram.

## Start Claude Code in the right folder

In the Ubuntu (WSL) terminal:

```
cd ~/Muneem/zerobrain
claude remote-control
```

Leave it running. That lets the Claude Duet app reach this folder. Or run `claude` there and paste the prompt below.

## The prompt for Claude Code

```
You are in the ZeroBrain repo on my laptop. Put the PR #7 update live and test it hard.
1. Read docs/GO_LIVE.md, docs/TESTING.md and docs/LAPTOP_RUN.md.
2. Run deploy/go-live.sh. It backs up the running bot, builds into target-next, runs every laptop test, runs the
   Worker's tests plus a local end-to-end simulation and stress burst, and asks before anything goes live. Show me
   the summary and wait for my yes at that question.
3. After it is live, run deploy/stress-local.sh 1000 100 and the report card:
   ./target/release/zb-eval --env .env --questions syllabus --models gemini-3.5-flash-lite --mode baseline --data-dir <DATA_DIR from .env> --learn on --delay 4
4. Tell me what passed, what failed and why, and fix anything that failed, with tests. Never touch .env secrets in
   output, never skip or delete a test to make it pass, and roll back (docs/GO_LIVE.md, Undo) if the bot stops
   answering.
```

## Then in Telegram

Send `/help`, `/menu`, `/engines`, `/place Bashundhara Block D`, a floor plan photo with the caption `floor plan`,
and a plain question. `/status` should say the laptop is online.
