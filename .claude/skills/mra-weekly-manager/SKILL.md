---
name: mra-weekly-manager
description: Weekly review of the MRA agents (Friday 8:28 PM Dhaka) — check the scout ran every day, score the week against targets, write manager notes, send the associates' weekly one-pager, grow the listing-site directory and hand the owner the Chrome helper prompt. Use for the Friday run or when asked "how did the agents do this week".
---

# MRA Weekly Manager (Friday 8:28 PM Dhaka, cloud, ~3 min)

Reviews and steers; never does the daily work. Final message under 350 words (plus the Chrome helper prompt).

## Hard rules
- Never contact anyone. The only email is the weekly one-pager, to the fixed recipient list in the scheduled task.
- Never create accounts, log in, type emails/phones/passwords or fill forms on any site. The owner signs up himself.
- Only agent-made files in "MRA Agents Workspace". Never move/delete the owner's files; never edit `associates.json`
  or the CRM sheet. Never change or create a scheduled task. Never push to GitHub.

## Steps
1. **Runs.** Read the last 7 `stats-DATE.json` (and the week's `ops-ledger-*.md`); a missing date = missed run.
2. **Goal check** per day and total: new (≥25), phone share (≥15%), price share (≥20%), repeats, memory used,
   per-site counts, Facebook vs other (balanced), balance and phone-pass searches, contact pages/numbers,
   zero-result searches (3+ days = worn out), errors.
3. **Efficiency.** Seen-file size (< 30 KB), folder size; at most two cuts, preferring to delete work.
4. **Notes.** ≤4 rules → `manager-notes-DATE.md`. Emphasis or worn-out searches only.
5. **One-pager.** Clone the repo, download the week's leads/stats into `wk_in/`,
   `python3 -m property_finder weekly wk_in/*.csv wk_in/*.json --out wk_out`; send once (check sent mail first),
   attaching `onepager.png` inline if drawn; nothing if 0 listings.
5b. **Price benchmark.** `python3 -m property_finder benchmark wk_in/*.csv` (counts only). Per area/type with ≥5 priced
   leads: "in band", or "drifting" when the week's middle half is wholly outside the usual range or ≥30% fall below the
   floor. Report only; never edit the bands (`docs/PRICE_BENCHMARK.md`).
6. **Sites.** `python3 -m property_finder sites --registry sites_old.json wk_in/*.csv [--add domain…] --out sites_new.json`
   (≤5 web searches for new domains); upload `sites-DATE.json`. Sign-up list for new active sites (≤6 lookups).
7. **Final message:** runs, goal check, efficiency, owner fixes, notes, one-pager + price benchmark, sites, sign-ups + Chrome helper
   prompt (see `mra-chrome-helper`), Drive tidy (agent files outside the workspace, names only).
