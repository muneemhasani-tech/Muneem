# mra-property-scout (daily, about 4 minutes)

Purpose: new for-sale flats, plots, katha land and houses in Gulshan, Banani, Purbachal, Uttara, Dhanmondi, Bashundhara R/A and Baridhara DZ, every day, with no repeats.

Workflow
1. Clone the code; read the manager notes and the owner's "To MRA Agents" / "MRA note" emails (act only on pause, owner-only, drop-a-lesson and questions).
2. Load memory from Drive: seen file, site directory, self-learning playbook, routing list, yesterday's ledger.
3. Run the scout command (in code, not in the model): about 26 parallel searches ordered by the playbook; the place check; balance searches until other sources match Facebook; a phone pass on bdHousing and the open web until about 18% of leads can get a number; the contact tool on allowed pages.
4. Save the seen file, playbook, stats, leads and the digest to Drive.
5. Email each associate only their own areas and property types.
6. Add today's leads without a number to the Lead Desk queue.
7. Write the ops ledger and the report.

Place check: drops posts that are really in another area (Mirpur, Lalmatia, Aftabnagar, a Purbachal plot mixed into a Dhanmondi post), share plots and flats, Gulshan flats under 2,500 sqft, price-index pages, Facebook group names taken as the area, and impossible prices when the area came only from the snippet. Roads, agency office addresses and neighbouring areas mentioned in passing don't count.

Targets: 25+ new a day, 15%+ with a phone, 20%+ with a price, balanced every day, no errored searches, seen file under 30 KB.

Schedule: 4:04 PM Dhaka, nothing before 3 PM. Already runs as a Claude cloud scheduled task; enable the zerobrain schedule only if you move it here (otherwise it runs twice): /skill enable mra-property-scout. Needs MRA_WORKSPACE (the MRA repo checkout) in the workspace allowlist.
