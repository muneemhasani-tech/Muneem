# Spatial intelligence for MRA and the worker-housing plan (22 Dec 2026)

Spatial intelligence is AI that understands places in 3D: where things are, how far, how big, how to move through
them. This is what ZeroBrain can do with it for free today, what was built, and what needs paid tools.

## Built and tested (laptop on or off, once deployed)

| Command | What it does | Data |
|---|---|---|
| `/place <area or latitude, longitude>` | Schools, hospitals, mosques, markets, transport, parks and banks within 1.5 km, the nearest of each with distance and walking time, and a listing line ("Within about a 16-minute walk: ...") | OpenStreetMap (Nominatim and Overpass), cached 30 days, one lookup a second, credited |
| `/distance <place> \| <place>` | Straight-line distance and the usual road range (1.3 to 1.5 times), e.g. a worker-housing plot to an economic zone gate | OpenStreetMap |
| `/pin`, `/pins`, `/map` | Save plots and listings as pins; export a CSV that Google My Maps imports (the Dhaka property map he planned) | his own pins |
| Floor plan photo with the caption `floor plan` | Rooms and sizes read by a picture-reading engine; every number checked in code: a room's printed area against its sides, rooms against the stated size, katha, decimal, bigha, sqm and sqft converted; a listing line | the photo |
| `/tour add <title> \| <link to a scan>` | A 3D tour page at `/tour/<name>` on the Worker, shown with the open-source Spark viewer (MIT) | a phone scan he hosts |

Honest limits: distances are straight lines; OpenStreetMap misses places in parts of Dhaka; the floor plan reader
copies what is printed and says what it could not read. Tests: `edge/test/spatial.test.ts` (23), the Worker's
end-to-end simulation and the stress burst.

## Free 3D tours, step by step

1. Scan each room with Scaniverse (free, processes on the phone) and export `.spz`. Lights on, move slowly, avoid
   mirrors. A three-bedroom flat comes to roughly 30 to 80 MB ([polyvia3d guide](https://polyvia3d.pages.dev/guides/gaussian-splatting-real-estate)).
2. Put the file on Cloudflare R2 (free tier) with a public link.
3. `/tour add Banani 3 bed | <link>` and share the page. A whole workflow like this can run on free tools
   ([GadgetReview, 14 Sep 2026](https://www.gadgetreview.com/a-200-tool-is-undercutting-3500-real-estate-tour-services)).

## Rules to keep

- Virtually staged or AI-altered listing photos must be labelled in more and more places: California AB 723 (in
  force), Wisconsin Act 69 (from 1 Jan 2027), New York and New Jersey bills pending
  ([Law Commentary, 10 Sep 2026](https://www.lawcommentary.com/articles/ai-altered-real-estate-listings-state-laws)).
  For MRA's London and Sydney work, and as good practice in Dhaka: label staged images and keep the originals.
- OpenStreetMap: identify the app, at most one request a second, cache, credit
  ([Nominatim policy](https://operations.osmfoundation.org/policies/nominatim/); Overpass allows about 10,000 requests
  a day per user, [manual](https://dev.overpass-api.de/overpass-doc/en/preface/commons.html)).

## Not built (needs money, accounts or a GPU)

- Drone mapping of plots (orthophotos, plot outlines, volumes) with OpenDroneMap or WebODM: free software, but heavy
  for an 8 GB laptop; his drone footage would make it worth trying on a small plot first.
- Turning photos into a walkable world with World Labs' Marble or Google's Genie 4: World Labs is now part of AMD
  (completed 16 Nov 2026) and Genie 4 is for trusted testers only, so access and pricing are unclear.
- AI virtual staging: possible with image-editing models, but it needs a label on every image (above).
