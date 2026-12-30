# MRA site reader and search backups (28 Dec 2026)

Why: the scout stopped on 27 Dec 2026 because Serper's free searches ran out.

## Search engines, in order (the scout moves on by itself)
1. Serper (SERPER_API_KEY)
2. Bright Data (BRIGHTDATA_API_KEY + BRIGHTDATA_ZONE): 5,000 free a month, capped at 150 a day
3. Brave (BRAVE_API_KEY): about 1,000 free a month, capped at 28 a day
4. Claude's own web search: the routine saves results to a file (SEARCH_HITS_FILE). No account.
Caps: SEARCH_DAILY_CAP_BRIGHTDATA, SEARCH_DAILY_CAP_BRAVE. Stats: "search_engines".

## Site reader (no search engine)
- Cloud scout: `scout ... --direct cloud` reads Bproperty, bdHousing, Aabason, Homefair, Property Finder BD, Concord.
- Laptop (ZeroBrain): `python3 -m property_finder direct --where laptop --out leads-direct-YYYY-MM-DD.csv`
  adds Bikroy (it refuses cloud servers). Save the file to Drive "MRA Property Scout"; the scout adds it with `--merge`.
- Pages are opened only where robots.txt allows, AI-crawler bans included (Bdstall stays closed). Facebook is never read.
- Stats: "site_reader".
