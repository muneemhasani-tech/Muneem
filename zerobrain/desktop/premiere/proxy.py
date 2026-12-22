"""Record Claude's Premiere edits live (a backup to the logs traces.py reads).

On the Mac, point Claude Desktop's premiere-pro entry (~/Library/Application Support/Claude/
claude_desktop_config.json) at this file instead of the server:
    "command": "python3", "args": ["-m", "premiere.proxy"], "cwd": "<the desktop folder>"
It starts the real server, passes every message through unchanged, and appends each tools/call with its
result to traces/live-YYYYMMDD.jsonl. Nothing is sent anywhere else.
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import threading
from datetime import datetime

from .mcp_client import DEFAULT_COMMAND, default_env

HERE = os.path.dirname(os.path.abspath(__file__))


def log_path(base: str = "") -> str:
    base = base or os.path.join(HERE, "traces")
    os.makedirs(base, exist_ok=True)
    return os.path.join(base, f"live-{datetime.now():%Y%m%d}.jsonl")


class Recorder:
    def __init__(self, path: str):
        self.path = path
        self.pending: dict = {}
        self.lock = threading.Lock()

    def request(self, msg: dict) -> None:
        if msg.get("method") == "tools/call" and "id" in msg:
            p = msg.get("params") or {}
            self.pending[msg["id"]] = {"tool": p.get("name"), "args": p.get("arguments") or {},
                                       "at": datetime.now().isoformat(timespec="seconds")}

    def reply(self, msg: dict) -> None:
        call = self.pending.pop(msg.get("id"), None)
        if not call:
            return
        res = msg.get("result") or {}
        value = res.get("structuredContent")
        if value is None:
            text = "\n".join(c.get("text", "") for c in res.get("content", []) if c.get("type") == "text")
            try:
                value = json.loads(text)
            except (json.JSONDecodeError, ValueError):
                value = text
        call.update(result=value, ok=("error" not in msg and not res.get("isError")))
        with self.lock, open(self.path, "a", encoding="utf-8") as f:
            f.write(json.dumps(call) + "\n")


def _pump(src, dst, on_msg) -> None:
    for line in src:
        dst.write(line)
        dst.flush()
        s = line.strip()
        if s.startswith("{"):
            try:
                on_msg(json.loads(s))
            except (json.JSONDecodeError, ValueError, TypeError):
                pass


def main(argv=None) -> int:
    rec = Recorder(log_path())
    child = subprocess.Popen((argv or sys.argv[1:]) or DEFAULT_COMMAND, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                             env=default_env(), text=True, encoding="utf-8", bufsize=1)
    t = threading.Thread(target=_pump, args=(child.stdout, sys.stdout, rec.reply), daemon=True)
    t.start()
    try:
        _pump(sys.stdin, child.stdin, rec.request)
    finally:
        child.stdin.close()
        child.wait()
        t.join(timeout=2)
    return child.returncode or 0


def live_trace(path: str) -> dict:
    """A day's live log -> one trace in the same shape as traces.from_claude_code_jsonl."""
    calls = []
    with open(path, encoding="utf-8") as f:
        for line in f:
            try:
                calls.append(json.loads(line))
            except json.JSONDecodeError:
                continue
    return {"id": os.path.basename(path).removesuffix(".jsonl"), "source": path,
            "started": calls[0]["at"] if calls else None, "calls": calls}


if __name__ == "__main__":
    sys.exit(main())
