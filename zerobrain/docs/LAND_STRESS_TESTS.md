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

## Part 2: Find a plot (/plotfind)

The fake records follow the 28 Dec United City run (roads 109 and 113, deed dag 19066 for plot 34): a family
block that is not the target on 19061, 19062, 19065 and 19066, the developer on 19064 and 19068 to 19070, no
record on 19059 or 19071, and a government khatian on 19069's survey (BRS) record. Owner names are made up.

Run them: `cd zerobrain/desktop && python3 -m pytest tests/test_plotfind.py` and `cd zerobrain && cargo test --lib plotfind`.

| # | What he sends | What must happen | Where |
|---|---|---|---|
| P1 | United City, 10 katha, dag 19066, far from the family | Run 19060-19070; most likely 19070, 19069, 19068; never 19064 | pytest p01, cargo f05 |
| P2 | The family name as Karim, karim, Kareem, করিম, KARIM | The same 4 dags crossed out | pytest p02 |
| P3 | The block given by its dags | Same answer; a block near the middle lists both ends and says why | pytest p03, p03b |
| P4 | The family at the high end | The far end is the low end | pytest p04 |
| P5 | No known block | Both ends, low confidence | pytest p05 |
| P6 | Mouza, dag, size or the known block missing | Asked for all at once; nothing searched | pytest p06, cargo f02 |
| P7 | Deed dags far apart | At most 30 searches in a run | pytest p07 |
| P8 | Site down | Clear stop | pytest p08 |
| P9 | Titles like মোঃ | Never read as a family name | pytest p09 |
| P10 | A pin | Free map links: Google satellite, Esri Wayback, OpenStreetMap | pytest p10 |
| P11 | Government land on a candidate | Moved to the bottom; survey (BRS) government land is named | pytest p01, p11 |
| P12 | The dag fit (plot_hunt) | Reproduces the plot thread's run 4: 19066 touched 80-93%, 19064 main 12% at most | pytest p12 |
| P13 | His whole message | ZeroBrain runs the real program on the fake records | pytest p13, cargo f05 |
| P14 | Name matching | Spelling slips match (Rahman, রহমান); different names never do (Rahman/Rahima, Rahim/Rahima) | pytest p14 |
| P15 | Other ways he says it | "10 katha" without "size", "dags 19060-19070", "not 19065 19066", "corner" | cargo f03 |
| P16 | United City pin | "no building at the pin in any year 2016-2023", an empty frontier area, 23 buildings, tallest about 12 floors (2022); the dag answer is unchanged | pytest p16, cargo f05 |
| P17 | Five other areas (saved real answers) | Bashundhara older and Dhanmondi mature, Purbachal frontier, Bashundhara newer filling fast | pytest p17 |
| P18 | A built pin; a year that flips | "a building at the pin since 2016"; unsure years counted | pytest p18 |
| P19 | Pin reversed, outside Bangladesh, not numbers | Plain message; nothing read | pytest p19, cargo f06 |
| P20 | Helpers missing, outside coverage, site timeout | A one-line note; the dags still come | pytest p20, cargo f07 |
| P21 | A huge or tiny box | Kept to 100-600 m | pytest p21 |
| P22 | No pin, or signals switched off | No building step | pytest p22 |

Live check from the sandbox on 28 Dec: the United City pin read "no building at the pin in any year 2016-2023",
an empty frontier area; a pin in the sea at 20.8, 89.0 read "doesn't cover this pin".
| P23 | Plot 12, road 113, north and east corner, known plot 04 (dags 19056, 19061, 19062, road on its north) and plot 34 across the road | "4 plots east of plot 04, about 88 m" (72 ft a plot from the legend); dags to check near 19044-19062; never 19063-19070 (not even searched), never plot 04's own dags | pytest p23, cargo f05 |
| P24 | The family block on the same side | Left out | pytest p24 |
| P25 | No numbering direction | Says "along the row" and asks which way | pytest p25 |
| P26 | A lower number (02) | Goes the other way | pytest p26 |
| P27 | Only a deed plot across the road | Says it's across the road and asks for one on the same side | pytest p27 |
| P28 | Road, faces or the known plot missing | Asked for; nothing searched | pytest p28, cargo f09 |
| P29 | Odd and even mixed | Flagged | pytest p29 |
| P30 | No plot number | The far-end mode still works | pytest p30 |
| P31 | His own words: "Face: North Face/East cornar plot" | Faces north and east | cargo f08b |
| P32 | Legend sizes 10, 5, 4 and 3 katha | 72, 50, 45 and 36 ft frontage; each legend size is exactly its katha | pytest p32 |
| P33 | 7 katha (no legend), or a typed depth | Falls back to the depth | pytest p33 |
| P34 | Dags read off the layout plan | Only those dags searched; high confidence for the dag; "only what the plan draws counts" | pytest p34, cargo f10 |
| P35 | Plan dags with no mouza | Asks for the mouza | pytest p35 |
| P36 | Plot 12 in Joar Sahara, deeds in Boro Kathaldia (28 Dec ground truth) | Picks Joar Sahara under Cantonment; searches a rare full owner name from plot 04's records there; dags near the hit (40627 in the fake); never searches Boro Kathaldia numbers in Joar Sahara; "name match only", very low confidence | pytest p36, cargo f05 |
| P37 | A deed from the plot's own mouza in the row | Counts from that deed; neighbours in the other mouza are not used | pytest p37 |
| P38 | Mouza unknown | Searches both mouzas (deed count in Boro Kathaldia, owner name in Joar Sahara) and says so | pytest p38, cargo f05 f12 |
| P39 | Mouza unknown, deeds in both mouzas | Searches both from their own deeds; one shared search budget | pytest p39 |
| P40 | No mouza at all | Asks for the plot's own mouza first, and says not to borrow a neighbour's | pytest p40, cargo f12 |
| P41 | Deeds with no mouza named | Taken to be in the plot's own mouza (the old behaviour) | pytest p41 |
| P42 | Mouza names typed loosely | Same mouza matches; two mouzas never do | pytest p42 |
| P43 | Owner lines to full names | Titles and "and others" dropped; single words, companies and the government never searched | pytest p43 |
| P44 | Which name first | The rarest full name (fewest dags), longest on a tie | pytest p44 |
| P45 | A common name (more than 15 records) | Skipped for the next name | pytest p45 |
| P46 | No name hit | Says what it searched and what to send; lists no dags | pytest p46 |
| P47 | A site without the owner search | Falls back to asking for a deed from that mouza | pytest p47 |
| P48 | Each mouza's revenue circle | Joar Sahara under Cantonment, Boro Kathaldia under Gulshan, any spelling | pytest p48 |


## Part 3: RAJUK areas (RAJUK's free owner search, epms.rajuk.gov.bd)

For a plot in a RAJUK area the owner is RAJUK's lessee, so /landlook and /plotfind check RAJUK first. Read only, no
sign-in; the owner's name only (never parents' names, ID numbers or home addresses from the details page, which is
never opened). Owner names in the fake site are made up.

| # | Case | Expected | Test |
|---|------|----------|------|
| R1 | Nikunja 1, road 7, plot 33 | The owner's name only, and the plots RAJUK lists on that road | pytest r01, cargo j05 |
| R2 | Area names as people type them | Nikunja-1, Purbachal New Town, Uttara 3rd phase, Jhilmil all found | pytest r02 |
| R3 | "Uttara" with no phase | Finds the phase from the sector | pytest r03, cargo j05 |
| R4 | Roads with letters (7B, Lake Drive) | Read as the site writes them | pytest r04 |
| R5 | A plot not on the road | Says so and lists the plots there | pytest r05, cargo j05 |
| R6 | Several sectors, none sent | Asks which, with the list | pytest r06 |
| R7 | Missing road or plot | Asked for; nothing opened | pytest r07, cargo j03 |
| R8 | Not a RAJUK area (Bashundhara) | Says which areas RAJUK covers | pytest r08 |
| R9 | No record | Said plainly | pytest r09 |
| R10 | Details page, sign-in, other RAJUK portals | Blocked in the browser | pytest r10 |
| R11 | Whole program, and the site down | JSON; a plain error | pytest r11 |
| J1 | Which lookup runs | RAJUK area words and no mouza, dag or khatian go to RAJUK; "Dhaka Gulshan mutation mouza 7 dag 19064" stays DLRMS | cargo j01 |
