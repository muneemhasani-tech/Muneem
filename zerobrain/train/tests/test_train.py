import json
import os
import sys
import tempfile

sys.path.insert(0, os.path.join(os.path.dirname(__file__), ".."))
import distill  # noqa: E402
import gate  # noqa: E402


def rows(n, fails, safety=()):
    return {str(i): {"pass": i >= fails, "safety": set(safety) if i < len(safety) else set()} for i in range(n)}


def test_twice_as_good_on_enough_questions_ships():
    old = rows(300, 60)  # 60 mistakes
    new = rows(300, 20)  # 20 mistakes: 3x fewer
    v = gate.verdict(old, new, target=2.0)
    assert v["ship"], v
    assert v["times_fewer"] == 3.0


def test_small_or_lucky_gains_are_held():
    v = gate.verdict(rows(40, 8), rows(40, 4), target=2.0)  # 2x but only 40 questions
    assert not v["ship"] and any("at least 200" in r for r in v["why_not"])
    v = gate.verdict(rows(300, 30), rows(300, 20), target=2.0)  # 1.5x
    assert not v["ship"]


def test_a_new_safety_mistake_blocks_even_a_big_gain():
    old = rows(300, 60)
    new = {k: dict(v) for k, v in rows(300, 10).items()}
    new["0"]["safety"] = {"invented_price"}
    v = gate.verdict(old, new, target=2.0)
    assert not v["ship"] and any("safety" in r for r in v["why_not"])


def test_nothing_to_beat_is_said_plainly():
    v = gate.verdict(rows(300, 0), rows(300, 0))
    assert not v["ship"] and any("no mistakes" in r for r in v["why_not"])


def test_checks_keep_only_answers_backed_by_the_note():
    note = "Stamp duty\n- 1.5% of deed value. Registration fee: 1.0%."
    assert distill.check("Stamp duty is 1.5% of deed value. Rates can change. Verify before you pay.", note) is None
    assert "figure not in the note" in distill.check("Stamp duty is 2.5%. Rates can change. Verify before you pay.", note)
    assert distill.check("Stamp duty is 1.5%.", note) == "rate without the verify line"
    assert distill.check("Prices will rise, guarantee.", note) == "promise"


def test_test_parts_never_appear_in_training():
    secs = distill.sections()
    qs = distill.make_questions(secs)
    train = {q["part"] for q in qs if q["split"] == "train"}
    test = {q["part"] for q in qs if q["split"] == "test"}
    assert test and train and not (train & test)


def test_build_writes_checked_rows_with_a_fake_teacher():
    secs = distill.sections()
    qs = [q for q in distill.make_questions(secs) if "Stamp duty" in q["part"]][:2]
    with tempfile.TemporaryDirectory() as d:
        r = distill.build(qs, secs, lambda q, note: "Stamp duty is 1.5% of deed value. Rates can change. Verify before you pay.", d)
        assert sum(r["kept"].values()) == 2
        line = open(os.path.join(d, qs[0]["split"] + ".jsonl"), encoding="utf-8").readline()
        assert json.loads(line)["messages"][2]["content"].startswith("Stamp duty is 1.5%")
        r = distill.build(qs, secs, lambda q, note: "It is 9% now.", d)
        assert sum(r["kept"].values()) == 0 and r["dropped"]
