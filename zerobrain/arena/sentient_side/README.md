# Sentient's side of the arena, run for real

Our own script, written for the match. It feeds Sentient's engine (existence-master/Sentient, commit e6d599c) the
same scripted model replies that `tests/arena.rs` feeds ZeroBrain. Nothing in it is copied from Sentient, which is
AGPL; it imports Sentient and uses Sentient's own test helpers.

To run it on a computer that has Sentient checked out with its test tools (`uv pip install -e '.[dev,voice]'`):

```bash
cd path/to/sentient
PYTHONPATH=. .venv/bin/python -m pytest -q -s -p no:cacheprovider \
  --rootdir path/to/zerobrain/arena/sentient_side -c path/to/zerobrain/arena/sentient_side/pytest.ini \
  path/to/zerobrain/arena/sentient_side/test_sentient_side.py | grep ARENA
```

Each scenario prints `ARENA name=PASS` or `FAIL`. Every test passes either way; the lines are the score.
Results on 18 Dec 2026: `docs/ARENA.md`.
