---
title: MRA real estate facts (index)
keywords: index, notebooklm, facts, notes
as_of: 2026-12-31
---
# MRA real estate facts

These notes replace the owner's NotebookLM fact notebooks. ZeroBrain reads them in the cloud and on the laptop,
so a fact question about land, tax or property needs no NotebookLM, no Google sign-in and no laptop.

How it works, in plain words:
- Each note is a short `.md` file about one subject. Links like [[taxes-and-fees]] join them, the same way Obsidian does.
- `node zerobrain/kb/build.cjs` turns the notes into one small file, `kb.json` (a few tens of KB). Nothing runs in the background, so it uses almost no memory.
- For each message, ZeroBrain picks the 3 parts that match it best and puts them in front of the model, with their source and date.
- Facts only. Every line says where it came from. Where two sources disagree, both are kept and the note says so.
- No owner, client, team or lead details go in these notes. The repo is public.

## The notes
- [[taxes-and-fees]]: stamp duty, registration fee, local government tax, source (gain) tax, VAT, developer AIT, capital gains, a worked example.
- [[land-records-and-mutation]]: e-mutation (namjari) fees and steps, khatian copies, land tax portal, land service sites.
- [[rajuk-planning]]: DAP 2022-2035, FAR, planning permit, WPLRS map, sale permission, developer rules.
- [[area-layouts]]: plot and flat counts for government housing areas, Gulshan and Bashundhara layouts.
- [[compliance-aml]]: bank transfer and cash report limits, beneficial owner rule, disputes, accounting.
- [[market-data]]: BBS census, household income, building materials prices, and MRA's own price notes.
- [[laws]]: the laws behind all of this and what each one covers.

## Where the facts came from
- The owner's NotebookLM question and answer sheet "MRA notebooklm Q:A batch 1" (Sep 2026), which was made from his fact notebooks: MoHPW development schedules, Gulshan and Bashundhara layouts, government land services, BBS, and the MRA Fiscal Intelligence notebook.
- His "fiscal-intelligence-memory.md" (8 Jun 2026) and "fiscal-knowledge-base.md" (Jun 2026) in Google Drive.

## Adding or fixing a fact
1. Open the note, add one line with its source and date, like `- Stamp duty is 1.5% of deed value. (Stamp Act 1899; IRD gazette 26 Dec 2019)`.
2. Run `node zerobrain/kb/build.cjs`, then the tests.
3. The owner can also send the bot `/remember` for a quick fact. That goes into shared memory, not here.
