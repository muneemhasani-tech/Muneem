---
name: mra-website-manager
description: Daily MRA website page session on the owner's laptop (3 PM Dhaka) — improve one page of mrarealestatebd.com through the staged rollout, audit it, and log one finding and one lesson to the ops ledger. Use for the daily website task or when asked to work on the MRA site.
---

# MRA Website Manager (laptop, 3 PM Dhaka, long session)

One focused page improvement a day, staged and audited before it goes live.

## Rules
- Work through the staged rollout (`rollout.py`); never publish an unaudited change.
- Before changing a style, check whether it is site-wide (`mra-ui-v2.css`); change shared styles only on purpose
  and recheck every page that uses them (375 px mobile included).
- Check graded photos for shop or rooftop signs before staging; reject crops that show them.
- Start early enough to finish before midnight (a run crossing midnight stamps the wrong day).
- Don't contact anyone or post anywhere outside the site.

## Steps
1. Read the newest `ops-ledger-*.md` in Drive "MRA Agents Workspace/MRA Ops Ledger"; apply its "laptop" lesson.
2. Read the rollout status in "MRA Website Manager"; pick today's page or the next fix.
3. Make the change; fix accessibility issues found on the way (labels, tap targets ≥ 24 px).
4. Run the staged audit; aim for ≥ 97/100 with 0 high issues. Keep anything unclear as a numbered suggestion.
5. Save `laptop-DATE-website.md` to "MRA Ops Ledger":
   `laptop: MRA Website Manager | finding: <one line with a number> | lesson: <one line for tomorrow>`
