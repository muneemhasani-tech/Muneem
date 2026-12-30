# In-house versions of five paid tools (from a reel Abdul shared, 19 Dec 2026)

Each tool becomes a part of ZeroBrain, using the free engines (docs/AUTONOMY.md) and the Worker that runs
with the laptop off. Nothing here is built yet. The detail is in the three plans beside this file.

| Tool it replaces | ZeroBrain version | Runs laptop off? | Needs from Abdul | Build time | Plan |
|---|---|---|---|---|---|
| ManyChat (Instagram comment to DM) | Worker checks reel comments every minute; a keyword gets a private DM with the details and the lead goes in a sheet; unclear asks come to him on Telegram to approve | Yes | A Meta developer app, switched to Live, and a token | 1 weekend, plus 1 day for AI replies | instagram-and-scheduler.md |
| Buffer (scheduler) | `/schedule` and `/queue` from Telegram; the Worker publishes to Instagram, Facebook Page, Threads and his LinkedIn profile at the time | Yes | The same Meta app, a LinkedIn app, Cloudflare R2 for media | Same weekend as above | instagram-and-scheduler.md |
| Granola (meeting notes) | Small Windows recorder (mic plus call audio), local Whisper transcript, summary and action items to Telegram with Remind and Task buttons | Phone recordings sent to the bot, yes; laptop calls, no | Telling people on the call that it records | 1 weekend for English | notes-and-dictation.md |
| Jack & Jill (AI recruiter) | Apply page on the Worker, scorecard per role, engine scores with quotes, morning digest with Shortlist and No buttons; he decides every step | Yes | Scorecards per role; posting the job links himself | 1 weekend | hiring-engine.md |
| Wispr Flow (dictation) | Hold a hotkey, speak, text is pasted; fast English model | No | Nothing | 1 weekend | notes-and-dictation.md |

## Suggested order

1. Instagram comment to DM with lead capture: it feeds the MRA lead pipeline directly and runs 24/7.
2. The scheduler, built on the same Meta app and the existing daily posts skill.
3. English meeting notes.
4. The hiring engine, when a role is open.
5. Dictation last: Telegram voice notes already cover most of it, and no free Bangla model is fast enough yet.

## Limits found

- Instagram comment webhooks need Meta's App Review and business verification; checking every minute works
  until then. Posts from an app still in Development mode are seen only by people with a role on the app.
- X has no free posting tier now (per X's pricing page), so X stays a one-tap manual post.
- TikTok public posting needs TikTok's audit; until then videos go to his TikTok inbox as drafts.
- Stock Whisper is weak in Bangla. Bangla meeting notes need a Bangla-tuned model or Gemini's transcriber,
  where free-tier audio may be used by Google.
- Hiring uses only people who applied, or public data a site allows. No scraping of LinkedIn or Facebook, no
  bought lists, no cold messages. Applicant data goes only to engines that say they don't train on it.

## NotebookLM (laptop only)

The fact notes in `kb/` now hold what these notebooks answer, for the cloud and the laptop, and grow nightly from new NotebookLM answers (docs/FACT_NOTES.md). NotebookLM is still asked when it is set up, but nothing needs it.

`notebook_ask` lets the laptop bot ask the owner's NotebookLM notebooks through the `nlm` tool on Windows
(`src/tools/notebook.rs`). WSL starts `nlm.exe` directly, so it uses the sign-in from `nlm login`.

Facts only (owner's rule, 2026-12-23): only fact-source notebooks are connected (law, fees and taxes, RAJUK/MoHPW,
government land services, BBS, layouts), not idea notebooks (avatars, SOPs, strategy, content plans). Every question
is sent with a "facts in the sources, with citations, else NOT IN SOURCES" rule; an answer is kept only when NotebookLM
returns the source passage it cites, and that passage is passed on with the notebook's name.

Settings in `.env`: `NOTEBOOKLM_BIN` (empty = off), `NOTEBOOKLM_NOTEBOOKS=Label=notebook-id,...` (asked one by one,
4 at a time, as JSON with quotes), else `NOTEBOOKLM_TAGS=mra-facts` (one cross query, no quotes to check),
`NOTEBOOKLM_TIMEOUT_S=150`. When the Google sign-in runs out the bot says to run `nlm login`. The cloud never has this tool.
