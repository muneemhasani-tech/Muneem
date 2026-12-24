#!/usr/bin/env bash
# Install ZeroBrain's video worker on the Mac (the only machine that does Adobe work).
# It keeps running in the background with launchd, takes /edit jobs from the cloud and practises nightly.
#   ./deploy/mac/install-video-worker.sh https://<your worker>.workers.dev <VIDEO_KEY>
# Uninstall: launchctl unload ~/Library/LaunchAgents/com.zerobrain.video.plist && rm that file
set -euo pipefail
[ "$(uname)" = "Darwin" ] || { echo "This is for the Mac only."; exit 1; }
EDGE="${1:-}"; KEY="${2:-}"
case "$EDGE" in https://*) ;; *) echo "Usage: $0 https://<worker>.workers.dev <VIDEO_KEY>"; exit 1;; esac
[ "${#KEY}" -ge 16 ] || { echo "VIDEO_KEY must be at least 16 characters (the same value you set in the cloud)."; exit 1; }
HERE="$(cd "$(dirname "$0")/../../desktop" && pwd)"
PY="$(command -v python3)"
command -v premiere-pro-mcp >/dev/null || echo "Note: premiere-pro-mcp is not on PATH yet. Install it with: npm install -g premiere-pro-mcp"
"$PY" -c "import sys; assert sys.version_info >= (3, 9)" || { echo "Python 3.9 or newer is needed."; exit 1; }
PLIST="$HOME/Library/LaunchAgents/com.zerobrain.video.plist"
mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs/ZeroBrain"
umask 077
cat > "$PLIST" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>com.zerobrain.video</string>
  <key>ProgramArguments</key><array><string>$PY</string><string>-m</string><string>premiere.worker</string></array>
  <key>WorkingDirectory</key><string>$HERE</string>
  <key>EnvironmentVariables</key><dict>
    <key>ZB_EDGE_URL</key><string>$EDGE</string>
    <key>ZB_VIDEO_KEY</key><string>$KEY</string>
    <key>PATH</key><string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin</string>
  </dict>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><true/>
  <key>StandardOutPath</key><string>$HOME/Library/Logs/ZeroBrain/video-worker.log</string>
  <key>StandardErrorPath</key><string>$HOME/Library/Logs/ZeroBrain/video-worker.log</string>
</dict></plist>
PL
launchctl unload "$PLIST" 2>/dev/null || true
launchctl load "$PLIST"
echo "Video worker installed and running. Log: ~/Library/Logs/ZeroBrain/video-worker.log"
echo "Try it from Telegram: /edit doctor   (Premiere must be open)"
