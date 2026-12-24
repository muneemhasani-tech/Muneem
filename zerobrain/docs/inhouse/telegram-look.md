# How ZeroBrain looks in Telegram

ZeroBrain writes the way the MRA site does ("Every deed checked. Every deal defensible."): calm, exact,
no decoration. Telegram has no colours or fonts of its own, so the look comes from weight, spacing and words.

## The rules (applied to every message, laptop and cloud)

1. **The point first, in bold**, with an empty line under it.
2. **Fact rows get a bold label**: `• Stamp duty: ৳1.8 lakh` shows the label in bold, like the site's fact rows.
3. **Quiet notes**: sources and caveats close the message in italics.
4. **No emoji at the start of a line.** They were decoration. Emoji inside a sentence (yours or a client's) stay.
5. **Buttons are a plain name led by one symbol that means only that thing** ("📅 My day", "💻 Laptop on?").
   The symbols are a fixed list (BUTTON_SYMBOLS); any other emoji on a button is taken off when it is sent.
6. Rule lines go, and empty lines never pile up.
7. The engines are asked to write in the same style (lead with the answer, bold labels, no emoji, no headings).

Code: `edge/src/style.ts` (cloud) and `src/tgformat.rs` (laptop). Keep the two in step; both have tests.
If Telegram ever refuses the formatting, the same words go out without marks, so nothing is lost.

## Before and after

Before:

```
🏦 ৳66,060 a month for 20 years at 11% on a loan of ৳64 lakh.

• Down payment: ৳16 lakh
• Total paid: ৳1.59 crore
• Of that, interest: ৳94.54 lakh

Banks cap home loans at a share of the price and add fees; ...
```

After (bold and italics as Telegram shows them):

> **৳66,060 a month for 20 years at 11% on a loan of ৳64 lakh.**
>
> • **Down payment:** ৳16 lakh
> • **Total paid:** ৳1.59 crore
> • **Of that, interest:** ৳94.54 lakh
>
> *Banks lend a share of the price and add fees. Islamic home finance uses rent instead of interest.*

## The menu

| Button | What it does |
|---|---|
| 📅 My day | Today's meetings and reminders |
| ⏰ Reminders | See them, add one, or delete one |
| 🔎 Search | Find anything from past chats and notes |
| 🏠 Property | Registration cost, loan, rental income, price per sqft, katha to sqft, MRA fee, papers, listings |
| 🛠 Do a task | Tell ZeroBrain a job; it plans it and does it step by step |
| 💻 Laptop on? | Whether the laptop is running ZeroBrain |
| 👍 Good answer / 👎 Wrong answer | Rate the last answer, so it learns tonight |
| ☰ More | This week, tomorrow, morning brief, laptop alerts, what it learned, check its answers, Instagram, post queue, hiring, AI engines, saved places, 3D tours, video edits, brief settings |

Before: 👍 Good · 👎 Bad · 📅 Today / ⏰ Reminders · 🔎 Find · 📊 Status / 🧠 Learn · 🧪 Tests · ☰ More.
"Learn" and "Tests" moved into More as "🧠 What I learned" and "✅ Check my answers".

When the menu changes (MENU_VERSION), the next reply brings the new buttons to the phone by itself, once.
The old buttons keep working until then.

## Going live

Cloud: redeploy the Worker from the laptop. Laptop: rebuild and restart the zerobrain service.
