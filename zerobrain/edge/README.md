# zerobrain-edge

Cloudflare Worker (free plan) that is zerobrain's only Telegram receiver, so the bot answers while the laptop is off.

- **Telegram → Worker:** webhook at `/tg/webhook` (checked with `x-telegram-bot-api-secret-token`); every owner message is stored in D1.
- **Laptop off:** questions get a Gemini answer (Workers AI as backup), `/status` and `/help` are answered, commands and heavy jobs are held. The webhook returns at once and the reply is sent in the background; a message counts as done only after its reply went out (otherwise the cron sweep retries it).
- **Laptop on:** zerobrain polls `/bot<EDGE_KEY>/getUpdates`, which mimics Telegram's API, and gets queued and held messages in order.
- **Cron (every minute):** answers messages the laptop stopped collecting, re-queues cut-off replies, deletes rows older than 7 days.

Secrets (never in files): `TELEGRAM_BOT_TOKEN`, `TELEGRAM_USER_ID`, `WEBHOOK_SECRET`, `EDGE_KEY`, `LLM_API_KEY`. `setup-test-bot.ps1` sets them for the test bot from zerobrain's `.env` (pass `-FromClipboard` to read the bot token from the clipboard).

```
npm install
npm run typecheck
npm test                      # unit tests (src/logic.ts)
npm run sim                   # end-to-end: needs `node test/mock.mjs` and `npx wrangler dev -c wrangler.test.toml --test-scheduled`
npm run deploy
```
Reset the local test database before `npm run sim`: `npx wrangler d1 execute zerobrain-edge-test --local -c wrangler.test.toml --command "DELETE FROM updates; DELETE FROM kv;"`.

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
