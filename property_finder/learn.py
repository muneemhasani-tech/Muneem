"""Self-learning playbook: the scout reads it before a run and updates it after, so each run spends its searches where
earlier runs found new leads with phone numbers. All the learning is done here in Python; the agent only runs the
command and reads a summary of a few lines.

    python -m property_finder learn plan --playbook playbook.json   (what changes today and why, at most 10 lines)

playbook.json holds only per-family totals and short lessons (no URLs, phones or addresses), and stays under 8 KB.
"""
from __future__ import annotations

import json
import random
from pathlib import Path

W_PHONE = 3  # a lead with a phone is worth 3 plain leads (the same weight the simulation used)
RETIRE_RUNS, RETIRE_YIELD = 3, 1.0  # a family is benched after 3 runs below 1 new lead per search
EXPLORE = 0.2  # share of balance searches kept for benched or untried families, so a family can come back
MAX_LESSONS = 30
# The only settings a lesson may change. The hard rules (no logins, no forms, never contact sellers, nothing private in the
# repo, associates.json / CRM / reveals untouched) are not settings, so no lesson can ever reach them.
ALLOWED = {"family_order", "bench", "balance_max_searches"}


def load(path: str | None) -> dict:
    if path and Path(path).exists():
        try:
            return json.loads(Path(path).read_text(encoding="utf-8"))
        except ValueError:
            pass
    return {"families": {}, "lessons": [], "runs": 0}


def save(path: str, pb: dict) -> None:
    pb["lessons"] = pb["lessons"][-MAX_LESSONS:]
    Path(path).write_text(json.dumps(pb, ensure_ascii=False, separators=(",", ":")), encoding="utf-8")


def family(label: str) -> str:
    return label.split(" (page")[0]


def score(f: dict) -> float:
    return (f["new"] + W_PHONE * f["phone"]) / max(1, f["searches"])


def benched(pb: dict) -> set[str]:
    return {k for k, f in pb["families"].items() if f.get("poor_runs", 0) >= RETIRE_RUNS}


def order(labels: list[str], pb: dict, rng: random.Random | None = None) -> list[str]:
    """Families best first by a Thompson-style draw: score plus noise that shrinks as a family gets more searches, so
    untried families get a fair chance and proven ones usually lead. Benched families go last."""
    rng = rng or random.Random(pb.get("runs", 0))
    bench = benched(pb)

    def draw(lab: str) -> float:
        f = pb["families"].get(lab)
        if not f:
            return 99 + rng.random()  # untried: try it first
        return score(f) + rng.gauss(0, 3 / (1 + f["searches"]) ** 0.5) - (100 if lab in bench else 0)
    return sorted(dict.fromkeys(labels), key=draw, reverse=True)


def apply_lesson(pb: dict, setting: str, value, text: str, evidence: str, date: str) -> bool:
    if setting not in ALLOWED:
        return False
    pb["lessons"].append({"date": date, "setting": setting, "value": value, "lesson": text, "evidence": evidence, "status": "trial"})
    return True


def update(pb: dict, log: list[tuple], new: list[dict], date: str, cost: float | None = None) -> list[str]:
    """Add one run's results per family; returns the lessons written today (at most 3)."""
    per: dict[str, dict] = {}
    for label, _q, code, _n, _kept in log:
        if code == 200:
            per.setdefault(family(label), {"searches": 0, "new": 0, "phone": 0})["searches"] += 1
    for r in new:
        p = per.setdefault(family(r["site"]), {"searches": 0, "new": 0, "phone": 0})
        p["new"] += 1
        p["phone"] += 1 if r.get("phone") else 0
    was_bench = benched(pb)
    for lab, p in per.items():
        f = pb["families"].setdefault(lab, {"runs": 0, "searches": 0, "new": 0, "phone": 0, "poor_runs": 0})
        for k in ("searches", "new", "phone"):
            f[k] += p[k]
        f["runs"] += 1
        y = p["new"] / max(1, p["searches"])
        f["poor_runs"] = f["poor_runs"] + 1 if p["searches"] and y < RETIRE_YIELD else 0
        f["last"] = round(y, 2)
    pb["runs"] = pb.get("runs", 0) + 1
    if cost is not None:
        pb["cost_total"] = round(pb.get("cost_total", 0) + cost, 2)
        pb["phones_total"] = pb.get("phones_total", 0) + sum(1 for r in new if r.get("phone"))
    lessons = []
    for lab in sorted(benched(pb) - was_bench):
        f = pb["families"][lab]
        t = f"Bench '{lab}': {RETIRE_RUNS} runs under {RETIRE_YIELD:g} new per search"
        if apply_lesson(pb, "bench", lab, t, f"last {f['last']} new/search", date):
            lessons.append(t)
    for lab in sorted(was_bench - benched(pb)):
        t = f"Un-bench '{lab}': it came back ({pb['families'][lab]['last']} new/search)"
        if apply_lesson(pb, "bench", "-" + lab, t, "explore search", date):
            lessons.append(t)
    ranked = sorted((k for k in per if per[k]["searches"]), key=lambda k: score(pb["families"][k]), reverse=True)
    if ranked and len(lessons) < 3:
        k = ranked[0]
        t = f"Lead with '{k}' (score {score(pb['families'][k]):.1f})"
        if not any(l["lesson"] == t for l in pb["lessons"][-5:]) and apply_lesson(pb, "family_order", k, t, f"{per[k]['new']} new today", date):
            lessons.append(t)
    return lessons[:3]


def summary(pb: dict) -> str:
    """At most 10 lines: what the next run does differently and why."""
    if not pb["families"]:
        return "Playbook empty: today's run explores every family evenly."
    fams = sorted(pb["families"].items(), key=lambda kv: score(kv[1]), reverse=True)
    out = [f"Playbook after {pb['runs']} runs. Best families (score = new + 3 x phone, per search):"]
    out += [f"  {k}: {score(f):.1f} ({f['new']} new, {f['phone']} with phone, {f['searches']} searches)" for k, f in fams[:4]]
    b = sorted(benched(pb))
    if b:
        out.append("Benched (get explore searches only): " + ", ".join(b)[:200])
    if pb.get("cost_total") and pb.get("phones_total"):
        out.append(f"Cost per lead with phone: ${pb['cost_total'] / pb['phones_total']:.2f}")
    out += [f"Lesson {l['date']}: {l['lesson']}" for l in pb["lessons"][-3:]]
    return "\n".join(out[:10])


def drop(pb: dict, n: int) -> bool:
    """A person's veto ('drop N' in an owner note): lesson N (1 = oldest kept) is marked dropped and undone."""
    if not 1 <= n <= len(pb["lessons"]):
        return False
    l = pb["lessons"][n - 1]
    l["status"] = "dropped"
    if l["setting"] == "bench" and l["value"] in pb["families"]:
        pb["families"][l["value"]]["poor_runs"] = 0
    return True
