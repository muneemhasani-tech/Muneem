#!/bin/bash
# Undo cutover.sh: the live bot goes back to the laptop polling Telegram directly.
# First lets the laptop collect every message still waiting in the Worker (skip with --no-drain).
set -uo pipefail
export MSYS_NO_PATHCONV=1  # Git Bash must not rewrite the Linux paths passed to wsl.exe
cd "$(dirname "$0")"
# ZB_* overrides exist only to rehearse these scripts on the test bot; with none set they act on the live bot.
LIVE_ENV=${ZB_ENV:-/home/muneem/Muneem/zerobrain/.env}
UNIT=${ZB_UNIT:-zerobrain}
LOG=${ZB_LOG:-/home/muneem/zb/zerobrain.log}
wsl_root() { wsl.exe -d Ubuntu -u root -- bash -c "$1"; }
URL=$(wsl_root "grep -E '^EDGE_URL=' $LIVE_ENV | head -1 | cut -d= -f2- | tr -d '\r'")
KEY=$(wsl_root "grep -E '^EDGE_KEY=' $LIVE_ENV | head -1 | cut -d= -f2- | tr -d '\r\"'")
TOKEN=$(wsl_root "grep -E '^TELEGRAM_BOT_TOKEN=' $LIVE_ENV | head -1 | cut -d= -f2- | tr -d '\r\"'")
[ -n "$TOKEN" ] || { echo "STOP: no TELEGRAM_BOT_TOKEN in the live .env"; exit 1; }
if [ "${1:-}" != "--no-drain" ] && [ -n "$URL" ]; then
  echo "== draining: waiting for the laptop to collect queued messages (up to 3 min)"
  for i in $(seq 1 36); do
    H=$(curl -s -m 10 -H "x-edge-key: $KEY" "$URL/health"); echo "  $H"
    echo "$H" | grep -q '"waiting":0' && break
    sleep 5
  done
fi
echo "== deleteWebhook (pending messages are kept by Telegram)"
curl -s -X POST "https://api.telegram.org/bot$TOKEN/deleteWebhook" | sed -E 's/[0-9]{8,}:[A-Za-z0-9_-]{30,}/[REDACTED]/g'; echo
wsl_root "sed -i.pre-rollback-\$(date +%Y%m%d-%H%M%S) -e '/^EDGE_URL=/d' -e '/^EDGE_KEY=/d' $LIVE_ENV && systemctl restart $UNIT"
sleep 10
wsl_root "systemctl is-active $UNIT; tail -5 $LOG | grep -v -i token"
echo "== rolled back: the laptop polls Telegram directly. The live Worker stays deployed but receives nothing."
