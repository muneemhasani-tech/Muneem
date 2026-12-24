#!/bin/bash
# Switch the LIVE bot to zerobrain-edge (run from Git Bash on the laptop, only after the owner approved it).
# Prints names and lengths, never secret values. Any failure after the webhook is set rolls back by itself.
set -uo pipefail
export MSYS_NO_PATHCONV=1  # Git Bash must not rewrite the Linux paths passed to wsl.exe
cd "$(dirname "$0")"
CFG=${ZB_WRANGLER:-wrangler.live.toml}
D1=${ZB_D1:-zerobrain-edge-live}
BOT=${ZB_BOT:-work_MRA_Insectech_bot}
# ZB_* overrides exist only to rehearse these scripts on the test bot; with none set they act on the live bot.
LIVE_ENV=${ZB_ENV:-/home/muneem/Muneem/zerobrain/.env}
UNIT=${ZB_UNIT:-zerobrain}
LOG=${ZB_LOG:-/home/muneem/zb/zerobrain.log}
NEW_BIN=${ZB_NEW_BIN:-/home/muneem/zb-test-target/release/zerobrain}
BIN=${ZB_BIN:-/home/muneem/Muneem/zerobrain/target/release/zerobrain}
STAMP=$(date +%Y%m%d-%H%M%S)
wsl_root() { wsl.exe -d Ubuntu -u root -- bash -c "$1"; }
die() { echo "STOP: $*"; exit 1; }
redact() { sed -E 's/[0-9]{8,}:[A-Za-z0-9_-]{30,}/[REDACTED]/g'; }

echo "== 1. checks"
npx wrangler whoami 2>&1 | grep -q "associated with" || die "wrangler is not logged in: run 'npx wrangler login' first"
TOKEN=$(wsl_root "grep -E '^TELEGRAM_BOT_TOKEN=' $LIVE_ENV | head -1 | cut -d= -f2- | tr -d '\r\"'")
UID_=$(wsl_root "grep -E '^TELEGRAM_USER_ID=' $LIVE_ENV | head -1 | cut -d= -f2- | tr -d '\r\"'")
LLM=$(wsl_root "grep -E '^LLM_API_KEY=' $LIVE_ENV | head -1 | cut -d= -f2- | tr -d '\r\"'")
for n in TOKEN UID_ LLM; do [ -n "${!n}" ] || die "$n missing from the live .env"; done
wsl_root "grep -q '^EDGE_URL=.' $LIVE_ENV" && die "the live .env already has EDGE_URL: already cut over? (rollback.sh undoes it)"
wsl_root "test -x $NEW_BIN" || die "new binary missing at $NEW_BIN"
ME=$(curl -s "https://api.telegram.org/bot$TOKEN/getMe" | grep -o '"username":"[^"]*"')
echo "live bot: $ME"
[ "$ME" = "\"username\":\"$BOT\"" ] || die "the .env token is not @$BOT"

echo "== 2. live Worker and database"
if grep -q SET_BY_CUTOVER $CFG; then
  OUT=$(npx wrangler d1 create $D1 2>&1)
  ID=$(echo "$OUT" | grep -oE '[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}' | head -1)
  [ -n "$ID" ] || { echo "$OUT" | tail -5; die "could not create the D1 database"; }
  sed -i "s/SET_BY_CUTOVER/$ID/" $CFG
  echo "created D1 $D1"
fi
npx wrangler d1 execute $D1 --remote -c $CFG --file schema.sql 2>&1 | grep -qiE "success|executed" || die "schema not applied"
npx wrangler deploy -c $CFG 2>&1 | tee /dev/stderr | grep -q "Current Version" || die "deploy failed"
URL=$(npx wrangler deployments list -c $CFG 2>/dev/null | grep -oE 'https://[a-z0-9.-]+workers\.dev' | head -1)
[ -n "$URL" ] || URL="https://$(grep -E '^name' $CFG | cut -d'"' -f2).zerobrain-edge.workers.dev"
# a new workers.dev address can take a minute or two to come online after its first deploy
# /health needs the key (set in step 3): a 401 already proves the Worker answers
for i in $(seq 1 24); do [ "$(curl -s -m 10 -o /dev/null -w '%{http_code}' "$URL/health")" = 401 ] && break; sleep 5; done
[ "$(curl -s -m 10 -o /dev/null -w '%{http_code}' "$URL/health")" = 401 ] || die "the live Worker does not answer at $URL/health"
echo "live Worker: $URL"

echo "== 3. secrets"
WS=$(openssl rand -hex 20); KEY=$(openssl rand -hex 24)
put() { printf '%s' "$2" | npx wrangler secret put "$1" -c $CFG 2>&1 | grep -q Success && echo "stored $1 (${#2} chars)" || die "could not store $1"; }
put TELEGRAM_BOT_TOKEN "$TOKEN"; put TELEGRAM_USER_ID "$UID_"; put LLM_API_KEY "$LLM"; put WEBHOOK_SECRET "$WS"; put EDGE_KEY "$KEY"
sleep 5
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H "x-telegram-bot-api-secret-token: $WS" -H 'content-type: application/json' -d '{"update_id":1}' $URL/tg/webhook)" = 200 ] || die "the Worker refuses its own webhook secret"
[ "$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'x-telegram-bot-api-secret-token: nope' -d '{}' $URL/tg/webhook)" = 403 ] || die "the Worker accepts a wrong webhook secret"
echo "webhook secret: right 200, wrong 403"

echo "== 4. switch (zerobrain stops for about a minute; messages sent meanwhile wait at Telegram, then the Worker)"
wsl_root "systemctl stop $UNIT" || die "could not stop zerobrain"
R=$(curl -s -X POST "https://api.telegram.org/bot$TOKEN/setWebhook" --data-urlencode "url=$URL/tg/webhook" --data-urlencode "secret_token=$WS" --data-urlencode 'allowed_updates=["message","edited_message","callback_query"]')
echo "setWebhook: $R" | redact
if ! echo "$R" | grep -q '"ok":true'; then wsl_root "systemctl start $UNIT"; die "setWebhook failed; zerobrain restarted unchanged"; fi
fail() { echo "FAILED: $*  -> rolling back"; bash ./rollback.sh --no-drain; exit 1; }
wsl_root "cp -p $LIVE_ENV $LIVE_ENV.pre-edge-$STAMP && cp -p $BIN $BIN.pre-edge-$STAMP && install -o muneem -g muneem -m 755 $NEW_BIN $BIN" || fail "could not back up / install"
printf 'EDGE_URL=%s\nEDGE_KEY=%s\n' "$URL" "$KEY" | wsl.exe -d Ubuntu -u root -- bash -c "cat >> $LIVE_ENV" || fail "could not write EDGE_* to the live .env"
wsl_root "systemctl start $UNIT" || fail "zerobrain did not start"
sleep 12
wsl_root "systemctl is-active $UNIT >/dev/null && tail -20 $LOG | grep -q 'receiving messages through zerobrain-edge'" || fail "zerobrain is not polling the Worker"
curl -s -H "x-edge-key: $KEY" "$URL/health" | grep -q '"laptop_online":true' || fail "the Worker does not see the laptop"
echo "== DONE: live bot receives through $URL. Backups: .env.pre-edge-$STAMP, zerobrain.pre-edge-$STAMP. Undo: bash edge/rollback.sh"
