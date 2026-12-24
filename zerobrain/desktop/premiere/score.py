"""How close is ZeroBrain's timeline to Claude's finished one? A score from 0 to 100, no model involved.

Both sides are sequence snapshots (get_sequence_structure pages, or the normalized shape the MCP's own
diff_sequence_snapshots takes). The score weighs what a viewer would notice:

  kept footage  35  the same parts of the same source clips stay in (overlap of source ranges)
  cut points    25  edits land on the same frames, within 2 frames
  length        15  total duration
  layers        15  captions, titles, zooms and B-roll on the upper tracks (clips per track)
  structure     10  clips per track type
"""
from __future__ import annotations

import json
from typing import Any, Optional

WEIGHTS = {"kept": 35, "cuts": 25, "length": 15, "layers": 15, "structure": 10}
PASS = 90.0
FRAME_TOL = 2


def _num(v: Any) -> Optional[float]:
    if isinstance(v, bool):
        return None
    if isinstance(v, (int, float)):
        return float(v)
    if isinstance(v, dict):
        for k in ("seconds", "secs", "value"):
            if k in v:
                return _num(v[k])
        if "ticks" in v:
            try:
                return int(v["ticks"]) / 254016000000
            except (TypeError, ValueError):
                return None
    if isinstance(v, str):
        try:
            return float(v)
        except ValueError:
            return None
    return None


def _pick(d: dict, *names) -> Optional[float]:
    for n in names:
        if n in d:
            x = _num(d[n])
            if x is not None:
                return x
    return None


def _clip(c: dict, i: int) -> Optional[dict]:
    start = _pick(c, "start_seconds", "startSeconds", "start", "timelineStart")
    end = _pick(c, "end_seconds", "endSeconds", "end", "timelineEnd")
    if start is None or end is None or end <= start:
        return None
    inp = _pick(c, "in_seconds", "inSeconds", "inPoint", "in", "sourceIn")
    out = _pick(c, "out_seconds", "outSeconds", "outPoint", "out", "sourceOut")
    media = c.get("media_basename") or c.get("mediaPath") or c.get("media_path") or c.get("name") or f"clip{i}"
    media = str(media).replace("\\", "/").rsplit("/", 1)[-1]
    return {"start": start, "end": end, "in": inp if inp is not None else 0.0,
            "out": out if out is not None else (inp or 0.0) + (end - start),
            "media": media, "disabled": bool(c.get("disabled") or c.get("enabled") is False)}


def normalize(snap: Any) -> dict:
    """Any of the snapshot shapes -> {"fps", "tracks": [{"type", "index", "clips": [...]}]}."""
    if isinstance(snap, str):
        snap = json.loads(snap)
    if isinstance(snap, list):  # several pages
        merged: dict = {}
        for page in snap:
            n = normalize(page)
            merged.setdefault("fps", n["fps"])
            for t in n["tracks"]:
                key = (t["type"], t["index"])
                tgt = next((x for x in merged.setdefault("tracks", []) if (x["type"], x["index"]) == key), None)
                if tgt is None:
                    merged["tracks"].append(t)
                else:
                    tgt["clips"] += t["clips"]
        return merged if merged else {"fps": 30.0, "tracks": []}
    fps = _pick(snap, "frame_rate", "frameRate", "fps", "timebase") or 30.0
    if fps > 1000:  # ticks per frame
        fps = 254016000000 / fps
    tracks = []
    found = False
    for key, ttype in (("tracks", None), ("videoTracks", "video"), ("audioTracks", "audio"),
                       ("video_tracks", "video"), ("audio_tracks", "audio")):
        for i, t in enumerate(snap.get(key) or []):
            found = True
            typ = ttype or str(t.get("type", "video")).lower()
            clips = [x for x in (_clip(c, j) for j, c in enumerate(t.get("clips") or [])) if x]
            tracks.append({"type": "audio" if typ.startswith("a") else "video", "index": int(t.get("index", i)), "clips": clips})
    if not found and isinstance(snap.get("clips"), list):  # flat clip list with track fields
        by: dict = {}
        for j, c in enumerate(snap["clips"]):
            x = _clip(c, j)
            if not x:
                continue
            typ = "audio" if str(c.get("track_type", c.get("trackType", "video"))).lower().startswith("a") else "video"
            idx = int(c.get("track_index", c.get("trackIndex", 0)))
            by.setdefault((typ, idx), []).append(x)
        tracks = [{"type": t, "index": i, "clips": cl} for (t, i), cl in sorted(by.items())]
    for name in ("sequence", "snapshot", "data", "result"):
        if not tracks and isinstance(snap.get(name), (dict, list)):
            return normalize(snap[name])
    for t in tracks:
        t["clips"].sort(key=lambda c: c["start"])
    return {"fps": fps, "tracks": tracks}


def duration(n: dict) -> float:
    return max((c["end"] for t in n["tracks"] for c in t["clips"] if not c["disabled"]), default=0.0)


def _ranges(n: dict) -> dict:
    """Source ranges kept, per media file, from the primary video and audio tracks (index 0)."""
    out: dict = {}
    for t in n["tracks"]:
        if t["index"] != 0:
            continue
        for c in t["clips"]:
            if not c["disabled"]:
                out.setdefault((t["type"], c["media"]), []).append((c["in"], c["out"]))
    return {k: _merge(v) for k, v in out.items()}


def _merge(rs: list) -> list:
    rs = sorted(rs)
    out: list = []
    for a, b in rs:
        if out and a <= out[-1][1] + 1e-6:
            out[-1] = (out[-1][0], max(out[-1][1], b))
        else:
            out.append((a, b))
    return out


def _length(rs: list) -> float:
    return sum(b - a for a, b in rs)


def _overlap(xs: list, ys: list) -> float:
    total, i, j = 0.0, 0, 0
    while i < len(xs) and j < len(ys):
        a, b = max(xs[i][0], ys[j][0]), min(xs[i][1], ys[j][1])
        total += max(0.0, b - a)
        if xs[i][1] < ys[j][1]:
            i += 1
        else:
            j += 1
    return total


def _cuts(n: dict) -> list:
    pts = set()
    for t in n["tracks"]:
        for c in t["clips"]:
            if not c["disabled"]:
                pts.add(round(c["start"], 4))
                pts.add(round(c["end"], 4))
    pts.discard(0.0)
    end = duration(n)
    return sorted(p for p in pts if abs(p - end) > 1e-6)


def _f1(ref: list, got: list, tol: float) -> float:
    if not ref and not got:
        return 1.0
    if not ref or not got:
        return 0.0
    used = [False] * len(got)
    hit = 0
    for r in ref:
        best, bi = tol + 1, -1
        for i, g in enumerate(got):
            d = abs(g - r)
            if not used[i] and d <= tol and d < best:
                best, bi = d, i
        if bi >= 0:
            used[bi] = True
            hit += 1
    p, r = hit / len(got), hit / len(ref)
    return 0.0 if hit == 0 else 2 * p * r / (p + r)


def _ratio(a: float, b: float) -> float:
    if a == b:
        return 1.0
    return min(a, b) / max(a, b) if max(a, b) > 0 else 1.0


def _counts(n: dict, upper: bool) -> dict:
    return {(t["type"], t["index"]): sum(1 for c in t["clips"] if not c["disabled"])
            for t in n["tracks"] if (t["index"] >= 1) == upper}


def _count_match(a: dict, b: dict) -> float:
    keys = set(a) | set(b)
    if not keys:
        return 1.0
    return sum(_ratio(a.get(k, 0), b.get(k, 0)) for k in keys) / len(keys)


def compare(reference: Any, attempt: Any) -> dict:
    ref, got = normalize(reference), normalize(attempt)
    fps = ref["fps"] or 30.0
    rr, gr = _ranges(ref), _ranges(got)
    keys = set(rr) | set(gr)
    inter = sum(_overlap(rr.get(k, []), gr.get(k, [])) for k in keys)
    union = sum(_length(rr.get(k, [])) + _length(gr.get(k, [])) for k in keys) - inter
    parts = {
        "kept": inter / union if union > 0 else 1.0,
        "cuts": _f1(_cuts(ref), _cuts(got), FRAME_TOL / fps + 1e-6),
        "length": max(0.0, 1 - abs(duration(ref) - duration(got)) / max(duration(ref), 1.0)),
        "layers": _count_match(_counts(ref, True), _counts(got, True)),
        "structure": _count_match(_counts(ref, False), _counts(got, False)),
    }
    total = sum(WEIGHTS[k] * v for k, v in parts.items())
    worst = min(parts, key=lambda k: parts[k])
    return {"score": round(total, 1), "passed": total >= PASS, "parts": {k: round(v, 3) for k, v in parts.items()},
            "weakest": worst, "ref_seconds": round(duration(ref), 2), "got_seconds": round(duration(got), 2)}


def explain(result: dict) -> str:
    names = {"kept": "kept footage", "cuts": "cut points", "length": "length", "layers": "captions, titles and zooms",
             "structure": "clips per track"}
    verdict = "passed" if result["passed"] else f"not yet (pass is {PASS:.0f})"
    return (f"{result['score']:.0f}/100, {verdict}. Weakest: {names[result['weakest']]} "
            f"({result['parts'][result['weakest']] * 100:.0f}%). Length {result['got_seconds']}s vs Claude's {result['ref_seconds']}s.")
