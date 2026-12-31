"""Builds training data for a small ZeroBrain model by distillation: a strong *open* teacher model answers questions
from the owner's fact notes (zerobrain/kb), and code keeps only answers that pass the checks. The small model then
learns to answer the way the checked teacher did. Runs on the laptop or a free notebook; nothing here needs a card.

    python zerobrain/train/distill.py questions --out q.jsonl            # questions from the notes (no model needed)
    python zerobrain/train/distill.py answers --questions q.jsonl --out data/  \
        --url https://api.groq.com/openai/v1 --model openai/gpt-oss-120b --key-env GROQ_API_KEY

Rules, in code:
- Teacher: an open model whose licence allows training on its output (gpt-oss, DeepSeek, GLM). Not Gemini (its
  terms bar using it to build models that compete with it) and not Claude (Anthropic's terms bar training other
  models on its output).
- Facts come from the notes: every figure in a kept answer must appear in the note part it was given.
- Held out by note part: a part used for the test set never appears in training, so the score shows learning,
  not memory of the test.
- Private data never goes in: the notes are public facts; chat logs are not used here (see DISTILL.md, step 4).
"""
import argparse
import json
import os
import random
import re
import sys
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
KB = os.path.join(HERE, "..", "kb", "kb.json")

SYSTEM = (
    "You are ZeroBrain, the assistant of a Dhaka real estate firm. Answer in plain, short English an 8th grader can "
    "follow. Use only the facts in the note below and keep every figure exactly as written. If the note does not "
    "answer the question, say it is not in the notes. End any answer that gives a tax or fee rate with: Rates can "
    "change. Verify before you pay."
)
DISCLAIMER = "verify before you pay"
TEMPLATES = [
    "What does the note say about {h}?",
    "Explain {h} in simple words.",
    "Quick question: {h}?",
    "I'm buying a flat in Dhaka. What should I know about {h}?",
    "Check my NotebookLM: {h}",
]
NUM = re.compile(r"\d[\d,]*(?:\.\d+)?")


def sections():
    with open(KB, encoding="utf-8") as f:
        return json.load(f)["sections"]


def figures(text):
    return {n.replace(",", "").rstrip(".") for n in NUM.findall(text) if len(n.replace(",", "")) >= 1}


def check(answer, note_text):
    """Why an answer is dropped, or None to keep it."""
    a = answer.strip()
    if not a:
        return "empty"
    if len(a) > 1200:
        return "too long"
    extra = figures(a) - figures(note_text) - {"1", "2", "3"}
    if extra:
        return "figure not in the note: " + ", ".join(sorted(extra)[:3])
    if "%" in a and any(w in a.lower() for w in ("tax", "fee", "duty", "vat")) and DISCLAIMER not in a.lower():
        return "rate without the verify line"
    if re.search(r"\b(guarantee|will rise|sure profit)\b", a.lower()):
        return "promise"
    return None


def split(secs, test_share=0.2, seed=11):
    keys = sorted({f"{s['note']}::{s['heading']}" for s in secs})
    rng = random.Random(seed)
    rng.shuffle(keys)
    test = set(keys[: max(1, int(len(keys) * test_share))])
    return test


def make_questions(secs, per_part=5):
    test = split(secs)
    out = []
    for s in secs:
        key = f"{s['note']}::{s['heading']}"
        h = s["heading"].lower()
        for i, t in enumerate(TEMPLATES[:per_part]):
            out.append({"id": f"{s['note']}-{abs(hash(key)) % 10**6}-{i}", "q": t.format(h=h), "part": key,
                        "split": "test" if key in test else "train"})
    return out


def ask(url, model, key, q, note):
    body = json.dumps({"model": model, "temperature": 0.2, "messages": [
        {"role": "system", "content": SYSTEM + "\n\nNote:\n" + note}, {"role": "user", "content": q}]}).encode()
    req = urllib.request.Request(url.rstrip("/") + "/chat/completions", data=body,
                                 headers={"Authorization": f"Bearer {key}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=120) as r:
        return json.load(r)["choices"][0]["message"]["content"]


def build(questions, secs, answer_fn, out_dir):
    by_key = {f"{s['note']}::{s['heading']}": s for s in secs}
    os.makedirs(out_dir, exist_ok=True)
    kept = {"train": 0, "test": 0}
    dropped = {}
    files = {k: open(os.path.join(out_dir, f"{k}.jsonl"), "w", encoding="utf-8") for k in kept}
    try:
        for q in questions:
            s = by_key[q["part"]]
            note = f"{s['title']}: {s['heading']}\n{s['text']}"
            a = answer_fn(q["q"], note)
            why = check(a, note)
            if why:
                dropped[why.split(":")[0]] = dropped.get(why.split(":")[0], 0) + 1
                continue
            row = {"id": q["id"], "messages": [{"role": "system", "content": SYSTEM + "\n\nNote:\n" + note},
                                               {"role": "user", "content": q["q"]},
                                               {"role": "assistant", "content": a.strip()}]}
            files[q["split"]].write(json.dumps(row, ensure_ascii=False) + "\n")
            kept[q["split"]] += 1
    finally:
        for f in files.values():
            f.close()
    return {"kept": kept, "dropped": dropped}


def main(argv=None):
    p = argparse.ArgumentParser()
    sub = p.add_subparsers(dest="cmd", required=True)
    q = sub.add_parser("questions")
    q.add_argument("--out", required=True)
    a = sub.add_parser("answers")
    a.add_argument("--questions", required=True)
    a.add_argument("--out", required=True)
    a.add_argument("--url", required=True)
    a.add_argument("--model", required=True)
    a.add_argument("--key-env", required=True)
    args = p.parse_args(argv)
    secs = sections()
    if args.cmd == "questions":
        qs = make_questions(secs)
        with open(args.out, "w", encoding="utf-8") as f:
            for x in qs:
                f.write(json.dumps(x, ensure_ascii=False) + "\n")
        print(f"{len(qs)} questions ({sum(x['split'] == 'test' for x in qs)} held out for the test)")
        return 0
    key = os.environ.get(args.key_env, "")
    if not key:
        print(f"set {args.key_env} first", file=sys.stderr)
        return 2
    qs = [json.loads(l) for l in open(args.questions, encoding="utf-8") if l.strip()]
    r = build(qs, secs, lambda qq, note: ask(args.url, args.model, key, qq, note), args.out)
    print(json.dumps(r))
    return 0


if __name__ == "__main__":
    sys.exit(main())
