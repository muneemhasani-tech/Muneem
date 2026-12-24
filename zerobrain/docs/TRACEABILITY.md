# Traceability: source documents → code → tests

Sources: **WP** = Written Posts Workflow, **SV** = Statics & Carousels Workflow (both run for MRA with MRA brand settings in each skill's `skill.json`), **MRA** = MRA Agent Skills Playbook.
Run everything with `cargo test` (about 15 s, zero model tokens). `conformance.rs` = one test per rule, `stress.rs` = fuzz / clock / concurrency / hostile input / soak.

Status: ✅ enforced by code and tested · 👤 a human check (the daemon lists it, cannot see it) · 🖥 happens outside zerobrain (needs your machine) · ⚠️ known limit.

## Written posts

| Rule in the document | Where | Test | Status |
|---|---|---|---|
| 5 X / 5 Threads / 3 LinkedIn; 280 and 500 character limits | `posts::Rules`, `validate` | `wp_01` | ✅ |
| No em or en dashes (the document's own failing examples) | `validate` (`em_dash`) | `wp_02`, fuzz | ✅ |
| Six banned words (and their forms), three hedges | `banned_hit` (stems), hedges (whole words) | `wp_03`, fuzz | ✅ |
| No made-up statistics | `unverified_numbers` (%, $, Nx) | `wp_04`, fuzz | ✅ numbers; ⚠️ invented client names/results are 👤 |
| X one or two lines; Threads hook + 2-4 paragraphs; LinkedIn first line, short paragraphs, 3-5 hashtags alone on the last line | `validate` shapes | `wp_05` | ✅ |
| Each LinkedIn post in its own copy box | `Outcome::render` | `wp_06` | ✅ |
| Don't repeat last week's topics; lean on winners | `run_daily` avoid / winners lists | `wp_07`, soak | ✅ |
| Posts log columns; weekly top 3 per platform; note posts that led to leads | `PostLog`, `weekly_report` | `wp_08` | ✅ |
| "More 3 for LinkedIn" / "5 more for X" | `/skill mra-written-posts more <platform> [n]` | `wp_09` | ✅ |
| MRA voice (benchmarks, worked lines, legal wording) and every hard rule in every prompt | `SKILL.md`, `rules_text` | `wp_10` | ✅ sent; ⚠️ whether the model obeys is measured by the live eval |
| MRA rules: banned words incl. legal ones, required disclaimer allowed and unlocks rates, link CTA on every post, no hashtags on Threads, X 220 | `validate` with `allowed_phrases`, `disclaimer`, `cta_required`, `hashtags: none` | `mra_rules_from_the_brand_settings` | ✅ |
| Sounds like MRA; true; spread through the day; reply to first comments | footer text only | n/a | 👤 |

## Statics and carousels

| Rule | Where | Test | Status |
|---|---|---|---|
| Brief from the calendar entry, text copied exactly, check it yourself | `brief_messages`, `grounding_warnings` | `sv_07` | ✅ warns; 👤 you confirm |
| Check the format first (Oct 10 was a video) | `blocking_problems` | `sv_05` | ✅ |
| Stat needs its source; carousel slide count confirmed | `blocking_problems` | `sv_06` | ✅ |
| Approve the text before any image | `prompt` requires `approved` | `sv_10` | ✅ |
| Master prompt, own post: every block, one word in the accent colour, palette hexes, must-appear colour, fonts, logo, footer (no phone number), inset, 1080×1350 | `master_prompt` | `sv_01`, `sv_03b` | ✅ |
| Client concept: no PDF, no RULES block, references' style and colours, say what stays | `master_prompt` (Client) | `sv_02` | ✅ |
| Carousel additions (one set, products, stickers, black/white/green only, every slide) | `master_prompt` | `sv_03` | ✅ |
| All revision prompts (10 static + 5 carousel), one change per round, pick one of two images, start a new chat | `REVISIONS`, `revise` | `sv_04` | ✅ |
| Brand size (MRA 1080×1350) on every image, one image per static, slide count = plan, date_topic file name | `check_dir` | `sv_09`, fuzz of headers | ✅ |
| Final checks: spelling, fonts, colours, logo, hands, labels, consistency, swipe | `manual_checklist`, `review` (Claude looks) | `sv_08` | 👤 / 🖥 Claude review |
| Image generation, references, Canva fixes, logging in the calendar | n/a | n/a | 🖥 ChatGPT, by hand |

## MRA

| Rule | Where | Test | Status |
|---|---|---|---|
| Schedule table (times, days, Dhaka), nothing before 3 PM | `skill.json` schedules | `mra_01`, `mra_02`, `mra_03`, clock soak | ✅ |
| Shared rules (never contact sellers, no sign-ups, public repo, never edit associates.json/CRM, only agent-made files, finding + lesson in ledger) attached to every Claude task | `_shared_rules.md`, `run_skill` | `mra_04`, `mra_05` | ✅ attached; ⚠️ obeyed only by Claude, see live smoke |
| Scout and weekly run in the MRA workspace, inside the allowlist; never queued twice | `claude` kind | `mra_05` | ✅ |
| Laptop jobs (Chrome helper, website manager) only remind, with the document's set-up prompt | `laptop` kind | `mra_07` | ✅ reminder; 🖥 the job |
| Owner undoes lesson N | `/skill drop` | `mra_08` | ✅ |
| By-hand phrases ("run the scout", "reveal today's numbers") | phrase triggers | `mra_09` | ✅ |
| Scout/weekly workflow steps, Drive, email, Lead Desk, place check, targets | inside the real skills in the MRA repo | n/a | 🖥 not in zerobrain |
| MRA cloud routines vs local schedules double-running | schedules are opt-in | `skills.rs` | ⚠️ you must keep only one side on |

## Stress (zerobrain itself)

Fuzz (validator, parsers, image headers, `run_daily` invariant "never accept an invalid post, never over-deliver, bounded model calls"), a 60-day clock for every schedule
(once per day, in its minute, downtime and catch-up, clock jumps, ±14 h offsets, invalid specs), concurrent runs refused, retry bounded at 3, hostile skill folders and symlinks,
corrupt state files, injection text treated as data with no tools, forwarded messages cannot trigger skills, secrets redacted, 60-day soak with a bounded prompt, RSS growth.

Bugs this suite found and fixed: the install loop skipped every file after the first of a skill; an oversize `SKILL.md` loaded silently as empty; banned words missed
"synergies"/"passionately"; `is_due` trusted an unvalidated spec; no run lock; a failed scheduled run was never retried; phrase triggers fired on any sentence containing a phrase.
