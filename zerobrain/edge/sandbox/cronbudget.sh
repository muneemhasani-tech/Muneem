#!/usr/bin/env bash
# Prints what one cron minute costs on this branch: D1 queries and outbound fetches per job, for a busy minute,
# a quiet one and an idle one, for each scenario (the daily jobs at their live hours, and all at once) (test/cronbudget.test.ts). Runs only the test: no network, no deploy, no secrets.
#
#   bash sandbox/cronbudget.sh          (or: npm run cronbudget)
#
# On a branch without test/cronbudget.test.ts, the file is taken from zb/cronbudget (git show) for this run only.
# Exit codes: 0 every minute is within the safe budget (900 D1 queries, 45 fetches: 90% of the free plan's 1,000 and 50)
#             1 the harness ran and some minute is over that budget (the table says which and by how much)
#             2 the harness broke (a seed insert failed on a different schema, or a job logged a failure),
#               so the numbers are not trustworthy
set -u
cd "$(dirname "$0")/.." || exit 2
TEST=test/cronbudget.test.ts
borrowed=0
if [ ! -f "$TEST" ]; then
  if git show zb/cronbudget:zerobrain/edge/$TEST > "$TEST" 2>/dev/null; then
    borrowed=1
    echo "(using $TEST from zb/cronbudget)"
  else
    rm -f "$TEST"
    echo "no $TEST here and no zb/cronbudget branch to take it from" >&2
    exit 2
  fi
fi
tmp="$(mktemp -d 2>/dev/null || echo "${TMPDIR:-/tmp}/cronbudget.$$")"
mkdir -p "$tmp"
CRONBUDGET_OUT="$tmp/report.txt" npx vitest run "$TEST" --reporter=json --outputFile="$tmp/result.json" > "$tmp/vitest.log" 2>&1
[ "$borrowed" = 1 ] && rm -f "$TEST"
echo "branch: $(git rev-parse --abbrev-ref HEAD 2>/dev/null) @ $(git rev-parse --short HEAD 2>/dev/null)"
if [ -s "$tmp/report.txt" ]; then cat "$tmp/report.txt"; else echo "(no report was written)"; fi
code="$(node -e '
  const fs = require("fs");
  let r; try { r = JSON.parse(fs.readFileSync(process.argv[1], "utf8")); } catch { console.log(2); process.exit(0); }
  const tests = r.testResults.flatMap((f) => f.assertionResults);
  const bad = tests.filter((t) => t.status !== "passed");
  if (!tests.length || bad.some((t) => !/stays within/.test(t.title))) console.log(2);
  else console.log(bad.length ? 1 : 0);
' "$tmp/result.json")"
case "$code" in
  0) echo "RESULT: within the safe budget." ;;
  1) echo "RESULT: over the safe budget (see TOTAL lines above)." ;;
  *) echo "RESULT: the harness broke; the numbers above (if any) are not trustworthy. vitest said:"; tail -40 "$tmp/vitest.log" ;;
esac
rm -rf "$tmp"
exit "$code"
