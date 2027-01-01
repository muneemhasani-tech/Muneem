"""Replay exam, clean version (31 Dec): give OpenCode jobs that Claude Code already did, and check its work the
way Claude's was checked. Same job choice as replay.py (filter, seed 31 shuffle, first --n).

What the first run got wrong, and what this one does instead:
- OpenCode saw the answers in git history (git show <answer commit>). Each job is now a copy of the parent
  commit made with `git archive`, in its own folder, with a fresh one-commit git and no history.
- OpenCode wandered into the main clone and the live workspace. It now runs as claude-runner inside a private
  mount namespace where /home/muneem, /home/claude-runner, /mnt and /tmp are empty; it sees only its job folder
  and a fresh home.
- ZeroBrain's rules file sent it hunting for the shared memory file. CLAUDE.md and AGENT_MEMORY.md are removed.
- OpenCode may never run cargo (its bash permission denies it, and it has no Rust toolchain anyway).
- Rust tests use one job (-j1) and one kept target folder; Worker tests use one worker. Before each heavy step
  the harness waits until Ubuntu has --min-mem MB free.
- When the tests fail, the same tests run on an untouched copy, so a broken test setup is reported as a harness
  problem and not as OpenCode's.

A job passes when its tests pass and OpenCode changed at least one of the files Claude changed.
Run as root (it switches users itself): python3 -I replay_clean.py <repo> <jobs.jsonl> --out result.json [--n 20] [--dry]"""
import re, signal, argparse, json, os, random, shutil, subprocess, time
ap = argparse.ArgumentParser()
ap.add_argument("repo"); ap.add_argument("jobs"); ap.add_argument("--n", type=int, default=20)
ap.add_argument("--kind"); ap.add_argument("--model", default="opencode/deepseek-v4.1-flash-free")
ap.add_argument("--out", required=True); ap.add_argument("--min-mem", type=int, default=900); ap.add_argument("--min-win-commit", type=int, default=3000); ap.add_argument("--dry", action="store_true")
ap.add_argument("--only", help="comma-separated commit prefixes to run (default: all selected)")
ap.add_argument("--tasks-file", help="JSON {commit prefix: instructions} used instead of the commit subject (retry with clearer instructions)")
a = ap.parse_args()
repo = os.path.abspath(a.repo)
TASKS = json.load(open(a.tasks_file, encoding="utf-8")) if a.tasks_file else {}
ROOT = "/srv/zb-replay"; HOME_OC = ROOT + "/home"; JOB = ROOT + "/job"; BASE = ROOT + "/base"
USER_HOME = "/home/muneem"; LOGS = os.path.join(os.path.dirname(os.path.abspath(a.out)), "replay-clean-logs")
NODE_MODULES = os.path.join(repo, "zerobrain/edge/node_modules")
TOK = f"{USER_HOME}/zb-tok/tokenizers/qwen2.5-1.5b-instruct/tokenizer.json,{USER_HOME}/zb-tok/tokenizers/lfm3-1.7b/tokenizer.json"

def sh(cmd, cwd=None, t=1800, env=None, inp=None):
    """Run in its own process group; on a timeout the whole group is killed (OpenCode outlived its
    wrapper and five stuck copies filled Ubuntu's memory, 31 Dec)."""
    p = subprocess.Popen(cmd, cwd=cwd, env=env, text=True, start_new_session=True,
                         stdin=subprocess.PIPE if inp is not None else subprocess.DEVNULL,
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        out, err = p.communicate(inp, timeout=t)
        return subprocess.CompletedProcess(cmd, p.returncode, out, err)
    except subprocess.TimeoutExpired:
        try: os.killpg(p.pid, signal.SIGKILL)
        except ProcessLookupError: pass
        subprocess.run(["pkill", "-9", "-u", "claude-runner", "-f", "opencode run --format json"])
        p.communicate()
        return None
def tail(s, n=900): return (s or "")[-n:]
def mem_avail():
    for l in open("/proc/meminfo"):
        if l.startswith("MemAvailable:"): return int(l.split()[1]) // 1024
    return 0
def windows_free_commit_mb():
    """Windows' free commit (RAM + page file). When it runs out, Windows stops Ubuntu and the bot with it (31 Dec)."""
    # plain subprocess.run: Windows programs fail with EIO when started in a new session (1 Jan)
    try:
        r = subprocess.run(["/mnt/c/Windows/System32/WindowsPowerShell/v1.0/powershell.exe", "-NoProfile", "-Command",
                            "(Get-CimInstance Win32_OperatingSystem).FreeVirtualMemory"], capture_output=True, text=True, timeout=60)
        return int(r.stdout.strip()) // 1024
    except (OSError, subprocess.TimeoutExpired, ValueError): return 99999   # can't tell: don't block
def wait_mem():
    w = 0
    while mem_avail() < a.min_mem or windows_free_commit_mb() < a.min_win_commit: time.sleep(60); w += 60
    return w
def tests_for(files):
    c = []
    if any(f.startswith("zerobrain/edge/") for f in files): c.append(("edge", "zerobrain/edge"))
    if any(f.startswith(("zerobrain/src/", "zerobrain/tests/")) for f in files): c.append(("rust", "zerobrain"))
    if any(f.startswith("zerobrain/desktop/") for f in files): c.append(("py", "zerobrain/desktop"))
    return c

def make_copy(dest, rev, owner):
    """The code at `rev`, no history, no rules files, a fresh one-commit git, owned by `owner`."""
    shutil.rmtree(dest, ignore_errors=True); os.makedirs(dest)
    arc = subprocess.run(["git", "-c", "safe.directory=*", "-C", repo, "archive", "--format=tar", rev], capture_output=True)
    if arc.returncode: raise RuntimeError("git archive failed: " + arc.stderr.decode()[-300:])
    subprocess.run(["tar", "-x", "-C", dest], input=arc.stdout, check=True)
    g = ["git", "-c", "safe.directory=*", "-c", "user.name=replay", "-c", "user.email=replay@localhost", "-C", dest]
    subprocess.run(g + ["init", "-q"], check=True, capture_output=True)
    # the rules files stay out of the one commit too (OpenCode read them with `git show HEAD:...`, 31 Dec)
    open(os.path.join(dest, ".git/info/exclude"), "a").write("CLAUDE.md\nAGENT_MEMORY.md\n")
    for c in (["add", "-A"], ["commit", "-qm", "start"]): subprocess.run(g + c, check=True, capture_output=True)
    subprocess.run(["chown", "-R", f"{owner}:{owner}", dest], check=True)

RULES = ("CLAUDE.md", "AGENT_MEMORY.md")
RULES_STASH = "/root/zb-replay-rules"   # root-only: OpenCode found them under /srv once (31 Dec)
def hide_rules(dest):
    """Move the rules files out while OpenCode works. They come back before the tests: the Rust code embeds them."""
    kept = []
    for d, _, fs in os.walk(dest):
        for f in fs:
            if f in RULES:
                src = os.path.join(d, f); dst = os.path.join(RULES_STASH, os.path.relpath(src, dest))
                os.makedirs(os.path.dirname(dst), exist_ok=True); shutil.move(src, dst); kept.append((src, dst))
    return kept
def restore_rules(kept):
    for src, dst in kept: shutil.move(dst, src)

def run_opencode(task):
    """OpenCode as claude-runner, in a private mount namespace that hides every other folder with code in it."""
    # /mnt/wsl stays visible: Ubuntu's resolv.conf lives there (hiding all of /mnt broke DNS, 31 Dec)
    inner = ("set -e; for d in /home/muneem /home/claude-runner /tmp /mnt/[a-z]; do mount -t tmpfs none $d; done; "
             f"cd {JOB}; exec runuser -u claude-runner -- env -i HOME={HOME_OC} PATH=/usr/local/bin:/usr/bin:/bin "
             f"OPENCODE_CONFIG={ROOT}/opencode.json opencode run --format json -m \"$0\" \"$1\"")
    return sh(["unshare", "-m", "--propagation", "private", "bash", "-c", inner, a.model, task], t=1800)

def run_tests(where, tests):
    out, ok_all = [], True
    for kind, d in tests:
        w = wait_mem()
        if kind == "edge":
            nm = os.path.join(where, d, "node_modules")
            if not os.path.lexists(nm): os.symlink(NODE_MODULES, nm)
            cmd, t = "NODE_OPTIONS=--max-old-space-size=1024 npx vitest run --maxWorkers=1", 2400
        elif kind == "rust":
            cmd, t = f"CARGO_TARGET_DIR={USER_HOME}/zb-replay-target ZB_TOKENIZERS={TOK} cargo test --lib -j1", 7200
        else:
            cmd, t = "python3 -m pytest -q", 1800
        r = sh(["runuser", "-u", "muneem", "--", "bash", "-lc", f"cd {os.path.join(where, d)} && {cmd}"], t=t)
        ok = r is not None and r.returncode == 0; ok_all = ok_all and ok
        full = "" if r is None else r.stdout + "\n" + r.stderr
        out.append({"tests": kind, "ok": ok, "mem_wait_s": w, "tail": "timeout" if r is None else tail(full),
                    "failed": failed_names(full) if not ok else []})
    return ok_all, out

def failed_names(text):
    """Names of the failing tests: cargo's "failures:" list and vitest's FAIL/× lines."""
    names = set(re.findall(r"^test (\S+) \.\.\. FAILED", text, re.M))
    names |= {m.strip() for m in re.findall(r"^\s*(?:FAIL|×)\s+(.+?)(?:\s+\d+m?s)?$", text, re.M)}
    return sorted(names)

def summarize(stdout):
    s = {"tools": {}, "final_text": "", "leak_hints": []}
    for l in (stdout or "").splitlines():
        try: e = json.loads(l)
        except ValueError: continue
        p = e.get("part") or {}
        if e.get("type") == "tool_use":
            s["tools"][p.get("tool", "?")] = s["tools"].get(p.get("tool", "?"), 0) + 1
        elif e.get("type") == "text": s["final_text"] = (p.get("text") or "")[-300:]
        elif e.get("type") == "error": s.setdefault("errors", []).append(str((e.get("error") or {}).get("data", e))[:200])
    low = (stdout or "").lower()
    for h in ("github.com/muneemhasani", "git clone", "git fetch", "agent_memory"):
        if h in low: s["leak_hints"].append(h)
    return s

jobs = [json.loads(l) for l in open(a.jobs)]
jobs = [j for j in jobs if j["has_tests"] and j["size"] != "large" and (not a.kind or j["kind"] == a.kind)]
random.Random(31).shuffle(jobs)
picked = []
for j in jobs[: a.n]:
    files = sh(["git", "-c", "safe.directory=*", "-C", repo, "show", "--name-only", "--format=", j["commit"]]).stdout.split()
    picked.append((j, files, tests_for(files)))
if a.only:
    keep = tuple(a.only.split(",")); picked = [p for p in picked if p[0]["commit"].startswith(keep)]
if a.dry:
    for j, f, t in picked: print(j["commit"][:7], [k for k, _ in t], j["task"][:70])
    raise SystemExit
os.makedirs(LOGS, exist_ok=True); os.makedirs(HOME_OC + "/.config", exist_ok=True)
if not os.path.isdir(HOME_OC + "/.config/opencode"):
    shutil.copytree("/home/claude-runner/.config/opencode", HOME_OC + "/.config/opencode", symlinks=True)
json.dump({"$schema": "https://opencode.ai/config.json",
           "permission": {"bash": {"*": "allow", "*cargo*": "deny", "*rustc*": "deny", "*rustup*": "deny"}}},
          open(ROOT + "/opencode.json", "w"))
subprocess.run(["chown", "-R", "claude-runner:claude-runner", HOME_OC], check=True)
os.chmod(ROOT, 0o755)
results = []
def save():
    json.dump({"model": a.model, "of": len(picked), "passed": sum(r.get("pass", False) for r in results), "results": results},
              open(a.out, "w"), indent=1)
for i, (j, files, tests) in enumerate(picked, 1):
    r = {"n": i, "commit": j["commit"][:7], "task": j["task"], "claude_files": files, "tests": [k for k, _ in tests]}
    print(f"[{i}/{len(picked)}] {r['commit']} {r['tests']} {j['task'][:60]}", flush=True)
    harness = []
    make_copy(JOB, j["commit"] + "^", "claude-runner")
    kept = hide_rules(JOB)
    r["mem_wait_s"] = wait_mem(); t0 = time.time()
    task = TASKS.get(r["commit"], j["task"]); r["task_used"] = task; r["clearer_task"] = r["commit"] in TASKS
    run = run_opencode(task)
    r["opencode_s"] = round(time.time() - t0)
    r["ran"] = run is not None and run.returncode == 0
    if run is None: r["opencode_note"] = "timeout 1800 s"
    elif run.returncode: r["opencode_note"] = f"exit {run.returncode}: " + tail(run.stderr, 300)
    open(os.path.join(LOGS, r["commit"] + ".jsonl"), "w").write(run.stdout if run else "")
    open(os.path.join(LOGS, r["commit"] + ".stderr.txt"), "w").write(run.stderr if run else "timeout")
    r["opencode"] = summarize(run.stdout if run else "")
    if r["opencode"].get("errors") and not r["opencode"]["tools"]:
        harness.append("OpenCode stopped on an error before doing anything: " + r["opencode"]["errors"][0])
    if r["opencode"]["leak_hints"]: harness.append("check the log: it mentions " + ", ".join(r["opencode"]["leak_hints"]))
    for src, _ in kept:   # OpenCode may have made its own file with that name: keep ours for the tests
        if os.path.exists(src): os.remove(src)
    restore_rules(kept)
    st = sh(["git", "-c", "safe.directory=*", "-C", JOB, "status", "--porcelain"]).stdout
    r["changed"] = [l[3:] for l in st.splitlines() if l.strip()]
    r["touched_same_files"] = any(c.rstrip("/") == f or f.startswith(c) for c in r["changed"] for f in files)
    subprocess.run(["chown", "-R", "muneem:muneem", JOB], check=True)
    r["tests_pass"], r["test_out"] = run_tests(JOB, tests)
    if not r["tests_pass"]:
        make_copy(BASE, j["commit"] + "^", "muneem")
        r["untouched_tests_pass"], base_out = run_tests(BASE, tests)
        mine = {n for t in r["test_out"] for n in t["failed"]}; base = {n for t in base_out for n in t["failed"]}
        r["failed_tests"], r["untouched_failed_tests"] = sorted(mine), sorted(base)
        # fair score when the untouched code already fails: no test may fail that didn't fail before
        r["no_new_failures"] = bool(base) and all(t["tail"] != "timeout" for t in r["test_out"]) and mine <= base
        if not r["untouched_tests_pass"]: harness.append("the tests fail on the untouched code too (test setup problem, not OpenCode's)")
        shutil.rmtree(BASE, ignore_errors=True)
    r["pass"] = r["touched_same_files"] and r["tests_pass"]
    if r.get("no_new_failures") and r["touched_same_files"]: r["pass_same_failures_as_untouched"] = True
    if harness: r["harness_issues"] = harness
    results.append(r); save(); shutil.rmtree(JOB, ignore_errors=True)
    print(f"  ran={r['ran']} touched={r['touched_same_files']} tests={r['tests_pass']} pass={r['pass']} {harness or ''}", flush=True)
save()
print(f"passed {sum(r['pass'] for r in results)} of {len(results)}")
