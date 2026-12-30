# Handing Claude Code's role to OpenCode

The owner's rule (31 Dec 2026): Claude Code is used only to change ZeroBrain itself. Everything else that ZeroBrain
does for MRA runs on free models through OpenCode, with no paid tokens and no local GPU.

## The switch

| Setting | Effect |
|---|---|
| `CODE_ENGINE=claude-for-self` | jobs whose folder is inside `CLAUDE_ONLY_DIRS` get Claude Code, with OpenCode behind it when Claude is out of usage; every other job gets OpenCode only; the nightly teacher gets OpenCode |
| `CLAUDE_ONLY_DIRS` | comma-separated folders of ZeroBrain's own code, including the folder `/code` jobs run in (DEFAULT_WORKSPACE), e.g. `/home/<you>/zb/code/Muneem/zerobrain,/home/<you>/Muneem/zerobrain`. Empty means nothing counts, so Claude never runs |

A folder that only looks like ZeroBrain's (`zerobrain-copy`) does not count: the check is on the real path.

## What OpenCode learns from Claude, before every job

1. **The same rules.** The protocol, the swarm playbook and the code-map note (as before), plus every `CLAUDE.md`
   and `AGENTS.md` from the job's folder up to the root, nearest first, the files Claude Code loads by itself
   (`src/handoff.rs`, `role_files`).
2. **Worked examples.** Up to 3 finished jobs from `AGENT_MEMORY.md` that share the most words with this one, each
   as the directive and the accepted result, redacted and clipped (`casebook`). Failed and unfinished jobs are
   never used, and a job never sees its own block.
3. **Code lessons.** `code_lessons.md`, written by the nightly teacher from repeated mistakes (as before).

## How we check it learned

- `eval/handoff/mine_commits.py` turns the 192 Claude-written commits on ZeroBrain into replay jobs (`jobs.jsonl`).
- `eval/handoff/replay.py` gives OpenCode 20 of them on fresh worktrees and runs the tests Claude's change had to
  pass. Run it where OpenCode is installed; `--dry` shows the plan only.
- `eval/handoff/sim.mjs` models 60 days of MRA work under five setups. Its numbers marked ASSUMED are guesses
  until replay.py gives real ones.

Simulation, 400 runs each (share of jobs done right):

| Setup | Base assumptions | Pessimistic |
|---|---|---|
| Claude does everything (today) | 89.1% | 88.6% |
| OpenCode for everything, no learning | 72.9% | 72.7% |
| Claude only for ZeroBrain edits, full handoff | 88.2% | 80.2% |
| the same without worked examples | 85.4% | 79.1% |

With the cloud runner, no job waits for the laptop; on the laptop alone, jobs wait 2.4 hours on average.
