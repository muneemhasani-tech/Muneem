import json
import os
import shutil
import sys

import pytest

from premiere import recipe as rc
from premiere import runner, score, teach, traces
from premiere.mcp_client import McpClient, McpError
from premiere.proxy import Recorder, live_trace

FAKE = [sys.executable, os.path.join(os.path.dirname(__file__), "fake_premiere.py")]
WT = {"source_project_item_id": "item-talk", "transcript_revision": "sha256:" + "a" * 64,
      "words": [{"text": "Hi", "start_seconds": 0.5, "end_seconds": 0.8}], "duration_seconds": 20, "speakers": []}
KEEP = [{"start_seconds": 0.35, "end_seconds": 2.55}, {"start_seconds": 3.45, "end_seconds": 5.45}]


def jl(*events):
    return [json.dumps(e) for e in events]


def use(i, name, args):
    return {"type": "assistant", "timestamp": f"2026-12-01T10:00:0{i}Z",
            "message": {"content": [{"type": "tool_use", "id": f"t{i}", "name": name, "input": args}]}}


def result(i, value, err=False):
    return {"type": "user", "timestamp": f"2026-12-01T10:00:0{i}Z",
            "message": {"content": [{"type": "tool_result", "tool_use_id": f"t{i}", "is_error": err,
                                     "content": [{"type": "text", "text": json.dumps(value) if not isinstance(value, str) else value}]}]}}


def claude_session():
    """What Claude Code's log looks like after Claude tightened pauses on 'Bashundhara talk'."""
    return jl(
        use(1, "mcp__premiere-pro__get_project_info", {}), result(1, {"name": "MRA reels", "sequences": []}),
        use(2, "mcp__premiere-pro__get_clip_transcript_uxp", {"sequence_id": "Bashundhara talk", "clip_id": "clip-000123"}),
        result(2, {"word_timeline": WT}),
        use(3, "Bash", {"command": "ls"}), result(3, "ok"),
        use(4, "mcp__premiere-pro__plan_pause_tightening", {"word_timeline": WT, "target_pause_seconds": 0.3}),
        result(4, {"keep_ranges": KEEP}),
        use(5, "mcp__premiere-pro__execute_extendscript", {"script": "app.quit()"}), result(5, "done"),
        use(6, "mcp__premiere-pro__ripple_delete", {"clip_id": "nope"}), result(6, "Clip not found", err=True),
        use(7, "mcp__premiere-pro__rebuild_from_keep_ranges", {"sequence_id": "Bashundhara talk", "keep_ranges": KEEP}),
        result(7, {"clips": 2}),
    )


# ---- traces

def test_trace_from_claude_code_log():
    t = traces.from_claude_code_jsonl(claude_session(), source="x.jsonl")
    assert [c["tool"] for c in t["calls"]] == ["get_project_info", "get_clip_transcript_uxp", "plan_pause_tightening",
                                               "execute_extendscript", "ripple_delete", "rebuild_from_keep_ranges"]
    assert t["calls"][4]["ok"] is False and t["calls"][2]["result"] == {"keep_ranges": KEEP}
    assert "6 Premiere calls (1 failed)" in traces.summary(t)
    assert traces.from_claude_code_jsonl(jl(use(1, "Bash", {}), result(1, "x"))) is None


def test_premiere_tool_names():
    assert traces.premiere_tool("mcp__premiere-pro__add_keyframe") == "add_keyframe"
    assert traces.premiere_tool("mcp__my_premiere_box__cut") == "cut"
    assert traces.premiere_tool("mcp__gmail__search") is None


def test_import_all_scans_claude_code_projects(tmp_path):
    proj = tmp_path / ".claude" / "projects" / "C--Users-user-reels"
    proj.mkdir(parents=True)
    (proj / "a.jsonl").write_text("\n".join(claude_session()))
    (proj / "b.jsonl").write_text("\n".join(jl(use(1, "Bash", {}))))
    saved = traces.import_all(str(tmp_path / "out"), home=str(tmp_path))
    assert len(saved) == 1 and json.load(open(saved[0]))["calls"]


# ---- recipes

def test_distill_links_inputs_knobs_and_drops():
    r = rc.distill(traces.from_claude_code_jsonl(claude_session()), "pauses")
    tools = [s["tool"] for s in r["steps"]]
    assert tools == ["get_clip_transcript_uxp", "plan_pause_tightening", "rebuild_from_keep_ranges"]
    assert r["inputs"]["sequence"] == "Bashundhara talk"
    s1, s2, s3 = r["steps"]
    assert s1["args"]["sequence_id"] == "${inputs.sequence}"
    assert s2["args"]["word_timeline"] == "${s1.result.word_timeline}"
    assert s2["args"]["target_pause_seconds"] == "${knobs.target_pause_seconds}"
    assert s3["args"]["keep_ranges"] == "${s2.result.keep_ranges}" and s3["kind"] == "edit"
    assert r["knobs"]["target_pause_seconds"]["value"] == 0.3
    joined = " ".join(r["dropped"])
    assert "execute_extendscript (not allowed" in joined and "ripple_delete (failed" in joined
    assert "get_project_info (a look" in joined
    assert rc.problems(r) == []


def test_fill_and_problems():
    scope = {"inputs": {"sequence": "copy1"}, "knobs": {"gap": 0.25}, "s1": {"result": {"a": [{"b": 7}]}}}
    assert rc.fill({"x": "${s1.result.a[0].b}", "y": "${knobs.gap}", "z": "seq ${inputs.sequence}!"}, scope) == \
        {"x": 7, "y": 0.25, "z": "seq copy1!"}
    with pytest.raises(KeyError):
        rc.fill("${s1.result.missing}", scope)
    bad = {"inputs": {}, "knobs": {}, "steps": [{"id": "s1", "tool": "execute_extendscript", "args": {"a": "${s2.result}"}},
                                                {"id": "s2", "tool": "x", "args": {"k": "${knobs.nope}"}}]}
    msgs = " ".join(rc.problems(bad))
    assert "not allowed" in msgs and "uses s2 before it runs" in msgs and "unknown knob nope" in msgs


def test_denied_tools():
    assert rc.denied("delete_sequence") and rc.denied("transcribe_audio") and not rc.denied("ripple_delete")
    assert rc.kind("get_sequence_structure") == "read" and rc.kind("plan_captions") == "plan" and rc.kind("add_keyframe") == "edit"


# ---- score

def snap(ranges, fps=30, upper=0):
    t, v = 0.0, []
    for a, b in ranges:
        v.append({"start_seconds": t, "end_seconds": t + b - a, "in_seconds": a, "out_seconds": b, "media_basename": "talk.mp4"})
        t += b - a
    tracks = [{"type": "video", "index": 0, "clips": v}, {"type": "audio", "index": 0, "clips": copy_clips(v)}]
    if upper:
        tracks.append({"type": "video", "index": 1, "clips": [{"start_seconds": i, "end_seconds": i + 0.5} for i in range(upper)]})
    return {"frame_rate": fps, "tracks": tracks}


def copy_clips(v):
    return [dict(c) for c in v]


def test_score_identical_is_100():
    s = snap([(0, 2), (3, 5)], upper=3)
    r = score.compare(s, s)
    assert r["score"] == 100.0 and r["passed"]


def test_score_drops_for_different_edits():
    ref = snap([(0.5, 2.4), (3.6, 5.3), (7.9, 10.8)], upper=4)
    close = snap([(0.5, 2.43), (3.6, 5.3), (7.9, 10.8)], upper=4)
    far = snap([(0, 20)])
    assert score.compare(ref, close)["score"] > 95
    r = score.compare(ref, far)
    assert r["score"] < 50 and not r["passed"]
    assert "not yet" in score.explain(r)


def test_normalize_shapes():
    paged = [{"frame_rate": 25, "tracks": [{"type": "video", "index": 0, "clips": [{"start_seconds": 0, "end_seconds": 1}]}]},
             {"tracks": [{"type": "video", "index": 0, "clips": [{"start_seconds": 1, "end_seconds": 2}]}]}]
    n = score.normalize(paged)
    assert n["fps"] == 25 and len(n["tracks"][0]["clips"]) == 2
    flat = score.normalize({"result": {"frameRate": 30, "clips": [
        {"start": {"seconds": 0}, "end": {"seconds": 2}, "trackType": "audio", "trackIndex": 0, "name": "C:\\x\\talk.mp4"}]}})
    assert flat["tracks"][0]["type"] == "audio" and flat["tracks"][0]["clips"][0]["media"] == "talk.mp4"
    assert score.normalize({"videoTracks": [{"clips": [{"start": 0, "end": {"ticks": 254016000000}}]}]})["tracks"][0]["clips"][0]["end"] == 1.0


# ---- client, runner and practice against the stand-in Premiere

@pytest.fixture
def client():
    c = McpClient(FAKE, env=dict(os.environ), timeout=20).start()
    yield c
    c.close()


def test_client_calls_and_errors(client):
    assert client.server_info["name"] == "fake-premiere"
    assert len(client.list_tools()) == 4
    assert client.call("get_project_info")["name"] == "MRA reels"
    with pytest.raises(McpError, match="Premiere said no"):
        client.call("explode")


def recipe_from_claude():
    return rc.distill(traces.from_claude_code_jsonl(claude_session()), "pauses")


def test_runner_edits_a_copy_and_leaves_the_original(client):
    out = runner.run(client, recipe_from_claude(), "raw")
    assert out["copy_id"].startswith("seq-copy")
    n = score.normalize(out["snapshot"])
    assert len(n["tracks"][0]["clips"]) == 5 and score.duration(n) < 12
    raw = score.normalize(runner.snapshot(client, "raw"))
    assert score.duration(raw) == 20 and len(raw["tracks"][0]["clips"]) == 1


def test_runner_plan_only_stops_before_edits(client):
    out = runner.run(client, recipe_from_claude(), "raw", plan_only=True)
    assert [l["tool"] for l in out["log"]] == ["duplicate_sequence", "get_clip_transcript_uxp", "plan_pause_tightening"]
    assert score.duration(score.normalize(out["snapshot"])) == 20


def test_runner_reports_the_failing_step(client):
    r = recipe_from_claude()
    r["steps"].append({"id": "s9", "tool": "explode", "kind": "edit", "args": {}})
    with pytest.raises(runner.StepFailed) as e:
        runner.run(client, r, "raw")
    assert "s9 (explode)" in str(e.value) and e.value.log[-1]["ok"] is False


@pytest.fixture
def lessons(tmp_path, monkeypatch):
    src = os.path.join(os.path.dirname(os.path.dirname(__file__)), "premiere", "syllabus.json")
    shutil.copy(src, tmp_path / "syllabus.json")
    for d in ("recipes", "refs", "traces"):
        (tmp_path / d).mkdir()
    monkeypatch.setattr(teach, "HERE", str(tmp_path))
    return tmp_path


def test_syllabus_shape():
    s = json.load(open(os.path.join(os.path.dirname(os.path.dirname(__file__)), "premiere", "syllabus.json")))
    ids = [l["id"] for l in s["lessons"]]
    assert len(ids) == 10 and ids[0] == "v01-read" and ids[-1] == "v10-full" and s["pass"] == 90


def test_practice_learns_claudes_pause_length(client, lessons):
    # Claude's finished edit used 0.3 s pauses; ZeroBrain's recipe starts at 0.5 and must find it
    claude = runner.run(client, recipe_from_claude(), "raw", knobs={"target_pause_seconds": 0.3})
    teach.capture_reference(client, "v02-pauses", claude["copy_id"])
    r = recipe_from_claude()
    r["knobs"]["target_pause_seconds"].update(value=0.5, min=0.1, max=0.8, step=0.1)
    rc.save(r, str(lessons / "recipes" / "pauses.json"))
    s = teach.syllabus()
    l = next(x for x in s["lessons"] if x["id"] == "v02-pauses")
    l.update(recipe="pauses", raw="raw")
    teach.save_syllabus(s)
    assert teach.ready(l) is None
    out = teach.practice(client, "v02", budget=8, now="2026-12-22T23:00")
    assert out["passed"] and out["score"] >= 99 and abs(out["knobs"]["target_pause_seconds"] - 0.3) < 1e-6
    assert rc.load(str(lessons / "recipes" / "pauses.json"))["knobs"]["target_pause_seconds"]["value"] == pytest.approx(0.3)
    assert json.load(open(lessons / "needs_claude.json")) == []
    seqs = [x["id"] for x in client.call("get_project_info")["sequences"]]
    assert out["copy"] in seqs and claude["copy_id"] in seqs and "seq-raw" in seqs
    assert len([x for x in seqs if x.startswith("seq-copy")]) == 2  # practice copies tidied, best kept
    assert "passed" in teach.status_text()


def test_practice_queues_a_lesson_it_cannot_learn(client, lessons):
    claude = runner.run(client, recipe_from_claude(), "raw", knobs={"target_pause_seconds": 0.3})
    teach.capture_reference(client, "v02-pauses", claude["copy_id"])
    r = recipe_from_claude()
    r["knobs"] = {}
    r["steps"][1]["args"]["target_pause_seconds"] = 3.0
    rc.save(r, str(lessons / "recipes" / "pauses.json"))
    s = teach.syllabus()
    next(x for x in s["lessons"] if x["id"] == "v02-pauses").update(recipe="pauses", raw="raw")
    teach.save_syllabus(s)
    out = teach.practice(client, "v02-pauses", budget=3)
    assert not out["passed"] and out["tries"] == 1
    q = json.load(open(lessons / "needs_claude.json"))
    assert q[0]["lesson"] == "v02-pauses" and q[0]["recipe"] == "pauses"


def test_practice_skips_lessons_without_answers(client, lessons):
    out = teach.practice(client, "v05-zooms")
    assert out["skipped"] and "recipe" in out["needs"]


def test_cli_status_and_distill(lessons, capsys):
    from premiere import cli
    tr = traces.from_claude_code_jsonl(claude_session())
    json.dump(tr, open(lessons / "traces" / f"trace-{tr['id']}.json", "w"))
    assert cli.main(["--json", "distill", tr["id"], "pauses"]) == 0
    out = json.loads(capsys.readouterr().out.strip())
    assert out["steps"] == 3 and out["knobs"] == ["target_pause_seconds"]
    assert cli.main(["status"]) == 0
    assert "v01-read" in capsys.readouterr().out


def test_proxy_records_calls(tmp_path):
    p = tmp_path / "live.jsonl"
    rec = Recorder(str(p))
    rec.request({"jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": {"name": "add_keyframe", "arguments": {"t": 1}}})
    rec.request({"jsonrpc": "2.0", "id": 5, "method": "tools/list"})
    rec.reply({"jsonrpc": "2.0", "id": 4, "result": {"content": [{"type": "text", "text": "{\"ok\": 1}"}]}})
    rec.reply({"jsonrpc": "2.0", "id": 5, "result": {"tools": []}})
    t = live_trace(str(p))
    assert len(t["calls"]) == 1 and t["calls"][0]["tool"] == "add_keyframe" and t["calls"][0]["result"] == {"ok": 1}


# ---- the Mac: Claude Desktop's MCP log, and the video worker

def desktop_log():
    c = lambda i, name, args: (f'2026-12-21T10:00:0{i}.000Z [premiere-pro] [info] Message from client: '
                               + json.dumps({"method": "tools/call", "params": {"name": name, "arguments": args}, "jsonrpc": "2.0", "id": i}) + " { metadata: undefined }")
    s = lambda i, value, err=False: (f'2026-12-21T10:00:0{i}.500Z [premiere-pro] [info] Message from server: '
                                     + json.dumps({"jsonrpc": "2.0", "id": i, "result": {"content": [{"type": "text", "text": json.dumps(value)}], "isError": err}}))
    return [
        "2026-12-21T09:59:59.000Z [premiere-pro] [info] Initializing server...",
        c(1, "get_clip_transcript_uxp", {"sequence_id": "Purbachal plot", "clip_id": "clip-000777"}), s(1, {"word_timeline": WT}),
        c(2, "plan_pause_tightening", {"word_timeline": WT, "target_pause_seconds": 0.25}), s(2, {"keep_ranges": KEEP}),
        '2026-12-21T10:00:03.000Z [premiere-pro] [info] Message from client: {"method":"tools/list","jsonrpc":"2.0","id":3}',
        c(4, "rebuild_from_keep_ranges", {"sequence_id": "Purbachal plot", "keep_ranges": KEEP}), s(4, "Sequence locked", err=True),
        c(5, "rebuild_from_keep_ranges", {"sequence_id": "Purbachal plot", "keep_ranges": KEEP}), s(5, {"clips": 2}),
        c(6, "export_frame", {"time": 3}),
    ]


def test_trace_from_claude_desktop_log_on_the_mac():
    t = traces.from_desktop_log(desktop_log(), source="mcp-server-premiere-pro.log")
    assert [c["tool"] for c in t["calls"]] == ["get_clip_transcript_uxp", "plan_pause_tightening", "rebuild_from_keep_ranges",
                                               "rebuild_from_keep_ranges", "export_frame"]
    assert [c["ok"] for c in t["calls"]] == [True, True, False, True, False]
    assert t["calls"][1]["result"] == {"keep_ranges": KEEP} and t["started"] == "2026-12-21T10:00:01.000Z"
    r = rc.distill(t, "pauses-mac")
    assert [s["tool"] for s in r["steps"]] == ["get_clip_transcript_uxp", "plan_pause_tightening", "rebuild_from_keep_ranges"]
    assert r["knobs"]["target_pause_seconds"]["value"] == 0.25


def test_import_all_finds_mac_desktop_logs(tmp_path):
    logs = tmp_path / "Library" / "Logs" / "Claude"
    logs.mkdir(parents=True)
    (logs / "mcp-server-premiere-pro.log").write_text("\n".join(desktop_log()))
    (logs / "mcp-server-gmail.log").write_text("\n".join(desktop_log()))
    saved = traces.import_all(str(tmp_path / "out"), home=str(tmp_path))
    assert len(saved) == 1 and "premiere-pro" in json.load(open(saved[0]))["source"]


def test_client_command_suits_the_platform():
    from premiere import mcp_client
    assert mcp_client.DEFAULT_COMMAND == (["cmd", "/c", "premiere-pro-mcp"] if sys.platform == "win32" else ["premiere-pro-mcp"])


from premiere import worker


def test_worker_only_runs_the_edit_commands():
    ok = [["--json", "status"], ["--json", "doctor"], ["--json", "import-traces"], ["--json", "practice", "all"],
          ["--json", "run", "mra-reel", "Talk 1"], ["--json", "run", "mra-reel", "Talk 1", "--plan"]]
    bad = [["status"], ["--json", "distill", "x", "y"], ["--json", "run", "r", "s", "--server", "sh"], ["--json", "practice", "a", "b"],
           ["--json", "run", "r", "--plan", "s"], ["--json", "status", "--server=x"], "--json status", ["--json", "run", "r", "s" * 300]]
    assert all(worker.allowed(a) for a in ok)
    assert not any(worker.allowed(a) for a in bad)


def test_worker_summaries():
    assert "Edited a copy of Talk 1 in 9s" in worker.summarize(["--json", "run", "r", "Talk 1"], True, '{"steps": 3, "seconds": 9, "length": 31.5}')
    assert "Planned on a copy" in worker.summarize(["--json", "run", "r", "T", "--plan"], True, '{"steps": 2, "plan_only": true}')
    assert "✅ v02-pauses: 97/100" in worker.summarize(["--json", "practice", "all"], True,
                                                       '{"results": [{"lesson": "v02-pauses", "passed": true, "summary": "97/100"}, {"lesson": "v05", "skipped": true}]}')
    assert "couldn't finish" in worker.summarize(["--json", "doctor"], False, "McpError: the Premiere MCP server closed")


class FakeEdge(worker.Edge):
    def __init__(self, jobs):
        super().__init__("https://edge.example", "k" * 20)
        self.jobs, self.reports = list(jobs), []

    def next_job(self):
        return self.jobs.pop(0) if self.jobs else None

    def done(self, jid, ok, text):
        self.reports.append((jid, ok, text))


def test_worker_runs_a_job_and_reports(lessons):
    seen = []
    edge = FakeEdge([{"id": 7, "args": ["--json", "run", "pauses", "Talk 1"], "label": "edit"},
                     {"id": 8, "args": ["--json", "rm", "-rf"], "label": "?"}])
    runner = lambda a: (seen.append(a), (True, '{"steps": 3, "seconds": 4, "length": 10}'))[1]
    from datetime import datetime as dt
    clock = lambda: dt(2026, 12, 22, 9, 0)
    worker.loop(edge, once=True, runner=runner, clock=clock, sleep=lambda s: None)
    worker.loop(edge, once=True, runner=runner, clock=clock, sleep=lambda s: None)
    assert seen == [["--json", "run", "pauses", "Talk 1"]]
    assert edge.reports[0][:2] == (7, True) and "copy of Talk 1" in edge.reports[0][2]
    assert edge.reports[1][:2] == (8, False) and "refused" in edge.reports[1][2]


def test_worker_practises_once_a_night(lessons):
    from datetime import datetime as dt
    runs = []
    runner = lambda a: (runs.append(a), (True, '{"results": []}'))[1]
    edge = FakeEdge([])
    worker.loop(edge, once=True, runner=runner, clock=lambda: dt(2026, 12, 22, 21, 0), sleep=lambda s: None)
    assert runs == []
    worker.loop(edge, once=True, runner=runner, clock=lambda: dt(2026, 12, 22, 22, 45), sleep=lambda s: None)
    worker.loop(edge, once=True, runner=runner, clock=lambda: dt(2026, 12, 22, 23, 30), sleep=lambda s: None)
    assert runs == [["--json", "practice", "all"]]
    worker.loop(edge, once=True, runner=runner, clock=lambda: dt(2026, 12, 23, 22, 31), sleep=lambda s: None)
    assert len(runs) == 2


def test_worker_edge_requests_carry_the_key():
    sent = []

    class R:
        def __init__(self, body):
            self.body = body

        def __enter__(self):
            return self

        def __exit__(self, *a):
            return False

        def read(self):
            return self.body

    def opener(req, timeout):
        sent.append((req.full_url, req.get_header("X-video-key"), json.loads(req.data)))
        return R(b'{"job": {"id": 1, "args": ["--json", "status"], "label": "s"}}')

    e = worker.Edge("https://edge.example/", "k" * 20, opener=opener)
    assert e.next_job()["id"] == 1
    e.done(1, True, "hi")
    assert sent[0][:2] == ("https://edge.example/video/next", "k" * 20)
    assert sent[1][0] == "https://edge.example/video/done" and sent[1][2] == {"id": 1, "ok": True, "text": "hi"}
