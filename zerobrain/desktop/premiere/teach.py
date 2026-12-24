"""The practice loop: ZeroBrain redoes Claude's edits until its timeline matches, with no model tokens.

For each lesson in syllabus.json:
  1. run the lesson's recipe on a copy of the raw sequence
  2. score the copy against Claude's finished sequence (score.py)
  3. nudge one knob at a time (pause length, zoom size...) and keep a change only if the score goes up
  4. save the best knob values into the recipe, and the result into progress.json

A lesson that still scores under the pass mark after its tries goes to needs_claude.json. That is the only
place a model comes in: the nightly Claude Code teaching run reads it and improves the recipe once.
"""
from __future__ import annotations

import json
import os
from datetime import datetime
from typing import Optional

from . import recipe as rc
from . import runner, score

HERE = os.path.dirname(os.path.abspath(__file__))


def path(*parts) -> str:
    return os.path.join(HERE, *parts)


def _read(p: str, default):
    try:
        with open(p, encoding="utf-8") as f:
            return json.load(f)
    except (FileNotFoundError, json.JSONDecodeError):
        return default


def _write(p: str, value) -> None:
    os.makedirs(os.path.dirname(p), exist_ok=True)
    tmp = p + ".tmp"
    with open(tmp, "w", encoding="utf-8") as f:
        json.dump(value, f, indent=1)
    os.replace(tmp, p)


def syllabus() -> dict:
    return _read(path("syllabus.json"), {"lessons": []})


def save_syllabus(s: dict) -> None:
    _write(path("syllabus.json"), s)


def lesson(lid: str) -> dict:
    for l in syllabus()["lessons"]:
        if l["id"] == lid or l["id"].startswith(lid + "-"):
            return l
    raise KeyError(f"no lesson {lid}")


def ready(l: dict) -> Optional[str]:
    """None when a lesson can be practised, else what it still needs."""
    if not l.get("recipe"):
        return "a recipe (distill one of Claude's traces)"
    if not os.path.exists(path("recipes", l["recipe"] + ".json")):
        return f"the recipe file recipes/{l['recipe']}.json"
    if not l.get("raw"):
        return "the raw sequence Claude started from"
    if not os.path.exists(path("refs", l["id"] + ".json")):
        return "Claude's finished sequence (capture it with: reference " + l["id"] + " <sequence>)"
    return None


def capture_reference(client, lid: str, sequence: str) -> dict:
    snap = runner.snapshot(client, sequence)
    _write(path("refs", lid + ".json"), snap)
    s = syllabus()
    for l in s["lessons"]:
        if l["id"] == lid:
            l["claude_edit"] = sequence
    save_syllabus(s)
    n = score.normalize(snap)
    return {"lesson": lid, "seconds": round(score.duration(n), 2), "clips": sum(len(t["clips"]) for t in n["tracks"])}


def _tries(knobs: dict, current: dict) -> list:
    """Neighbouring knob settings to try next: one knob up or down a step, within its range."""
    out = []
    for k, spec in knobs.items():
        for sign in (1, -1):
            v = current[k] + sign * spec["step"]
            if spec.get("int"):
                v = int(round(v))
            if spec["min"] - 1e-9 <= v <= spec["max"] + 1e-9 and v != current[k]:
                out.append({**current, k: round(v, 4) if not spec.get("int") else v})
    return out


def practice(client, lid: str, budget: int = 8, tidy: bool = True, now: Optional[str] = None) -> dict:
    l = lesson(lid)
    missing = ready(l)
    if missing:
        return {"lesson": l["id"], "skipped": True, "needs": missing}
    rpath = path("recipes", l["recipe"] + ".json")
    recipe = rc.load(rpath)
    ref = _read(path("refs", l["id"] + ".json"), None)
    made: list = []
    best = None
    tried = 0
    current = rc.knob_values(recipe)
    queue = [current]
    seen: set = set()
    errors: list = []
    while queue and tried < budget:
        knobs = queue.pop(0)
        key = json.dumps(knobs, sort_keys=True)
        if key in seen:
            continue
        seen.add(key)
        tried += 1
        try:
            out = runner.run(client, recipe, l["raw"], inputs=l.get("inputs"), knobs=knobs)
        except runner.StepFailed as e:
            errors.append(str(e))
            continue
        made.append(out["copy_id"])
        res = score.compare(ref, out["snapshot"])
        if best is None or res["score"] > best["result"]["score"]:
            best = {"result": res, "knobs": knobs, "copy_id": out["copy_id"]}
            queue = _tries(recipe.get("knobs", {}), knobs) + queue  # climb from the new best
        if res["passed"]:
            break
    if tidy:
        for cid in made:
            if not best or cid != best["copy_id"]:
                try:
                    client.call("delete_sequence", {"sequence_id": cid})  # only copies made in this run
                except Exception:
                    pass
    stamp = now or datetime.now().isoformat(timespec="minutes")
    entry = {"lesson": l["id"], "at": stamp, "tries": tried, "errors": errors[:3]}
    if best:
        for k, v in best["knobs"].items():
            if k in recipe.get("knobs", {}):
                recipe["knobs"][k]["value"] = v
        rc.save(recipe, rpath)
        entry.update(score=best["result"]["score"], passed=best["result"]["passed"], parts=best["result"]["parts"],
                     weakest=best["result"]["weakest"], knobs=best["knobs"], copy=best["copy_id"],
                     summary=score.explain(best["result"]))
    else:
        entry.update(score=0.0, passed=False, summary="every try failed: " + (errors[0] if errors else "no runs"))
    prog = _read(path("progress.json"), {"runs": []})
    prog["runs"] = (prog["runs"] + [entry])[-500:]
    _write(path("progress.json"), prog)
    queue_file = path("needs_claude.json")
    waiting = [x for x in _read(queue_file, []) if x.get("lesson") != l["id"]]
    if not entry["passed"]:
        waiting.append({"lesson": l["id"], "recipe": l["recipe"], "score": entry["score"],
                        "weakest": entry.get("weakest"), "errors": errors[:3], "at": stamp})
    _write(queue_file, waiting)
    return entry


def status() -> list:
    prog = _read(path("progress.json"), {"runs": []})["runs"]
    rows = []
    for l in syllabus()["lessons"]:
        last = next((r for r in reversed(prog) if r["lesson"] == l["id"]), None)
        need = ready(l)
        rows.append({"lesson": l["id"], "title": l["title"],
                     "state": ("passed" if last and last.get("passed") else
                               f"{last['score']:.0f}/100" if last else ("waiting for " + need if need else "ready")),
                     "best": max((r.get("score", 0) for r in prog if r["lesson"] == l["id"]), default=None)})
    return rows


def status_text() -> str:
    lines = ["🎬 Video lessons (pass mark 90):"]
    for r in status():
        mark = "✅" if r["state"] == "passed" else "⏳" if r["state"].startswith("waiting") else "🔁"
        lines.append(f"{mark} {r['lesson']}: {r['title']}: {r['state']}")
    return "\n".join(lines)
