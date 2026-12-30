# The 3-choice menu

His rule (28 Dec 2026): a user is never shown more than 3 choices at a step.

## What he sees

- **Bottom keyboard:** My day · Property · MRA (plain words, no emoji, since 30 Dec). Old buttons still on his phone keep working.
- **Home** (type `menu`, or tap ⌂ Home on any screen): the same 3, with Settings in the last row.
- **Every screen:** 3 choices or fewer, one to a row. The last row is ‹ Back and ⌂ Home. Those are not counted as choices.
- **A question:** 2 likely answers and "Type or say it". A question that can't be typed shows 2 answers and More….
- **A photo or file with no caption:** 2 likely jobs and More….
- **Posting a video or photo:** All of them / Facebook and Instagram / Let me pick. Picking shows 3 platforms a page, then Next. When: Now / Tomorrow 9 AM / More….
- Typing and voice notes work exactly as before. Every typed command still works.

## The tree

| Home | Next | Then |
|---|---|---|
| My day | 📅 My day | Today · Tomorrow · This week |
| | ⏰ Remind me | New reminder · My reminders · ☀ Morning brief (now, on or off, link calendar) |
| | 🛠 Do a job | New job · ✅ Check on jobs (my jobs, recent tasks, schedules) · 🤖 Laptop helpers (Claude Code, skills, stop) |
| 🏠 Property | 🧾 Money | Registration cost · 🏦 Loan and rent (loan, rent or buy, rental income) · 📏 Price check (per sqft, katha to sqft, MRA fee) |
| | 📜 Land | 🔎 Check a plot (land look, find a plot, plot report) · 📑 Papers needed (papers, free land checks) · 📍 Saved places (nearby, pins) |
| | ✍ Sell | Write a listing · 🎬 Post designs (picture post, library) · Plan site visits |
| 📣 MRA | ✏ Post | New post · Write captions · 🗂 Waiting posts (queue, ideas, post for real) |
| | 💼 People | 📸 Replies and leads · 🧑‍💼 Hiring · 🎙 Meetings |
| | 🔔 Platforms | FB, Insta, WhatsApp · YouTube, TikTok, more · All platforms |
| ⚙️ Settings | 💻 Laptop | Is it on · Usage · More laptop (engines, alerts, start again) |
| | 🧠 Memory | What you know (facts, ventures, forget) · Remember this · Search my notes (search, tidy) |
| | 📈 Learning | What I learned (lessons, undo, syllabus) · Teach now (teach, test questions) · 👍 Correct me |

Every one of the 73 jobs opens within 4 taps of Home. The tests check this, and that no screen has more than 3
choices: `edge/test/tapmenu.test.ts`, `edge/sandbox/buttons/buttons.test.ts`, `edge/test/postwiz.test.ts`.
Every screen is drawn in `edge/sandbox/buttons/preview.txt`.

## Not changed yet

Answer buttons from other parts still list their items: a Delete button per reminder or test question, and the
laptop's approval cards. Those are lists of his own things, not menus.
