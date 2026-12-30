#!/usr/bin/env bash
# ZeroBrain's Rust build cache (~/zb-build-cache): never deleted by a rollout (owner's rule, 31 Dec 2026).
# It only saves build time: all code is in GitHub, so losing it means one 50-minute clean build, nothing else.
#   bash deploy/cache.sh save      compress the cache to ~/zb-cache-backup/zb-build-cache-<date>.tar.xz (latest.tar.xz
#                                  points to it); then run deploy/cache.ps1 save on Windows for the D: copy, and upload
#                                  that file to the Drive folder "ZeroBrain build cache".
#   bash deploy/cache.sh restore   unpack latest.tar.xz back to ~/zb-build-cache (only when the cache folder is missing)
#   bash deploy/cache.sh free      remove the cache folder to free space, ONLY after a save newer than the cache passed
#                                  its check (xz -t). Old archives are never deleted by this script.
#   bash deploy/cache.sh status    sizes and dates
set -euo pipefail
C="$HOME/zb-build-cache"; B="$HOME/zb-cache-backup"; L="$B/latest.tar.xz"
mkdir -p "$B"
case "${1:-status}" in
  save)
    [ -d "$C" ] || { echo "no cache at $C"; exit 1; }
    pgrep -f "[c]argo .*" >/dev/null && { echo "a build is running; save after it ends"; exit 1; }
    f="$B/zb-build-cache-$(date +%Y%m%d-%H%M).tar.xz"
    # only the release build is kept (debug/tmp are throwaway); xz -6 with 2 threads stays inside the laptop's memory
    tar -C "$HOME" --exclude='zb-build-cache/debug' --exclude='zb-build-cache/tmp' -cf - zb-build-cache | xz -T2 -6 > "$f.part"
    xz -t "$f.part" && mv "$f.part" "$f" && ln -sfn "$(basename "$f")" "$L"
    echo "saved $(du -h "$f" | cut -f1): $f"; sha256sum "$f" | cut -c1-16
    ;;
  restore)
    [ -d "$C" ] && { echo "cache already at $C; nothing to do"; exit 0; }
    [ -f "$L" ] || { n=$(ls -t "$B"/zb-build-cache-*.tar.xz 2>/dev/null | head -1); [ -n "$n" ] && ln -sfn "$(basename "$n")" "$L"; }
    [ -f "$L" ] || { echo "no saved copy in $B (copy one back from D: with deploy/cache.ps1 restore)"; exit 1; }
    xz -t "$L" && xz -dc "$L" | tar -C "$HOME" -xf - && echo "restored $C from $(readlink "$L")"
    ;;
  free)
    [ -d "$C" ] || { echo "no cache folder; nothing to free"; exit 0; }
    [ -f "$L" ] && [ "$L" -nt "$C/release/zerobrain" ] && xz -t "$L" || { echo "save first: no checked copy newer than the cache"; exit 1; }
    pgrep -f "[c]argo .*" >/dev/null && { echo "a build is running"; exit 1; }
    echo "freeing $(du -sh "$C" | cut -f1); the copy $(readlink "$L") stays"; rm -rf "$C"
    ;;
  status)
    du -sh "$C" 2>/dev/null || echo "no cache folder"; ls -lh "$B"/*.tar.xz 2>/dev/null || echo "no saved copies"; df -h / | tail -1
    ;;
  *) echo "usage: cache.sh save|restore|free|status"; exit 2;;
esac
