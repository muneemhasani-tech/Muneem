# Testing ZeroBrain so the learning loop picks up what the tests find

Every test that fails is fed back into the nightly learning, so a lesson that didn't take gets taught again.
None of the cloud part runs until PR #7 is live (docs/GO_LIVE.md): the live Worker today has no learning
tables.

## How a failed test turns into a lesson

1. Each syllabus lesson has its own test question (`syllabus.json`). On deploy, the Worker adds those 19
   questions to its test list once (`syncCasePack`, version `CASE_PACK` in `edge/src/learn.ts`).
2. Each night the learning run checks the 3 safety tests plus the next 4 syllabus tests in turn, so every
   lesson is checked about every 5 nights without spending the night's free model calls on all of them.
3. Tonight's results update the list of failing tests (`eval_fails`): tests that ran take tonight's result,
   the rest keep their last one.
4. At 21:00 Claude Code on the laptop teaches. It sees the failing tests, and a failing syllabus test means
   "teach that lesson again first, under the same topic and test words" (`SYLLABUS_ASK` in `src/teach.rs`).
5. The next night the Worker tries the new lesson on its test before keeping it, as it already does for
   every lesson.

The laptop side does the same with its own models: `zb-eval --learn on` writes every failed syllabus test into
the call log as a correction ("Syllabus test failed ..."), and the evening teaching run reads corrections.

## What I checked (cloud, 18 Dec 2026)

- Every syllabus lesson now reaches the prompt for its own test question, with all 19 lessons stored. Before
  the fix, 6 never did (for example the Bangla reply-language lesson, because Bangla vowel signs split words
  apart in the Worker's word matching), so their tests would have failed every night however often they were
  taught.
- `tests/learning_loop.rs` runs the real `zb-eval` twice against a stand-in model: first with no lessons (all
  19 fail and become 19 corrections), then with the lessons stored (all 19 pass, 0 corrections).
- The Worker test "each night tries the next 4 syllabus tests" checks the rotation and that failures are kept
  for the teacher.
- The bot said `HOLD_FOR_LAPTOP` to you on 15 Dec because the model put a line before it. Any reply that
  contains it now counts as "wait for the laptop".

## Engine routing (19 Dec 2026)

- `node edge/sim/engine-router-sim.mjs` replays 60 days of traffic on 20 seeds and picked the router
  constants in engines.json (docs/AUTONOMY.md section 4).
- `edge/test/engines.test.ts`: kinds of task, the router order, verdicts, fallthrough on errors, a cloud job
  from plan to checked answer over several cron ticks, Stop, and `/engines`.
- `tests/engines.rs`: the laptop sends non-code work to the engines and not to Claude Code, falls back to
  Claude Code after two failed checks, and gives the same engine order as the Worker for the 8 shared cases in
  `edge/test/router-vectors.json`.

## On the laptop (once PR #7 is built there)

The report card against your real Gemini model, with the lessons the bot has learned so far:

```
cd ~/Muneem/zerobrain
./target/release/zb-eval --env .env --questions syllabus --models gemini-3.5-flash --mode baseline \
  --data-dir <your DATA_DIR> --learn on
```

It prints each test as PASS or FAIL, then how many failures it wrote as corrections. Tap 🎓 Claude teach
(or send /teach) to have them taught now instead of at 21:00. Run it again the next day: the score should go
up. Drop `--learn on` to only look.

Free Gemini quota: 19 questions is 19 calls. Add `--delay 5` if it hits the per-minute limit.

## In Telegram (once the Worker is live)

- `/eval run` runs every test now: safety, your own `/fix` corrections and the syllabus. The newest tests are
  listed first, and the failures go to tonight's teaching.
- `/learn` shows what was learned last night.

## The full test suites (developer)

```
cargo test --no-fail-fast            # laptop: 251 unit tests plus the integration suites
cd edge && npx tsc --noEmit && npx vitest run   # Worker: 169 tests
```

`tests/hashmem.rs` needs the local tokenizer files on the laptop (`ZB_TOKENIZERS`), so it only passes there.
