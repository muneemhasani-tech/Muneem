# DLRMS and RAJUK data for ZeroBrain

Checked 23 Dec 2026, public pages only, no sign-in anywhere.

## What each site gives for free

**DLRMS (dlrms.land.gov.bd), Ministry of Land**
- Free, no sign-in: khatian list per mouza (number and first owner), search by khatian, search by dag or owner name ("অধিকতর অনুসন্ধান"), the mutation (namjari) khatian tab, application status.
- Paid: a khatian copy with QR code, Tk 120 (shows dag, area, land class and share); a certified copy, Tk 120 by post; mouza map sheets by post. Ordering needs a mobile number and an NID.
- map.land.gov.bd shows mouza maps for free.
- land.gov.bd (the parent site) puts a Cloudflare "checking your browser" page in front of automated visitors, so a bot on the Worker would be stopped there.
- The official way in for software is LISF, the Land Information and Services Framework (Ministry of Land and a2i). Its integration standard (v1.4, waiting for final approval) lists 48 APIs: khatian, dag, owner, deed and mouza lookups. An app must register and be approved for each method, and may not store LISF's core data.

**RAJUK (rajuk.gov.bd)**
- DAP 2022-2035 online map: masterplan.rajuk.gov.bd. Find Plot (district, upazila, mouza, plot) then Download Report gives the land use and building rules for a dag. Free, no sign-in. It runs on Esri ArcGIS with RAJUK's own map key; ZeroBrain must not reuse that key.
- Public lists (scanned Bangla PDFs): registered real estate developers (updated 16 Jun 2026, 15 pages), approved private housing projects, land acquisition cases, and approved layouts for 11 private projects including Bashundhara.
- eCPS (ecps.gov.bd) handles land use clearance and plan approval. It needs an applicant account; it was hacked and suspended in May 2025 (Financial Express, Aug 2025). No public search of approved building plans was found.
- The plot-based land record system (wplrs.rajuk.gov.bd) and its land acquisition viewer did not load on 23 Dec.

## What ZeroBrain does now (no sign-in, no scraping)

- `/landcheck mouza Purbachal dag 3381` (also `/khatian`, `/dap`, and the "📜 Check land records" button): the four free steps, tailored to what he typed, with the links. `/landcheck project X` points to RAJUK's approved project and acquisition lists. (Developer checks were dropped on his word: nothing to gain.)
- He sends back a photo or PDF captioned `khatian ...` (or `porcha`, `namjari`, `খতিয়ান`) or `dap ...`, with the deed details after it. ZeroBrain reads it with a land-records question: owners and shares, dags and areas, land class, khas or acquisition notes; for DAP, the zone, what may be built, FAR or height, road width and warnings such as flood flow zone or water body. It says which deed details match and which don't, with one next step.
- The sandbox's land paper check (`edge/sandbox/realtor.ts` `checkLand`) compares the deed to the record once both are typed in. It goes live when the khatian photo can be turned into fields.

## Options for more (each needs his say)

1. **Apply for LISF access** (free for now, per the standard): the only approved way for software to read DLRMS records. Needs a registered company and an application to the Ministry of Land and a2i.
2. **Import RAJUK's public lists once a month**: the Worker downloads the PDFs, a picture reader turns the scanned pages into text, and `/landcheck developer X` answers from that copy, with the list's date. Public data, so a free model is fine. About a day's work.
3. **Ask RAJUK for DAP data**: RAJUK's GIS cell could share the DAP land use layer or a key for it.
4. **His Chrome, on request**: ZeroBrain opens DLRMS or the DAP map in his own browser and reads the result for one plot at a time, when he asks. Slower, but uses the sites the way a person does.

## RAJUK acquired land list (built 23 Dec 2026)

- Source: RAJUK's public PDF "acquired land (Estate and Land-01) LA cases included in the gazette", 23 scanned Bangla pages, linked from RAJUK's lists page. Default address is `RAJUK_LA_PDF` in `edge/src/acquired.ts`; kv `rajuk_la_url` overrides it when RAJUK posts a new file.
- How: once a month the cloud cron fetches the PDF and a free Gemini model reads 3 pages a minute (Gemini's own generateContent API with the PDF inline; needs LLM_API_KEY). Rows: case, project, year, acres, mouza (Bangla), mouza in English letters, district. The new list replaces the old one only when the whole PDF is read and at least 20 rows came out; a failed read keeps the old list and tries again the next day.
- Use: `/landcheck mouza X ...` and a khatian or DAP photo whose caption names the mouza put a warning first when the mouza is on the list, with up to 3 case lines. The list names mouzas, not dags, so the warning says to check the dag against the case before paying. `/landcheck refresh` reads it again now.
- Limits: the PDF must stay under 14 MB for an inline read. Only land RAJUK acquired itself is on it, not other government acquisitions.

## One plot on both sites: /plot (built 23 Dec 2026)

- Key: DLRMS (khatian) and RAJUK (DAP map, Find Plot) both name a plot by mouza + dag, so that is the join. Neither site is queried; he sends both papers.
- Reading: a khatian or DAP photo or PDF gets its usual plain answer, and the reader also returns one PLOT_DATA JSON line (mouza, jl, dag, area in decimal, land class, owners, khatian no, zone, allowed use, FAR, road width, warnings). That line is cut from the reply and kept in kv under `plot:<mouza>|<dag>`, using the mouza and dag typed in the caption when given.
- Report: when both papers are in, ZeroBrain adds a plot report: same plot (dag, and mouza when both are in the same script), size gap over 10%, owner, land type against RAJUK's zone (water land, farmland needing a land type change, flood flow, water body, park, farmland zones), RAJUK's acquired land list, building rules. Problems come first, then one next step. `/plot mouza X dag Y` shows the report or says which paper is missing.
