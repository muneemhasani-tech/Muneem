"""Turn Claude-written commits on ZeroBrain into replay jobs (task = commit subject, answer = Claude's diff).
Usage: python3 -I mine_commits.py <repo> <ref> > jobs.jsonl"""
import json, re, subprocess, sys
repo, ref = sys.argv[1], sys.argv[2]
def git(*a): return subprocess.run(["git", "-C", repo, *a], capture_output=True, text=True).stdout
KINDS = [("land", r"dlrms|rajuk|khatian|dag|plot|land|mouza"), ("design", r"design|carousel|static|look|wallpaper|photo|resvg"),
         ("social", r"post|instagram|tiktok|youtube|whatsapp|threads|facebook|queue"), ("learning", r"lesson|learn|teach|syllabus|eval"),
         ("menu", r"menu|button|tap|keyboard"), ("engines", r"engine|model|gemini|glm|groq|opencode|llm|router"),
         ("deploy", r"deploy|rollout|go-live|golive|wrangler|build"), ("property", r"property|emi|yield|stamp|cost|rent|visit|invest"),
         ("docs", r"^docs|plain words|readme")]
for line in git("log", ref, "--no-merges", "--format=%H%x1f%ae%x1f%s", "--", "zerobrain").splitlines():
    h, ae, subj = line.split("\x1f")
    if ae != "noreply@anthropic.com" and "Claude" not in git("log", "-1", "--format=%B", h): continue
    stat = git("show", "--numstat", "--format=", h)
    files, added, removed = [], 0, 0
    for s in stat.splitlines():
        p = s.split("\t")
        if len(p) == 3 and p[0].isdigit():
            added += int(p[0]); removed += int(p[1]); files.append(p[2])
    if not files: continue
    low = subj.lower()
    kind = next((k for k, rx in KINDS if re.search(rx, low)), "other")
    tests = [f for f in files if "/test" in f or f.endswith(".test.ts") or "/tests/" in f]
    size = "small" if added + removed < 80 else "medium" if added + removed < 400 else "large"
    print(json.dumps({"commit": h[:7], "task": subj, "kind": kind, "files": len(files), "lines": added + removed,
                      "size": size, "has_tests": bool(tests), "langs": sorted({f.rsplit('.', 1)[-1] for f in files if '.' in f})}))
