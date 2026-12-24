# ZeroBrain on its own, 24/7: engines, a token ledger, and learning from each engine's mistakes

Goal (Abdul, 19 Dec 2026): talk to ZeroBrain on Telegram about any work or conversation, laptop on or off.
Complex work goes to the free engines first, not to Claude Code. Every call is counted in tokens and
judged, and the router learns which engine to trust for which kind of task.

This file is the shared contract. The laptop (Rust) and the Worker (TypeScript) implement the same rules
and must stay mirrored, like syllabus.json and pickLessons.

## 1. The engine list: `engines.json`

One file read by both sides. Each engine has an id, an OpenAI-compatible `base_url` (or `binding:AI` for
Cloudflare Workers AI), a `model`, the name of the secret that holds its key (`key`), its free daily request
limit (`daily_requests`), per-minute limit (`rpm`), context size, whether it takes tools and pictures, the
kinds of task it is known to be good at (`strengths`), and where it can run (`cloud`, `laptop`).
An engine whose key is not set is left out silently. Paid engines are never added without Abdul's yes.

## 2. Kinds of task

`chat, lookup, plan, write, code, long, vision, bangla, verify`. `kindOf(text, hasImage)` decides with
rules only (no model call), first match wins:

1. a picture is attached → `vision`
2. more than 30% of letters are Bangla script (U+0980 to U+09FF) → `bangla`
3. code words (`code`, `bug`, `function`, `python`, `javascript`, `regex`, `sql`, `api`, `error:`, a ``` fence, `.rs`, `.ts`,
   `.py`, `.js`) → `code`
4. more than 6000 characters → `long`
5. plan words (`plan`, `steps`, `strategy`, `roadmap`, `schedule for`, `break down`, `how should i`) → `plan`
6. write words (`write`, `draft`, `email to`, `post`, `caption`, `script for`, `reply to`, `rewrite`) → `write`
7. lookup words (`what is`, `who is`, `when`, `where`, `how much`, `how many`, `price of`, `define`) → `lookup`
8. otherwise → `chat`

`verify` is never chosen by `kindOf`; it is the kind used when one engine checks another's answer.

## 3. The token ledger

Every engine call writes one row. Cloud: D1 table `eng_calls`. Laptop: `<data_dir>/ledger/engines/<day>.jsonl`
(day in his time zone). Fields:

| field | meaning |
|---|---|
| `at` | unix ms |
| `engine` | engine id |
| `kind` | kind of task |
| `in_tok`, `out_tok` | from the provider's `usage` (`prompt_tokens`, `completion_tokens`) when given, else chars/4 |
| `est` | 1 if the token numbers are estimates |
| `ms` | how long the call took |
| `ok` | 1 if the engine answered, 0 on error, timeout or empty answer |
| `err` | short error class: `quota`, `timeout`, `http5xx`, `http4xx`, `empty`, `network` or empty |
| `verdict` | null until judged, then 1 (right) or 0 (wrong) |
| `why` | where the verdict came from: `thumb` (👍/👎), `fix` (/fix correction), `test` (syllabus or eval test), `verify` (a second engine's check) |
| `ref` | the answer id (cloud `lm_answers.id`) or turn id, so a later 👎 or /fix finds the row |

A 👎 or a /fix on an answer sets verdict 0 on that answer's row; a 👍 sets 1. A test run sets the verdict of
the rows it made. A verifier sets the verdict of the row it checked. A later human verdict always replaces a
`verify` or `test` verdict.

Usage per engine per day (requests, tokens, failures) comes from the ledger, and so does the quota headroom
the router uses. `/engines` in Telegram shows today's table.

## 4. The router: which engine, in which order

For a kind `k`, each usable engine `e` (key set, runs here, has the needed capability: `vision` needs
`vision`, a tool loop needs `tools`) gets a score from its judged rows in the last `window_days`:

```
pass, fail  = judged rows of (e, k) with verdict 1 / 0
prior       = router.prior if k is in e.strengths else 0
mean        = (pass + prior + 1) / (pass + fail + prior + 2)
n           = pass + fail            (judged rows of e for k)
N           = sum of n over all usable engines for k
bonus       = router.explore * sqrt(ln(N + 1) / (n + 1))
used        = calls of e today (ok or not) / e.daily_requests
slow        = router.slow_penalty if e's median ms over its last 20 ok calls > router.slow_ms else 0
score       = mean + bonus - router.quota_weight * used - slow
```

Only kinds in `router.learned_kinds` (plan, write, code, long) are ordered by score. For every other kind the
order is engines.json order, with the same engines dropped. The simulation showed the learned order wins for
big asks, and the hand-picked order is as good or better for chat, lookup and Bangla, where the first engine
is already right and judged answers are few.

Engines with `used >= router.quota_stop`, or with an `err = quota` row in the last hour, are dropped. The
answer is the engines sorted by score, highest first (ties: order in engines.json). The caller tries them in
that order, so the next engine is the fallback. This is a deterministic UCB rule, so both sides give the same
order for the same ledger. The constants were chosen with `edge/sim/engine-router-sim.mjs` (60 days, 20
seeds, 384 settings): explore 0 (the nightly tests on the least-judged engine do the exploring), prior 4,
quota_weight 0.2, window 60 days. Result: 86.1% of answers right against 84.9% for a fixed order and 87.2% for
an oracle that knows the best engine; no message went unanswered; after an engine got worse for a week the
router moved away within about 6 days, the fixed order never did.

An environment variable `<ID>_MODEL` (the engine id in capitals with `-` as `_`, e.g. `GEMINI_FLASH_MODEL`)
overrides an engine's model name, and on the Worker the existing `LLM_MODEL` overrides `gemini-flash-lite`'s and
`WORKERS_AI_MODEL` overrides `workers-ai-llama`'s, so a renamed model never needs a code change.

## 5. Learning from each engine's mistakes

- The router itself learns: a wrong answer lowers that engine's score for that kind.
- The nightly learning run already turns 👎, /fix and failed tests into lessons that every engine gets. Now
  the teacher prompt also gets each engine's weak kinds (lowest mean with at least 3 judged rows), so a lesson
  can target what the engines in use get wrong.
- Each night the 4 rotating syllabus tests run on the engine whose score for their kind is least certain (fewest
  judged rows), so every engine gets tested, not only the first in line.
- A verifier: for `plan`, `write`, `code` and `long` work done in the cloud work queue, a second engine (first
  `verify`-ordered engine whose model is not the same model as the one that answered: compare the model name
  after the last `/`, so `@cf/zai-org/glm-4.7-flash` and `glm-4.7-flash` count as the same) checks the answer against the request and answers
  `PASS` or `FAIL: <reason>`. A FAIL makes one retry on the next engine with the reason added; the verifier's
  word becomes the row's verdict until Abdul's 👍/👎 replaces it.

## 6. Laptop off: the cloud does the work

Plain questions are answered at once as today, now with the router choosing the engine. Bigger asks become a
cloud job (`/work <ask>`, or automatically when the kind is `plan` or `long`; `write` and `code` are answered
at once so quick asks stay quick):

1. The job is saved in D1 (`work_jobs`) and Abdul gets "On it" with a ⏹ Stop button.
2. The every-minute cron runs one step per tick within its time limit: plan (split into at most 5 steps),
   then each step on the router's engine, then the verifier, then the final answer with 👍/👎.
3. Steps can use the cloud's own read tools only: notes and past chats (`/find`), calendar, reminders list.
   Nothing is sent, paid, deleted or changed outside ZeroBrain by a cloud job.
4. Anything that needs the laptop (files, shell, Claude Code) is queued for the laptop, as today.

## 7. Laptop on: engines before Claude Code

The Fast Brain already answers chat. A request triage sends to Claude Code (`Route::Delegate`) now goes
first to the engine worker when it is not code that changes files: plan, write, long reading, research over
his notes. The engine worker is the Fast Brain agent loop with the router's engine order and the same tools
and approvals, followed by the verifier. Claude Code still gets: editing or creating files in a repo, git,
builds and tests, or anything the engine worker failed after the verifier's retry. Claude Code's own runs stay
in the heavy ledger as before, so the daily Claude budget still applies.

## 8. What needs Abdul

- Keys he already has or can get free: Gemini (LLM_API_KEY), Z.ai GLM (BACKUP_LLM_API_KEY). Optional free
  keys from docs/ENGINES.md go into `.env` on the laptop and `wrangler secret put` on the Worker.
- Deploying PR #7 (docs/GO_LIVE.md). Until then the live bot runs old code.

## 9. Where it stands (19 Dec 2026)

Built and tested on the open change, not live. Laptop off: every answer goes through the router with a ledger
row, 👍/👎 and /fix judge the engine that answered, plans and long reading become cloud jobs that are checked by
a second model before he sees them, and the nightly tests rotate across engines. Laptop on: the same router
and ledger, and non-code work Claude Code used to get goes to the engines first, with Claude Code as the
fallback. Not built yet: laptop-side nightly tests per engine (the cloud does these). The Worker's
`WORKERS_AI_MODEL` setting still names Llama 3.3 70B, which overrides engines.json's GLM pick for Workers AI
until he changes it.
