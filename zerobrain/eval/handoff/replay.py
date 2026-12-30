"""Replay exam: give OpenCode jobs that Claude Code already did, and check its work the way Claude's was checked.
For each job in jobs.jsonl: a fresh git worktree at the commit's parent, the commit's subject as the task, one
`opencode run`, then the tests of the folders Claude touched. A job passes when those tests pass and OpenCode
changed at least one of the files Claude changed. Nothing is pushed; worktrees are removed after.
Usage: python3 -I replay.py <repo> <jobs.jsonl> [--n 20] [--kind land] [--model opencode/deepseek-v4.1-flash-free] [--dry]"""
import argparse, json, os, random, shutil, subprocess, tempfile
ap = argparse.ArgumentParser()
ap.add_argument("repo"); ap.add_argument("jobs"); ap.add_argument("--n", type=int, default=20)
ap.add_argument("--kind"); ap.add_argument("--model", default="opencode/deepseek-v4.1-flash-free"); ap.add_argument("--dry", action="store_true")
a = ap.parse_args()
jobs = [json.loads(l) for l in open(a.jobs)]
jobs = [j for j in jobs if j["has_tests"] and j["size"] != "large" and (not a.kind or j["kind"] == a.kind)]
random.Random(31).shuffle(jobs)
def sh(cmd, cwd, t=1800):
    try: return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, timeout=t)
    except subprocess.TimeoutExpired: return None
def tests_for(files):
    cmds = []
    if any(f.startswith("zerobrain/edge/") for f in files): cmds.append((["npx", "vitest", "run"], "zerobrain/edge"))
    if any(f.startswith("zerobrain/src/") or f.startswith("zerobrain/tests/") for f in files): cmds.append((["cargo", "test", "--lib", "-j2"], "zerobrain"))
    if any(f.startswith("zerobrain/desktop/") for f in files): cmds.append((["python3", "-m", "pytest", "-q"], "zerobrain/desktop"))
    return cmds
results = []
for j in jobs[: a.n]:
    files = sh(["git", "show", "--name-only", "--format=", j["commit"]], a.repo).stdout.split()
    plan = {"commit": j["commit"], "task": j["task"], "kind": j["kind"], "tests": [c[1] for c in tests_for(files)]}
    if a.dry: results.append(plan); continue
    wt = tempfile.mkdtemp(prefix="zb-replay-")
    sh(["git", "worktree", "add", "--detach", wt, j["commit"] + "^"], a.repo)
    run = sh(["opencode", "run", "--format", "json", "-m", a.model, j["task"]], wt)
    changed = sh(["git", "status", "--porcelain"], wt).stdout.split("\n")
    touched = any(any(c.endswith(f) for c in changed) for f in files)
    passed = all((r := sh(cmd, os.path.join(wt, d))) is not None and r.returncode == 0 for cmd, d in tests_for(files))
    results.append({**plan, "ran": run is not None and run.returncode == 0, "touched_same_files": touched, "tests_pass": passed, "pass": touched and passed})
    sh(["git", "worktree", "remove", "--force", wt], a.repo); shutil.rmtree(wt, ignore_errors=True)
print(json.dumps(results, indent=1))
if not a.dry:
    n = len(results); print(f"passed {sum(r['pass'] for r in results)} of {n}")
