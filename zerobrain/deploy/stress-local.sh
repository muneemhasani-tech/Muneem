#!/usr/bin/env bash
# Runs the Worker on this machine with a stand-in Telegram and model (nothing touches the live bot or Cloudflare):
# the 104-check end-to-end simulation, then a stress burst. Usage: deploy/stress-local.sh [messages] [at once]
set -euo pipefail
cd "$(dirname "$0")/../edge"
export WRANGLER_SEND_METRICS=false CI=1
N="${1:-500}"; PAR="${2:-50}"
# Stop a process and everything it started. wrangler dev runs node, which runs workerd: killing only the first
# left the test Worker on port 8787 (on Windows every time), and the next run then failed or tested the old one.
killtree() {
  local p="$1"
  [ -n "$p" ] || return 0
  if [ -r "/proc/$p/winpid" ]; then # Git Bash on Windows: let Windows end the whole tree
    taskkill //F //T //PID "$(cat "/proc/$p/winpid")" >/dev/null 2>&1 || true
    return 0
  fi
  local c
  for c in $(pgrep -P "$p" 2>/dev/null || true); do killtree "$c"; done
  kill "$p" 2>/dev/null || true
}
cleanup() {
  killtree "${WD:-}"
  killtree "${MOCK:-}"
  for _ in $(seq 1 10); do # wait until the port is free, so the next run starts clean
    curl -s -o /dev/null -m 1 http://127.0.0.1:8787/health || return 0
    sleep 1
  done
  echo "warning: something still answers on port 8787 after the test" >&2
}
trap cleanup EXIT
if curl -s -o /dev/null -m 2 http://127.0.0.1:8787/health; then
  echo "port 8787 is already in use (an old test Worker?): stop it first, or this run would test the old one" >&2
  trap - EXIT
  exit 1
fi
rm -rf .wrangler/state
npx wrangler d1 execute zerobrain-edge-test --local -c wrangler.test.toml --file=schema.sql >/dev/null
node test/mock.mjs >/tmp/zb-mock.log 2>&1 & MOCK=$!
# wrangler's own entry point, not npx: on Windows npx starts it through a shell that exits, which cuts the tree
node node_modules/wrangler/bin/wrangler.js dev -c wrangler.test.toml --port 8787 --ip 127.0.0.1 --local --test-scheduled >/tmp/zb-wrangler.log 2>&1 & WD=$!
for _ in $(seq 1 60); do
  sleep 2
  [ "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8787/health || true)" = "401" ] && break
done
echo "== end-to-end simulation =="
# the whole log is kept, and every failed check is shown, not only the last lines
node test/sim.mjs >/tmp/zb-sim.log 2>&1 || { grep -E "^FAIL" /tmp/zb-sim.log; tail -2 /tmp/zb-sim.log; exit 1; }
tail -2 /tmp/zb-sim.log
echo "== stress: $N messages, $PAR at once =="
node test/stress.mjs "$N" "$PAR" | grep -v "other replies"
