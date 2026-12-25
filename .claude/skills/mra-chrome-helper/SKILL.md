---
name: mra-chrome-helper
description: Collect hidden seller phone numbers for MRA leads in the owner's own logged-in Chrome (Claude in Chrome), saving each into the Lead Desk with its "Save number" button. Use for the 5:45 PM laptop task or when asked to "reveal numbers" / "work the Lead Desk".
---

# MRA Chrome helper (laptop, 5:45 PM Dhaka, 30–45 min)

Runs only on the owner's laptop in Chrome with the Claude extension, using accounts the owner already signed in to.
It reveals numbers the owner's own accounts are allowed to see — nothing more.

## Hard rules
- Never send a message, chat, comment, offer or call. Never create an account, log in, type a password or change a setting.
- Never fill any form except the Lead Desk's number box.
- Login prompt, CAPTCHA, "verify you are human", unusual-activity warning or a limit → stop that site at once and report it.
- Never guess or type a number you did not read on the page.

## Steps
1. Read the newest `ops-ledger-*.md` in Drive "MRA Agents Workspace/MRA Ops Ledger" and apply its "laptop" lesson.
2. Open the Lead Desk (https://claude.ai/artifact/8hdfzJAwQgeh9swPEVJ1hM), set **Show** to "To reveal".
3. Sources in order: Bikroy, Bproperty, Bdstall, any site the Manager marked "seller phone behind login: yes", then Facebook.
   Per source, at most 20 leads:
   a. **Open ad**, use the site's own button ("Show phone number" on Bikroy, the agent card on Bproperty, "Show number"
      on Bdstall; on Facebook only read a number written in the post).
   If "Open ad" is a Google search ("Find post"), open only the result whose title AND size/price match the lead; if
      none matches, skip the lead. If the title matches but the size or price differs, still save, and list it under
      "check on the call" in the final message.
   b. Paste the number exactly into that lead's box on the Lead Desk → **Save number**. Always use the button; never write
      to the Lead Desk's database directly (the button keeps the real save time and the Desk's checks).
   c. Close the ad tab, wait ~20 seconds.
4. Skip removed ads, ads with no number, or unclear numbers. Mark a number "agent" in the final message when the page
   shows an agency or broker, and note numbers that repeat across leads.
5. Save `laptop-DATE-chrome.md` to "MRA Ops Ledger":
   `laptop: MRA Chrome helper | finding: <saved X of Y per source, skipped Z> | lesson: <one line for tomorrow>`
