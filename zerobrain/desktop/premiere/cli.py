"""python -m premiere <command>   (run from the desktop folder, on Windows, with Premiere open)

  doctor                         is the Premiere MCP reachable, and what is open
  import-traces                  find Claude's Premiere edits in Claude Code's logs
  traces                         list the traces found so far
  distill <trace> <name>         make recipes/<name>.json from a trace
  lesson <id> --recipe R --raw S give a lesson its recipe and the raw sequence Claude started from
  reference <id> <sequence>      save Claude's finished sequence as the lesson's answer
  run <recipe> <sequence> [--plan]  edit a copy of <sequence> with a recipe (--plan stops before edits)
  practice [<id>|all] [--budget N]  the practice loop for one lesson or all ready ones
  status                         every lesson and its best score

Add --json for one machine-readable line (ZeroBrain's /edit command uses it).
"""
from __future__ import annotations

import argparse
import glob
import json
import os
import sys

from . import recipe as rc
from . import runner, score, teach, traces
from .mcp_client import McpClient


def _client(args):
    cmd = args.server.split() if args.server else None
    return McpClient(cmd)


def _out(args, data, text: str) -> None:
    print(json.dumps(data) if args.json else text)


def _trace_path(tid: str) -> str:
    for p in [teach.path("traces", f"trace-{tid}.json"), teach.path("traces", tid), teach.path("traces", tid + ".json"),
              teach.path("traces", tid + ".jsonl"), tid]:
        if os.path.exists(p):
            return p
    raise SystemExit(f"no trace {tid} (try: traces)")


def _load_trace(p: str) -> dict:
    if p.endswith(".jsonl"):
        from .proxy import live_trace
        return live_trace(p)
    return traces.load(p)


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(prog="premiere", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--server", default=os.environ.get("ZB_PREMIERE_SERVER", ""), help="command that starts the MCP server")
    sub = ap.add_subparsers(dest="cmd", required=True)
    sub.add_parser("doctor")
    p = sub.add_parser("import-traces"); p.add_argument("--home", default=None)
    sub.add_parser("traces")
    p = sub.add_parser("distill"); p.add_argument("trace"); p.add_argument("name"); p.add_argument("--about", default="")
    p = sub.add_parser("lesson"); p.add_argument("id"); p.add_argument("--recipe"); p.add_argument("--raw"); p.add_argument("--trace")
    p = sub.add_parser("reference"); p.add_argument("id"); p.add_argument("sequence")
    p = sub.add_parser("run"); p.add_argument("recipe"); p.add_argument("sequence"); p.add_argument("--plan", action="store_true")
    p = sub.add_parser("practice"); p.add_argument("id", nargs="?", default="all"); p.add_argument("--budget", type=int, default=8)
    p.add_argument("--keep-copies", action="store_true")
    sub.add_parser("status")
    args = ap.parse_args(argv)

    if args.cmd == "import-traces":
        saved = traces.import_all(teach.path("traces"), args.home)
        found = [traces.summary(traces.load(s)) for s in saved]
        _out(args, {"traces": len(saved)}, f"{len(saved)} sessions with Premiere edits:\n" + "\n".join(found))
        return 0
    if args.cmd == "traces":
        rows = []
        for f in sorted(glob.glob(teach.path("traces", "*"))):
            rows.append(traces.summary(_load_trace(f)))
        _out(args, {"traces": rows}, "\n".join(rows) or "No traces yet. Run: import-traces")
        return 0
    if args.cmd == "distill":
        r = rc.distill(_load_trace(_trace_path(args.trace)), args.name, args.about)
        dest = teach.path("recipes", args.name + ".json")
        rc.save(r, dest)
        text = (f"Saved recipes/{args.name}.json: {len(r['steps'])} steps, inputs {list(r['inputs'])}, "
                f"knobs {list(r['knobs'])}.\nLeft out: " + ("; ".join(r["dropped"]) or "nothing"))
        _out(args, {"steps": len(r["steps"]), "inputs": r["inputs"], "knobs": list(r["knobs"]), "dropped": r["dropped"]}, text)
        return 0
    if args.cmd == "lesson":
        s = teach.syllabus()
        l = next((x for x in s["lessons"] if x["id"] == args.id), None)
        if not l:
            raise SystemExit(f"no lesson {args.id}")
        for k in ("recipe", "raw", "trace"):
            if getattr(args, k):
                l[k] = getattr(args, k)
        teach.save_syllabus(s)
        _out(args, l, f"{l['id']}: recipe {l.get('recipe')}, raw {l.get('raw')}. Still needs: {teach.ready(l) or 'nothing'}")
        return 0
    if args.cmd == "status":
        _out(args, {"lessons": teach.status()}, teach.status_text())
        return 0

    with _client(args) as c:
        if args.cmd == "doctor":
            tools = c.list_tools()
            info = c.call("get_project_info", {})
            name = info.get("name") if isinstance(info, dict) else None
            seqs = info.get("sequences") if isinstance(info, dict) else None
            data = {"server": c.server_info, "tools": len(tools), "project": name,
                    "sequences": [s.get("name") for s in seqs][:20] if isinstance(seqs, list) else None}
            _out(args, data, f"Connected to {c.server_info.get('name', 'the Premiere MCP')} with {len(tools)} tools. "
                             f"Project: {name or 'none open'}.")
        elif args.cmd == "reference":
            res = teach.capture_reference(c, args.id, args.sequence)
            _out(args, res, f"Saved Claude's edit for {args.id}: {res['clips']} clips, {res['seconds']}s.")
        elif args.cmd == "run":
            r = rc.load(teach.path("recipes", args.recipe + ".json"))
            out = runner.run(c, r, args.sequence, plan_only=args.plan)
            n = score.normalize(out["snapshot"])
            data = {"copy": out["copy_id"], "steps": len(out["log"]) - 1, "seconds": out["seconds"],
                    "length": round(score.duration(n), 2), "plan_only": out["plan_only"]}
            _out(args, data, f"Done in {out['seconds']}s on a copy of {args.sequence} ({out['copy_id']}): "
                             f"{data['steps']} steps, {data['length']}s long. The original is untouched.")
        elif args.cmd == "practice":
            ids = [l["id"] for l in teach.syllabus()["lessons"]] if args.id == "all" else [args.id]
            results = [teach.practice(c, i, budget=args.budget, tidy=not args.keep_copies) for i in ids]
            done = [r for r in results if not r.get("skipped")]
            lines = [f"{r['lesson']}: {r.get('summary', '')}" for r in done] or ["No lesson is ready yet. See: status"]
            _out(args, {"results": results}, "\n".join(lines))
    return 0


if __name__ == "__main__":
    sys.exit(main())
