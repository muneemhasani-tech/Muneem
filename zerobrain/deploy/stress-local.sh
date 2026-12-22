#!/usr/bin/env bash
# Runs the Worker on this machine with a stand-in Telegram and model (nothing touches the live bot or Cloudflare):
# the 104-check end-to-end simulation, then a stress burst. Usage: deploy/stress-local.sh [messages] [at once]
set -euo pipefail
cd "$(dirname "$0")/../edge"
export WRANGLER_SEND_METRICS=false CI=1
N="${1:-500}"; PAR="${2:-50}"
cleanup() { kill "${WD:-0}" "${MOCK:-0}" 2>/dev/null || true; }
trap cleanup EXIT
rm -rf .wrangler/state
npx wrangler d1 execute zerobrain-edge-test --local -c wrangler.test.toml --file=schema.sql >/dev/null
node test/mock.mjs >/tmp/zb-mock.log 2>&1 & MOCK=$!
npx wrangler dev -c wrangler.test.toml --port 8787 --ip 127.0.0.1 --local --test-scheduled >/tmp/zb-wrangler.log 2>&1 & WD=$!
for _ in $(seq 1 60); do
  sleep 2
  [ "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8787/health || true)" = "401" ] && break
done
echo "== end-to-end simulation =="
node test/sim.mjs | tail -3
echo "== stress: $N messages, $PAR at once =="
node test/stress.mjs "$N" "$PAR" | grep -v "other replies"
