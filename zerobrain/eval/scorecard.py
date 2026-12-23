"""ZeroBrain scorecard: one run of the stress suite, the zero-token simulations and the cloud's own tests,
written as a scorecard (by feature, against the last run) and a result card (every failure, with its right answer).

Runs on the Windows side of the laptop (it needs Node for the Worker tests); the bot, zb-eval and the private suite
live in WSL. The suite holds MRA figures, so it is never in this repo: pass its WSL path.

    python eval/scorecard.py --suite /home/muneem/zb/data/eval/stress_suite.jsonl --label after-facts [--learn]

--learn: failed questions that carry a right answer ("fix") become corrections in the bot's call log (zb-eval
--learn on), and a lessons file is drafted for the cloud (send it with /edge/learn/import after reading it).
Questions whose id ends in -H are held out: scored, never taught, so the score shows real learning.
"""
import argparse
import datetime as dt
import json
import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
EDGE = os.path.join(HERE, "..", "edge")
WSL_REPO = "/home/muneem/Muneem/zerobrain"
WSL_OUT = "/home/muneem/zb/data/eval"
FEATURES = {
    "fee": "Fees and taxes",
    "rec": "Land records",
    "aml": "Compliance",
    "mkt": "Market data and prices",
    "clear": "Direct, clear, no invention",
}


def wsl(script, timeout=1800):
    # bytes, not text: on Windows a text pipe turns every "\n" into "\r\n", which bash then reads as part of commands
    r = subprocess.run(["wsl", "-u", "muneem", "-e", "bash", "-s"], input=script.replace("\r", "").encode("utf-8"),
                       capture_output=True, timeout=timeout, cwd="D:\\")
    return r.returncode, r.stdout.decode("utf-8", "replace"), r.stderr.decode("utf-8", "replace")


def run_suite(suite, label, learn):
    out = f"{WSL_OUT}/results/{label}"
    wsl(f"mkdir -p {WSL_OUT}/results")
    learn_flag = "--learn on" if learn else ""
    code, so, se = wsl(f"""
cd {WSL_REPO}
./target-next/release/zb-eval --env .env --questions {suite} --models gemini-3.5-flash-lite --mode grounded \\
  --data-dir /home/muneem/zb/data --memory /home/muneem/zb/memory/AGENT_MEMORY.md \\
  --embed-base http://127.0.0.1:8081/v1 --embed-transport wincurl --embed-model embeddinggemma --embed-style gemma \\
  --out {out} --delay 4 {learn_flag} > {out}.log 2>&1
cat $(ls -t {out}/*.jsonl | head -1)
""")
    if not so.strip():
        so = ""
        _, log, _ = wsl(f"tail -5 {out}.log")
        se = log + se
    rows = [json.loads(l) for l in so.splitlines() if l.startswith("{")]
    if not rows:
        sys.exit(f"zb-eval gave no rows: {se[-400:]}")
    return rows


def suite_fixes(suite):
    code, so, _ = wsl(f"cat {suite}")
    fixes = {}
    for l in so.splitlines():
        if l.startswith("{"):
            c = json.loads(l)
            fixes[c["id"]] = c
    return fixes


def sims():
    """Zero-token checks: Worker plain words, price check and fact picking; laptop NotebookLM filter and forced call."""
    res = {}
    r = subprocess.run("npx vitest run test/plainwords.test.ts test/logic.test.ts test/figures.test.ts", shell=True, cwd=EDGE,
                       capture_output=True, text=True, encoding="utf-8", errors="replace")
    m = re.search(r"Tests\s+(?:(\d+) failed \| )?(\d+) passed", r.stdout)
    res["Worker: plain words, price check, fact picking"] = (int(m.group(2)), int(m.group(1) or 0)) if m else (0, 1)
    code, so, _ = wsl(f"""
source ~/.cargo/env; cd {WSL_REPO}
export ZB_TOKENIZERS=$HOME/zb/tokenizers/qwen2.5-1.5b-instruct/tokenizer.json,$HOME/zb/tokenizers/lfm3-1.7b/tokenizer.json
CARGO_TARGET_DIR={WSL_REPO}/target-next-test cargo test -j 2 --lib -- notebook agent::tests::notebooklm syllabus 2>&1 | grep "^test result"
""")
    m = re.search(r"(\d+) passed; (\d+) failed", so)
    res["Laptop: NotebookLM filter, forced call, corrections"] = (int(m.group(1)), int(m.group(2))) if m else (0, 1)
    return res


def cloud():
    """The cloud's own test list: how many are failing right now."""
    code, so, _ = wsl("""
set -a; . <(grep -E "^(EDGE_URL|EDGE_KEY)=" /home/muneem/Muneem/zerobrain/.env); set +a
curl -s -m 30 -H "x-edge-key: $EDGE_KEY" "$EDGE_URL/edge/learn/queue"
""", timeout=60)
    try:
        q = json.loads(so)
    except Exception:
        return None
    tests = q.get("tests") or []
    failing = [t for t in tests if t.get("failing")]
    return {"tests": len(tests), "failing": len(failing), "failing_q": [t.get("q", "")[:90] for t in failing][:12]}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--suite", required=True)
    ap.add_argument("--label", default=dt.datetime.now().strftime("run-%Y%m%d-%H%M"))
    ap.add_argument("--learn", action="store_true")
    a = ap.parse_args()
    cases = suite_fixes(a.suite)
    rows = run_suite(a.suite, a.label, a.learn)
    sim = sims()
    cl = cloud()

    by = {}
    for r in rows:
        f = FEATURES.get(r["id"].split("-")[0], "Other")
        p, n = by.get(f, (0, 0))
        by[f] = (p + (1 if r["pass"] else 0), n + 1)
    held = [r for r in rows if r["id"].endswith("-H")]
    total = sum(1 for r in rows if r["pass"])

    code, so, _ = wsl(f"tail -1 {WSL_OUT}/scorecards/history.jsonl 2>/dev/null")
    last = json.loads(so) if so.strip().startswith("{") else None

    now = dt.datetime.now().strftime("%Y-%m-%d %H:%M")
    L = [f"# ZeroBrain scorecard: {a.label} ({now})", ""]
    trend = f" (last run {last['label']}: {last['pass']}/{last['n']})" if last else " (first run)"
    L.append(f"**Answers: {total}/{len(rows)} pass**{trend}. Held-out (never taught): "
             f"{sum(1 for r in held if r['pass'])}/{len(held)}.")
    L += ["", "| Feature | Pass | Last run |", "|---|---|---|"]
    for f, (p, n) in by.items():
        lp = (last or {}).get("features", {}).get(f)
        L.append(f"| {f} | {p}/{n} | {f'{lp[0]}/{lp[1]}' if lp else '-'} |")
    for name, (p, fl) in sim.items():
        L.append(f"| {name} (simulation) | {p}/{p + fl} | |")
    if cl:
        L.append(f"| Cloud test list | {cl['tests'] - cl['failing']}/{cl['tests']} | |")
    L += ["", "## Result card (every failure)", ""]
    lessons = []
    for r in rows:
        if r["pass"]:
            continue
        c = cases.get(r["id"], {})
        L.append(f"- **{r['id']}**: {r['q']}")
        L.append(f"  - Why: {r['why']}")
        L.append(f"  - Said: {r['answer'][:240].replace(chr(10), ' / ')}")
        if c.get("fix"):
            L.append(f"  - Right answer: {c['fix']}" + ("  (held out: not taught)" if r["id"].endswith("-H") else ""))
            if not r["id"].endswith("-H"):
                must = (c.get("must") or c.get("any") or [])[:3]
                lessons.append({"topic": r["id"], "rule": c["fix"][:300], "example_q": r["q"][:300], "example_a": c["fix"][:600],
                                "test": {"q": r["q"][:500], "must": must[:1] if not c.get("must") else must, "must_not": (c.get("must_not") or [])[:4]}})
    if cl and cl["failing_q"]:
        L += ["", "## Cloud tests failing now", ""] + [f"- {q}" for q in cl["failing_q"]]
    card = "\n".join(L) + "\n"

    hist = {"label": a.label, "at": now, "pass": total, "n": len(rows), "held_pass": sum(1 for r in held if r["pass"]),
            "held_n": len(held), "features": by, "sims": sim, "cloud": cl and {k: cl[k] for k in ("tests", "failing")}}
    wsl(f"mkdir -p {WSL_OUT}/scorecards; cat > {WSL_OUT}/scorecards/{a.label}.md <<'ZBEOF'\n{card}ZBEOF\n"
        f"echo '{json.dumps(hist, ensure_ascii=False).replace(chr(39), '')}' >> {WSL_OUT}/scorecards/history.jsonl")
    if a.learn and lessons:
        body = json.dumps({"run": f"claude-{a.label}", "lessons": lessons[:12]}, ensure_ascii=False)
        wsl(f"cat > {WSL_OUT}/scorecards/{a.label}-lessons.json <<'ZBEOF'\n{body}\nZBEOF")
    sys.stdout.write(card)


if __name__ == "__main__":
    main()
