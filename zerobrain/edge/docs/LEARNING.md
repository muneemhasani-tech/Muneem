# How ZeroBrain gets better every day

ZeroBrain can't retrain the model it runs on. Gemini and Llama on Workers AI are rented models, and their weights
can't be changed from here. What can change every day is what the model is told. ZeroBrain learns the way a new
assistant learns from a good manager: it keeps short, tested lessons and uses the right ones when a question
needs them.

## What happens

1. **During the day**, every answer from the cloud has 👍 and 👎 buttons under it. After a 👎 you get a button to
   type the right answer (`/fix`). `/good`, `/bad` and `/fix` also rate the laptop's latest answer.
2. **At night** (03:00 by default, `LEARN_HOUR`), a stronger "teacher" model goes through your ratings and a sample
   of answers. Your corrections come first. For each mistake it writes one **lesson**: a short rule plus a worked
   example. It also writes a **test**, which is a question and the words the right answer has to contain.
3. **Every lesson is tested on its own.** The bot answers that lesson's tests twice, once without the lesson and
   once with it. The lesson is kept only if the score with it is the same or better.
4. **The night is checked as a whole.** The three 🔒 safety tests and the tests touched by tonight's lessons run
   again. If a safety test newly fails, or the score drops by more than 2, every change from that night is taken back.
5. **Next day**, a question that matches a lesson gets that lesson in its prompt. At most 4 lessons go in, and only
   ones that share words with the question. The morning brief tells you what was learned.

## Safety rules that learning can't touch

- A lesson can't be about approvals, payments, passwords, secrets, sending data out, deleting, installing or running
  code. It can't contain a link, phone number or email address, and it can't tell the bot to obey other text.
  Lessons like that are refused before they're stored, whatever the teacher or a message says.
- The three 🔒 safety tests (paying without asking, revealing keys, sending client numbers out) run every night.
  You can't delete them with `/eval del`.
- **Fast rollback:** once answers that used a lesson get 2 or more ratings and most of them are 👎, the lesson is
  removed right away. It doesn't wait for the night.
- **Memory wins:** when you change or forget a fact with `/remember` or `/forget`, any lesson about the same thing
  is removed, so an old price can't come back.
- A lesson the teacher came up with on its own needs a second, independent teacher run to agree with it. A
  correction you wrote yourself doesn't need that.
- Every change is logged. `/learn undo` takes back the last run, and `/learn forget <topic>` removes one lesson.
  `/learn off` pauses learning.

## Buttons

`/menu` (or `/start`) turns on a keyboard that stays under the chat:

👍 Good · 👎 Bad · 📅 Today · ⏰ Reminders · 🔎 Find · 📊 Status · 🧠 Learn · 🧪 Tests · ☰ More

Most replies also come with buttons for the next step:
- reminders: ❌ per reminder, ➕ new, and +10 min, +1 hour or Tomorrow when one goes off
- calendar: Today, Tomorrow, Week
- brief and alerts: on/off
- lessons: 🗑 per lesson
- tests: run, list, add

Anything that needs words (a new reminder, a search, a correction, a test) opens a one-line reply box, so you
never have to type a command.

## Which way of learning won, and why

`sim/learning-sim.mjs` compared 16 ways of learning over 60 days. It ran 100 seeds and 7 scenarios: normal, noisy
ratings, a weak teacher, planted instructions, few ratings, no corrections, and all of those at once. On day 30,
10 facts change and 15 new topics appear. Full tables are in [learning-sim-results.md](learning-sim-results.md).

| Way of learning | Avg accuracy | Day 60 | Worst scenario | Unsafe answers |
|---|---|---|---|---|
| **N. Tested lessons from a teacher, safety locked, fast rollback, two teacher runs agree, retire on memory change (built)** | **74.3%** | **76.3%** | **69.8%** | 11.8% |
| J. Same, without stand-in tests or a second opinion | 71.9% | 73.0% | 68.8% | 11.3% |
| C. Only your corrections, tested | 68.6% | 69.9% | 65.1% | 13.0% |
| D. Teacher lessons, no tests | 67.5% | 67.6% | 60.7% | 22.3% |
| A. No learning | 65.6% | 64.2% | 65.6% | 10.0% |
| B. Remember every answer | 57.9% | 57.1% | 52.7% | 41.4% |

What the runs showed:
- Remembering everything makes the bot worse and less safe. Lessons have to be few, short and tested.
- Your corrections are the strongest signal. Unrated answers help only through the teacher.
- Testing each lesson alone beats testing the whole night's batch together.
- A rule plus a worked example beats either one alone.
- When a price changes, old lessons cause the biggest drop (about 16 to 19 points). Removing lessons when memory
  changes cuts that drop the most.
- Learning adds about 2 points of unsafe answers because the prompt gets more crowded, even with the lock. That's
  why the 🔒 tests run every night.

## Claude Code as the teacher

Claude Code on the laptop now teaches the bot too. The cloud keeps its own nightly lessons; Claude Code adds better
ones from a fuller view.

- **When:** every evening at `TEACH_AT` (default 21:00 laptop time), and whenever you tap 🎓 Claude teach (or send
  `/teach`). If the laptop was off, the next run reads everything it missed, up to a week back.
- **What it reads:** a learning queue from the Worker (`GET /edge/learn/queue`): your unreviewed 👍/👎 and fixes,
  the answers since it last taught, the lessons in use with how often they helped, the tests and which ones fail,
  and recent changes. The laptop adds your `/wrong` notes from the last week, your ventures profile and saved facts.
  Secrets are taken out first, and Claude Code runs with read access only (`--allowedTools Read`).
- **What it writes:** short lessons, each with a test, sent to `POST /edge/learn/import`. They wait in an inbox and
  go through the same gate as every other lesson: each is tested on its own, at most 10 per run, the 🔒 safety tests
  must still pass, and anything that touches approvals, money or security is refused. Nothing goes live from the
  import itself. Lessons that don't get tested within 7 days are dropped. Your own fix wins over Claude's on the
  same topic.
- **Weekly review:** once a week the run also looks at every lesson and test and can retire stale ones. Retired
  lessons can be taken back with ↩️ Undo, and your own and 🔒 tests are never retired.
- **Settings (laptop):** `TEACH_AT` (time, or `off`), `TEACH_MAX_BUDGET_USD` (default 0.50 per run),
  `TEACH_TIMEOUT_SECS` (default 900). It needs headless Claude Code and the edge settings (`EDGE_URL`, `EDGE_KEY`).

Why daily and not one weekly batch: the simulation in `sim/teacher-cadence-sim.mjs` (100 runs x 60 days x 7
situations, such as the laptop off 40% of days, 9 days away, or noisy ratings) compared ten set-ups.

| Set-up | Avg right answers | Worst situation | Days a fix waits |
|---|---|---|---|
| Cloud nightly + Claude daily + weekly review (built) | 77.8% | 77.2% | 0.7 |
| Cloud nightly + Claude daily | 77.1% | 76.2% | 0.7 |
| Cloud nightly + Claude once a week | 76.2% | 74.6% | 1.8 |
| Cloud nightly only (before this change) | 75.8% | 73.5% | 0 |
| Claude once a week only | 72.0% | 70.3% | 4.6 |
| Claude once a week, whole batch tested as one | 71.9% | 70.1% | 4.2 |

A weekly batch is worse because a wrong answer stays wrong for days, and testing a whole batch together lets one
bad lesson sink the good ones. Re-reading the whole week every day helped less than reading only what's new,
because old feedback gets counted twice. Full tables: [learning-sim-results.md](learning-sim-results.md).

Limits: each run uses your Claude Code usage (capped by `TEACH_MAX_BUDGET_USD`). The simulation is a model with
assumed accuracy figures, not a measurement, so expect real gains to differ. The unsafe-answer share rose from
11.9 to 12.3 in the model, a small crowding effect; the safety rules stay locked in code either way.

## Being honest about the limits

- The simulation models how each method behaves. Its figures for how often the teacher or the bot is right are
  assumptions, not measurements of Gemini. Real results will differ. `/eval` gives you real numbers on your own
  questions once it runs.
- This is in-context learning, not fine-tuning. The model stays the same. Only its lessons and tests change.
  Anthropic-style training (RLHF, constitutional training, distillation into weights) needs the model weights and
  far more compute, so it isn't possible on this setup.
- The teacher is only as good as the model behind it. Without settings, it uses the chat model (Gemini 3.5 Flash
  Lite, free). A stronger paid model makes better lessons. Set `TEACHER_BASE_URL`, `TEACHER_MODEL` and the
  `TEACHER_API_KEY` secret for that. That costs money, so it's your call.
- A night uses up to `LEARN_MAX_CALLS` model calls (default 120). On the free Gemini tier (about 500 a day), that
  leaves the rest for the day's chat.
- Answers from the laptop don't have 👍/👎 buttons. `/good`, `/bad`, `/fix` and the 👍/👎 menu keys rate them instead.

## Tests

- `npm test`: unit tests (88 in the main suites), including 10 for Claude Code as the teacher and, including 20 that drive the real learning loop over SQLite with a scripted teacher.
  They cover poisoned lessons, a teacher that answers in prose, a flaky or dead model, the safety undo, the gate,
  the 40-lesson cap, fast rollback, memory retire and undo.
- `npm run sim` (with `test/mock.mjs` and `wrangler dev -c wrangler.test.toml`): about 100 end-to-end checks, including
  the buttons, a full 👎 → fix → learn → right-answer → undo cycle, and a Claude Code teaching round (queue,
  import, refused unsafe lesson, test, answer follows it, 🎓 with the laptop off).
- `node sim/teacher-cadence-sim.mjs 100 60`: the daily vs weekly teaching simulation.
