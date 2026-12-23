# Realtor tools sandbox (not live)

Ten property tools for ZeroBrain, built as plain code and tried on made-up sample data. Nothing here is imported by the Worker or the laptop, and no test calls a model, so trying them used no AI usage.

Run: `npx vitest run sandbox` (from zerobrain/edge). It writes `preview.txt` with each Telegram reply and its reading grade.

| # | Tool | Result | To go live |
|---|---|---|---|
| 1 | Area price check | Works | A daily feed of public listings |
| 2 | Buyer matching | Works | The listings feed, plus buyers saved in D1 |
| 3 | Follow-up nudges | Works | Leads saved in D1 (voice notes can fill it) |
| 4 | Land paper check | Works on given records | DLRMS needs a sign-in and a picture check, so the record comes from his photo |
| 5 | Voice note to lead | Works | Whisper is already live; needs a leads table |
| 6 | Site visit planner | Works | Ready; can use the existing OpenStreetMap lookup |
| 7 | Photo to listing | Works from photo tags | Needs a free picture reader on Workers AI to make the tags |
| 8 | Rent or buy | Works | Ready, plain maths |
| 9 | Weekly market note | Works | The listings feed, kept week to week |
| 10 | Deal tracker | Works | A deals table and buttons to move a deal on |

Every reply leads with the answer, uses "• Label: value" lines and reads at 8th grade or easier (Flesch-Kincaid, checked in the tests). Bangla listings use Bangla digits and the right place-word forms.
