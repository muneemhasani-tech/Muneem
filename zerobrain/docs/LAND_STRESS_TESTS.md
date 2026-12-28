# Land lookup stress tests (plot search, step 1)

Every case below runs before anything goes to the laptop. The fake DLRMS uses lists copied from the real site on
28 Dec 2026 (Dhaka district's revenue circles, the Gulshan circle's 23 mouzas, and the real mutation dag search for
dag 19064 in mouza 7 Boro Kathaldia, which returned khatians 11223 and 15933, both Neptune Land Development).
Private owners in the tests have made-up names. ZeroBrain never stores owner names.

Run them: `cd zerobrain/desktop && python3 -m pytest tests/test_land_stress.py` and `cd zerobrain && cargo test --lib landlook`.

| # | What he sends | What must happen | Where |
|---|---|---|---|
| 1 | United City, mutation, mouza Boro Kathaldia, dag 19064 | Gulshan circle, mouza 7, khatians 11223 and 15933, "all in a company's name" | pytest s01, cargo s01, s09 |
| 2 | Same with "around 2" | Dags 19062 to 19066 in order; khatians on two dags are named as maybe crossing both; at most 5 each side | pytest s02, cargo s06, s09 |
| 3 | Bashundhara with a mouza (Vatara) | Dhaka, Gulshan circle, mouza 15 Bhatara | pytest s03, cargo s03 |
| 4 | Bashundhara with no mouza | Asks for the mouza from the deed's schedule; the site is not opened | pytest s03b, cargo s03 |
| 5 | Mouza misspelled, in Bangla, Bangla with a slip, JL as 7, ৭ or 07 | Always mouza 7 Boro Kathaldia | pytest s04 (10 spellings) |
| 6 | Wrong mouza (Mirpur, Uttara, "Kath", JL 99) | Stops with the closest names on the site; no dag is searched | pytest s05, cargo s09 |
| 7 | Two mouzas that look alike (Palashia, Choto Palashia) | Picks only when clear; asks otherwise | pytest s05b |
| 8 | Circle names: Gulshan, "gulshan circle", গুলশান, Keraniganj vs Keraniganj South | The right circle every time | pytest s06 (10 names) |
| 9 | District in English, Bangla, capitals or with a slip; unknown district | Dhaka; unknown stops before opening | pytest s07, s07b |
| 10 | Mutation khatian with a year (2025-100001) | Read whole, exact match only (1600 is not 16001) | pytest s08, s08b, cargo s05 |
| 11 | A dag with 30 owners | Counts 30, shows 25, "and others" for গং and ",..." | pytest s09, cargo s06 |
| 12 | Free preview shows only the first dag | Says the preview starts at another dag; never calls it a wrong dag; at most 3 previews a dag | pytest s10, s10b, cargo s06, s09 |
| 13 | Anything touches the cart or correction button | Safety stop; nothing ordered | pytest s10c |
| 14 | Site down for 2 tries, then up | Third try works | pytest s11 |
| 15 | Site down for good | "DLRMS didn't open after 3 tries" | pytest s11b, cargo s08, s09 |
| 16 | A list that never loads | "didn't load ... slow or down", not "no such name" | pytest s11c |
| 17 | Government land on a dag | Flagged: can't be bought, only leased or allotted | pytest s12, cargo s06 |
| 18 | Survey records by dag (BRS) | Survey tab and BRS picked; survey records without a survey ask for it | pytest s13, s13b, cargo s02 |
| 19 | Bad dag (abc, 19-064x, empty, -5) | Stops before the site opens | pytest s14, cargo |
| 20 | A dag with nothing on it | An answer, with the next thing to try | pytest s15, cargo s07 |
| 21 | Only a pin | Says a pin can't name a dag on free maps, and what to send from the deed | cargo s04 |
| 22 | Only road numbers | Says road numbers aren't on free maps, and what to send | cargo s04 |
| 23 | Only "the deed" | Lists what to read from the deed's schedule | cargo s04 |
| 24 | Mouza typed without the word "mouza" | Read as the mouza | cargo s01b |
| 25 | His message to the answer, whole | ZeroBrain runs the real program on the fake site and words the answer | cargo s09 |

What this cannot test here: the real site's buttons in a real headless browser (the cloud sandbox can't download
Chromium or reach DLRMS by script). The clicks were checked by hand on the live site on 28 Dec 2026: mutation tab,
Dhaka, Dhaka, Gulshan circle, mouza 7, "অধিকতর অনুসন্ধান", dag box "দাগ নংঃ", search, double-click preview. The
first run on the laptop is the live check.
