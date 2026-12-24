"""The Mac's video worker: takes /edit jobs from ZeroBrain's cloud, runs them here, sends the answer back.

    ZB_EDGE_URL=https://<your worker>.workers.dev ZB_VIDEO_KEY=<key> python3 -m premiere.worker

Runs on the Mac only (Premiere and its MCP server are there). No AI model is called: every job is one of the
fixed commands in cli.py. It also practises the video lessons once a night (ZB_VIDEO_PRACTICE_AT, default
22:30 local time) when nothing else is waiting. deploy/mac/install-video-worker.sh keeps it running.
"""
from __future__ import annotations

import io
import json
import os
import sys
import time
import urllib.request
from contextlib import redirect_stdout
from datetime import datetime
from typing import Callable, Optional

from . import cli, teach

ALLOWED = {"status", "doctor", "import-traces", "run", "practice"}
IDLE_SECONDS = 20


def allowed(args: list) -> bool:
    """Only the fixed commands, with --json first and no other flags but run's --plan."""
    if not isinstance(args, list) or len(args) < 2 or args[0] != "--json" or args[1] not in ALLOWED:
        return False
    if not all(isinstance(a, str) and len(a) <= 200 for a in args):
        return False
    rest = args[2:]
    flags = [a for a in rest if a.startswith("--")]
    if args[1] == "run":
        return len(rest) in (2, 3) and flags in ([], ["--plan"]) and (len(rest) == 2 or rest[-1] == "--plan")
    if args[1] == "practice":
        return len(rest) == 1 and not flags
    return not rest


def run_cli(args: list) -> tuple:
    buf = io.StringIO()
    try:
        with redirect_stdout(buf):
            code = cli.main(args)
        return code == 0, buf.getvalue()
    except SystemExit as e:
        return False, buf.getvalue() + str(e)
    except Exception as e:  # Premiere closed, MCP server missing...
        return False, f"{type(e).__name__}: {e}"


def _last_json(out: str) -> Optional[dict]:
    for line in reversed(out.strip().splitlines()):
        if line.strip().startswith("{"):
            try:
                return json.loads(line)
            except json.JSONDecodeError:
                return None
    return None


def summarize(args: list, ok: bool, out: str) -> str:
    """The job's answer as a Telegram message."""
    v = _last_json(out)
    sub = args[1] if len(args) > 1 else ""
    if not ok or v is None:
        detail = out.strip().splitlines()[-1] if out.strip() else "no details"
        return f"🎬 The Mac couldn't finish that: {detail[:300]}"
    if sub == "status":
        lines = ["🎬 Video lessons (pass mark 90):"]
        for l in v.get("lessons", []):
            st = l.get("state", "")
            mark = "✅" if st == "passed" else "⏳" if st.startswith("waiting") else "🔁"
            lines.append(f"{mark} {l.get('lesson')}: {l.get('title')}: {st}")
        return "\n".join(lines)
    if sub == "doctor":
        return f"🎬 Premiere on the Mac: {v.get('tools', '?')} tools. Project open: {v.get('project') or 'none'}."
    if sub == "import-traces":
        return f"🎬 Found {v.get('traces', 0)} of Claude's Premiere sessions on the Mac. Next: distill one into a recipe."
    if sub == "run":
        seq = args[3] if len(args) > 3 else "the sequence"
        if v.get("plan_only"):
            return f"🎬 Planned on a copy of {seq}: {v.get('steps')} step(s), no edits made."
        return (f"🎬 Edited a copy of {seq} in {v.get('seconds')}s: {v.get('steps')} step(s), now {v.get('length')}s long. "
                f"Your original sequence is untouched.")
    if sub == "practice":
        done = [r for r in v.get("results", []) if not r.get("skipped")]
        if not done:
            return "🎬 No lesson is ready to practise yet: each needs a recipe and Claude's finished edit. /edit status shows what's missing."
        return "🎬 Practice done:\n" + "\n".join(
            f"{'✅' if r.get('passed') else '🔁'} {r['lesson']}: {r.get('summary', '')}" for r in done)
    return "🎬 Done."


class Edge:
    def __init__(self, base: str, key: str, opener: Callable = urllib.request.urlopen):
        self.base, self.key, self.opener = base.rstrip("/"), key, opener

    def post(self, path: str, body: dict) -> dict:
        req = urllib.request.Request(self.base + path, data=json.dumps(body).encode(), method="POST",
                                     headers={"content-type": "application/json", "x-video-key": self.key,
                                              "user-agent": "zerobrain-video-worker"})
        with self.opener(req, timeout=30) as r:
            return json.loads(r.read().decode() or "{}")

    def next_job(self) -> Optional[dict]:
        return self.post("/video/next", {}).get("job")

    def done(self, jid: int, ok: bool, text: str) -> None:
        self.post("/video/done", {"id": jid, "ok": ok, "text": text})


def handle(edge: Edge, job: dict, runner: Callable = run_cli) -> str:
    args = job.get("args")
    if not allowed(args):
        text, ok = "🎬 The Mac refused that job: it isn't one of the /edit commands.", False
    else:
        ok, out = runner(args)
        text = summarize(args, ok, out)
    edge.done(job["id"], ok, text)
    return text


def practice_due(now: datetime, at: str, last_day: Optional[str]) -> bool:
    hh, mm = (int(x) for x in at.split(":"))
    return now.strftime("%Y-%m-%d") != last_day and (now.hour, now.minute) >= (hh, mm)


def loop(edge: Edge, once: bool = False, runner: Callable = run_cli, clock: Callable = datetime.now,
         sleep: Callable = time.sleep, practice_at: str = "22:30") -> None:
    state_file = teach.path("worker-state.json")
    last_day = teach._read(state_file, {}).get("practised")
    while True:
        try:
            job = edge.next_job()
        except Exception as e:  # offline: try again later
            print(f"{datetime.now():%H:%M} cloud unreachable: {e}", file=sys.stderr)
            job = None
            if once:
                return
            sleep(60)
            continue
        if job:
            print(f"{datetime.now():%H:%M} job #{job['id']}: {job.get('label')}")
            handle(edge, job, runner)
        elif practice_due(clock(), practice_at, last_day):
            last_day = clock().strftime("%Y-%m-%d")
            teach._write(state_file, {"practised": last_day})
            ok, out = runner(["--json", "practice", "all"])
            v = _last_json(out) or {}
            if any(not r.get("skipped") for r in v.get("results", [])):
                print(summarize(["--json", "practice", "all"], ok, out))
        if once:
            return
        if not job:
            sleep(IDLE_SECONDS)


def main() -> int:
    base, key = os.environ.get("ZB_EDGE_URL", ""), os.environ.get("ZB_VIDEO_KEY", "")
    if not base.startswith("https://") or len(key) < 16:
        print("Set ZB_EDGE_URL (https://...) and ZB_VIDEO_KEY (the same VIDEO_KEY the cloud has).", file=sys.stderr)
        return 2
    print(f"ZeroBrain video worker on {sys.platform}, asking {base} for jobs.")
    loop(Edge(base, key), practice_at=os.environ.get("ZB_VIDEO_PRACTICE_AT", "22:30"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
