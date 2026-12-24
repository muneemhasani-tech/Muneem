"""Pull Claude's Premiere edits out of its own logs, as traces ZeroBrain can learn from.

Three sources, same output (the Adobe work happens on the Mac):
  * Claude Code keeps every session as JSONL under ~/.claude/projects/. Each Premiere tool call there has
    its arguments and the result Premiere gave back.
  * Claude Desktop logs each MCP server's messages in ~/Library/Logs/Claude/mcp-server-<name>.log on a Mac
    (%APPDATA%/Claude/logs on Windows): "Message from client: {...}" and "Message from server: {...}".
  * proxy.py records the same thing live, if those logs are ever turned off or rotated away.

A trace is {"id", "source", "started", "calls": [{"tool", "args", "result", "ok", "at"}]}.
"""
from __future__ import annotations

import glob
import hashlib
import json
import os
from typing import Iterable, Optional

PREFIXES = ("mcp__premiere-pro__", "mcp__premiere_pro__", "mcp__premiere__")


def premiere_tool(name: str) -> Optional[str]:
    """'mcp__premiere-pro__get_active_sequence' -> 'get_active_sequence'; None for other tools."""
    for p in PREFIXES:
        if name.startswith(p):
            return name[len(p):]
    if name.startswith("mcp__") and "premiere" in name.split("__")[1].lower():
        return name.split("__", 2)[2]
    return None


def _result_value(content) -> object:
    """A tool_result's content as the value the tool returned (JSON when it is JSON)."""
    if isinstance(content, list):
        text = "\n".join(c.get("text", "") for c in content if isinstance(c, dict) and c.get("type") == "text")
    else:
        text = content if isinstance(content, str) else json.dumps(content)
    try:
        return json.loads(text)
    except (json.JSONDecodeError, TypeError, ValueError):
        return text


def from_claude_code_jsonl(lines: Iterable[str], source: str = "") -> Optional[dict]:
    """One Claude Code session log -> one trace, or None when it made no Premiere calls."""
    pending: dict = {}
    calls: list = []
    started = None
    for raw in lines:
        raw = raw.strip()
        if not raw:
            continue
        try:
            ev = json.loads(raw)
        except json.JSONDecodeError:
            continue
        at = ev.get("timestamp")
        started = started or at
        msg = ev.get("message") or {}
        content = msg.get("content")
        if not isinstance(content, list):
            continue
        for block in content:
            if not isinstance(block, dict):
                continue
            if block.get("type") == "tool_use":
                tool = premiere_tool(block.get("name", ""))
                if tool:
                    call = {"tool": tool, "args": block.get("input") or {}, "result": None, "ok": None, "at": at}
                    pending[block.get("id")] = call
                    calls.append(call)
            elif block.get("type") == "tool_result" and block.get("tool_use_id") in pending:
                call = pending.pop(block["tool_use_id"])
                call["result"] = _result_value(block.get("content"))
                call["ok"] = not block.get("is_error", False)
    if not calls:
        return None
    tid = hashlib.sha256((source + (started or "")).encode()).hexdigest()[:12]
    return {"id": tid, "source": source, "started": started, "calls": calls}


def from_desktop_log(lines: Iterable[str], source: str = "") -> Optional[dict]:
    """A Claude Desktop MCP server log -> one trace of its tools/call requests and replies."""
    pending: dict = {}
    calls: list = []
    started = None
    for raw in lines:
        for marker, side in (("Message from client: ", "client"), ("Message from server: ", "server")):
            i = raw.find(marker)
            if i < 0:
                continue
            try:
                msg, _ = json.JSONDecoder().raw_decode(raw[i + len(marker):].strip())
            except (json.JSONDecodeError, ValueError):
                break
            at = raw[:i].split(" ", 1)[0] or None
            if side == "client" and msg.get("method") == "tools/call" and "id" in msg:
                p = msg.get("params") or {}
                call = {"tool": p.get("name"), "args": p.get("arguments") or {}, "result": None, "ok": None, "at": at}
                pending[msg["id"]] = call
                calls.append(call)
                started = started or at
            elif side == "server" and msg.get("id") in pending:
                call = pending.pop(msg["id"])
                res = msg.get("result") or {}
                value = res.get("structuredContent")
                if value is None:
                    value = _result_value(res.get("content", []))
                call["result"] = value
                call["ok"] = "error" not in msg and not res.get("isError")
            break
    for c in calls:
        if c["ok"] is None:
            c["ok"] = False  # no reply in the log: treat as failed
    if not calls:
        return None
    tid = hashlib.sha256((source + (started or "")).encode()).hexdigest()[:12]
    return {"id": tid, "source": source, "started": started, "calls": calls}


def desktop_logs(home: Optional[str] = None) -> list:
    home = home or os.path.expanduser("~")
    dirs = [os.path.join(home, "Library", "Logs", "Claude"), os.path.join(home, "AppData", "Roaming", "Claude", "logs")]
    out = []
    for d in dirs:
        out += glob.glob(os.path.join(d, "mcp-server-*premiere*.log*")) + glob.glob(os.path.join(d, "mcp-server-*Premiere*.log*"))
    return sorted(set(out))


def claude_code_logs(home: Optional[str] = None) -> list:
    home = home or os.path.expanduser("~")
    return sorted(glob.glob(os.path.join(home, ".claude", "projects", "**", "*.jsonl"), recursive=True))


def import_all(out_dir: str, home: Optional[str] = None) -> list:
    """Scan every Claude Code log and save one trace per session that edited in Premiere."""
    os.makedirs(out_dir, exist_ok=True)
    saved = []
    sources = [(p, from_claude_code_jsonl) for p in claude_code_logs(home)] + [(p, from_desktop_log) for p in desktop_logs(home)]
    for path, reader in sources:
        with open(path, encoding="utf-8", errors="replace") as f:
            trace = reader(f, source=path)
        if trace:
            dest = os.path.join(out_dir, f"trace-{trace['id']}.json")
            with open(dest, "w", encoding="utf-8") as f:
                json.dump(trace, f, indent=1)
            saved.append(dest)
    return saved


def load(path: str) -> dict:
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def summary(trace: dict) -> str:
    calls = trace["calls"]
    tools = {}
    for c in calls:
        tools[c["tool"]] = tools.get(c["tool"], 0) + 1
    top = ", ".join(f"{t} x{n}" for t, n in sorted(tools.items(), key=lambda x: -x[1])[:6])
    failed = sum(1 for c in calls if c["ok"] is False)
    return f"{trace['id']}: {len(calls)} Premiere calls ({failed} failed), started {trace.get('started')}: {top}"
