"""A stand-in for premiere-pro-mcp, for tests: same JSON-RPC over stdio, a tiny in-memory timeline.

Raw sequence "raw": one 20 s talking clip (talk.mp4) on V1 and A1. Its transcript has pauses of different
lengths. plan_pause_tightening keeps speech and shortens pauses longer than target_pause_seconds;
rebuild_from_keep_ranges lays those source ranges end to end, as Claude would apply a keep list.
"""
import copy
import json
import sys

WORDS = [("This", 0.5, 0.8), ("flat", 0.9, 1.3), ("in", 1.35, 1.5), ("Bashundhara", 1.6, 2.4),
         ("costs", 3.6, 4.0), ("less", 4.1, 4.4), ("than", 4.45, 4.6), ("you", 4.65, 4.8), ("think", 4.85, 5.3),
         ("Here", 7.9, 8.2), ("is", 8.25, 8.4), ("why", 8.45, 8.9), ("the", 9.6, 9.7), ("price", 9.75, 10.2),
         ("holds", 10.3, 10.8), ("Call", 13.5, 13.8), ("MRA", 13.9, 14.5), ("today", 14.6, 15.1)]


def clip(cid, start, end, cin, cout):
    return {"id": cid, "name": "talk.mp4", "media_basename": "talk.mp4", "start_seconds": round(start, 4),
            "end_seconds": round(end, 4), "in_seconds": round(cin, 4), "out_seconds": round(cout, 4), "disabled": False}


SEQS = {"seq-raw": {"name": "raw", "tracks": [
    {"type": "video", "index": 0, "clips": [clip("v1", 0, 20, 0, 20)]},
    {"type": "audio", "index": 0, "clips": [clip("a1", 0, 20, 0, 20)]}]}}
COUNTER = [0]
CALLS = []


def find(sid):
    for k, s in SEQS.items():
        if k == sid or s["name"] == sid:
            return k, s
    raise KeyError(f"Sequence not found: {sid}")


def keep_ranges(target):
    out = []
    for i, (_, s, e) in enumerate(WORDS):
        if out and s - out[-1][1] <= target + 1e-9:
            out[-1][1] = e
        else:
            if out:
                out[-1][1] += target / 2
                s -= target / 2
            out.append([s, e])
    return [{"start_seconds": round(a, 4), "end_seconds": round(b, 4)} for a, b in out]


def tool(name, a):
    CALLS.append(name)
    if name == "get_project_info":
        return {"name": "MRA reels", "sequences": [{"id": k, "name": s["name"]} for k, s in SEQS.items()]}
    if name == "duplicate_sequence":
        k, s = find(a["sequence_id"])
        COUNTER[0] += 1
        nk = f"seq-copy{COUNTER[0]}"
        SEQS[nk] = copy.deepcopy(s)
        SEQS[nk]["name"] = s["name"] + " Copy"
        return {"id": nk, "name": SEQS[nk]["name"]}
    if name == "set_active_sequence":
        find(a["sequence_id"])
        return {"active": a["sequence_id"]}
    if name == "delete_sequence":
        k, _ = find(a["sequence_id"])
        del SEQS[k]
        return {"deleted": k}
    if name == "get_sequence_structure":
        k, s = find(a.get("sequence_id", "seq-raw"))
        off = a.get("offset", 0)
        page = []
        more = False
        for t in s["tracks"]:
            page.append({**t, "clips": t["clips"][off:off + 3]})
            more = more or len(t["clips"]) > off + 3
        return {"sequence_id": k, "frame_rate": 30, "tracks": page, "pagination": {"nextOffset": off + 3 if more else None}}
    if name == "get_clip_transcript_uxp":
        return {"word_timeline": {"source_project_item_id": "item-talk", "transcript_revision": "sha256:" + "a" * 64,
                                  "words": [{"text": w, "start_seconds": s, "end_seconds": e} for w, s, e in WORDS],
                                  "duration_seconds": 20, "speakers": []}}
    if name == "plan_pause_tightening":
        if not a.get("word_timeline", {}).get("words"):
            raise ValueError("word_timeline is required")
        return {"keep_ranges": keep_ranges(float(a.get("target_pause_seconds", 0.4))), "removed_seconds": 0}
    if name == "rebuild_from_keep_ranges":
        k, s = find(a["sequence_id"])
        t = 0.0
        v, au = [], []
        for i, r in enumerate(a["keep_ranges"]):
            d = r["end_seconds"] - r["start_seconds"]
            v.append(clip(f"v{i}", t, t + d, r["start_seconds"], r["end_seconds"]))
            au.append(clip(f"a{i}", t, t + d, r["start_seconds"], r["end_seconds"]))
            t += d
        s["tracks"] = [{"type": "video", "index": 0, "clips": v}, {"type": "audio", "index": 0, "clips": au}]
        return {"clips": len(v), "duration_seconds": round(t, 4)}
    if name == "explode":
        raise ValueError("Premiere said no")
    raise ValueError(f"unknown tool {name}")


def main():
    for line in sys.stdin:
        msg = json.loads(line)
        if "id" not in msg:
            continue
        m, p = msg.get("method"), msg.get("params") or {}
        try:
            if m == "initialize":
                res = {"protocolVersion": p.get("protocolVersion"), "serverInfo": {"name": "fake-premiere", "version": "0"},
                       "capabilities": {"tools": {}}}
            elif m == "tools/list":
                res = {"tools": [{"name": n, "inputSchema": {"type": "object"}} for n in
                                 ("get_project_info", "duplicate_sequence", "get_sequence_structure", "plan_pause_tightening")]}
            elif m == "tools/call":
                try:
                    out = tool(p["name"], p.get("arguments") or {})
                    res = {"content": [{"type": "text", "text": json.dumps(out)}]}
                except (KeyError, ValueError) as e:
                    res = {"content": [{"type": "text", "text": str(e).strip("'\"")}], "isError": True}
            else:
                raise ValueError("no method")
            reply = {"jsonrpc": "2.0", "id": msg["id"], "result": res}
        except Exception as e:
            reply = {"jsonrpc": "2.0", "id": msg["id"], "error": {"code": -32601, "message": str(e)}}
        print("[fake] log line that is not JSON")
        print(json.dumps(reply), flush=True)


if __name__ == "__main__":
    main()
