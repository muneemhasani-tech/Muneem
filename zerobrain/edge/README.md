# zerobrain-edge

Cloudflare Worker (free plan) that is zerobrain's only Telegram receiver, so the bot answers while the laptop is off.

- **Telegram → Worker:** webhook at `/tg/webhook` (checked with `x-telegram-bot-api-secret-token`); every owner message is stored in D1.
- **Laptop off:** questions get a Gemini answer (Workers AI as backup), `/status` and `/help` are answered, commands and heavy jobs are held. The webhook returns at once and the reply is sent in the background; a message counts as done only after its reply went out (otherwise the cron sweep retries it).
- **Laptop on:** zerobrain polls `POST /edge/getUpdates` (Telegram's getUpdates shape) with the key in the `x-edge-key` header (never in a URL), and gets queued and held messages in order: text, voice, photos, documents, captions, edits and button presses.
- **Brain heartbeat:** zerobrain itself posts `/edge/heartbeat` every 30 s (paused if one message has been stuck for 5 min). A laptop counts as online only when it polls AND its brain beats; otherwise the cloud answers, and messages handed to a dead brain are re-answered after the sweep delay instead of the 10-minute grace. The heartbeat's answer carries the cloud's own replies (table `edge_log`, kept 30 days) so the laptop's memory has the whole conversation.
- **Forwarded messages** are refused by the cloud and by the laptop alike.
- `/health` needs the key too. Long replies are split into several messages; the cloud answer has a 25 s budget (primary model with one retry on 429/5xx, then Workers AI) so it always finishes inside `waitUntil`.
- **Cron (every minute):** answers messages the laptop stopped collecting, re-queues cut-off replies, deletes rows older than 7 days, records `sweep_at` (shown in `/health`), and once makes sure the webhook delivers edits and button presses.

Secrets (never in files): `TELEGRAM_BOT_TOKEN`, `TELEGRAM_USER_ID`, `WEBHOOK_SECRET`, `EDGE_KEY`, `LLM_API_KEY`. `setup-test-bot.ps1` sets them for the test bot from zerobrain's `.env` (pass `-FromClipboard` to read the bot token from the clipboard).

Optional free backup model: `npx wrangler secret put BACKUP_LLM_API_KEY` with a free Z.ai key. When the main model (Gemini) fails or its free quota is used up, the Worker asks Z.ai's free GLM-4.7-Flash before Workers AI. Messages sent to it go to Z.ai's servers.

```
npm install
npm run typecheck
npm test                      # unit tests (src/logic.ts)
npm run sim                   # end-to-end: needs `node test/mock.mjs` and `npx wrangler dev -c wrangler.test.toml --test-scheduled`
npm run deploy
```
Reset the local test database before `npm run sim`: `npx wrangler d1 execute zerobrain-edge-test --local -c wrangler.test.toml --command "DELETE FROM updates; DELETE FROM kv;"`.

## Daily learning and buttons

The bot learns every night from your 👍/👎 and `/fix` corrections: short tested lessons, a safety lock and undo. `/menu` turns on tap buttons. Claude Code on the laptop also teaches it every evening (🎓 or `/teach` for now), catching up a week after days off. How it works, the simulations that picked this design and its honest limits: [docs/LEARNING.md](docs/LEARNING.md).

## Shared memory

The Worker keeps the owner's facts and recent chat turns in D1 (`mem_facts`, `mem_turns`, created automatically on first use,
also listed in `schema.sql`). `POST /edge/mem/sync` (key-protected) is the laptop's sync; the cloud's own chat uses the same data, and
`/remember`, `/forget`, `/memory`, `/ventures`, `/venture` work in cloud mode. `MEM_TURN_DAYS` (default 30) sets turn retention.
The venture profile comes from `../ventures.json` (bundled at deploy time), shared with the laptop bot.
`npm run sim` covers sync, cloud chat context, tombstones and redaction.

## Live cutover and rollback

The test bot uses `wrangler.toml`; the live bot gets its own Worker and D1 database (`wrangler.live.toml`),
created by the cutover. Both scripts run from Git Bash on the laptop and print names, never secret values.

- `bash edge/cutover.sh`: checks that the live `.env` token really is @work_MRA_Insectech_bot, creates and deploys
  the live Worker, stores its secrets, stops zerobrain, sets the webhook (pending messages are kept), installs the
  new binary and appends `EDGE_URL`/`EDGE_KEY` to the live `.env` (both backed up first), starts zerobrain and checks
  it receives through the Worker. Any failure after the webhook is set runs the rollback by itself.
- `bash edge/rollback.sh`: waits until the laptop has collected every queued message (`/health` `waiting:0`, up to
  3 minutes), deletes the webhook, removes `EDGE_*` from the live `.env` and restarts zerobrain on direct polling.

Both were rehearsed end to end on the test bot (`ZB_*` variables point them at a rehearsal systemd unit).
