# What ZeroBrain learned from Grok Bot, OpenAI dots and Duet

Researched 2026-12-16 from each product's own pages and open material:

- Grok Bot (xAI): grok.com/news/introducing-grok-bot. Closed source; an open clone, Rakazo (github.com/elie222/rakazo), exists but documents little of how it works.
- OpenAI dots: the learn guides at learn.chatgpt.com/docs/dots (overview, Tasks and memory, Working with agents).
- Duet: the open-source agent harness github.com/dzhng/duet-agent (duet.so), Apache-2.0.
- Anthropic's own write-up on its multi-agent research system (anthropic.com/engineering/multi-agent-research-system), because it is the one source with measured token numbers.

## What each one does that matters here

| Idea | Who | What it means for ZeroBrain |
|---|---|---|
| A lead that coordinates specialists and escalates only judgment calls | Grok Bot, dots | Headless Claude Code is the lead; sub-agents do parts; decisions stay with the owner |
| A delegated task gets only the context it needs, not the whole history | dots, Anthropic | Short scoped briefs (at most 150 words) instead of sharing the whole thread |
| Sub-agents save full work to files and pass back a reference | Anthropic, Duet | Findings go to `DATA_DIR/artifacts/<task>/`; only a gist and a file name return |
| Spawn by effort: none for simple, 2 to 4 for comparisons, more for research; coding rarely splits | Anthropic | Built into the lead's playbook |
| Cheap model for well-scoped leaf work | Claude Code docs, Duet's model router | Gatherers and checkers run on haiku |
| Small memory preload, the rest recalled on demand; prefix frozen for the prompt cache | Duet | Chat brain preload cut from 2,500 to 1,400 tokens, plus a `memory_recall` tool |
| Mechanical steps run as scripts or timers with no model call | Duet relays | The lead writes scripts for repeated steps and names them so they can become routines |
| Routines learned by watching, corrections applied next time | Grok Bot | Already covered by ZeroBrain's lessons and skills; scripts from the lead feed it |
| Notes that are updated as decisions change, shared across channels | dots | Already covered by the shared D1 memory between laptop and cloud |
| Separate stop for each delegated task; read-only background research | dots | Sub-agents have no Bash, no Edit and cannot start more agents |

Anthropic's numbers, quoted: agents use about 4 times the tokens of chat and multi-agent systems about 15 times;
token use alone explains 80% of performance differences on their research eval; tasks that need shared context or
have many dependencies "are not a good fit for multi-agent systems today". So more agents only saves tokens when each
one reads less, and only for work that splits cleanly.

## Which way won

`edge/sim/swarm-token-sim.mjs` modelled 13 setups on the same task mix (45% chat, 18% lookups, 10% comparisons,
7% research, 8% coding, 12% routine checks), 100 runs x 30 days x 4 situations. Relative paid cost counts the free
cloud model and the laptop model as 0, haiku as 1 and the main Claude model as 3 per token.

| Setup | Tasks done right | Paid cost vs today |
|---|---|---|
| ZeroBrain before this change | 71.7% | 100% |
| Swarm where every agent sees the shared thread (group-chat style) | 76.1% | 87% |
| Coordinator with scoped briefs and short results | 73.7% | 54% |
| + recall on demand and frozen prefix | 76.5% | 45% |
| + routine steps as scripts | 78.2% | 39% |
| **+ cheap sub-agent model for comparisons and routine (built)** | **77.7%** | **36%** |
| All sub-agents on haiku (`SWARM=cheap`) | 76.8% | 26%, but research done right falls from 83% to 73% |
| Free laptop model for sub-agents | 73.8% | 20%, research falls to 56% |
| Split coding too (no effort scaling) | 76.8% | 36%, coding done right falls from 89% to 82% |
| Send simple chat through a coordinator too | 78.1% | 36%, three times the free cloud calls |

Full tables: `edge/docs/swarm-sim-results.md`.

## What was built

- `src/swarm.rs`: the three sub-agents (`researcher`, `gatherer`, `checker`) and the lead's playbook. `SWARM=on`
  (default), `cheap` or `off`; `SWARM_MAX_AGENTS` (default 5, at most 8).
- `src/executor.rs`: each headless run gets `--agents`, the `Agent` tool for the lead only, a private
  `artifacts/<task>/` folder (`AGENT_ARTIFACT_DIR`), no nesting (`CLAUDE_CODE_MAX_SUBAGENT_SPAWN_DEPTH=1`), at most
  `SWARM_MAX_AGENTS` running at once, and the edge key removed from its environment.
- `src/tools/memory_recall.rs` and `Budgets::lean()`: the chat brain's preload shrinks and it looks things up when
  needed (`RECALL_ON_DEMAND`, default true). Owner turns only.
- Tests: swarm unit tests, the recall tool, and two end-to-end runs with a stand-in Claude that check the flags, the
  folder, the cap, no nesting, no secrets, and that `SWARM=off` runs exactly as before.

## Honest limits

- The simulation is a model with assumed skill levels and prices, not a measurement. The real saving shows in
  `/usage` after a week of use.
- Sub-agents count toward your Claude usage like the main run. `CLAUDE_MAX_BUDGET_USD` still caps a single run.
- Needs a recent Claude Code (the `Agent` tool name dates from v2.1.63, `--agents` checking from v2.1.242). Run
  `claude update` on the laptop first.
- Heavy work still waits for the laptop. Grok Bot and dots run on an always-on cloud computer; the free Worker cannot
  run Claude Code. A cloud runner for heavy jobs would cost money, so it is the owner's call.

## Free GLM backup (added 2026-12-16)

GLM on the laptop: the full GLM-5.3 (744B, 40B active) needs over 200 GB of RAM with llama.cpp on CPU. colibri
streams it from disk in 16 to 25 GB but writes 0.05 to 0.4 tokens a second. GLM-4.7-Flash (30B, about 3B active)
needs about 11 GB at its smallest. None fits an 8 GB laptop well, so the laptop keeps its small Qwen models.

Instead, Z.ai lists GLM-4.7-Flash at $0 on its API (OpenAI-compatible, supports tools). Set `BACKUP_LLM_API_KEY`
and both the laptop bot and the Worker ask it after every Gemini model fails or runs out of free quota; the
Worker still has Workers AI after that. Unset key = exactly as before. Tests: `tests/backup_llm.rs`, config
tests, `edge/test/logic.test.ts`, and three checks in `npm run sim`. Z.ai lists no rate limits for the free
models, and the exact model name `glm-4.7-flash` should be checked against Z.ai's model list on first use.

## Stress test against Sentient (added 2026-12-18)

Sentient (github.com/existence-master/Sentient, commit e6d599c) is AGPL-3.0, so none of its code is copied here. We read its agent loop and its test suite, wrote the same failure cases against ZeroBrain in `tests/sentient_parity.rs`, and fixed what failed in our own code. Sentient itself was not run.

Before the fixes 17 of 21 cases failed; now all 23 pass (two added for watches).

What changed:
- **Agent loop (`src/agent_guard.rs`, `src/agent.rs`)**: one nudge when the model answers empty; `<think>` blocks stripped; tool calls the model writes out as text (`<tool_call>`, JSON, `name({...})`) are run as real calls through the broker, so risky ones still need approval; loose JSON arguments parsed; the same call with the same result twice is a loop and is stopped; after 5 tool rounds one last call with no tools asks for the answer, and the findings so far are shown if it still has none; replies cut off by the length limit say so; "I saved that to memory" without a real save gets a correction.
- **Outside content**: tool output from web pages and other untrusted sources is wrapped in markers the model is told never to obey; fake markers inside the content are removed.
- **Plain errors**: the owner sees "Gemini's free daily quota is used up" instead of raw HTTP errors (`llm::plain_error`).
- **Telegram**: a 429 with `retry_after` up to 30 s is retried twice.
- **Watches**: `schedule_job op=watch` checks a page on a schedule and messages only when its text changes (numbers can be ignored). Private and local addresses are refused, redirects re-checked, pages capped at 1 MB. Starting a watch shows the plan and waits for /approve.
- **Nightly memory tidy**: repeated facts are merged (the longer wording stays, tags combined) and two facts that disagree on where someone lives, works, their phone, email, birthday or a price are settled by keeping the newer. Nothing is deleted: set-aside facts go to `memory/semantic/.replaced/`, every change goes to `memory/journal/YYYY-MM-DD.md`, and `/tidy restore <name>` brings one back. Runs with the daily maintenance and on `/tidy`; the owner hears about it only when something changed.

## Gemini subscriptions (checked 2026-12-18)

A Google AI Plus subscription does not raise Gemini API key limits, which is what ZeroBrain uses. Gemini CLI did not support AI Plus at all, and Antigravity CLI (its replacement since 18 June 2026) gives AI Plus the same weekly quota and model as the free plan. Driving a consumer sign-in from a bot is also a grey area in Google's terms. More Gemini for ZeroBrain means a paid Gemini API key (pay as you go) in `LLM_API_KEY`; the free GLM backup already covers a used-up quota.

## Sentient's breakthroughs, and where each one lives in ZeroBrain (18 Dec 2026)

Read from existence-master/Sentient (README, docs/ARCHITECTURE.md, ADRs 0001 to 0035). Our own code throughout.

| Breakthrough | In ZeroBrain |
|---|---|
| Watchers that wake the model only on a change | page watches in `scheduler.rs` |
| Nightly memory tidy (dreaming) | `MemoryStore::tidy_at`, /tidy |
| Plans shown once before a long job | watch plans wait for /approve (`broker.rs`) |
| Outside content marked in prompts | `agent_guard::mark_outside` |
| Empty and announce-only nudges | `agent_guard`, `agent.rs` |
| Steering: messages sent mid-answer are used | `Agent::try_steer`, poll loop in `main.rs` |
| Stop everything, in code | /stop and /resume (`daemon.rs`, `agent.rs`, `executor.rs`) |
| A memory update can't drop a name, place or number | `store::dropped_details`, `memory_write.rs` |
| Read-only tools side by side | `Tool::read_only`, `agent.rs` |
| Risk checks and approvals | `broker.rs` (stricter: default deny) |
| Untrusted content can't send or remember | taint in `agent.rs` (stricter: refused, not held) |
| Self-written skills | skill lessons and Claude Code teaching |
| Not taken: lasting Allow rules (would loosen safety), undo windows (sends already wait for /approve) | |
| Still to build: checkpoint and resume, an "about you" picture with reasons, hands-free voice | |

The match against Sentient is in [ARENA.md](ARENA.md) and the syllabus in [SYLLABUS.md](SYLLABUS.md).
