# ZeroBrain and the computer: browser and desktop apps

Written 2026-12-28 for the owner's request: "make sure that Zero Brain can use the Google Chrome browser and use other
applications in my particular computer, like using the Instagram edits tool".

## What ZeroBrain can do today (measured)

| Ability | Status | Guard |
|---|---|---|
| Read a web page (`browser_read`) | live | allowlisted domains only, no clicks, no JavaScript, text marked untrusted |
| Run a CLI-Anything program (`computer_run`) | live since 34c197b | only `cli-anything-*` in `~/cli-anything/bin`, refused before any card (0dd6e64), each run waits for /approve |
| Click, type or fill forms in a browser | not built | `browser_act` slot reserved, approval tier |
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

1. **The browser.** A headless Chromium inside WSL (Playwright's free build, on D:) with its own empty profile in
   `~/zb/browser-profile`. It never sees the owner's Windows Chrome, cookies or passwords. Anything that needs a login
   needs the owner to sign in to that profile himself, once.
2. **One tool, `browser_act`, with fixed verbs:** `open <url>`, `look` (text plus a screenshot sent to Telegram),
   `click <element>`, `type <element> <text>`, `back`, `close`. No JavaScript, file downloads or uploads.
3. **Guardrails, all enforced in code:**
   - `open` only on domains in `BROWSER_ACT_DOMAINS` (empty means the tool is off).
   - `open` and `look` are read-only and need no approval, but they mark the turn untrusted like `browser_read`.
   - `click` and `type` always wait for /approve, and the card shows the page address, the element's text and the
     words to be typed.
   - Typing is refused into password, card number and one-time code fields, and on pages with a payment form.
   - Login, CAPTCHA, payment and "confirm purchase" pages make it stop and tell the owner; it never gets past them.
   - At most 20 actions an hour; `/stop` closes the browser at once; the browser closes by itself after 10 idle
     minutes.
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

## Go-live gate

Each phase is built and proven in a zero-token simulation first, with the setting off on the live bot. Switching
`BROWSER_ACT_DOMAINS` on needs the owner's explicit yes after seeing this list.
