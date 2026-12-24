"""Turn one of Claude's Premiere edits (a trace) into a recipe ZeroBrain can repeat with no model.

A recipe is a fixed list of tool calls. Values that Claude copied from an earlier result (a clip ID, the
transcript, the keep ranges a planner returned) become links to that step's result, so the same steps work on
new footage. Names and paths become inputs. Numbers that a planner takes (pause length, zoom size) become
knobs the practice loop may tune.

    ${inputs.sequence}            the value given for this run
    ${knobs.pause_target}         the current knob value
    ${s3.result.words}            part of step s3's result
"""
from __future__ import annotations

import copy
import json
import re
from typing import Any, Optional

# Never in a recipe, whatever Claude did: arbitrary scripts, anything that deletes or moves project files,
# paid uploads to a third party, and project-wide settings.
DENIED = {
    "execute_extendscript", "evaluate_expression", "delete_bin", "delete_sequence", "close_project",
    "consolidate_and_transfer", "set_scratch_disk_path", "transcribe_audio", "create_project",
    "open_project", "save_project_as",
}
READ_PREFIXES = ("get_", "list_", "search_", "inspect_", "read_", "map_")
PLAN_PREFIXES = ("plan_", "rank_", "detect_", "check_", "compute_", "audit_", "diff_", "build_", "review_", "preview_")
TUNABLE = re.compile(r"(target|threshold|min_|max_|padding|pad_|pause|cooldown|intensity|scale|hold|gap|db|level|"
                     r"seconds|duration|zoom|speed_factor|sensitivity)", re.I)
INPUT_KEYS = re.compile(r"(path|file|folder|sequence_name|name|title|text|preset)$", re.I)
INPUT_FIRST = re.compile(r"^(sequence|sequence_id|sequence_name)$|(path|file|folder)$", re.I)
REF = re.compile(r"\$\{([a-zA-Z_][\w]*)((?:\.[\w\-]+|\[\d+\])*)\}")


def kind(tool: str) -> str:
    if tool.startswith(READ_PREFIXES):
        return "read"
    if tool.startswith(PLAN_PREFIXES):
        return "plan"
    return "edit"


def denied(tool: str) -> bool:
    return tool in DENIED or (("delete" in tool or "remove_project" in tool) and tool != "ripple_delete")


# -- finding where a value came from --------------------------------------------------------------------------
def _linkable(v: Any) -> bool:
    if isinstance(v, bool) or v is None:
        return False
    if isinstance(v, str):
        return len(v) >= 6
    if isinstance(v, float):
        return v != int(v)
    if isinstance(v, (list, dict)):
        return len(json.dumps(v)) >= 12
    return False


def find_path(hay: Any, needle: Any, path: str = "", depth: int = 0) -> Optional[str]:
    """Where in `hay` does `needle` sit? Returns '.a.b[2]' style, '' for the root, None if absent."""
    if hay == needle:
        return path
    if depth > 12:
        return None
    if isinstance(hay, dict):
        for k, v in hay.items():
            if not re.fullmatch(r"[\w\-]+", str(k)):
                continue
            p = find_path(v, needle, f"{path}.{k}", depth + 1)
            if p is not None:
                return p
    elif isinstance(hay, list):
        for i, v in enumerate(hay[:5000]):
            p = find_path(v, needle, f"{path}[{i}]", depth + 1)
            if p is not None:
                return p
    return None


def _link(value: Any, earlier: list) -> Optional[str]:
    """A ${sN.result...} reference for a value copied from the most recent earlier result, else None."""
    if not _linkable(value):
        return None
    for sid, result in reversed(earlier):
        p = find_path(result, value)
        if p is not None:
            return "${" + sid + ".result" + p + "}"
    return None


def distill(trace: dict, name: str, about: str = "") -> dict:
    """One trace -> one recipe. Failed calls and denied tools are dropped; reads nobody used are dropped."""
    steps: list = []
    earlier: list = []  # (step id, result) of kept steps
    inputs: dict = {}
    knobs: dict = {}
    dropped: list = []
    for call in trace["calls"]:
        tool, args = call["tool"], copy.deepcopy(call.get("args") or {})
        if call.get("ok") is False:
            dropped.append(f"{tool} (failed in Claude's run)")
            continue
        if denied(tool):
            dropped.append(f"{tool} (not allowed in recipes)")
            continue
        sid = f"s{len(steps) + 1}"

        def as_input(v, key):
            base = "sequence" if key.lower().startswith("sequence") else key
            iname = base if base not in inputs or inputs[base] == v else f"{base}_{sid}"
            inputs[iname] = v
            return "${inputs." + iname + "}"

        def walk(v, key=""):
            if isinstance(v, str) and INPUT_FIRST.search(key or ""):
                return as_input(v, key)
            ref = _link(v, earlier)
            if ref:
                return ref
            if isinstance(v, dict):
                return {k: walk(x, k) for k, x in v.items()}
            if isinstance(v, list):
                return [walk(x, key) for x in v]
            if isinstance(v, str) and INPUT_KEYS.search(key or ""):
                return as_input(v, key)
            if isinstance(v, (int, float)) and not isinstance(v, bool) and kind(tool) == "plan" and TUNABLE.search(key or ""):
                kname = key if key not in knobs or knobs[key]["value"] == v else f"{key}_{sid}"
                lo, hi = (v * 0.5, v * 1.5) if v > 0 else (v * 1.5, v * 0.5)
                knobs[kname] = {"value": v, "min": round(lo, 4), "max": round(hi, 4),
                                "step": round(abs(v) * 0.1, 4) or 0.05, "int": isinstance(v, int)}
                return "${knobs." + kname + "}"
            return v

        steps.append({"id": sid, "tool": tool, "kind": kind(tool), "args": {k: walk(v, k) for k, v in args.items()}})
        earlier.append((sid, call.get("result")))
    # drop reads whose results no later step uses (Claude looking around)
    used = set(re.findall(r"\$\{(s\d+)\.", json.dumps(steps)))
    kept = [s for s in steps if s["kind"] != "read" or s["id"] in used]
    for s in steps:
        if s not in kept:
            dropped.append(f"{s['tool']} (a look that changed nothing)")
    # number the kept steps s1, s2... again and point every link at the new numbers
    rename = {s["id"]: f"s{i + 1}" for i, s in enumerate(kept)}
    for s in kept:
        s["id"] = rename[s["id"]]
        s["args"] = json.loads(re.sub(r"\$\{(s\d+)\.", lambda m: "${" + rename[m.group(1)] + ".", json.dumps(s["args"])))
    return {"name": name, "version": 1, "about": about, "learned_from": [trace.get("id")], "inputs": inputs,
            "knobs": knobs, "steps": kept, "dropped": dropped}


# -- checking and filling ------------------------------------------------------------------------------------
def problems(recipe: dict) -> list:
    out = []
    ids = set()
    for s in recipe.get("steps", []):
        if denied(s["tool"]):
            out.append(f"{s['id']}: {s['tool']} is not allowed in a recipe")
        for ref, _ in REF.findall(json.dumps(s["args"])):
            if ref not in ("inputs", "knobs") and ref not in ids:
                out.append(f"{s['id']}: uses {ref} before it runs")
        ids.add(s["id"])
    for m in REF.finditer(json.dumps([s["args"] for s in recipe.get("steps", [])])):
        root, rest = m.group(1), m.group(2).lstrip(".")
        if root == "inputs" and rest.split(".")[0] not in recipe.get("inputs", {}):
            out.append(f"unknown input {rest}")
        if root == "knobs" and rest.split(".")[0] not in recipe.get("knobs", {}):
            out.append(f"unknown knob {rest}")
    return out


def _get(value: Any, path: str) -> Any:
    for part in re.findall(r"\.([\w\-]+)|\[(\d+)\]", path):
        key, idx = part
        if key:
            if not isinstance(value, dict) or key not in value:
                raise KeyError(f"no '{key}' in the result")
            value = value[key]
        else:
            i = int(idx)
            if not isinstance(value, list) or i >= len(value):
                raise KeyError(f"no item {i} in the result")
            value = value[i]
    return value


def fill(args: Any, scope: dict) -> Any:
    """Replace ${...} references using scope = {"inputs": {...}, "knobs": {...}, "s1": {"result": ...}, ...}."""
    if isinstance(args, dict):
        return {k: fill(v, scope) for k, v in args.items()}
    if isinstance(args, list):
        return [fill(v, scope) for v in args]
    if isinstance(args, str):
        whole = REF.fullmatch(args)
        if whole:
            return _resolve(whole, scope)
        return REF.sub(lambda m: str(_resolve(m, scope)), args)
    return args


def _resolve(m: re.Match, scope: dict) -> Any:
    root, path = m.group(1), m.group(2)
    if root not in scope:
        raise KeyError(f"nothing called {root} yet")
    value = _get(scope[root], path)
    if root == "knobs" and isinstance(value, dict) and "value" in value:
        value = value["value"]
    return value


def knob_values(recipe: dict) -> dict:
    return {k: v["value"] for k, v in recipe.get("knobs", {}).items()}


def load(path: str) -> dict:
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def save(recipe: dict, path: str) -> None:
    with open(path, "w", encoding="utf-8") as f:
        json.dump(recipe, f, indent=1)
