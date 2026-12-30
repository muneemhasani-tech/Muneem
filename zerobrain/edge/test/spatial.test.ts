import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { bodyOf, mockFetch, res } from "./fetchmock";
import {
  OSM_CREDIT,
  blockOf,
  namesBlock,
  OVERPASS_SKIP_MS,
  OVERPASS_SOLO_MS,
  OVERPASS_TIMEOUT_MS,
  USER_AGENT,
  checkFloorPlan,
  csvCell,
  distanceCommand,
  floorPlanAnswer,
  geocode,
  haversineKm,
  isFloorPlanCaption,
  listingLine,
  mapExport,
  onTour,
  overpassQuery,
  parseFloorPlan,
  parseLatLon,
  loosePin,
  pinCommand,
  pinItButton,
  pinsList,
  placeCommand,
  resetSpatialSchema,
  summarise,
  toSqft,
  tourCommand,
  tourPage,
  tourUrlOk,
  walkMinutes,
  type SpatialDeps,
} from "../src/spatial";
import { parseCloudCommand } from "../src/extras";
import { MORE_KEYBOARD, PROMPTS, rewriteTaps } from "../src/buttons";

// A made-up point in Bashundhara and a few OpenStreetMap elements around it (no real listings or people).
const HOME = { lat: 23.8193, lon: 90.4315 };
const ELEMENTS = [
  { type: "node", lat: 23.8213, lon: 90.4315, tags: { amenity: "school", name: "Lakeside School" } },
  { type: "node", lat: 23.8173, lon: 90.4315, tags: { amenity: "school" } },
  { type: "way", center: { lat: 23.8283, lon: 90.4315 }, tags: { amenity: "hospital", name: "Evercare Hospital" } },
  { type: "node", lat: 23.8199, lon: 90.4321, tags: { amenity: "place_of_worship", religion: "muslim", name: "Block D Mosque" } },
  { type: "node", lat: 23.8199, lon: 90.4321, tags: { amenity: "place_of_worship", religion: "hindu", name: "Temple" } },
  { type: "node", lat: 23.8190, lon: 90.4330, tags: { highway: "bus_stop", name: "Jamuna gate" } },
  { type: "node", lat: 23.8190, lon: 90.4330, tags: { shop: "bakery", name: "not counted" } },
];

let now = 1_766_400_000_000;
let deps: SpatialDeps;
const visionReplies: string[] = [];

beforeEach(() => {
  resetSpatialSchema();
  now += 10_000_000;
  deps = {
    DB: d1(),
    now: () => now,
    base: async () => "https://zerobrain-edge.example.workers.dev",
    sleep: async (ms) => {
      now += ms;
    },
    vision: async () => visionReplies.shift() ?? "",
  };
});
afterEach(() => vi.unstubAllGlobals());

describe("geometry", () => {
  it("measures straight-line distance", () => {
    // one degree of latitude is about 111.2 km
    expect(haversineKm({ lat: 23, lon: 90 }, { lat: 24, lon: 90 })).toBeCloseTo(111.2, 0);
    expect(haversineKm(HOME, HOME)).toBe(0);
  });
  it("reads latitude, longitude and refuses nonsense", () => {
    expect(parseLatLon("23.8193, 90.4315")).toEqual(HOME);
    expect(parseLatLon("23.8193 90.4315")).toEqual(HOME);
    expect(parseLatLon("123.1, 90")).toBeNull();
    expect(parseLatLon("Bashundhara")).toBeNull();
  });
  it("estimates walking minutes from the straight line", () => {
    expect(walkMinutes(1)).toBe(16);
    expect(walkMinutes(0.01)).toBe(1);
  });
});

describe("OpenStreetMap lookups", () => {
  it("geocodes in Bangladesh first, identifies itself, caches, and waits a second between calls", async () => {
    const calls = mockFetch([["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.8193", lon: "90.4315", display_name: "Block D, Bashundhara, Dhaka, Dhaka Division, Bangladesh" }])]]);
    const p = await geocode(deps, "Bashundhara Block D");
    expect(p).toEqual({ ...HOME, name: "Block D, Bashundhara, Dhaka" });
    expect(calls[0].url).toContain("countrycodes=bd");
    expect(calls[0].headers["user-agent"]).toBe(USER_AGENT);
    await geocode(deps, "bashundhara block d ");
    expect(calls.length).toBe(1); // cached
  });

  it("falls back to anywhere when Bangladesh has no match", async () => {
    const calls = mockFetch([
      [/countrycodes=bd/, () => res([])],
      ["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "-33.86", lon: "151.21", display_name: "Sydney, New South Wales, Australia" }])],
    ]);
    const p = await geocode(deps, "Sydney Opera House");
    expect(p?.name).toBe("Sydney, New South Wales, Australia");
    expect(calls.length).toBe(2);
    expect(calls[1].url).not.toContain("countrycodes");
  });

  it("asks Overpass for every category around the point", () => {
    const q = overpassQuery(HOME, 1500);
    expect(q).toContain("around:1500,23.819300,90.431500");
    for (const k of ["school", "hospital", "religion=muslim", "supermarket", "bus_stop", "railway", "leisure=park", "bank"]) expect(q).toContain(k);
  });

  it("sorts what it finds into categories with the nearest named place", () => {
    const rows = summarise(HOME, ELEMENTS);
    const by = Object.fromEntries(rows.map((r) => [r.label, r]));
    expect(by["Schools and colleges"].count).toBe(2);
    expect(by["Schools and colleges"].nearest?.name).toBe("Lakeside School");
    expect(by["Mosques"].count).toBe(1); // the temple is not counted as a mosque
    expect(by["Markets and shops"].count).toBe(0); // a bakery is not on the list
    expect(by["Hospitals and clinics"].nearest?.km).toBeCloseTo(1.0, 1);
    expect(listingLine(rows)).toMatch(/^Within about a 16-minute walk: 2 schools and colleges, a mosque and a bus stop\.$/);
  });

  it("/place answers with distances, a listing line, the credit and a pin button", async () => {
    const calls = mockFetch([
      ["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.8193", lon: "90.4315", display_name: "Block D, Bashundhara, Dhaka, Bangladesh" }])],
      ["POST https://overpass-api.de/api/interpreter", () => res({ elements: ELEMENTS })],
    ]);
    const out = await placeCommand(deps, "Bashundhara Block D");
    expect(out.text).toContain("Schools and colleges: 2; nearest Lakeside School, 220 m");
    expect(out.text).toContain("straight-line");
    expect(out.text).toContain("None found for markets and shops, parks, banks and atms");
    expect(out.text).toContain(OSM_CREDIT);
    expect(JSON.stringify(out.markup)).toContain("c:/pin Bashundhara Block D | 23.81930,90.43150");
    expect(decodeURIComponent(calls[1].body)).toContain("[out:json]");
    // the same place again comes from the cache
    await placeCommand(deps, "Bashundhara Block D");
    expect(calls.length).toBe(2);
  });

  it("/place says so when the map service is busy, without crashing", async () => {
    mockFetch([
      ["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.8", lon: "90.4", display_name: "X" }])],
      ["POST https://overpass-api.de/api/interpreter", () => res("busy", 429)],
      ["POST https://maps.mail.ru/", () => res("busy", 504)],
    ]);
    expect((await placeCommand(deps, "X")).text).toContain("busy");
  });

  it("/place falls back to the Overpass mirror when the main server is down or garbled", async () => {
    // Seen live on 2026-12-22: overpass-api.de answered 521/522 while the mail.ru mirror worked.
    const calls = mockFetch([
      ["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.8193", lon: "90.4315", display_name: "Block D, Bashundhara, Dhaka, Bangladesh" }])],
      ["POST https://overpass-api.de/api/interpreter", () => res("<html>origin down</html>", 521)],
      ["POST https://maps.mail.ru/osm/tools/overpass/api/interpreter", () => res({ elements: ELEMENTS })],
    ]);
    const out = await placeCommand(deps, "Bashundhara Block D");
    expect(out.text).toContain("Schools and colleges: 2; nearest Lakeside School");
    expect(calls.map((c) => c.url)).toEqual([
      expect.stringContaining("nominatim"),
      "https://overpass-api.de/api/interpreter",
      "https://maps.mail.ru/osm/tools/overpass/api/interpreter",
    ]);
    expect(calls[2].headers["user-agent"]).toBe(USER_AGENT);

    // a 200 with an HTML error page is not an answer either
    resetSpatialSchema();
    deps.DB = d1();
    mockFetch([
      ["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.8193", lon: "90.4315", display_name: "Block D" }])],
      ["POST https://overpass-api.de/api/interpreter", () => res("<html>runtime error</html>", 200, { "content-type": "text/html" })],
      ["POST https://maps.mail.ru/", () => res({ elements: ELEMENTS })],
    ]);
    expect((await placeCommand(deps, "Bashundhara Block D")).text).toContain("Lakeside School");
  });

  it("/place answers within the time limit when the map service never replies", async () => {
    // Seen live: the map lookup hung and Telegram got no answer at all. A fetch that only ends when aborted.
    let aborted = 0;
    vi.stubGlobal("fetch", (_url: string, init: any = {}) =>
      new Promise((_resolve, reject) => {
        const signal: AbortSignal | undefined = init.signal;
        if (!signal) return; // without a time limit this would hang forever and the test times out
        signal.addEventListener("abort", () => {
          aborted++;
          reject(signal.reason ?? new DOMException("timed out", "TimeoutError"));
        });
      }),
    );
    deps.timeoutMs = 50;
    const out = await placeCommand(deps, "Somewhere slow");
    expect(out.text).toContain("slow right now");
    expect(aborted).toBe(1);
    const far = await distanceCommand(deps, "Somewhere slow | Elsewhere");
    expect(far.text).toContain("slow right now");
  });

  it("/place calls a 5xx from the map service busy, not a bare number", async () => {
    mockFetch([["GET https://nominatim.openstreetmap.org/search", () => res("origin down", 521)]]);
    const out = await placeCommand(deps, "Bashundhara Block D");
    expect(out.text).toContain("busy");
    expect(out.text).not.toContain("521");
  });

  it("after the main Overpass server fails it is skipped for 30 minutes, and the mirror gets the longer limit", async () => {
    // Seen live on 2026-12-22: overpass-api.de timed out for hours while the mirror needed about 13 s, more than the
    // 9 s each server got when both were tried.
    const limits: number[] = [];
    const real = AbortSignal.timeout.bind(AbortSignal);
    vi.spyOn(AbortSignal, "timeout").mockImplementation((ms: number) => {
      limits.push(ms);
      return real(60_000);
    });
    const routes: Array<[string, () => Response]> = [
      ["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.8193", lon: "90.4315", display_name: "Block D, Bashundhara, Dhaka" }])],
      ["POST https://overpass-api.de/api/interpreter", () => res("at capacity", 502)],
      ["POST https://maps.mail.ru/", () => res({ elements: ELEMENTS })],
    ];
    const hosts = (calls: Array<{ url: string }>) => calls.map((c) => new URL(c.url).host).filter((h) => h !== "nominatim.openstreetmap.org");

    // 1) both tried; the main server is marked down
    let calls = mockFetch(routes);
    expect((await placeCommand(deps, "23.8193, 90.4315")).text).toContain("Lakeside School");
    expect(hosts(calls)).toEqual(["overpass-api.de", "maps.mail.ru"]);
    // the main server answered at once, so the mirror gets the rest of the 17 s
    expect(limits).toEqual([OVERPASS_TIMEOUT_MS, OVERPASS_SOLO_MS]);

    // 2) 25 minutes later, another place: still straight to the mirror with the longer limit (a 10-minute skip,
    //    the first version, let the hung main server eat 9 s of every lookup again)
    expect(OVERPASS_SKIP_MS).toBe(30 * 60_000);
    now += 25 * 60_000;
    limits.length = 0;
    calls = mockFetch(routes);
    expect((await placeCommand(deps, "23.7500, 90.4000")).text).toContain("Lakeside School");
    expect(hosts(calls)).toEqual(["maps.mail.ru"]);
    expect(limits).toEqual([OVERPASS_SOLO_MS]);
    expect(OVERPASS_SOLO_MS).toBeGreaterThan(13_000); // the mirror's real time that night

    // 3) past the 30 minutes, the main server gets its turn again
    now += OVERPASS_SKIP_MS;
    limits.length = 0;
    calls = mockFetch([[routes[1][0], () => res({ elements: ELEMENTS })]]);
    expect((await placeCommand(deps, "23.7000, 90.3500")).text).toContain("Lakeside School");
    expect(hosts(calls)).toEqual(["overpass-api.de"]);
    vi.restoreAllMocks();
  });

  it("retries the mirror after a quick 504, the way it behaved live, and stops when its time is used", async () => {
    // Seen from WSL on 2026-12-23: the mirror answered 504 in 1-2 s twice, then the full answer on the third try.
    let mirrorTries = 0;
    mockFetch([
      ["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.8193", lon: "90.4315", display_name: "Block D" }])],
      ["POST https://overpass-api.de/api/interpreter", () => res("at capacity", 502)],
      [
        "POST https://maps.mail.ru/",
        () => {
          mirrorTries++;
          now += 1_500; // a quick answer
          return mirrorTries < 3 ? res("<html>504 Gateway Time-out</html>", 504) : res({ elements: ELEMENTS });
        },
      ],
    ]);
    expect((await placeCommand(deps, "Bashundhara Block D")).text).toContain("Lakeside School");
    expect(mirrorTries).toBe(3);

    // a mirror that keeps saying 504 is given up on inside its time, and the answer still comes back
    resetSpatialSchema();
    deps.DB = d1();
    mirrorTries = 0;
    mockFetch([
      ["POST https://overpass-api.de/api/interpreter", () => res("at capacity", 502)],
      [
        "POST https://maps.mail.ru/",
        () => {
          mirrorTries++;
          now += 1_500;
          return res("<html>504</html>", 504);
        },
      ],
    ]);
    const start = now;
    expect((await placeCommand(deps, "23.8193, 90.4315")).text).toContain("busy");
    expect(mirrorTries).toBeGreaterThan(1);
    expect(now - start).toBeLessThanOrEqual(OVERPASS_SOLO_MS);
  });

  it("prefers a result in the block typed (seen live: Block D matched a bank in Block B)", async () => {
    // The real top results for "Bashundhara Block D" on 2026-12-23, shortened: two in Block B, then Block D ones.
    const RESULTS = [
      { lat: "23.81667", lon: "90.42942", addresstype: "building", display_name: "Korean school, Bashundhara R/A, Aftab Uddin Ahmed Road, ব্লক বি, কুড়িল, ঢাকা" },
      { lat: "23.81292", lon: "90.42696", addresstype: "building", display_name: "Prime Bank Bashundhara Branch, Al Haj Abdus Sobhan Road, ব্লক বি, কুড়িল, ঢাকা" },
      { lat: "23.81658", lon: "90.43606", addresstype: "building", display_name: "Bashundhara Eye Hospital, সড়ক নং ৫, ব্লক ডি, বসুন্ধরা" },
      { lat: "23.81598", lon: "90.43326", addresstype: "quarter", display_name: "ব্লক ডি, বসুন্ধরা আবাসিক এলাকা, ঢাকা, ঢাকা বিভাগ" },
    ];
    const calls = mockFetch([["GET https://nominatim.openstreetmap.org/search", () => res(RESULTS)]]);
    const p = await geocode(deps, "Bashundhara Block D");
    expect(p).toEqual({ lat: 23.81598, lon: 90.43326, name: "ব্লক ডি, বসুন্ধরা আবাসিক এলাকা, ঢাকা" }); // the area, not the hospital
    expect(calls[0].url).toContain("limit=10");
    // without a block, one result is enough, as before
    await geocode(deps, "Gulshan 2 circle");
    expect(calls[1].url).toContain("limit=1&");
  });

  it("reads blocks in English and Bangla without mixing up similar letters", () => {
    expect(blockOf("Bashundhara Block D")).toBe("D");
    expect(blockOf("bashundhara block-c road 5")).toBe("C");
    expect(blockOf("Mirpur blk 2")).toBe("2");
    expect(blockOf("Gulshan 2 circle")).toBeNull();
    expect(blockOf("Blockchain house")).toBeNull();
    expect(namesBlock("Road 11, Block F, Banani", "F")).toBe(true);
    expect(namesBlock("Road 11, Block F, Banani", "E")).toBe(false);
    expect(namesBlock("ব্লক ডি, বসুন্ধরা", "D")).toBe(true);
    expect(namesBlock("ব্লক বি, কুড়িল", "D")).toBe(false);
    expect(namesBlock("ব্লক এফ, বসুন্ধরা", "A")).toBe(false); // এ (A) is the start of এফ (F)
    expect(namesBlock("ব্লক এ, বসুন্ধরা", "A")).toBe(true);
  });

  it("says so when nothing is in the block typed, and still answers with the closest match", async () => {
    mockFetch([
      ["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.81292", lon: "90.42696", addresstype: "building", display_name: "Prime Bank, Abdus Sobhan Road, ব্লক বি, কুড়িল" }])],
      ["POST https://overpass-api.de/api/interpreter", () => res({ elements: ELEMENTS })],
    ]);
    const out = await placeCommand(deps, "Bashundhara Block K");
    expect(out.text).toContain("Prime Bank");
    expect(out.text).toContain("couldn't find Block K itself");
    expect(out.text).toContain("Lakeside School");
  });

  it("/distance gives the straight line and the usual road range", async () => {
    mockFetch([]);
    const out = await distanceCommand(deps, "23.8193, 90.4315 | 23.8283, 90.4315");
    expect(out.text).toContain("1.0 km in a straight line");
    expect(out.text).toContain("1.3 km to 1.5 km");
    expect((await distanceCommand(deps, "only one")).text).toContain("Two places");
    expect((await distanceCommand(deps, "23.8193, 90.4315")).text).toContain("Two places");
  });
});

describe("pins and the Google My Maps export", () => {
  it("saves pins, lists them, exports a safe CSV and deletes", async () => {
    mockFetch([]);
    expect((await pinCommand(deps, "Rupganj plot | 23.79, 90.53 | 12 katha, owner wants offers")).text).toContain("Saved #1");
    await pinCommand(deps, "=HYPERLINK(evil) | 23.8, 90.4");
    const list = await pinsList(deps);
    expect(list.text).toContain("#1 Rupganj plot: 23.79000, 90.53000 (12 katha, owner wants offers)");
    const csv = await mapExport(deps);
    expect(csv.private).toBe(true);
    expect(csv.text).toContain("name,latitude,longitude,note");
    expect(csv.text).toContain('Rupganj plot,23.790000,90.530000,"12 katha, owner wants offers"');
    expect(csv.text).toContain("'=HYPERLINK(evil)"); // never a live formula
    expect((await pinCommand(deps, "delete 1")).text).toContain("Removed");
    expect((await pinsList(deps)).text).not.toContain("Rupganj");
  });
  it("saving a place needs no typed syntax: a tap, then a name and the area", async () => {
    mockFetch([]);
    const empty = await pinsList(deps);
    expect(empty.text).not.toMatch(/\/pin|<|\|/);
    const btns = JSON.stringify(empty.markup);
    expect(btns).toContain("p:pin"); // Save a place opens the one-line prompt
    expect(btns).toContain("t:j:place"); // and Nearby places is one tap away
    expect(PROMPTS.pin.command).toBe("/pin");
    // his reply "Rupganj plot, Rupganj" becomes /pin Rupganj plot, Rupganj
    const u: any = { message: { text: "Rupganj plot, Rupganj", reply_to_message: { from: { is_bot: true }, text: PROMPTS.pin.text } } };
    expect(rewriteTaps(u)).toBe(true);
    expect(u.message.text).toBe("/pin Rupganj plot, Rupganj");
    expect(loosePin("Rupganj plot, Rupganj")).toEqual(["Rupganj plot", "Rupganj"]);
    expect(loosePin("Gulshan 2")).toEqual(["Gulshan 2", "Gulshan 2"]);
    expect(loosePin("Purbachal site 23.85, 90.52")).toEqual(["Purbachal site", "23.85, 90.52"]);
    expect(loosePin("23.85, 90.52")).toEqual(["Saved place", "23.85, 90.52"]);
    const calls = mockFetch([["GET https://nominatim.openstreetmap.org/search", () => res([{ lat: "23.84", lon: "90.56", display_name: "Rupganj, Narayanganj, Bangladesh" }])]]);
    const saved = await pinCommand(deps, "Rupganj plot, Rupganj");
    expect(saved.text).toContain('Saved #1 "Rupganj plot": Rupganj, Narayanganj, Bangladesh');
    expect(saved.text).toContain("https://www.google.com/maps?q=23.84000,90.56000");
    // the whole line is looked up first; nothing found, then the area after the name
    expect(calls.map((c) => new URL(c.url).searchParams.get("q"))).toEqual(["Rupganj plot, Rupganj"]);
    // "Jamuna Future Park, Dhaka" is the mall itself, not the middle of Dhaka
    const asked: string[] = [];
    mockFetch([["GET https://nominatim.openstreetmap.org/search", (c) => {
      const q = new URL(c.url).searchParams.get("q")!;
      asked.push(q);
      return res(q.startsWith("Jamuna") ? [{ lat: "23.8133", lon: "90.4241", display_name: "Jamuna Future Park, Kuril, Dhaka" }] : [{ lat: "23.76", lon: "90.39", display_name: "Dhaka, Bangladesh" }]);
    }]]);
    expect((await pinCommand(deps, "Jamuna Future Park, Dhaka")).text).toContain("Jamuna Future Park, Kuril, Dhaka, 23.81330, 90.42410");
    expect(asked).toEqual(["Jamuna Future Park, Dhaka"]);
    const fallback: string[] = [];
    mockFetch([["GET https://nominatim.openstreetmap.org/search", (c) => {
      const q = new URL(c.url).searchParams.get("q")!;
      fallback.push(q);
      return res(q === "Rupganj" ? [{ lat: "23.84", lon: "90.56", display_name: "Rupganj, Narayanganj, Bangladesh" }] : []);
    }]]);
    expect((await pinCommand(deps, "My plot, Rupganj")).text).toContain('"My plot": Rupganj');
    expect(fallback).toEqual(["My plot, Rupganj", "My plot, Rupganj", "Rupganj"]); // the whole line (in Bangladesh, then anywhere), then the area
    const list = await pinsList(deps);
    expect(list.text).toContain("#1 Rupganj plot: 23.84000, 90.56000");
    expect(JSON.stringify(list.markup)).toContain("c:/pin delete 1");
  });
  it("Pin it keeps the whole coordinates, even for a long or Bangla name", () => {
    for (const name of ["Bashundhara Block D", "x".repeat(80), "বসুন্ধরা আবাসিক এলাকা ব্লক ডি রোড ১২"]) {
      const [, data] = pinItButton(name, { lat: 23.81934, lon: 90.43151 });
      expect(new TextEncoder().encode(data).length, name).toBeLessThanOrEqual(64);
      expect(data.endsWith(" | 23.81934,90.43151"), data).toBe(true);
    }
  });
  it("csvCell quotes commas and defuses formulas", () => {
    expect(csvCell('a,"b"')).toBe('"a,""b"""');
    expect(csvCell("+1")).toBe("'+1");
  });
});

describe("floor plans", () => {
  const PLAN = JSON.stringify({
    rooms: [
      { name: "Master bed", w_ft: 12, l_ft: 14, area_sqft: 168 },
      { name: "Bed 2", w_ft: 11, l_ft: 12, area_sqft: 150 },
      { name: "Living", w_ft: 16, l_ft: 20, area_sqft: 320 },
      { name: "Kitchen", w_ft: null, l_ft: null, area_sqft: null },
    ],
    stated_size: { value: 1000, unit: "sqft" },
    beds: 2,
    baths: 2,
    balconies: 1,
  });

  it("converts the area units used in Bangladesh", () => {
    expect(toSqft(1, "katha")).toBe(720);
    expect(toSqft(1, "decimal")).toBe(435.6);
    expect(toSqft(1, "bigha")).toBe(14_400);
    expect(toSqft(100, "sq m")).toBeCloseTo(1076.39, 1);
    expect(toSqft(1200, "sft")).toBe(1200);
    expect(toSqft(1, "lightyears")).toBeNull();
  });

  it("checks every number in code: a wrong printed area, the share of the stated size, unreadable rooms", () => {
    const p = parseFloorPlan("Here you go:\n```json\n" + PLAN + "\n```")!;
    const c = checkFloorPlan(p);
    expect(c.roomsTotal).toBe(168 + 132 + 320); // Bed 2 uses its sides, not the wrong printed 150
    expect(c.issues.join(" ")).toContain("Bed 2: printed 150 sqft but 11 x 12 ft is 132");
    expect(c.issues.join(" ")).toContain("1 room's size could not be read");
    expect(c.share).toBeCloseTo(0.62, 2);
  });

  it("flags rooms that add up to more than the stated size", () => {
    const c = checkFloorPlan(parseFloorPlan(JSON.stringify({ rooms: [{ name: "A", w_ft: 40, l_ft: 40 }], stated_size: { value: 1, unit: "katha" } }))!);
    expect(c.issues.join(" ")).toContain("more than the stated 720 sqft");
  });

  it("refuses an answer with no rooms and no size, and never invents numbers", () => {
    expect(parseFloorPlan("I can't see a plan")).toBeNull();
    expect(parseFloorPlan('{"rooms":[],"stated_size":null}')).toBeNull();
    const p = parseFloorPlan('{"rooms":[{"name":"Bed","w_ft":"abc","l_ft":-3}]}')!;
    expect(p.rooms[0]).toEqual({ name: "Bed", w_ft: null, l_ft: null, area_sqft: null });
  });

  it("answers a floor plan photo with the rooms, the check and a listing line", async () => {
    visionReplies.push(PLAN);
    const t = await floorPlanAnswer(deps, "aGVsbG8=");
    expect(t).toContain("Master bed: 12 x 14 ft, 168 sqft");
    expect(t).toContain("Kitchen: size not readable");
    expect(t).toContain("Rooms add up to about 620 sqft");
    expect(t).toContain("For a listing: 2 bed, 2 bath, 1 balcony, 1,000 sqft.");
    visionReplies.push("not json at all");
    expect(await floorPlanAnswer(deps, "aGVsbG8=")).toContain("couldn't read rooms");
  });

  it("knows a floor plan caption", () => {
    for (const c of ["floor plan", "Floorplan of the Banani flat", "/floorplan", "layout"]) expect(isFloorPlanCaption(c)).toBe(true);
    expect(isFloorPlanCaption("what is this?")).toBe(false);
  });
});

describe("3D tours", () => {
  it("only takes a plain https link to a scan file", () => {
    expect(tourUrlOk("https://pub.example.r2.dev/banani.spz")).toBe("https://pub.example.r2.dev/banani.spz");
    expect(tourUrlOk("http://x.dev/a.spz")).toBeNull();
    expect(tourUrlOk("https://x.dev/a.spz?token=1")).toBeNull();
    expect(tourUrlOk("https://user:pw@x.dev/a.ply")).toBeNull();
    expect(tourUrlOk("https://x.dev/a.html")).toBeNull();
    expect(tourUrlOk("javascript:alert(1)")).toBeNull();
  });

  it("adds, lists, serves and deletes a tour page, escaped and locked down", async () => {
    const add = await tourCommand(deps, "add Banani <3 bed> | https://pub.example.r2.dev/banani.spz");
    expect(add.text).toContain("https://zerobrain-edge.example.workers.dev/tour/banani-3-bed");
    expect(add.text).toContain("public to anyone with the link");
    expect((await tourCommand(deps, "")).text).toContain("Banani <3 bed>");
    const r = await onTour(deps.DB, new URL("https://w.dev/tour/banani-3-bed"));
    expect(r.status).toBe(200);
    const html = await r.text();
    expect(html).toContain("Banani &lt;3 bed&gt;");
    expect(html).not.toContain("<3 bed>");
    expect(html).toContain('new SplatMesh({ url: "https://pub.example.r2.dev/banani.spz" })');
    expect(html).toContain("sparkjs.dev/releases/spark/2.1.0/spark.module.js");
    expect(r.headers.get("content-security-policy")).toContain("default-src 'none'");
    expect((await onTour(deps.DB, new URL("https://w.dev/tour/nope"))).status).toBe(404);
    expect((await onTour(deps.DB, new URL("https://w.dev/tour/..%2Fetc"))).status).toBe(404);
    expect((await tourCommand(deps, "delete banani-3-bed")).text).toContain("Removed");
    expect((await onTour(deps.DB, new URL("https://w.dev/tour/banani-3-bed"))).status).toBe(404);
  });

  it("refuses a tour without a usable link", async () => {
    expect((await tourCommand(deps, "add Banani | http://x/a.spz")).text).toContain("https link");
  });

  it("keeps a script-closing link from breaking out of the page", () => {
    expect(tourPage("t", "https://x.dev/</script><script>alert(1)</script>.spz")).not.toContain("</script><script>alert");
  });
});

describe("wiring", () => {
  it("the commands parse and the More menu has the buttons", () => {
    expect(parseCloudCommand("/place Banani")).toEqual({ op: "place", arg: "Banani" });
    expect(parseCloudCommand("/distance a | b")).toEqual({ op: "distance", arg: "a | b" });
    expect(parseCloudCommand("/pin x | y")).toEqual({ op: "pin", arg: "x | y" });
    expect(parseCloudCommand("/pins")).toEqual({ op: "pins" });
    expect(parseCloudCommand("/map")).toEqual({ op: "map" });
    expect(parseCloudCommand("/tour add a | b")).toEqual({ op: "tour", arg: "add a | b" });
    expect(JSON.stringify(MORE_KEYBOARD)).toContain("c:/pins");
    expect(JSON.stringify(MORE_KEYBOARD)).not.toContain("c:/tour"); // 3D tours left the menus (29 Dec 2026); /tour still parses
  });
});

// bodyOf is imported so the fetch helper's contract stays in use here too
void bodyOf;

describe("two places, however he splits them (owner's test, 30 Dec: 'to' was refused)", () => {
  it("reads |, to and a comma, and keeps one lat, lon as one place", async () => {
    const { twoPlaces } = await import("../src/spatial");
    expect(twoPlaces("Gulshan 1 | Bashundhara R/A")).toEqual(["Gulshan 1", "Bashundhara R/A"]);
    expect(twoPlaces("Gulshan 1 to Bashundhara R/A")).toEqual(["Gulshan 1", "Bashundhara R/A"]);
    expect(twoPlaces("Gulshan 1 TO Bashundhara")).toEqual(["Gulshan 1", "Bashundhara"]);
    expect(twoPlaces("Gulshan 1, Bashundhara R/A")).toEqual(["Gulshan 1", "Bashundhara R/A"]);
    expect(twoPlaces("23.8193, 90.4315 | 23.8283, 90.4315")).toEqual(["23.8193, 90.4315", "23.8283, 90.4315"]);
    expect(twoPlaces("23.8193, 90.4315")).toEqual([]);
    expect(twoPlaces("Tongi")).toEqual([]);
    expect(twoPlaces("Uttara, Banani, Gulshan")).toEqual([]);
  });
});
