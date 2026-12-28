"""Find a plot: which dag(s) a private-project plot most likely sits on, from the least information, with free
sources only. ZeroBrain (the laptop daemon) runs it for /plotfind and words the answer.

    python3 plotfind.py --json '{"district":"Dhaka","upazila":"Gulshan","mouza":"Boro Kathaldia","dags":["19066"],
                                 "size_katha":10,"end":"far","not_owners":["Karim"],"pin":[23.802784,90.455269]}'

The method is MRA's plot-search playbook (28 Dec 2026, United City run):
 1. Sweep DLRMS's free mutation dag search around the deed's dags and find where the run of records ends.
 2. Read ownership: developer-only dags, owner names that repeat across neighbouring dags (one family's block).
 3. Cross out the blocks he says are not the target. For "the far end", take the end of the run farthest from
    those blocks; the corner plot sits on the last recorded dags there.
 4. Optionally read survey (BRS) khatian totals and run the Monte Carlo dag fit (plot_hunt) when the deeds give
    plot sizes and a known plot-to-dag anchor.
 5. Say the most likely dags, how sure, what it rests on, the one free fact that would settle it, and the proof
    needed (the developer's layout with dags, the mouza map, or the Tk 120 certified khatian copy).

Guardrails: it reads only through landlookup.py's browser (cart, payment, sign-in and application pages blocked),
at most MAX_SEARCHES searches a run, with a pause between them. It never signs in, pays, orders or sends a form.
Owner names go only into the answer; nothing is saved.
"""
import argparse
import json
import math
import os
import random
import re
import sys

import landlookup as L
import plot_signals as OB

MAX_SEARCHES = 30
KATHA_ACRE = 0.0165  # 1 katha = 720 sq ft = 0.01653 acre


# ---------------------------------------------------------------- the Monte Carlo dag fit (plot_hunt, run 2)
def _one(cfg, rng):
    dags, plots = cfg["dags"], cfg["plots"]
    same = rng.random() < cfg.get("p_same_direction", 0.5)
    order = dags if same else dags[::-1]
    area = {d["id"]: rng.uniform(*d["area"]) for d in dags}
    for g in cfg.get("groups", []):
        tot = sum(area[i] for i in g["dags"] if i in area)
        if tot > g.get("max_total", 1e9) or tot < g.get("min_total", 0):
            return None
    edges, x = {}, 0.0
    for d in order:
        edges[d["id"]] = (x, x + area[d["id"]])
        x += area[d["id"]]
    y = rng.uniform(*cfg.get("strip_offset", [0, 0]))
    pl = {}
    for p in plots:
        a = rng.uniform(*p["area"])
        pl[p["id"]] = (y, y + a)
        y += a
    if y > x:
        return None

    def share(pid, did):
        s, e = pl[pid]
        ds, de = edges[did]
        return max(0.0, min(e, de) - max(s, ds)) / (e - s)

    for an in cfg.get("anchors", []):
        if an["dag"] not in edges or share(an["plot"], an["dag"]) < an.get("min_share", 0.5):
            return None
    return {d["id"]: share(cfg["target"], d["id"]) for d in dags}, same


def dag_fit(cfg, seed=7):
    """P(target plot touches each dag) and P(main dag), each with a 95% Monte Carlo margin."""
    rng = random.Random(seed)
    n = int(cfg.get("draws", 40000))
    valid, over, main = 0, {}, {}
    for _ in range(n):
        r = _one(cfg, rng)
        if r is None:
            continue
        shares, _same = r
        valid += 1
        for k, s in shares.items():
            if s > 0.05:
                over[k] = over.get(k, 0) + 1
        k = max(shares, key=shares.get)
        main[k] = main.get(k, 0) + 1
    out = {"valid": valid, "draws": n, "touches": {}, "main": {}}
    for name, src in (("touches", over), ("main", main)):
        for k, c in sorted(src.items()):
            p = c / valid
            out[name][k] = [round(p, 3), round(1.96 * math.sqrt(p * (1 - p) / valid), 3)]
    return out


# ---------------------------------------------------------------- reading the records
def name_words(owner: str):
    words = re.findall(r"[\u0980-\u09ff]+|[A-Za-z]+", owner)
    out = set()
    for w in words:
        if re.search(r"[\u0980-\u09ff]", w):
            out.add(L.squash(L.romanize(w)))
            out.add(L.squash(L.romanize(w, True)))
        else:
            out.add(L.squash(w))
    return {w for w in out if len(w) >= 3}


GENERIC = {L.squash(L.romanize(w)) for w in ("মোঃ", "মোছাঃ", "মোসাঃ", "মোহাম্মদ", "বেগম", "খাতুন", "আক্তার", "গং", "পক্ষে", "এর",
                                              "ব্যবস্থাপনা", "পরিচালক", "লিঃ", "লিমিটেড", "মেসার্স", "শেখ", "সৈয়দ")} | {"md", "mohammad"}


def _same_name(a: str, b: str) -> bool:
    import difflib
    if a == b:
        return True
    # a spelling slip (Rahman / রহমান read as "rahaman"), never a different name (Rahman / Rahima)
    if a[-1] != b[-1] and (a[-1] in "aeiou" or b[-1] in "aeiou"):
        return False  # Rahim and Rahima are two people
    return a[0] == b[0] and abs(len(a) - len(b)) <= 2 and min(len(a), len(b)) >= 4 and difflib.SequenceMatcher(None, a, b).ratio() >= 0.88


def mentions(owner: str, wanted: str) -> bool:
    """Does an owner line hold the name he typed (English or Bangla)? Every word of it must match a word there."""
    want = [w for w in name_words(wanted) if w not in GENERIC] if re.search(r"[\u0980-\u09ff]", wanted) else \
        [L.squash(w) for w in re.findall(r"[A-Za-z]+", wanted) if len(L.squash(w)) >= 3 and L.squash(w) not in GENERIC]
    if not want:
        return False
    have = name_words(owner) - GENERIC
    if re.search(r"[\u0980-\u09ff]", wanted):
        # Bangla gives two spellings of each word; one of them is enough
        return any(any(_same_name(w, x) for x in have) for w in want)
    return all(any(_same_name(w, x) for x in have) for w in want)


def sweep(site, ask, center_dags, reach):
    """Search every dag from the lowest deed dag - reach to the highest + reach, stopping at MAX_SEARCHES."""
    lo, hi = min(center_dags) - reach, max(center_dags) + reach
    rows, searched = {}, 0
    for n in range(max(1, lo), hi + 1):
        if searched >= MAX_SEARCHES:
            break
        rows[n] = site.search_dag(str(n).translate(L.BN_DIGITS))
        searched += 1
    return rows, searched


def record_run(rows, center_dags):
    """The unbroken run of dags with records around the deed dags; an empty dag ends it on that side."""
    have = {n for n, r in rows.items() if r}
    start = [d for d in center_dags if d in have] or [min(have, key=lambda n: min(abs(n - d) for d in center_dags))] if have else []
    if not start:
        return []
    lo = hi = start[0]
    while lo - 1 in have:
        lo -= 1
    while hi + 1 in have:
        hi += 1
    for d in start:
        lo, hi = min(lo, d), max(hi, d)
    return list(range(lo, hi + 1))


def clusters(info, run):
    """Person owners (not companies) whose name words repeat on two or more neighbouring dags: one family's block."""
    seen = {}
    for n in run:
        for k in info[n]["khatians"]:
            if k["kind"] != "person":
                continue
            for w in name_words(k["owner"]) - GENERIC:
                seen.setdefault(w, set()).add(n)
    out = []
    for w, ds in seen.items():
        ds = sorted(ds)
        group = [ds[0]]
        for n in ds[1:] + [None]:
            if n is not None and n - group[-1] <= 2:  # neighbours, allowing one dag between
                group.append(n)
                continue
            if len(group) >= 2:
                out.append({"name_word": w, "dags": group})
            if n is not None:
                group = [n]
    return sorted(out, key=lambda c: (-len(c["dags"]), c["dags"]))


def map_links(pin):
    lat, lon = pin
    return [
        {"name": "Google Maps satellite", "url": f"https://www.google.com/maps/@{lat:.6f},{lon:.6f},19z/data=!3m1!1e3",
         "use": "current imagery; private roads are drawn but not numbered"},
        {"name": "Esri World Imagery Wayback", "url": f"https://livingatlas.arcgis.com/wayback/#mapCenter={lon:.6f}%2C{lat:.6f}%2C18",
         "use": "dated older images: roads cut before houses, pegs and fences that show plot lines"},
        {"name": "OpenStreetMap", "url": f"https://www.openstreetmap.org/#map=18/{lat:.6f}/{lon:.6f}",
         "use": "named roads only; road numbers here can belong to Gulshan, not the project"},
    ]


class Stop(L.Stop):
    pass


def check(ask):
    """What he still has to send, in one list, before anything is looked up."""
    need = []
    if not (ask.get("mouza") or "").strip():
        need.append("the mouza (from the deed's schedule, তফসিল)")
    if not ask.get("dags") and ask.get("plot") in (None, "") and not ask.get("plan_dags"):
        need.append("at least one dag number from a deed in the same block (city survey dag)")
    if not ask.get("size_katha") and not ask.get("plan_dags"):
        need.append("the plot size in katha")
    if ask.get("end") == "far" and not ask.get("not_owners") and not ask.get("not_dags") and ask.get("plot") in (None, ""):
        need.append("the known block it is far from: an owner's name on that block, or its dags")
    if not ask.get("district") and not ask.get("upazila"):
        need.append("the project or the district and upazila")
    return need


OPPOSITE = {"north": "south", "south": "north", "east": "west", "west": "east"}
DEPTH_M = 37.0  # used only for a size with no legend entry; "depth" in the ask overrides it
FT = 0.3048
# Developer legend sizes, width x depth in feet (Bashundhara layout plan, 28 Dec): fixed inputs, not guesses
LEGEND_FT = {10: (72, 100), 5: (50, 72), 4: (45, 64), 3: (36, 60)}


def _num(x):
    t = L.number_of(str(x))
    return int(t) if t.isdigit() else None


def place_plot(ask):
    """Place a numbered plot from a known deed plot (rules from the 28 Dec ground truth):
    1. a plot's faces name its roads: "north face" = the road on its north side;
    2. a known plot with the same road on the same face is in the same row; on the opposite face, across the road;
    3. plot numbers keep one parity per side and rise one way, so count plots by twos from the known plot;
    4. then search dags near the known plot's dags on the same side of the road."""
    target = _num(ask.get("plot"))
    road = str(ask.get("road") or "").strip()
    faces = [f for f in ask.get("faces", []) if f in OPPOSITE]
    known = ask.get("known", [])
    if target is None:
        return None
    need = []
    if not road:
        need.append("the road the plot faces (road 113)")
    if not faces:
        need.append("which side faces that road (face north, or face north east for a corner)")
    if not known:
        need.append("one deed plot in the same sector: its plot number, its dags and which side its road is on "
                    "(known 04 dags 19056 19061 19062 north 113)")
    if need:
        raise Stop("To place plot " + str(target) + " I still need: " + "; ".join(need) + ".")
    main = faces[0]
    same = [k for k in known if str(k.get("road", "")) == road and k.get("face") == main and _num(k.get("plot")) is not None]
    across = [k for k in known if str(k.get("road", "")) == road and k.get("face") == OPPOSITE[main]]
    if not same:
        raise Stop(f"None of the deed plots you sent has road {road} on its {main} side, so I can't count to plot {target}. "
                   f"Send one deed plot from the same row (the side where road {road} is on the plot's {main})."
                   + (" The one you sent is across the road." if across else ""))
    k = same[0]
    kp = _num(k["plot"])
    parity_ok = (kp - target) % 2 == 0
    steps = abs(target - kp) // 2 if parity_ok else abs(target - kp)
    rise = (ask.get("rise") or "").lower()
    if rise in OPPOSITE:
        way = rise if target > kp else OPPOSITE[rise]
        where = f"{steps} plot{'s' if steps != 1 else ''} {way} of plot {k['plot']}"
    else:
        way = None
        where = f"{steps} plot{'s' if steps != 1 else ''} along the row from plot {k['plot']} (send which way the numbers rise to say the side)"
    size = float(ask["size_katha"])
    legend = LEGEND_FT.get(int(size)) if size == int(size) and not ask.get("depth") else None
    if legend:
        frontage, depth = legend[0] * FT, legend[1] * FT
        basis = f"at {round(frontage)} m ({legend[0]} ft) a plot, from the developer's legend size {legend[0]} x {legend[1]} ft"
    else:
        depth = float(ask.get("depth") or DEPTH_M)
        frontage = size * L_KATHA_M2 / depth
        basis = f"at {round(frontage)} m a plot if the block is about {round(depth)} m deep"
    corner = ""
    if len(faces) > 1:
        corner = f" It is a corner: road {road} on its {main} side and a cross road on its {faces[1]} side."
    dags = sorted(d for d in (_num(x) for x in k.get("dags", [])) if d is not None)
    across_dags = sorted(d for a in across for d in (_num(x) for x in a.get("dags", [])) if d is not None)
    text = (f"Plot {target} is in plot {k['plot']}'s row (road {road} on their {main} side), {where}, about "
            f"{round(steps * frontage)} m {basis}.{corner}")
    notes = []
    if not parity_ok:
        notes.append(f"Plot numbers usually keep one parity on each side; {kp} and {target} differ, so check the deed's neighbour list.")
    return {"plot": str(target), "known_plot": str(k["plot"]), "steps": steps, "way": way, "frontage_m": round(frontage, 1),
            "distance_m": round(steps * frontage), "anchor_dags": dags, "across_dags": across_dags, "text": text, "notes": notes,
            "corner": len(faces) > 1}


L_KATHA_M2 = 66.89


def find_by_plot(site, ask, placed):
    """Search dags near the known plot's dags on the same side of the road, nearest first."""
    anchor = placed["anchor_dags"]
    if not anchor:
        raise Stop(f"Send the dags of plot {placed['known_plot']} from its deed, so I know where to search.")
    lo, hi = min(anchor), max(anchor)
    reach = max(4, 3 * placed["steps"])
    across = set()
    for d in placed["across_dags"]:
        across |= {n for n in range(d - 4, d + 5) if not (lo <= n <= hi) and n not in anchor}
    window = [n for n in range(max(1, lo - reach), hi + reach + 1) if n not in across]
    window.sort(key=lambda n: (0 if lo <= n <= hi else min(abs(n - lo), abs(n - hi)), n))
    window = window[:MAX_SEARCHES]
    picked = L.place(site, ask.get("district", ""), ask.get("upazila", ""), "", ask["mouza"], "mutation", wait=ask.get("_wait", 4.0))
    info, searched = {}, 0
    for n in sorted(window):
        rs = site.search_dag(str(n).translate(L.BN_DIGITS))
        searched += 1
        ks = []
        for r in rs[:25]:
            num, owner = L.split_row(r)
            ks.append({"khatian": num or "", "owner": owner, "kind": L.kind_of(owner), "more_owners": L.more_owners(owner)})
        kinds = [x["kind"] for x in ks]
        info[n] = {"dag": str(n), "count": len(rs), "khatians": ks, "developer": "company" in kinds,
                   "only_developer": bool(ks) and set(kinds) == {"company"}, "government": "government" in kinds}
    excluded = set(anchor)
    for n in info:
        if any(mentions(x["owner"], w) for x in info[n]["khatians"] for w in ask.get("not_owners", [])):
            excluded.add(n)
    cands = [n for n in sorted(info, key=lambda n: (min(abs(n - lo), abs(n - hi)), n)) if n not in excluded and info[n]["count"]]
    cands = cands[:6]
    reasons = [placed["text"]] + placed["notes"]
    reasons.append(f"I searched dags {min(window)}-{max(window)} around plot {placed['known_plot']}'s dags "
                   f"{', '.join(map(str, anchor))}" + (f", leaving out {min(across)}-{max(across)} across the road" if across else "") + ".")
    if excluded - set(anchor):
        reasons.append(f"Left out {', '.join(map(str, sorted(excluded - set(anchor))))}: the owners you said aren't it.")
    reasons.append(f"Left out plot {placed['known_plot']}'s own dags.")
    return picked, info, searched, cands, excluded, reasons


def find_by_plan(site, ask):
    """The layout plan shows the dag lines: read those dags' owners and skip every estimate."""
    plan = [n for n in (_num(x) for x in ask["plan_dags"]) if n is not None][:MAX_SEARCHES]
    if not plan:
        raise Stop("The dag numbers from the plan should be digits, like 19058.")
    picked = L.place(site, ask.get("district", ""), ask.get("upazila", ""), "", ask["mouza"], "mutation", wait=ask.get("_wait", 4.0))
    info = {}
    for n in plan:
        rs = site.search_dag(str(n).translate(L.BN_DIGITS))
        ks = []
        for r in rs[:25]:
            num, owner = L.split_row(r)
            ks.append({"khatian": num or "", "owner": owner, "kind": L.kind_of(owner), "more_owners": L.more_owners(owner)})
        kinds = [x["kind"] for x in ks]
        info[n] = {"dag": str(n), "count": len(rs), "khatians": ks, "developer": "company" in kinds,
                   "only_developer": bool(ks) and set(kinds) == {"company"}, "government": "government" in kinds}
    reasons = [f"Dag{'s' if len(plan) > 1 else ''} {', '.join(map(str, plan))} read from the layout plan you sent: no estimate needed. "
               "Only what the plan itself draws counts, not its summary text."]
    return picked, info, len(plan), plan, set(), reasons


def find(site, ask):
    if ask.get("plan_dags"):
        if not (ask.get("mouza") or "").strip():
            raise Stop("To read the plan's dags I still need: the mouza (from the deed's schedule, তফসিল).")
        ask.setdefault("size_katha", ask.get("size_katha") or 0)
        picked, info, searched, ranked, excluded, reasons = find_by_plan(site, ask)
        return _finish(site, ask, picked, info, searched, ranked, excluded, reasons, [str(n) for n in sorted(info)],
                       "high for the dag (from the plan)", None)
    if ask.get("plot") not in (None, ""):
        placed = place_plot(ask)
        if not (ask.get("mouza") or "").strip():
            raise Stop("To find the plot I still need: the mouza (from the deed's schedule, তফসিল).")
        if not ask.get("size_katha"):
            raise Stop("To find the plot I still need: the plot size in katha.")
        picked, info, searched, ranked, excluded, reasons = find_by_plot(site, ask, placed)
        return _finish(site, ask, picked, info, searched, ranked, excluded, reasons, [str(n) for n in sorted(info)],
                       "low", placed)
    need = check(ask)
    if need:
        raise Stop("To find the plot I still need: " + "; ".join(need) + ".")
    center = [int(L.number_of(str(d))) for d in ask["dags"] if re.fullmatch(r"[0-9]+", L.number_of(str(d)) or "")]
    if not center:
        raise Stop("The dag numbers should be digits, like 19066.")
    reach = max(3, min(int(ask.get("reach", 6)), 10))
    picked = L.place(site, ask.get("district", ""), ask.get("upazila", ""), "", ask["mouza"], "mutation",
                     wait=ask.get("_wait", 4.0))
    rows, searched = sweep(site, ask, center, reach)
    info = {}
    for n, rs in rows.items():
        ks = []
        for r in rs[:25]:
            num, owner = L.split_row(r)
            ks.append({"khatian": num or "", "owner": owner, "kind": L.kind_of(owner), "more_owners": L.more_owners(owner)})
        kinds = [k["kind"] for k in ks]
        info[n] = {"dag": str(n), "count": len(rs), "khatians": ks, "developer": "company" in kinds,
                   "only_developer": bool(ks) and set(kinds) == {"company"}, "government": "government" in kinds}
    run = record_run(rows, center)
    excluded = set()
    for n in run:
        for k in info[n]["khatians"]:
            if any(mentions(k["owner"], w) for w in ask.get("not_owners", [])):
                excluded.add(n)
    excluded |= {int(L.number_of(str(d))) for d in ask.get("not_dags", []) if L.number_of(str(d)).isdigit()} & set(run)

    end = ask.get("end", "any")
    size = float(ask["size_katha"])
    k = 2 if size <= 5 else 3  # a corner plot spans about 2 (5 katha) or 3 (10 katha and up) dags here
    reasons, candidates, side = [], [], None
    if run:
        lo, hi = run[0], run[-1]
        mid = sum(excluded) / len(excluded) if excluded else None
        if end == "far" and excluded and abs((mid - lo) - (hi - mid)) > 1.5:
            side = "high" if (mid - lo) < (hi - mid) else "low"
            tail = run[-k:] if side == "high" else run[:k]
            candidates = [n for n in tail if n not in excluded]
            reasons.append(f"The blocks that aren't it sit on dags {', '.join(map(str, sorted(excluded)))}, at the "
                           f"{'low' if side == 'high' else 'high'} end of the run {lo}-{hi}, so the far end is the "
                           f"{side} end.")
        else:
            ends = [x for x in (run[:k] + run[-k:]) if x not in excluded]
            candidates = sorted(set(ends), key=ends.index)
            reasons.append(f"The run of records is {lo}-{hi}; a corner sits at one of its ends.")
            if end == "far" and excluded:
                reasons.append("The blocks that aren't it sit near the middle of the run, so I can't tell which end is far; "
                               "both ends are listed. A dag from the far block's deed, or which road it faces, would settle it.")
        if hi + 1 in rows and not rows[hi + 1]:
            reasons.append(f"Dag {hi + 1} has no mutation record, so the run ends at {hi}.")
        if lo - 1 in rows and not rows[lo - 1]:
            reasons.append(f"Dag {lo - 1} has no mutation record, so the run starts at {lo}.")

    def score(n):
        s = 0.0
        if side == "high":
            s += (n - run[0]) / max(1, run[-1] - run[0])
        elif side == "low":
            s += (run[-1] - n) / max(1, run[-1] - run[0])
        if info[n]["developer"]:
            s += 0.3  # the developer still has a share there: a plot it may still sell
        if info[n]["government"]:
            s -= 1.0
        return s

    ranked = sorted(candidates, key=lambda n: -score(n))
    confidence = "low-medium" if end == "far" and excluded else "low"
    return _finish(site, ask, picked, info, searched, ranked, excluded, reasons, [str(n) for n in run], confidence, None, run)


def _finish(site, ask, picked, info, searched, ranked, excluded, reasons, run_out, confidence, placed, run=None):
    size = float(ask.get("size_katha") or 0)
    end = ask.get("end", "any")
    run = run if run is not None else sorted(info)
    cands = [{"dag": str(n), "developer": info[n]["developer"], "only_developer": info[n]["only_developer"],
              "owners": len(info[n]["khatians"]), "government": info[n]["government"]} for n in ranked]
    # BRS (survey) check on the candidates: the original holding's khatian, its total area, and government land
    brs = {}
    if ranked and ask.get("brs", True) and searched < MAX_SEARCHES:
        try:
            L.place(site, ask.get("district", ""), ask.get("upazila", ""), "BRS", ask["mouza"], "survey", wait=ask.get("_wait", 4.0))
            for n in ranked[: max(0, min(3, MAX_SEARCHES - searched))]:
                rs = site.search_dag(str(n).translate(L.BN_DIGITS))
                searched += 1
                ks = [{"khatian": L.split_row(r)[0] or "", "kind": L.kind_of(L.split_row(r)[1])} for r in rs[:10]]
                area = ""
                if rs and hasattr(site, "preview"):
                    pv = L.read_preview(site, rs[-1] if len(rs) > 1 and L.is_government(L.split_row(rs[0])[1]) else rs[0])
                    area = pv.get("area", "")
                brs[str(n)] = {"khatians": ks, "government": any(k["kind"] == "government" for k in ks), "area": area}
        except L.Stop as e:
            reasons.append(f"The survey (BRS) check didn't run: {e}")
        for c in cands:
            b = brs.get(c["dag"])
            if b and b["government"]:
                c["government_survey"] = True
        for d, b in brs.items():
            if b["government"]:
                reasons.append(f"Part of dag {d} is government land on the survey (BRS) record: check it before any deal.")
    fit = dag_fit(ask["fit"]) if ask.get("fit") else None
    out = {
        "ok": True, "mode": "plotfind", "mouza": picked["mouza"], "upazila": picked["upazila"], "district": picked["district"],
        "deed_dags": [str(d) for d in ask.get("dags", [])], "searched": searched, "run": run_out,
        "excluded": [str(n) for n in sorted(excluded)], "clusters": clusters(info, [n for n in run if n in info])[:8],
        "developer_only": [str(n) for n in run if n in info and info[n]["only_developer"]], "candidates": cands, "reasons": reasons,
        "confidence": confidence, "fit": fit, "brs": brs, "size_katha": size, "end": end, "placed": placed,
        "settle": ("The certified khatian copy or the developer's layout for this plot, or a deed of a plot next to it in the same row."
                   if placed else "The developer's layout map with dag numbers, or one deed for a plot at that end (its schedule names the dag)."),
        "proof": "The developer's layout with dags, the mouza map, or the certified khatian copy (Tk 120), which you order yourself.",
        "dags": [info[n] for n in sorted(info)],
    }
    if ask.get("pin"):
        out["maps"] = map_links(ask["pin"])
        # free building signals at the pin (Google Open Buildings 2.5D Temporal, 2016 to mid-2023)
        if ask.get("signals", True):
            out["buildings"] = OB.safe_signals(ask["pin"][0], ask["pin"][1], size or None, run=ask.get("_signals_run"))
    return out


def main(argv=None, make_browser=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--json", required=True, help="the ask, as JSON")
    ap.add_argument("--profile", default=os.path.expanduser("~/.zerobrain/land-browser"))
    a = ap.parse_args(argv)
    try:
        ask = json.loads(a.json)
    except ValueError:
        print(json.dumps({"ok": False, "error": "The plot search details could not be read."}))
        return 0
    need = check(ask)
    if need:
        print(json.dumps({"ok": False, "need": need}, ensure_ascii=False))
        return 0
    try:
        b = (make_browser or L.Browser)(a.profile, "")
    except ImportError:
        print(json.dumps({"ok": False, "setup": True, "error": "Playwright is not installed on this laptop."}))
        return 0
    except Exception as e:
        print(json.dumps({"ok": False, "setup": True, "error": f"The lookup browser would not start: {str(e).splitlines()[0][:200]}"}))
        return 0
    try:
        out = find(b, ask)
    except L.Stop as e:
        out = {"ok": False, "error": str(e)}
    except Exception as e:
        out = {"ok": False, "error": f"The site did not answer as expected ({type(e).__name__}). It may be slow or changed; try again later."}
    finally:
        b.close()
    print(json.dumps(out, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    sys.exit(main())
