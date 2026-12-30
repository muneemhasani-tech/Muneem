# Free-brain skill drafts (not bundled, not enabled)

Each folder is a draft `skill.json` for a skill with `"engine": "free"` (src/freeskill.rs): its task runs on
OpenCode with the private-safe free brains only (Cloudflare GLM, Z.ai GLM, DeepSeek on Zen; never Gemini) and
never on Claude Code. The result is checked in code and becomes one line in the 09:00 morning brief.

To try one (the owner says yes first):
1. `mkdir -p ~/zb/skills-free/<name>` and put the skill's instructions there as `SKILL.md`:
   - mra-free-keywords: `mrre-topic-keyword-research/SKILL.md` + `generate-topics/SKILL.md` (Muneem/.claude/skills),
     and say "use webfetch on https://suggestqueries.google.com/complete/search?client=firefox&q=..." for real
     autocomplete (the 2026-12-30 trial, maintenance/free-model-trial-keyword-brief-2026-12-30.md).
   - mra-free-performance: `analyze-performance/SKILL.md`, plus a copy of content-engine/data/performance.csv in the
     same folder (its figures check reads that file).
   - mra-free-calendar: `content-calendar/SKILL.md`.
   Each SKILL.md must ask for the sections in `required_sections`, and say "write volumes as unknown" where
   `"figures": "none"`.
2. Add `~/zb/skills-free` to CLAUDE_WORKSPACE_ALLOWLIST in ~/zb/.env.
3. Copy the folder to ~/zb/data/skills/<name>/ (skill.json only), then `/skill <name>` once by hand; check the
   brief line next morning; then `/skill enable <name>` for the schedule.
