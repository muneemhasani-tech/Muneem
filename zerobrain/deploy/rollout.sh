#!/usr/bin/env bash
# One command to put committed ZeroBrain changes live, with no AI tokens: run it from Git Bash on Windows, in this repo.
#   bash zerobrain/deploy/rollout.sh            laptop bot + cloud Worker (asks once before anything live changes)
#   bash zerobrain/deploy/rollout.sh --worker   cloud Worker only
#   bash zerobrain/deploy/rollout.sh --laptop   laptop bot only
#   add --yes to skip the one question.
# Steps: WSL copy updated from this checkout -> every Rust test (no stopping early) -> release build -> Worker tests ->
# your yes -> laptop swap with a saved copy and automatic rollback -> changed skill settings copied -> Worker deploy ->
# the build cache is KEPT (~/zb-build-cache, owner's rule 31 Dec: never delete it; `deploy/cache.sh save` compresses a
# copy to D: and Drive), so the next build only redoes what changed (minutes, not the 50 min of a clean build).
# Never skips or deletes a test; stops before anything live changes if one fails. Nothing here reads or prints .env.
set -uo pipefail
BRANCH=claude/lead-verifier-build-spec-ryd2i6
HERE="$(cd "$(dirname "$0")/.." && pwd)"          # .../Muneem/zerobrain on Windows
REPO_WIN="$(cd "$HERE/.." && pwd)"
REPO_WSL="/mnt/$(echo "${REPO_WIN:1:1}" | tr 'A-Z' 'a-z')${REPO_WIN:2}"
DO_LAPTOP=1; DO_WORKER=1; YES=0
for a in "$@"; do case "$a" in --worker) DO_LAPTOP=0;; --laptop) DO_WORKER=0;; --yes) YES=1;; *) echo "unknown option $a"; exit 2;; esac; done
say() { printf '\n== %s ==\n' "$*"; }
wsl_u() { MSYS_NO_PATHCONV=1 wsl -u muneem -e bash -c "$1" </dev/null; }
wsl_r() { MSYS_NO_PATHCONV=1 wsl -u root -e bash -c "$1" </dev/null; }
cd /c 2>/dev/null || true

[ -n "$(git -C "$REPO_WIN" status --porcelain -- zerobrain/src zerobrain/tests zerobrain/edge/src zerobrain/edge/test zerobrain/skills)" ] \
  && { echo "Uncommitted code changes in zerobrain/. Commit them first, so live always matches a commit."; exit 1; }
echo "Putting live: $(git -C "$REPO_WIN" log --oneline -1)"

if [ $DO_LAPTOP = 1 ]; then
  say "1. Laptop copy (WSL) gets the same commit"
  # Ubuntu sometimes cannot read C: (I/O error); then the same commit comes from GitHub (push it first)
  wsl_u "cd ~/Muneem && { git pull -q --ff-only '$REPO_WSL' $BRANCH 2>/dev/null || git pull -q --ff-only origin $BRANCH; } && git log --oneline -1" || { echo "pull failed; nothing changed"; exit 1; }
  [ "$(wsl_u 'git -C ~/Muneem rev-parse --short HEAD')" = "$(git -C "$REPO_WIN" rev-parse --short HEAD)" ] || { echo "Ubuntu copy is not on this commit (push it?); nothing changed"; exit 1; }

  say "2. Every Rust test, then the release build (minutes with the kept cache, about 50 min from clean; nothing live changes)"
  wsl_u 'source ~/.cargo/env; cd ~/Muneem/zerobrain; export PATH=$HOME/zb-browser/bin:$PATH CARGO_TARGET_DIR=$HOME/zb-build-cache
    [ -d $CARGO_TARGET_DIR ] || [ ! -f ~/zb-cache-backup/latest.tar.xz ] || bash deploy/cache.sh restore
    T=$HOME/zb-tok/tokenizers; [ -f $T/lfm3-1.7b/tokenizer.json ] && export ZB_TOKENIZERS=$T/qwen2.5-1.5b-instruct/tokenizer.json,$T/lfm3-1.7b/tokenizer.json
    cargo test -j1 --release --no-fail-fast --lib --tests >/tmp/zb-test.log 2>&1; r=$?
    grep -E "^test result" /tmp/zb-test.log | awk "{p+=\$4; f+=\$6} END {print \"Rust tests: \" p \" passed, \" f \" failed\"}"
    [ $r = 0 ] || { grep -E "FAILED|panicked" /tmp/zb-test.log | head -20; exit 1; }
    cargo build -j1 --release 2>&1 | tail -1' || { echo "Rust tests or build failed (log /tmp/zb-test.log in Ubuntu). Nothing live changed."; exit 1; }
fi

if [ $DO_WORKER = 1 ]; then
  say "3. Worker tests"
  cd "$HERE/edge" || exit 1
  npx tsc --noEmit -p . || { echo "type check failed; nothing live changed"; exit 1; }
  # one worker, after Ubuntu drops its file cache: with more, the tests ran out of memory on this laptop (31 Dec)
  MSYS_NO_PATHCONV=1 wsl -u root -e bash -c 'sync; echo 1 > /proc/sys/vm/drop_caches' </dev/null 2>/dev/null
  NODE_OPTIONS=--max-old-space-size=1536 npx vitest run --maxWorkers=1 2>&1 | grep -E "Test Files|Tests |FAIL" ; [ "${PIPESTATUS[0]}" = 0 ] || { echo "Worker tests failed; nothing live changed"; exit 1; }
  git -C "$REPO_WIN" checkout -q -- zerobrain/edge/sandbox/preview.txt 2>/dev/null   # a test may rewrite it; keep the saved one
fi

if [ $YES = 0 ]; then
  read -r -p "All checks passed. Put it live now? [y/N] " ans
  [ "$ans" = y ] || [ "$ans" = Y ] || { echo "Stopped. Nothing live changed."; exit 0; }
fi

if [ $DO_LAPTOP = 1 ]; then
  say "4. Laptop bot: save a copy, swap, restart (rolls back by itself if it doesn't come up)"
  wsl_r 'B=/home/muneem/Muneem/zerobrain; R=/home/muneem/zb-rollback; S=$(date +%Y%m%d-%H%M); mkdir -p $R
    cp -p $B/target/release/zerobrain $R/zerobrain-$S
    for d in $B/skills/*/; do n=$(basename $d); f=$d/skill.json; L=/home/muneem/zb/data/skills/$n/skill.json
      [ -f $f ] && [ -f $L ] && ! cmp -s $f $L && cp -p $L $R/skill-$n-$S.json && install -o muneem -g muneem -m 644 $f $L && echo "skill settings updated: $n"; done
    systemctl stop zerobrain && install -o muneem -g muneem -m 755 /home/muneem/zb-build-cache/release/zerobrain $B/target/release/zerobrain && systemctl start zerobrain
    sleep 10
    if systemctl is-active --quiet zerobrain && tail -30 /home/muneem/zb/zerobrain.log | grep -q "zerobrain up"; then echo "laptop bot is up on the new build"
    else echo "did not come up; rolling back"; tail -5 /home/muneem/zb/zerobrain.log
      systemctl stop zerobrain; install -o muneem -g muneem -m 755 $R/zerobrain-$S $B/target/release/zerobrain; systemctl start zerobrain; exit 1; fi
    chown -R muneem:muneem $R; ls -1t $R/zerobrain-* | tail -n +3 | xargs -r rm -f     # keep the last 2 copies only' \
    || { echo "Laptop rollback done; the Worker was not touched."; exit 1; }
fi

if [ $DO_WORKER = 1 ]; then
  say "5. Cloud Worker"
  cd "$HERE/edge" || exit 1
  OLD=$(npx wrangler deployments list -c wrangler.live.toml 2>/dev/null | grep -oE "\(100%\) [0-9a-f-]+" | tail -1)
  npx wrangler deploy -c wrangler.live.toml 2>&1 | grep -E "Current Version|ERROR" || exit 1
  echo "Previous version $OLD. Undo: npx wrangler rollback -c wrangler.live.toml"
fi

if [ $DO_LAPTOP = 1 ]; then
  say "6. Build cache kept (never deleted); sizes"
  wsl_u 'du -sh ~/zb-build-cache ~/zb-rollback 2>/dev/null; df -h / | tail -1'
  echo "To back the cache up compressed (D: copy, then upload to Drive): wsl bash ~/Muneem/zerobrain/deploy/cache.sh save"
fi
say "Done. Check in Telegram: send /status and one plain question."
