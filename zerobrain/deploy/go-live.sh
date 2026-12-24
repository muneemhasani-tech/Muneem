#!/usr/bin/env bash
# Puts the PR #7 update live: laptop bot first, then the cloud Worker. Every step is checked; the laptop part rolls
# itself back if the new build does not start. Run from WSL in the repo: deploy/go-live.sh (add --yes to skip the
# one question before anything live changes). docs/GO_LIVE.md has the same steps by hand.
set -euo pipefail
BRANCH=claude/lead-verifier-build-spec-ryd2i6   # the repo's default branch (PR #6 and #7 were merged into it)
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
LOG="${ZB_LOG:-$HOME/zb/zerobrain.log}"
YES="${1:-}"
say() { printf '\n== %s ==\n' "$*"; }

STAMP=$(date +%Y%m%d-%H%M%S)
say "0. Back up the running build and settings (the build below replaces the binary)"
cd "$ROOT"
BACKUP="$HOME/zerobrain.backup-$STAMP"
[ -f target/release/zerobrain ] && cp target/release/zerobrain "$BACKUP" && echo "binary backed up to $BACKUP"
cp .env "$HOME/zerobrain.env.backup-$STAMP" && echo "settings backed up to $HOME/zerobrain.env.backup-$STAMP"

say "1. Get the update"
git fetch origin "$BRANCH"
git checkout "$BRANCH"
git pull --ff-only origin "$BRANCH"
git log --oneline -1

say "2. Build and test the laptop bot (nothing live changes yet)"
# build into a separate folder so the running bot's binary is untouched until the swap
CARGO_TARGET_DIR="$ROOT/target-next" cargo build --release
if CARGO_TARGET_DIR="$ROOT/target-next" cargo test --release --no-fail-fast >/tmp/zb-cargo-test.log 2>&1; then
  grep -E "^test result" /tmp/zb-cargo-test.log | awk '{p+=$4} END {print "laptop tests: all pass (" p ")"}'
else
  grep -E "FAILED|panicked" /tmp/zb-cargo-test.log | head -20
  echo "laptop tests: some failed (full log /tmp/zb-cargo-test.log); stopping before anything goes live"; exit 1
fi

say "3. Test the Worker, including a local end-to-end run and a stress burst"
cd "$ROOT/edge"
npm ci --no-audit --no-fund
npx tsc --noEmit
npx vitest run
"$ROOT/deploy/stress-local.sh" 300 30

if [ "$YES" != "--yes" ]; then
  read -r -p "All checks passed. Put the update live on the laptop and the Worker now? [y/N] " a
  [ "$a" = "y" ] || [ "$a" = "Y" ] || { echo "Stopped. Nothing live changed."; exit 0; }
fi

say "4. Laptop bot: swap in the new build and restart"
cd "$ROOT"
sudo systemctl stop zerobrain
cp "$ROOT/target-next/release/zerobrain" "$ROOT/target/release/zerobrain"
sudo systemctl start zerobrain
sleep 8
if systemctl is-active --quiet zerobrain && tail -40 "$LOG" | grep -qi "receiving\|zerobrain-edge\|started"; then
  echo "laptop bot is running the new build"
else
  echo "laptop bot did not come up cleanly; last log lines:"; tail -20 "$LOG" || true
  echo "Rolling back to the previous build."
  sudo systemctl stop zerobrain
  [ -f "$BACKUP" ] && cp "$BACKUP" "$ROOT/target/release/zerobrain"
  sudo systemctl start zerobrain
  exit 1
fi

say "5. Cloud Worker"
cd "$ROOT/edge"
if npx wrangler whoami 2>/dev/null | grep -qi "logged in\|account"; then
  npx wrangler deploy -c wrangler.live.toml
  echo "Worker deployed. Undo: npx wrangler rollback -c wrangler.live.toml"
else
  echo "Wrangler is not signed in here. In the Git Bash window used before, run:"
  echo "  cd <your Muneem folder>/zerobrain/edge && git pull && npm install && npx wrangler deploy -c wrangler.live.toml"
fi

say "6. Check in Telegram"
echo "Send /help, /menu, /engines, /place Bashundhara Block D, and a plain question. Then /status."
