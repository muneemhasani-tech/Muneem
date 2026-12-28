# ZeroBrain and the computer: browser and desktop apps

Written 2026-12-28 for the owner's request: "make sure that Zero Brain can use the Google Chrome browser and use other
applications in my particular computer, like using the Instagram edits tool".

## What ZeroBrain can do today (measured)

| Ability | Status | Guard |
|---|---|---|
| Read a web page (`browser_read`) | live | allowlisted domains only, no clicks, no JavaScript, text marked untrusted |
| Run a CLI-Anything program (`computer_run`) | live since 34c197b | only `cli-anything-*` in `~/cli-anything/bin`, refused before any card (0dd6e64), each run waits for /approve |
| Open and read pages in ZeroBrain's own browser (`browser_open`) | live since 2026-12-28 | allowlisted sites only; text marked untrusted |
| Click or type in that browser (`browser_act`) | live since 2026-12-28 | every action waits for /approve |
| Run the owner's browser jobs (`/browser`, docs/BROWSER_LESSONS.md) | built 28 Dec, off until `BROWSER_ACT_DOMAINS` is set | recipes only; every click, typed word or save waits for /approve |
| Control a Windows desktop app | not possible | the bot runs headless in WSL; computer_run refuses every Windows launcher |

## Facts that shape the plan

- **Instagram Edits on a computer is Mac only** (released for Apple-silicon Macs on 5 Nov 2026, no Windows date).
  This laptop is Windows, and Adobe and Mac work stay on the Mac. "Edits for PC" installers are not from Instagram, and
  an Android emulator adds risk for little gain. **So Edits is out for this laptop.** CapCut or Clipchamp are the
  Windows editors. Neither has an API, and both would mean screen clicking, below.
- **The chat model is small and free** (gemini flash-lite). On 2026-12-28 it made up a program result
  ("Python 3.12.3"). Clicking around a screen from screenshots is the hardest job for such a model, so it gets
  supervised steps, not free rein.
- **The bot is headless in WSL** (systemd, no screen). WSL runs in NAT mode, so it can't reach the control port of a
  Windows Chrome. Chrome 136+ also refuses remote control of the everyday profile.
- **The owner's everyday Chrome holds** Gmail, Meta, cPanel, Cloudflare and the Data Center's Drive. ZeroBrain must
  never drive that profile.
- **Hub browser CLIs checked:**
  - `browser-cdp` attaches to the everyday Chrome with every login, and comes from an unknown author: rejected.
  - `browser` needs a Chrome extension.
  - `clibrowser` is not Chrome.

## Plan

### Phase 1: a separate browser for ZeroBrain (build now, off until the owner says yes)

1. **The browser.** A headless Chromium inside WSL (Playwright 1.66, Apache-2.0, in `~/zb-browser`, 480 MB on D:)
   with its own empty profile in the bot's data folder (`browser/profile`). It never sees the owner's Windows Chrome, cookies or passwords. Anything that needs a login
   needs the owner to sign in to that profile himself, once.
2. **Two tools with fixed verbs.**
   - `browser_open`: `open <url>` or `look`. It returns the page text and numbered elements, with no screenshots yet.
   - `browser_act`: 1 to 5 steps of `click` or `type <text>`, optionally pressing Enter after typing. Each step names
     the exact words on the element. The element number is optional: without it, or when it's wrong, the one element
     with exactly those words is used. If none or several (going to different places) match, it is refused.
   - No JavaScript from the model, no downloads, no uploads, and pop-ups are closed.
   - Each call starts the browser, does one thing and closes it, so nothing keeps running between messages.
3. **Guardrails, all enforced in code:**
   - `open` only on domains in `BROWSER_ACT_DOMAINS` (empty means the tool is off).
   - `open` and `look` are read-only and need no approval, but they mark the turn untrusted like `browser_read`.
   - `click` and `type` always wait for /approve, and the card shows the page address, the element's text and the
     words to be typed.
   - Typing is refused into password, card number and one-time code fields, into big text boxes (textarea), and on
     pages with a payment form.
   - **Nothing is ever sent to a site.** Any field or button inside a form that posts data is refused (lead forms,
     contact-agent forms, edits, sign-ups). So are buttons saying publish, submit, send, post, save, sign up,
     register, apply, upload, comment, reply or confirm. Search forms (which only ask for a page) still work.
   - Login, CAPTCHA, payment and "confirm purchase" pages make it stop and tell the owner; it never gets past them.
   - At most 20 browser starts an hour, a 60-second hard limit per call, and one call at a time.
   - Any page or click that tries to go to a site off the list is blocked. That includes redirects.
   - It runs as the bot's user, but the profile folder holds nothing of the owner's, and secret paths are refused as
     everywhere else.
4. **Pace, an honest drawback:** a page read makes the turn untrusted, so in one message ZeroBrain can read, then
   ask for one action. Each action is its own message and approval. That is slow on purpose.

### Phase 2: Windows desktop apps (CapCut, Clipchamp and others): not built, and why

- Letting a free model click around the whole Windows screen could touch anything: files, the Data Center, payments.
  No free tool gives a safe "only this app" fence that we could check in code.
- The working path today is the one `mra-chrome-helper` already uses: ZeroBrain **reminds** and Claude on the laptop
  (with its own per-app permission prompts) does the clicking while the owner watches.
- To revisit, any desktop-app control would be a separate yes from the owner, after Phase 1 has run safely for a
  while.

## Also fixed with this plan (two loose ends from today)

- The "nothing was run" correction fired on plain questions that mention CLI-Anything. Now it needs a run request.
- `cli_help` returned third-party text without marking the turn. Now, after it runs, every tool except
  `computer_run` (which still waits for /approve) treats the turn as untrusted, so the text can't reach
  `memory_write` or `schedule_job`.

## Measured on 2026-12-28 (helper run by hand, and 558/558 laptop tests)

- example.com opened. A click on its link to iana.org was blocked as an off-list site.
- Wikipedia: typing "Dhaka" into the search field and pressing Enter opened the Dhaka article.
- Wikipedia's login page (on auth.wikimedia.org) was flagged as a login page. Its password field was marked, and
  acting there was refused. Before wikimedia.org was allowed, the redirect itself was blocked.
- A step whose expected words didn't match the element was refused.
- Simulation with a stand-in browser and a scripted model:
  - open runs at once;
  - an action in the same turn is refused with no card;
  - an off-list site never starts the browser;
  - an action in a new message waits for /approve, its card shows the typed text, and it runs exactly once.

## Live settings (2026-12-28, chosen and tested by Claude Code at the owner's request)

- **Allowed sites:** `BROWSER_ACT_DOMAINS=mrarealestatebd.com,bproperty.com,wikipedia.org`.
- **Left out after testing:**
  - bikroy.com: a Cloudflare bot check, which ZeroBrain never tries to get past;
  - rajuk.gov.bd: over 50 seconds to load;
  - eporcha.gov.bd: the address doesn't resolve.
- **Page scripts are off.** With them on, every site hung in this headless browser (mrarealestatebd.com never
  finished). With them off, pages read in 6 to 12 seconds, and no site code runs at all.
  - Drawback: buttons that need scripts do nothing. Bproperty's search box is one; open Bproperty listing pages by
    address instead.
  - Plain links and plain HTML forms work. Wikipedia search with Enter works.
- **Links are opened by their address** (the same site checks apply), because covered menu links can't be clicked.
- **Images, video and fonts aren't loaded.**
- **A 50-second watchdog** inside the helper always answers before the bot's 60-second kill. Running out of time is
  reported as "nothing is confirmed", never as done.

## Live test from Telegram (2026-12-28, 20:53 to 21:39)

1. "Open mrarealestatebd.com…" → the real menu was listed; the browser's saved page confirms it opened.
2. A click after the page was read in the same message → refused, by design.
3. The model once copied an earlier card into its own words (a "CAP-5" that didn't exist; Approve did nothing).
   Fixed: only cards the broker really made can appear (`strip_fake_cards`).
4. "Click the Services link on mrarealestatebd.com" → a real card (exact words, no element number). Approved → it
   landed on services.html; the reply is now short.
5. "Type Purbachal into the Search Wikipedia box…" → a card showing the typed text. The model's element number was
   wrong, but the exact words matched one field. Approved → the Purbachal article opened.
6. "Open facebook.com" → refused as not an allowed site.
7. Also checked by hand: Wikipedia's "Donate" link is refused as a payment button, even without an element number.

## Go-live gate

Each phase is built and proven in a zero-token simulation first, with the setting off on the live bot. Switching
`BROWSER_ACT_DOMAINS` on needs the owner's explicit yes after seeing this list.

- Phase 1 met this gate on 2026-12-28. The owner said "Choose the websites yourself and check everything out".
- **To switch it off:** delete the `BROWSER_ACT_DOMAINS` line in `~/Muneem/zerobrain/.env`, then
  `systemctl restart zerobrain`.
