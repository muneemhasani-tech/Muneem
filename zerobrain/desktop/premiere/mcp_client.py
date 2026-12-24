"""A small MCP client over stdio (JSON-RPC 2.0, one JSON object per line).

It starts the same `premiere-pro-mcp` server that Claude Desktop and Claude Code use, so ZeroBrain drives
Premiere through the same tools, with no model in the loop.
"""
from __future__ import annotations

import json
import os
import queue
import subprocess
import sys
import threading
from typing import Any, Optional

PROTOCOL_VERSION = "2025-06-18"
# The same server entry Claude uses. Video editing runs on the Mac, where npm puts it on the PATH.
DEFAULT_COMMAND = ["cmd", "/c", "premiere-pro-mcp"] if sys.platform == "win32" else ["premiere-pro-mcp"]


class McpError(RuntimeError):
    pass


def default_env() -> dict:
    env = dict(os.environ)
    if sys.platform == "win32":
        # Windows only: the private bridge folder made on 1 Dec, so the server trusts it
        env.setdefault("PREMIERE_TEMP_DIR", os.path.join(os.path.expanduser("~"), ".premiere-mcp-bridge"))
    elif sys.platform == "darwin":
        # launchd starts programs with a bare PATH; npm's global bin is usually in one of these
        extra = ["/opt/homebrew/bin", "/usr/local/bin", os.path.expanduser("~/.npm-global/bin")]
        env["PATH"] = os.pathsep.join([env.get("PATH", "")] + [x for x in extra if x not in env.get("PATH", "")])
    return env


class McpClient:
    def __init__(self, command: Optional[list] = None, env: Optional[dict] = None, timeout: float = 120.0):
        self.command = command or DEFAULT_COMMAND
        self.env = env if env is not None else default_env()
        self.timeout = timeout
        self.proc: Optional[subprocess.Popen] = None
        self._id = 0
        self._lock = threading.Lock()
        self.server_info: dict = {}
        self._replies: queue.Queue = queue.Queue()

    # -- lifecycle -----------------------------------------------------------------------------------------
    def start(self) -> "McpClient":
        self.proc = subprocess.Popen(self.command, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL, env=self.env, text=True, encoding="utf-8", bufsize=1)
        threading.Thread(target=self._reader, daemon=True).start()
        res = self._request("initialize", {"protocolVersion": PROTOCOL_VERSION, "capabilities": {},
                                           "clientInfo": {"name": "zerobrain-video", "version": "1.0"}})
        self.server_info = res.get("serverInfo", {})
        self._notify("notifications/initialized", {})
        return self

    def close(self) -> None:
        if self.proc and self.proc.poll() is None:
            try:
                self.proc.stdin.close()
                self.proc.wait(timeout=5)
            except Exception:
                self.proc.kill()
        self.proc = None

    def __enter__(self):
        return self.start()

    def __exit__(self, *exc):
        self.close()

    # -- protocol ------------------------------------------------------------------------------------------
    def _send(self, msg: dict) -> None:
        if not self.proc or self.proc.poll() is not None:
            raise McpError("the Premiere MCP server is not running")
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()

    def _notify(self, method: str, params: dict) -> None:
        self._send({"jsonrpc": "2.0", "method": method, "params": params})

    def _reader(self) -> None:
        for line in self.proc.stdout:
            line = line.strip()
            if not line.startswith("{"):
                continue
            try:
                msg = json.loads(line)
            except json.JSONDecodeError:
                continue
            if "id" in msg and ("result" in msg or "error" in msg):
                self._replies.put(msg)
        self._replies.put({"id": None, "error": {"message": "the Premiere MCP server closed"}})

    def _request(self, method: str, params: dict) -> dict:
        with self._lock:
            self._id += 1
            rid = self._id
            self._send({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
            while True:
                try:
                    msg = self._replies.get(timeout=self.timeout)
                except queue.Empty:
                    raise McpError(f"{method} took longer than {self.timeout:.0f}s")
                if msg.get("id") is None and "error" in msg:
                    raise McpError(msg["error"]["message"])
                if msg.get("id") == rid:
                    break
            if "error" in msg:
                raise McpError(msg["error"].get("message", "unknown error"))
            return msg.get("result", {})

    def list_tools(self) -> list:
        tools, cursor = [], None
        while True:
            res = self._request("tools/list", {"cursor": cursor} if cursor else {})
            tools += res.get("tools", [])
            cursor = res.get("nextCursor")
            if not cursor:
                return tools

    def call(self, name: str, args: Optional[dict] = None) -> Any:
        """Call a tool and return its result: parsed JSON when the tool answers with JSON text."""
        res = self._request("tools/call", {"name": name, "arguments": args or {}})
        payload = res.get("structuredContent")
        if payload is None:
            texts = [c.get("text", "") for c in res.get("content", []) if c.get("type") == "text"]
            joined = "\n".join(texts)
            try:
                payload = json.loads(joined)
            except (json.JSONDecodeError, ValueError):
                payload = joined
        if res.get("isError"):
            raise McpError(f"{name}: {payload if isinstance(payload, str) else json.dumps(payload)[:400]}")
        return payload
