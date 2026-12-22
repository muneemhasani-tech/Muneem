"""Play a recipe against Premiere, always on a copy of the sequence, never on the original.

1. duplicate the sequence you name and make the copy active
2. run each step, filling ${...} from inputs, knobs and earlier results
3. read the finished copy back as a snapshot, for score.py

Every call is logged, so a ZeroBrain run is itself a trace that can be compared with Claude's.
"""
from __future__ import annotations

import time
from datetime import datetime
from typing import Any, Optional

from . import recipe as rc


class StepFailed(RuntimeError):
    def __init__(self, step: dict, error: str, log: list):
        super().__init__(f"step {step['id']} ({step['tool']}) failed: {error}")
        self.step, self.error, self.log = step, error, log


def _seq_id(res: Any) -> Optional[str]:
    if isinstance(res, dict):
        for k in ("id", "sequenceId", "sequence_id", "sequenceID"):
            if res.get(k):
                return str(res[k])
        for k in ("sequence", "result", "data", "copy"):
            if isinstance(res.get(k), dict):
                got = _seq_id(res[k])
                if got:
                    return got
    return None


def snapshot(client, sequence_id: str, max_pages: int = 40) -> list:
    pages, offset = [], None
    for _ in range(max_pages):
        args = {"sequence_id": sequence_id, "track_type": "both"}
        if offset is not None:
            args["offset"] = offset
        page = client.call("get_sequence_structure", args)
        pages.append(page)
        nxt = (page.get("pagination") or {}).get("nextOffset") if isinstance(page, dict) else None
        if nxt is None or nxt == offset:
            break
        offset = nxt
    return pages


def run(client, recipe: dict, sequence: str, inputs: Optional[dict] = None, knobs: Optional[dict] = None,
        plan_only: bool = False, on_step=None) -> dict:
    bad = rc.problems(recipe)
    if bad:
        raise ValueError("the recipe has problems: " + "; ".join(bad))
    log: list = []
    started = time.time()
    copy = client.call("duplicate_sequence", {"sequence_id": sequence})
    copy_id = _seq_id(copy)
    if not copy_id:
        raise RuntimeError("Premiere made no copy of the sequence, so nothing was changed")
    client.call("set_active_sequence", {"sequence_id": copy_id})
    log.append({"tool": "duplicate_sequence", "args": {"sequence_id": sequence}, "result": copy, "ok": True})
    scope: dict = {"inputs": {**recipe.get("inputs", {}), **(inputs or {})},
                   "knobs": {**rc.knob_values(recipe), **(knobs or {})}}
    for k in list(scope["inputs"]):
        if k == "sequence" or k.startswith("sequence_"):
            scope["inputs"][k] = copy_id  # every step that names a sequence works on the copy
    for step in recipe["steps"]:
        if plan_only and step["kind"] == "edit":
            break
        try:
            args = rc.fill(step["args"], scope)
        except KeyError as e:
            raise StepFailed(step, f"a value it needs is missing: {e}", log)
        try:
            res = client.call(step["tool"], args)
        except Exception as e:  # McpError or a closed server
            log.append({"tool": step["tool"], "args": args, "result": str(e), "ok": False,
                        "at": datetime.now().isoformat(timespec="seconds")})
            raise StepFailed(step, str(e), log)
        scope[step["id"]] = {"result": res}
        log.append({"tool": step["tool"], "args": args, "result": res, "ok": True,
                    "at": datetime.now().isoformat(timespec="seconds")})
        if on_step:
            on_step(step, res)
    snap = snapshot(client, copy_id)
    return {"copy_id": copy_id, "snapshot": snap, "log": log, "seconds": round(time.time() - started, 1),
            "plan_only": plan_only, "knobs": scope["knobs"]}
