#!/usr/bin/env bash
# Turns on the code map for ZeroBrain's Claude Code jobs (see docs/inhouse/codemap.md). Run once on the laptop, in WSL:
#   bash deploy/codemap-setup.sh [folder ...]    (default: this repository)
# Installs CodeGraph 1.6.7 (MIT, runs locally, free), turns its telemetry off, indexes each folder,
# and sets CODEGRAPH=on in ZeroBrain's env file. Restart the zerobrain service afterwards.
set -euo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
npm install -g @colbymchenry/codegraph@1.6.7
codegraph telemetry off
for d in "${@:-$here}"; do
  (cd "$d" && codegraph init . && echo "indexed $d")
done
envf="${ZB_ENV_FILE:-$here/.env}"
if grep -q '^CODEGRAPH=' "$envf" 2>/dev/null; then sed -i 's/^CODEGRAPH=.*/CODEGRAPH=on/' "$envf"; else echo 'CODEGRAPH=on' >> "$envf"; fi
echo "CODEGRAPH=on set in $envf. Restart: sudo systemctl restart zerobrain"
