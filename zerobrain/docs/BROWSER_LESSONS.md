# Browser jobs: what Claude does in your Chrome, done by ZeroBrain

Built 28 Dec 2026 on the owner's ask ("Build them"), in the sandbox. Nothing is live until he says so.

## What it is

- **Recipes** (`recipes/browser/*.json`, read by `src/recipes.rs`): each job Claude has done in his Chrome, written
  down as steps: open a page, check words on it, click, type, save, or stop where the step is his.
- **ZeroBrain's own browser** runs them (`src/tools/browser_act.rs`, `deploy/browser_helper.py`). It is a separate
  Chromium with its own profile. It never touches his everyday Chrome.
- **Unit 12 of the syllabus** teaches the rules at 9 PM (docs/SYLLABUS.md).

## Commands

| Command | What happens |
|---|---|
| `/browser jobs` | The jobs ZeroBrain knows |
| `/browser show <job>` | Its steps and what stays his |
| `/browser run <job> <details>` | Opens and reads straight away; every click, typed word or save waits for `/approve BR-n` |
| `/browser stop` | Stops the job in progress |
| `/browser signin <site>` | A window opens on his laptop screen; he signs in himself and closes it |
| `/browser signout <site>` | Forgets that site's sign-in |

## The jobs

| Job | Site | Kind |
|---|---|---|
| youtube-short-link | studio.youtube.com | change: types a line at the top of a Short's description, then Save |
| instagram-bio-check | instagram.com | read |
| facebook-bio-check | facebook.com | read |
| business-profile-check | business.google.com | read |
| bing-places-signup | www.bingplaces.com | read, then stops: opening the account is his |
| bikroy-phone-reveal | bikroy.com | read, after one approved click on the show-number button |
| dlrms-khatian, rajuk-owner | DLRMS, RAJUK | point to `/landlook`, which already does these |

`confirmed: false` means the button words come from Claude's notes and haven't been checked on the real site yet.
The first run is a watched run: a word that doesn't match stops the job and changes nothing.

## Rules, enforced in code

1. Only sites in `BROWSER_ACT_DOMAINS`. Page scripts run only on sites also listed in `BROWSER_JS_DOMAINS` (apps
   like YouTube Studio need them); everywhere else they stay off.
2. Opening and reading need no approval. Every click, typed word or save waits for `/approve BR-n`. Steps that
   follow each other share one card and one browser run, so a typed description is still there when Save is pressed.
3. A save, publish or send button is pressed only when the step is a save in a change job that lists those exact
   words. The chat tool (`browser_act`) can never save.
4. Payment, purchase and delete buttons, and password, card, PIN and code fields, are refused whatever a recipe says.
5. Sign-in, CAPTCHA and payment pages stop the job. Signing in is his: `/browser signin` opens a window where he
   types, and ZeroBrain clicks and types nothing in it.
6. One job at a time; each approval runs once; the browser closes after every step.

## Honest limits

- **Google and Microsoft often refuse sign-ins from automated browsers.** If they do, those jobs go to Claude Code on
  his laptop, which uses his real Chrome while he watches.
- **The sign-in window needs WSLg** (Windows 11 shows Linux windows). Without it, `/browser signin` says so.
- **Once he signs in there, ZeroBrain's browser holds that account**, much like his Chrome does. Sign in only to the
  sites he wants, use a manager role where the site offers one, and `/browser signout` clears it.
- **YouTube description edits could also go through the YouTube API** if he adds the `youtube.force-ssl` scope; that
  would be steadier than the browser. Not done.

## Switching it on (on the laptop, when he says so)

1. Add the sites to `BROWSER_ACT_DOMAINS`, for example
   `studio.youtube.com,www.instagram.com,www.facebook.com,business.google.com,www.bingplaces.com,bikroy.com`.
2. Add the app sites to `BROWSER_JS_DOMAINS`, for example `studio.youtube.com,www.instagram.com,www.facebook.com`.
3. Restart ZeroBrain. `/browser jobs` lists the jobs.

## Tests

- `cargo test --lib recipes`: every bundled recipe is valid, bad recipes are refused, a change job types and saves
  only after approval in one batch, sign-in pages stop the job, read jobs report or stop, command jobs point to
  their command.
- `cargo test --lib browser_act` and the agent test: the chat tool still can't act in the same turn as a read.
- `pytest desktop/tests/test_browser_helper.py`: the helper's write guard.
