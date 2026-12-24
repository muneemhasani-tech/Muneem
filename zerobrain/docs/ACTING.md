# ZeroBrain that acts: posting, laptop control, voice, scheduling

Written 23 Dec 2026, on branch `claude/zerobrain-acts`. A plan to approve item by item. Nothing here is live,
nothing has been posted, and no setting on the laptop or the Worker was changed.

## 1. What exists today

Checked on 23 Dec 2026 against the live laptop (`~/Muneem`, branch `claude/zerobrain-next-10`, service active) and
the live Worker (`zerobrain-edge-live`, deployed 23 Dec 05:37 UTC, D1 `zerobrain-edge-live`). The running laptop
binary was built at 11:16 (Dhaka time), a little before the branch's latest commit (11:37), so "live" here means
that binary, not every line on the branch.

### Live and working

| What | Where | Note |
|---|---|---|
| Daily written posts (X, Threads, LinkedIn) at 15:00, rules checked by code | `src/skills/posts.rs`, skill `mra-written-posts` | Sent to Telegram as plain text; you copy and post by hand |
| `/schedule` and `/queue` (the in-house Buffer) | `edge/src/scheduler.ts` | Deployed: the `sched_posts`, `sched_media`, `sched_results` tables exist in the live database, and the every-minute cron runs the queue. But **no platform token is set and no R2 bucket is bound**, so by the code only X and TikTok can work today, as a "time to post" message with an Open X button (not seen used live). Instagram, Facebook, Threads and LinkedIn are refused with a line saying which secret is missing |
| Voice notes typed out | `edge/src/index.ts` `enrichSpeech` | Workers AI Whisper; you see "🎤 I heard: …" before anything acts. Weak in Bangla (docs/inhouse/notes-and-dictation.md quotes 78.8% word errors for stock Whisper) |
| Approvals | `src/broker.rs` | `/approve CAP-n`, 15 minutes, bound to the exact call shown, at most 1800 characters shown |

### Built and tested, but switched off or never set up

| What | State | What would switch it on |
|---|---|---|
| `computer_run` (run one program in WSL, approval each time) | Off: no `COMPUTER_RUN_ENABLED` in the laptop's `.env` | Two `.env` lines (item 6) |
| `browser_read` (read allowlisted web pages) | Off: no `BROWSER_ALLOWED_DOMAINS` | One `.env` line |
| `browser_act` | A reserved name in the broker (needs approval); no code behind it | Items 2 and 3 |
| Headless Claude Code | Off: `ENABLE_HEADLESS_CLAUDE=false`, and there is no `claude` program in WSL | Item 7 |
| Instagram comment replies | Deployed code, no tokens | Meta app and token (docs/inhouse/instagram-and-scheduler.md) |
| Windows dictation and meeting recorder | `desktop/dictate.py`, `desktop/recorder.py`, tested | Installing Python on Windows (desktop/README.md). Not checked whether you installed them |

### Planned, never built

- A way for the daily drafts to go into the post queue (the plan named `POST /edge/social/queue`; it does not exist).
  Today the drafts and the queue are separate: you would retype a draft into `/schedule`.
- Any browser that clicks or types for the bot.
- Spoken replies.

`docs/inhouse/README.md` still says "Nothing here is built yet". That is out of date: commit aa47430 (19 Dec) built
the Instagram replies, the scheduler, hiring, meeting notes and dictation.

## 2. Built on this branch (tested, not wired, not live)

- `src/outbox.rs`: the post outbox. A draft goes in; it is posted only after you reply
  `/post approve <n> <code>`, where the code is the first 8 characters of the SHA-256 of the exact text, so an
  edited text needs a new approval (this also gets around the broker's 1800-character limit for long LinkedIn
  posts). It is marked "posting" on disk before the browser touches anything, so it is never posted twice: if the
  browser can't tell whether Post went through, or the laptop stops halfway, the post becomes "unsure" and only you
  can say `/post posted <n>` or `/post retry <n> <code>`. Approvals expire after a day. Daily caps: X 6, Threads 6,
  LinkedIn 2 (an unsure post counts, since it may have gone up). A refused approval or retry changes nothing. It also makes share links (item 1). There is a `Driver` contract for the real browser and a fake
  driver for tests.
- `src/bin/zb-outbox-sim.rs`: the zero-token simulation (below). Safe to run by hand: no Telegram, no model, no
  browser.
- `src/tools/computer.rs`: `computer_run` refused `sh`, `bash` and `sudo`, but under WSL it would have run
  `cmd.exe`, `powershell.exe` or `wsl.exe`, which are shells too. These obvious shells are now refused as well
  (with or without `.exe`, any capitals), with tests. Programs like `python3 -c` or `node -e` can still run code,
  so the real control stays your approval of the exact command shown.

### The simulation (`cargo run --release --bin zb-outbox-sim`)

Real output, fake driver, nothing posted:

```
1. Two drafts added: #1 X, #2 LinkedIn.
2. Posting step before any approval: None; driver calls: 0
3. A repeat of the same X text: this text is already in the outbox as #1 (Drafted)
4. Approve #1 with a wrong code: ⚠️ that code does not match post #1's text; it is 04151f6a (the text may have changed: look at it again)
5. Approve #1 with its code: 👍 #1 approved. It goes out from your Chrome when the laptop is on and the posting step runs.
6. Posting step: ✅ #1 posted on X: https://x.com/mra/status/1
7. Posting step again: None; driver calls: 1; typed text identical to approved: true
8. #2 approved; driver stops before pressing Post: ❌ #2 on LinkedIn: not posted: the compose box did not open (signed out?). Retry: /post retry 2 dc0c6238
9. Retry with the code: 🔁 #2 approved again.
10. Posting step: ✅ #2 posted on LinkedIn: https://www.linkedin.com/feed/update/2
11. #3 approved; driver presses Post but can't confirm: ⚠️ #3 on X: unclear whether it went up (pressed Post, then the page did not show the post); look before retrying. If it is there: /post posted 3. If not: /post retry 3 b2712192
12. Posting step: None (an unsure post is never retried by itself); driver calls: 4
13. He checks X and it is there: ✅ #3 marked as posted.
14. Laptop restarted while #4 was being posted: ⚠️ #4 on X: the laptop stopped while this was being posted; check the network before retrying. If it is there: /post posted 4. If not: /post retry 4 82f0104e
15. Posting step after restart: None; driver calls: 4
16. #5 approved, posting step 25 hours later: None; #5 on Threads: Drafted (the approval expired after a day; approve it again to post)
17. Text of #5 changed on disk after approval, posting step: None; ❌ #5 on Threads: the text changed after it was approved; nothing was posted. Retry: /post retry 5 d1e5990c
18. LinkedIn daily cap: ⚠️ LinkedIn already has 2 posts today or waiting; that is the daily cap
19. Too long for X: X takes at most 280 characters; this has 281
20. Driver calls in total: 4 (posts that went up: 3)
```

## 3. The plan, in order. Approve each item on its own

Each item says what it needs from you. ZeroBrain never types your passwords or secrets: you sign in and you run
`wrangler secret put` yourself.

### Item 1. Tap to post yourself (share links). Approved 23 Dec 2026; built on this branch, not live

- **What:** every daily draft message in Telegram has buttons that open its own network (X, Threads or LinkedIn)
  with the whole draft already in the compose box. You press Post. No automation, so no risk to your accounts. On
  the phone the button opens the app (Threads' docs say so; X and LinkedIn usually do the same).
- **How it behaves:**
  - X and Threads drafts come several in one message, so the buttons read Open X 1, Open X 2 (three to a row), in
    the order of the drafts. Each LinkedIn draft is its own message with one Open in LinkedIn button. The header
    and footer messages have no buttons. The message text is exactly what it was before.
  - The link always carries the whole draft, never a shortened one, so what opens is exactly the draft. A link
    longer than 1,800 characters gets no button, and the message says to copy that draft instead. Telegram
    documents no length limit for button links; 1,800 is the cut the Worker's scheduler already uses.
  - Bangla is sent as UTF-8 in percent encoding: one Bangla letter is 9 link characters, so a Bangla draft over
    about 190 letters becomes a copy note rather than a button.
  - X counts characters its own way: links and bare domains such as mrarealestatebd.com count 23, emoji and
    Chinese, Japanese or Korean count 2, Bangla and Latin count 1. If a draft would count over 280, the message
    warns that X may refuse it. The button still opens, so you can trim it there.
  - Links: X `x.com/intent/tweet`, Threads `www.threads.com/intent/post` (both in the networks' own docs),
    LinkedIn `www.linkedin.com/feed/?shareActive=true` (**not documented by LinkedIn: try it once on your
    account**; if it opens an empty box, the text is still there to copy).
- **Built:** `share_url`, `share`, `share_keyboard`, `x_weight` and `score_link` in `src/outbox.rs`;
  `render_with_buttons` in `src/skills/posts.rs`; in `src/skillrun.rs`, the daily run (at 15:00 and by command)
  sends each message with its buttons through the button path the meeting notes already use. `run_skill` still
  returns plain text for its other callers.
- **Tests:** full `cargo test`: 510 passed, 0 failed (300 library, 210 integration), including a check that the real
  daily render gives each draft one button opening that exact draft.
- **Needs from you:** look at the scorecard below; then a rebuild and restart of the laptop bot (docs/GO_LIVE.md
  steps), done when you say so. Nothing in the Worker changes.
- **Undo:** go back to the previous binary (GO_LIVE.md "Undo").

#### Scorecard (`cargo run --release --bin zb-share-sim`)

Zero tokens: it reads `~/zb/data/skills/mra-written-posts/posts_log.jsonl` and nothing else, builds each link,
decodes it again, and checks that it opens the right compose page, that the decoded text is exactly the draft,
that it is under the link limit (otherwise there is no button and the message gets a copy note), and for X, X's own
count. The real drafts have no Bangla, so made-up hard cases follow, clearly marked.

Real drafts from the posts log (24):

| draft | network | characters | link length | right page | exact text | button | X count | result |
|---|---|---|---|---|---|---|---|---|
| 20261210-x-1 | X | 97 | 159 | yes | yes | yes | 101/280 | pass |
| 20261210-x-2 | X | 93 | 153 | yes | yes | yes | 97/280 | pass |
| 20261210-x-3 | X | 92 | 156 | yes | yes | yes | 96/280 | pass |
| 20261210-x-4 | X | 96 | 160 | yes | yes | yes | 100/280 | pass |
| 20261210-x-5 | X | 120 | 180 | yes | yes | yes | 99/280 | pass |
| 20261210-threads-1 | Threads | 179 | 282 | yes | yes | yes | - | pass |
| 20261210-threads-2 | Threads | 176 | 277 | yes | yes | yes | - | pass |
| 20261210-threads-3 | Threads | 171 | 278 | yes | yes | yes | - | pass |
| 20261210-threads-4 | Threads | 162 | 259 | yes | yes | yes | - | pass |
| 20261210-threads-5 | Threads | 179 | 268 | yes | yes | yes | - | pass |
| 20261210-linkedin-1 | LinkedIn | 317 | 478 | yes | yes | yes | - | pass |
| 20261210-linkedin-2 | LinkedIn | 287 | 434 | yes | yes | yes | - | pass |
| 20261210-linkedin-3 | LinkedIn | 349 | 518 | yes | yes | yes | - | pass |
| 20261223-x-1 | X | 121 | 187 | yes | yes | yes | 125/280 | pass |
| 20261223-x-2 | X | 161 | 235 | yes | yes | yes | 140/280 | pass |
| 20261223-x-3 | X | 98 | 160 | yes | yes | yes | 102/280 | pass |
| 20261223-x-4 | X | 134 | 200 | yes | yes | yes | 138/280 | pass |
| 20261223-threads-1 | Threads | 258 | 397 | yes | yes | yes | - | pass |
| 20261223-threads-2 | Threads | 251 | 384 | yes | yes | yes | - | pass |
| 20261223-threads-3 | Threads | 285 | 416 | yes | yes | yes | - | pass |
| 20261223-threads-4 | Threads | 220 | 337 | yes | yes | yes | - | pass |
| 20261223-linkedin-1 | LinkedIn | 723 | 1024 | yes | yes | yes | - | pass |
| 20261223-linkedin-2 | LinkedIn | 619 | 866 | yes | yes | yes | - | pass |
| 20261223-linkedin-3 | LinkedIn | 462 | 693 | yes | yes | yes | - | pass |

24 of 24 pass.

Made-up hard cases (9):

| draft | network | characters | link length | right page | exact text | button | X count | result |
|---|---|---|---|---|---|---|---|---|
| made-up: Bangla X, short | X | 65 | 423 | yes | yes | yes | 69/280 | pass |
| made-up: Bangla X, 4 sentences | X | 203 | 1539 | yes | yes | yes | 207/280 | pass |
| made-up: emoji-heavy X (X counts emoji double) | X | 160 | 1734 | yes | yes | yes | 304/280 | warned: X would refuse |
| made-up: Bangla Threads, 500 letters | Threads | 500 | 4145 | yes | yes | no: too long, copy note | - | pass |
| made-up: Bangla LinkedIn, 150 letters | LinkedIn | 150 | 1283 | yes | yes | yes | - | pass |
| made-up: symbols & lines | Threads | 102 | 214 | yes | yes | yes | - | pass |
| made-up: X at 280 | X | 276 | 310 | yes | yes | yes | 280/280 | pass |
| made-up: LinkedIn 1500 letters | LinkedIn | 1499 | 2050 | yes | yes | no: too long, copy note | - | pass |
| made-up: LinkedIn 3000 letters | LinkedIn | 2999 | 4250 | yes | yes | no: too long, copy note | - | pass |

8 of 9 pass.

The one made-up case that is not a pass is meant to fail: 140 house emoji count 304 on X, so the message warns that
X may refuse it.

### Item 2. The outbox and `/post` commands

- **What:** "Approve" on a draft puts it in the outbox, ready for item 3. On its own it posts nothing.
- **Built:** all the logic and tests. Not wired into the Telegram commands.
- **Needs:** your yes to wire `/post` into the laptop bot (main.rs and the command list). Laptop only.
- **Rule for the wiring:** the code is a fingerprint of text you can see, not a secret. So `/post approve` and
  `/post retry` must be accepted only from a message you typed yourself, never from a model's tool call, a
  forwarded message, or text read from a file or web page.
- **Undo:** previous binary; `outbox.json` in the data folder can be deleted.

### Item 3. The bot posts from Chrome (needs your sign-in; read the risk)

- **What:** a small program on Windows (Python with Playwright, like `desktop/dictate.py`) drives a **separate
  Chrome profile** that only the bot uses. You sign in to X, Threads and LinkedIn in that profile once, yourself.
  When an approved post is due it opens the compose box, types the exact approved text, presses Post once, checks
  the post appeared, and reports back. The laptop bot and this program talk only on the laptop (127.0.0.1).
- **Why a separate profile:** since Chrome 136, Chrome refuses remote control of your normal profile; it only
  allows it with a separate profile folder (Chrome's own announcement). That also keeps your personal browsing
  out of the bot's reach.
- **Test path:** first against fake compose pages on the laptop (a simulation, nothing posted). Then one real post
  on X that you watch. Then you decide.
- **Needs:** installing Python and Playwright on Windows; you signing in to the three sites in the bot's profile;
  your yes after the simulation; the laptop on at posting time.
- **Risk, plainly:** LinkedIn's User Agreement (section 8.2, the "Don'ts") forbids using bots or other automated
  methods to create or share posts, and accounts get restricted for it (check the current wording before
  deciding). X and Meta also limit automation outside their APIs. My advice: use the browser
  only for X (X has no free posting API: $0.015 a post, $0.20 with a link), and use the official free APIs for
  Threads and LinkedIn (item 5), which the scheduler already speaks.
- **Undo:** close the program; sign out of the bot's profile.

### Item 4. Drafts go into the queue with one tap

- **What:** a "Schedule" choice on each draft puts it in the Worker's queue for a time you pick, instead of retyping.
  Then the queue posts it (Threads, LinkedIn by API; X by the reminder, or by item 3 when the laptop is on).
- **Built:** no. Small: one Worker endpoint plus the laptop's call to it, both already have a shared key.
- **Needs:** your yes; a Worker deploy and a laptop restart.

### Item 5. Timed posting through the official APIs (the Buffer part)

- **What:** already built and deployed. It needs only your accounts.
- **Needs (yours, about an hour):** a Meta developer app with Threads (and Instagram/Facebook if wanted) and its
  tokens; a LinkedIn developer app with "Share on LinkedIn" (its token lasts 60 days, then you tap to renew);
  an R2 bucket for photos and videos. The exact steps are in docs/inhouse/instagram-and-scheduler.md section 6.
  You run `npx wrangler secret put ...` yourself.
- **Works with the laptop off.**

### Item 6. Laptop control, step A: `computer_run`

- **What:** the bot can run one program in WSL (tests, builds, scripts), and each command needs your
  `/approve CAP-n` for the exact command shown.
- **Built:** yes, and this branch closes the Windows-shell gap. Not on.
- **Needs:** this branch merged first; then two lines in `.env`: `COMPUTER_RUN_ENABLED=true` and
  `COMPUTER_RUN_ACK_SAME_USER=true` (the second says you know approved commands run as the bot's own user and can
  read its files). A restart.
- **Undo:** remove the two lines and restart.

### Item 7. Laptop control, step B: Claude Code does and tests tasks by itself

- **What:** for "do this and test it" jobs, the bot hands the work to Claude Code in a repo, which edits, builds,
  runs the tests and reports. The daily budget caps already exist (`HEAVY_DAILY_TOKEN_BUDGET`).
- **Needs:** installing the Claude Code program in WSL and signing in yourself; `ENABLE_HEADLESS_CLAUDE=true`;
  choosing which folders it may work in (`CLAUDE_WORKSPACE_ALLOWLIST`). Costs your Claude usage.
- **Undo:** set it back to false and restart.

### Item 8. Laptop control, step C: clicking around Windows apps

- **Not recommended yet.** It needs a Windows program with full screen and keyboard control, which is a big step
  in trust for little gain over items 3 and 7. Revisit after those have run for a few weeks.

### Item 9. Voice

- **Works today, nothing to build:** Wispr Flow types into any app, including Telegram Desktop, so you can talk to
  ZeroBrain by dictating into its chat. Telegram voice notes are also typed out already.
- **9a. Better Bangla voice notes:** send Bangla voice notes to Gemini's transcriber instead of Whisper. Free, but
  on the free tier Google may use the audio to improve its products. Your call.
- **9b. Spoken answers:** the Worker sends a short voice note back with the answer (Workers AI text to speech,
  English first). Not built; check the model's free allowance first.
- **9c.** If you want to drop Wispr Flow (about $15 a month), `desktop/dictate.py` already does hold-to-talk on
  Windows.

### Item 10. Fix the stale docs

`docs/inhouse/README.md` should say what is built (section 1 above). No approval needed beyond merging.

## 4. Suggested order

1 (approved, built), then 5 (Threads and LinkedIn by API, no risk to the accounts), then 2 and 4, then 3 for X only, then 6, then 7.
9a and 9b any time. 8 later, if ever.

Sources for the platform facts: Chrome's "Changes to remote debugging switches to improve security"
(developer.chrome.com/blog/remote-debugging-port); Meta's Threads Web Intents page
(developers.facebook.com/docs/threads/threads-web-intents); X's web intent page
(docs.x.com/x-for-websites/post-button/guides/web-intent); X's pricing as quoted in
docs/inhouse/instagram-and-scheduler.md (19 Dec 2026).
