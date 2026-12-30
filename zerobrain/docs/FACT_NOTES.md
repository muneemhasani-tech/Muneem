# Fact notes: NotebookLM without NotebookLM

The owner asked (31 Dec 2026) for his NotebookLM real estate facts as light `.md` files, Obsidian style, so ZeroBrain
uses them instead of NotebookLM, and for the nightly learning to grow them from what gets asked.

## What is in `kb/`
- 7 notes, 36 parts: taxes and fees, land records and mutation, RAJUK planning, area layouts, money and AML rules,
  market data, and the laws. `INDEX.md` is the map. Notes link to each other with `[[name]]`, like Obsidian.
- Sources: his NotebookLM question sheet "MRA notebooklm Q:A batch 1" (made from his fact notebooks), his
  fiscal-intelligence-memory.md (8 Jun 2026) and fiscal-knowledge-base.md, and the NotebookLM answers in the
  cloud's chat history. Avatars, ads and content ideas are left out (facts only, as for the notebooks).
- Every line names its source. Where two sources disagree (Gulshan plot counts, the old 8% / Tk 20 lakh gain tax,
  the undisclosed money window) the note keeps both and says so.
- The repo is public, so no owner, client, team or lead details go in.

## How ZeroBrain reads them
- `node kb/build.cjs` turns the notes into `kb/kb.json` (about 37 KB). A test fails if you edit a note and forget.
- Cloud (`edge/src/kb.ts`) and laptop (`src/kb.rs`) score each part against the message the same way and put the
  best 3 (about 2,600 characters at most) into the prompt with the facts-only rule. Small talk loads nothing.
- No app, no index process, no embeddings: a few KB read per message. Nothing like Obsidian's memory use.
- The cloud's price check already lets through figures that are in the prompt, so these figures pass and others don't.

## How the notes grow
1. Each NotebookLM answer that a quoted source backs is kept in `<data_dir>/kb/inbox.jsonl` (tools/notebook.rs).
2. Once a day after 3 AM the laptop files each one under the built-in note it fits best, in
   `<data_dir>/kb/learned/<note>.md` (a newer answer to the same question replaces the old one), and counts what
   gets asked most in `learned/ASKED.md`. He gets one line when notes grew.
3. The first time, past call-log answers said to come from NotebookLM seed the inbox, marked "check before quoting".
4. The laptop's mirror sends the learned parts to the cloud (up to 80), so the cloud answers from them too.
5. Learned parts are outside text shown with source and date, never owner facts in the memory store.

To move a learned fact into the built-in notes for good: copy the line into the right `kb/*.md`, run
`node kb/build.cjs`, run the tests.
