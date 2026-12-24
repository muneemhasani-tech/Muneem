# ZeroBrain with the laptop off

The goal: with the laptop off, ZeroBrain should still feel like one assistant that works all day, as Claude Duet or ChatGPT's agents do. No new hardware: the same Cloudflare Worker, D1 database, Workers AI and free Gemini.

## How it works

1. **Laptop mirror.** Every 5 minutes, and right after a posts run, the laptop sends the cloud a copy of its read-only replies (`/tasks`, `/jobs`, `/usage`, `/syllabus`, `/skills`, `/meetings`, `/recording`, `/notes`) and its posts kit (`src/brain/mirror.rs`, `POST /edge/mirror`). It skips the send when nothing changed. Secrets are redacted and each reply is cut at 3,500 characters.
2. **Answers from the mirror.** With the laptop off, those commands get the laptop's last reply and a line saying when it was made: "From your laptop today at 3:42 PM; it's off now."
3. **Posts in the cloud.** "give me posts for mra" or `/skill mra-written-posts` first hands out the laptop's newest batch if it hasn't been sent (once). Otherwise the cloud writes new drafts from the laptop's own prompt and checks them with the same hard rules (dashes, banned words, hedges, invented numbers, shape per platform, repeats against the last 80 posts, money and percentages that must be in the brand notes), with one repair round (`edge/src/offline.ts`).
4. **Meeting notes in the cloud.** A recording with the caption `notes`: Whisper types it out, then the laptop's own notes prompt gives a summary, decisions and action items.
5. **/stop and /resume.** `/stop` ends cloud jobs and holds reminders, the morning brief and new jobs until `/resume`. The laptop gets the same commands when it is back.
6. **/wrong** works as `/fix`.

## The 30 commands (`edge/test/offline30.mjs`)

Run against the local Worker and stand-in model (`deploy/stress-local.sh` starts both; `--no-mirror` shows the old behaviour).

| Before | After |
|---|---|
| 7 of 30 done with the laptop off | 19 of 30 done with the laptop off |

The stand-in model also "answers" the email, NotebookLM, laptop file and Monday leads asks; the real model holds those, so they are not counted.

Still held for the laptop (11): `/tidy`, `/skill mra-visual-posts`, `/skill mra-weekly-manager`, `/skill mra-property-scout`, website edits, `/code`, `/approve`, email, NotebookLM, laptop files, the weekly leads summary.

## What would move more to the cloud (each needs the owner's yes)

- **/code and /approve, visual posts, weekly manager, property scout:** GitHub Actions with the Claude Code action, signed in with his own Claude subscription token, on free runners. Needs a repository secret.
- **Email and the weekly leads summary:** a Gmail sign-in for the Worker (read-only to start).
- **Website edits:** a cPanel API token, with edits shown as a draft first.
- **NotebookLM and files on the laptop:** stay laptop-only. Files he wants anywhere can go in Google Drive.
