# Video editing on the Mac: ZeroBrain learns Claude's Premiere edits

Asked 22 Dec 2026: ZeroBrain should learn to edit videos in Adobe the way Claude already does through the
Premiere MCP, so the same edits come out at zero AI tokens. The Adobe work happens on the Mac only, so
everything here runs on the Mac. The Windows laptop is not involved.

## The idea in one paragraph

Claude edits through `premiere-pro-mcp`, a free MIT server with 453 tools. Most of those tools are fixed
programs, not AI: pause tightening, filler removal, caption planning, zoom keyframes and exports all compute
their answer from the timeline. The AI part is only deciding which tools to call in which order with which
numbers. So ZeroBrain records the calls Claude made once, turns them into a **recipe** (the same calls, with
values linked to the step that produced them), and then repeats the recipe on new footage through the same
server. It needs no model and no screen control: the MCP server talks to Premiere's own scripting. To check
itself, ZeroBrain redoes each of Claude's edits on a copy of the raw footage and scores its timeline against
Claude's finished one.

## How it works

| Piece | File | What it does |
|---|---|---|
| Trace reader | `desktop/premiere/traces.py` | Finds every Premiere tool call Claude made, with arguments and results, in Claude Desktop's MCP log on the Mac (`~/Library/Logs/Claude/mcp-server-*premiere*.log`) and in Claude Code's logs (`~/.claude/projects`) |
| Live recorder | `desktop/premiere/proxy.py` | Optional: sits between Claude Desktop and the server and records each call, in case the logs rotate away |
| Recipe maker | `desktop/premiere/recipe.py` | Turns a trace into a recipe: failed calls and looks that changed nothing are dropped; sequence names and paths become inputs; numbers given to planners (pause length, zoom size) become knobs |
| Runner | `desktop/premiere/runner.py` | Duplicates the sequence, works only on the copy, runs the recipe, reads the result back |
| Scorer | `desktop/premiere/score.py` | 0 to 100 against Claude's finished sequence: kept footage 35, cut points within 2 frames 25, length 15, captions/titles/zooms 15, clips per track 10. Pass is 90 |
| Practice loop | `desktop/premiere/teach.py` | Runs each lesson, nudges one knob at a time and keeps a change only if the score rises, saves the best values. Lessons that can't pass go to `needs_claude.json` |
| Lessons | `desktop/premiere/syllabus.json` | Ten lessons, from reading a timeline to a full MRA reel (below) |
| Mac worker | `desktop/premiere/worker.py` | Takes `/edit` jobs from the cloud, runs them, sends the answer to Telegram; practises every night at 22:30 |
| Cloud queue | `edge/src/video.ts` | `/edit` in Telegram adds a job; the Mac takes it with its own key (`VIDEO_KEY`), which can only take and finish video jobs |

## The syllabus

Each lesson's answer is one of Claude's finished edits. ZeroBrain practises on a copy of the same raw footage.

1. **v01-read:** read the project and a timeline back, changing nothing
2. **v02-pauses:** tighten long pauses to Claude's length
3. **v03-fillers:** cut filler words and the takes Claude threw away
4. **v04-captions:** captions in MRA's 9:16 style, inside the safe zone
5. **v05-zooms:** punch-in zooms on the same key words
6. **v06-broll:** B-roll on the upper track where Claude put it
7. **v07-music:** music bed and ducking at Claude's levels
8. **v08-titles:** the hook title and the MRA end card
9. **v09-deliver:** the 9:16 version, exported with Claude's preset
10. **v10-full:** the whole reel, raw to export

## The routine

**Once per kind of edit (this is the only time Claude's tokens are spent):**
1. Claude edits a video on the Mac, as you already do.
2. `python3 -m premiere import-traces` finds that session; `distill <trace> mra-reel` makes the recipe.
3. `lesson v10-full --recipe mra-reel --raw "<raw sequence>"` and `reference v10-full "<Claude's finished sequence>"`.

**Every night at 22:30, on the Mac, with no tokens:** the worker practises every ready lesson and keeps the best
knob values. `/edit status` in Telegram shows each lesson's best score.

**When a lesson gets stuck under 90:** it lands in `needs_claude.json`. Claude Code on the Mac reads it, looks at
what differs, and fixes the recipe once. Then practice carries on without tokens.

**Day to day:** `/edit run mra-reel <sequence>` in Telegram edits a copy of that sequence on the Mac. The
original is never touched. `/edit preview` plans without editing.

## Safety

- Recipes can never contain arbitrary scripts (`execute_extendscript`), deleting sequences or bins, closing or
  opening projects, project settings, or `transcribe_audio` (a paid upload to a third party).
- Every run duplicates the sequence first and edits only the copy. Practice deletes only the copies it made
  in that run, and keeps the best one for you to look at.
- `/edit` arguments reach the Mac as whole words, never through a shell, and the Mac runs only the six fixed
  commands.
- Traces, recipes and Claude's finished sequences stay on the Mac (they hold your file and project names) and
  are not committed to git.

## Setting it up on the Mac

What you need: Premiere open with the project; `premiere-pro-mcp` installed (`npm install -g premiere-pro-mcp`,
the same server Claude uses); Python 3.9+; this repo on the Mac. Then, in Terminal on the Mac:

```
git clone https://github.com/muneemhasani-tech/Muneem.git ~/Muneem   # or git pull if it's there
cd ~/Muneem && git checkout claude/lead-verifier-build-spec-ryd2i6
cd zerobrain/desktop && python3 -m premiere doctor
```

Then, once the cloud has been redeployed with a `VIDEO_KEY` secret (`npx wrangler secret put VIDEO_KEY -c wrangler.live.toml`,
any random 32 characters), install the worker with the same key:

```
~/Muneem/zerobrain/deploy/mac/install-video-worker.sh https://<your worker>.workers.dev <VIDEO_KEY>
```

### Paste-ready prompt for Claude Code on the Mac

> In ~/Muneem/zerobrain/desktop, set up ZeroBrain's video lessons (docs/inhouse/video-editing.md). Run
> `python3 -m premiere doctor`, then `python3 -m premiere import-traces` and `traces`. For each trace of a
> finished MRA edit, run `distill <trace> <short-name>`, then show me the steps, inputs and knobs before going
> on. Ask me which raw sequence and which finished sequence in Premiere belong to each lesson, then run
> `lesson` and `reference`. Then run `practice all --budget 8` and show me the scores. Don't delete or change
> any of my sequences; the tools only edit copies.
