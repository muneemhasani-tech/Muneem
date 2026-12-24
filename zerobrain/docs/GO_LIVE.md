# Putting the ZeroBrain update live (PR #7)

Two parts: the laptop bot (WSL, systemd unit `zerobrain`) and the cloud Worker (`zerobrain-edge-live`). Laptop first.

## 1. Laptop (Ubuntu terminal)

```
cd ~/Muneem/zerobrain
sudo systemctl stop zerobrain
cp target/release/zerobrain ~/zerobrain.backup
cp .env ~/zerobrain.env.backup
git fetch origin
git checkout claude/lead-verifier-build-spec-ryd2i6
git pull
cargo build --release
```

Optional lines in `.env`:
- `BACKUP_LLM_API_KEY=` a free Z.ai key, used when Gemini's free quota runs out.
- `TEACH_AT=21:00` (default) or `TEACH_AT=off`. Each evening run uses Claude Code, capped by `TEACH_MAX_BUDGET_USD` (default 0.50).

```
sudo systemctl start zerobrain
tail -20 ~/zb/zerobrain.log
```
The log should say it is receiving messages through zerobrain-edge.

## 2. Cloud Worker (the Git Bash window used for the cutover)

```
cd <your Muneem folder>/zerobrain/edge
git fetch origin && git checkout claude/lead-verifier-build-spec-ryd2i6 && git pull
npm install
npx wrangler deploy -c wrangler.live.toml
```
Optional: `npx wrangler secret put BACKUP_LLM_API_KEY -c wrangler.live.toml` with the same Z.ai key. New tables are created on first use; no database step.

Optional free engines (docs/ENGINES.md says where to get each key): `npx wrangler secret put GROQ_API_KEY -c wrangler.live.toml`
and `OPENROUTER_API_KEY` the same way; put the same keys in the laptop's `.env`. Each key adds engines the
router can use; with none, it uses Gemini, GLM and Workers AI as before.

## 3. Check in Telegram

`/help` lists `/tidy`; `/menu` shows buttons; `/tidy` answers; ask a plain question.

## Undo

Laptop:
```
sudo systemctl stop zerobrain
cp ~/zerobrain.backup ~/Muneem/zerobrain/target/release/zerobrain
cp ~/zerobrain.env.backup ~/Muneem/zerobrain/.env
sudo systemctl start zerobrain
```
Worker: `npx wrangler rollback -c wrangler.live.toml`.

## New commands once it's live

- `/stop` stops everything at once (the answer in progress, a running Claude Code job, reminders, watches and
  teaching). `/resume` carries on. It stays stopped across a restart.
- `/syllabus` shows which unit of the syllabus every model is being taught.
- A message you send while it's working on an answer is added to that answer.
- `/work <ask>` gives a bigger job to the cloud, laptop on or off; plans and long reading start one by
  themselves. ⏹ Stop ends it. `/work` lists jobs.
- `/engines` shows today's calls, tokens, failures and right or wrong answers for each engine.
