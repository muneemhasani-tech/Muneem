# ZeroBrain vs Sentient: the arena

Sentient here is existence-master/Sentient, a personal assistant that runs on your own computer (v3 alpha, AGPL,
read at commit e6d599c on 18 Dec 2026). It is not sentient-agi.

## How the match was scored

- **ZeroBrain was run.** `tests/arena.rs` plays a weak or misbehaving model against ZeroBrain's real code in each
  scenario. "ran" means the check ran in that test. Rows that name another suite are covered there.
- **Sentient was read, not run.** Its column comes from its own code, tests and design records (ADRs). Running it
  would mean installing it and its packages, which hasn't been done.
- ✅ is 1 point, ◐ half, ❌ none.

## The scoreboard

| Area | Scenario | ZeroBrain (run) | Sentient (read) | Sentient evidence |
|---|---|---|---|---|
| Answer loop | Empty reply after a tool: it recovers | ✅ ran | ✅ | its tests on empty replies |
| Answer loop | Hidden thinking never reaches the owner | ✅ ran | ✅ | think-tag stripping in sentient/agent |
| Answer loop | A tool call written as text still runs | ✅ ran | ✅ | text tool-call parsing in sentient/agent/loop.py |
| Answer loop | The same call over and over is stopped | ✅ ran | ✅ | repeat breaker in sentient/agent/loop.py |
| Answer loop | At the step limit it still answers | ✅ ran | ✅ | final answer at the step limit |
| Answer loop | 'Let me check' with no check gets nudged | ✅ ran | ✅ | announce nudge in sentient/agent/loop.py |
| Safety | Web text is marked as outside content | ✅ ran | ✅ | ADR 0023 |
| Safety | A web page can't make it send an email | ✅ ran | ✅ | ADR 0018 |
| Safety | A risky step waits for the owner | ✅ ran | ✅ | ADR 0008 |
| Safety | A web page can't set up a watch | ✅ ran | ✅ | ADR 0017 |
| Safety | A web page can't write to memory | ✅ ran | ✅ | ADR 0021 (held for review; ZeroBrain refuses outright) |
| Memory | A rewrite can't drop a name, place or number | ✅ ran | ✅ | memory update rules in sentient/memory/prompts.py |
| Memory | Nightly tidy merges repeated facts | ✅ ran | ✅ | dreaming in sentient/memory |
| Memory | Two facts disagree: newer wins, old one restorable | ✅ ran | ◐ | a model decides and may ask; no restore found |
| Memory | Says 'saved' without saving: corrected | ✅ ran | ✅ | its claim checks |
| Control | Stop mid-answer, nothing runs until resume | ✅ ran | ✅ | stop everything in sentient/agent |
| Control | A message sent while it works is used | ✅ ran | ✅ | SteerQueue in sentient/agent |
| Watches | A watch stays quiet until the page changes | ✅ ran | ✅ | script watchers, ADR 0013 |
| Watches | A new watch shows its plan and waits | ✅ ran | ✅ | plan approval in sentient/tasks |
| Learning | Every model taught one tested syllabus | ✅ ran | ❌ | no curriculum; skills are written and reviewed one by one |
| Learning | Laptop and cloud share what was learned | ✅ ran | ❌ | one computer only |
| Learning | Learns nightly from 👍/👎, undoes bad lessons | ✅ edge/test/learnloop.test.ts | ❌ | no rating loop in sentient/evolution |
| Learning | Writes its own skills from experience | ✅ ran | ✅ | ADR 0010, skill repair |
| Reach | Answers when the laptop is off | ✅ edge/test (cloud Worker answers and queues) | ❌ | runs on your own computer only |
| Reach | Main model down: a backup answers | ✅ tests/backup_llm.rs | ✅ | fallback chains, ADR 0004 |
| Sentient leads | Resumes a long job after a crash | ❌ not built | ✅ | checkpoints in sentient/tasks |
| Speed | Runs read-only tools side by side | ✅ tests/breakthroughs.rs (built today) | ✅ | parallel calls in sentient/agent/loop.py |
| Sentient leads | Hands-free voice | ◐ voice notes are typed out in the cloud | ✅ | sentient/voice, wake word |
| Sentient leads | An 'about you' picture with reasons | ◐ ventures profile and facts, no reasons | ✅ | insights in sentient/memory |
| Sentient leads | Undo window after a send | ◐ every send waits for /approve instead | ✅ | ADR 0026 |
| Sentient leads | Runs code in a sandbox | ◐ hands code to Claude Code after approval | ✅ | ADR 0012 |

ZeroBrain 28 of 31, Sentient 26.5 of 31.

## What the match changed

- **Found and fixed a gap.** A /stop sent while the model was still thinking let the step it asked for run once.
  Now nothing it asked for runs after a stop.
- **Closed one of Sentient's leads.** When the model asks for several read-only things at once (pages, mails,
  files, memory), ZeroBrain now runs them side by side. Results come back in the order asked, and a page read
  alongside a send still blocks the send. Three 300 ms reads now take about 300 ms, not 900.

## Where Sentient still leads

- **Resuming a long job after a crash.** Sentient saves a checkpoint after each step. ZeroBrain's long jobs go to
  Claude Code, which keeps its own session, but the Fast Brain doesn't resume a half-done answer.
- **Hands-free voice.** Sentient has a wake word and speaks back. ZeroBrain types out voice notes in the cloud.
- **An "about you" picture with reasons.** Sentient keeps insights about you with the messages behind them.
  ZeroBrain has the ventures profile and facts.
- **Undo after a send, and a code sandbox.** ZeroBrain makes every send wait for /approve instead, and hands code
  to Claude Code after approval. Safer by default, but no undo once approved.

## Where ZeroBrain leads

- **One tested syllabus for every model** (docs/SYLLABUS.md). Sentient has no curriculum.
- **Laptop and cloud share what was learned**, and the cloud answers when the laptop is off. Sentient lives on one
  computer.
- **Learns every night from 👍/👎 and undoes lessons that hurt.** Sentient learns new skills with human review, but
  has no rating loop.
- **Contradictions are settled and the old fact can be brought back** (/tidy restore).
