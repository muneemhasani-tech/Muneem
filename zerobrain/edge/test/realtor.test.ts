import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { mockFetch, res } from "./fetchmock";
import { investCommand, parseInvest, planVisits, visitsCommand, INVEST_HELP, VISITS_HELP } from "../src/realtor";
import { resetSpatialSchema, type SpatialDeps } from "../src/spatial";
import { parseCloudCommand } from "../src/extras";
import { PROPERTY_KEYBOARD, PROMPTS, rewriteTaps } from "../src/buttons";
import { look } from "../src/style";

// made-up map answers for a few Dhaka places
const PLACES: Record<string, [number, number]> = { office: [23.8193, 90.4325], gulshan: [23.7925, 90.4153], banani: [23.7937, 90.4066], uttara: [23.8696, 90.3988] };
let now = 1_766_400_000_000;
let deps: SpatialDeps;
beforeEach(() => {
  resetSpatialSchema();
  deps = { DB: d1(), now: () => now, base: async () => null, sleep: async (ms) => { now += ms; } };
});
afterEach(() => vi.unstubAllGlobals());
const map = () =>
  mockFetch([["GET https://nominatim.openstreetmap.org/search", (c) => {
    const q = decodeURIComponent(new URL(c.url).searchParams.get("q") ?? "").toLowerCase();
    const k = Object.keys(PLACES).find((x) => q.includes(x));
    return res(k ? [{ lat: String(PLACES[k][0]), lon: String(PLACES[k][1]), display_name: `${k}, Dhaka, Bangladesh` }] : []);
  }]]);

describe("/visits", () => {
  it("is a cloud command with a button and a one-line prompt", () => {
    expect(parseCloudCommand("/visits a, b")).toEqual({ op: "visits", arg: "a, b" });
    expect(JSON.stringify(PROPERTY_KEYBOARD)).toContain("Plan site visits");
    const u = { message: { text: "office, gulshan", reply_to_message: { from: { is_bot: true }, text: PROMPTS.visits.text } } };
    expect(rewriteTaps(u) && u.message.text).toBe("/visits office, gulshan");
  });
  it("plans the order from the first place, with drive times", async () => {
    map();
    const r = await visitsCommand(deps, "office, Uttara, Gulshan, Banani");
    expect(r.text).toMatch(/^Your 3 visits take about/);
    expect(r.text).toMatch(/Start at office/);
    expect(r.text.indexOf("Gulshan")).toBeLessThan(r.text.indexOf("Uttara")); // Gulshan and Banani before going north
    expect(look(r.text)).toMatch(/^<b>/);
  });
  it("names a place it can't find and asks for more detail", async () => {
    map();
    expect((await visitsCommand(deps, "office, Nowhere Lane")).text).toMatch(/couldn't find this place on the map: Nowhere Lane/);
  });
  it("explains itself when given too little", async () => expect((await visitsCommand(deps, "office")).text).toBe(VISITS_HELP));
  it("keeps the shortest order on the sample stops", () => {
    const s = { name: "s", lat: 23.8193, lon: 90.4325 };
    const r = planVisits(s, [{ name: "far", lat: 23.87, lon: 90.4 }, { name: "near", lat: 23.815, lon: 90.43 }]);
    expect(r.order).toEqual(["near", "far"]);
  });
});

describe("/invest", () => {
  it("reads the price, rent and any changes to the assumptions", () => {
    expect(parseInvest("1.4cr rent 45k")).toMatchObject({ price: 14_000_000, rentNow: 45_000, downPct: 30, ratePct: 11, years: 10 });
    expect(parseInvest("1.4 crore rent 45k down 20% rate 9.5% growth 8 for 15y service 5k")).toMatchObject({ price: 14_000_000, downPct: 20, ratePct: 9.5, growthPct: 8, years: 15, serviceMonthly: 5000 });
  });
  it("asks for the rent when it is missing", () => expect(investCommand("1.4cr").text).toMatch(/rent each month/));
  it("shows help with nothing given", () => expect(investCommand("").text).toBe(INVEST_HELP));
  it("answers plainly with the assumptions said out loud", () => {
    const t = investCommand("1.4cr rent 45k").text;
    expect(t).toMatch(/^(Buying|Renting) comes out ahead/);
    expect(t).toMatch(/Loan payment: ৳/);
    expect(t).toMatch(/This assumes 30% down, a loan at 11% over 20 years/);
  });
});

import { landcheckCommand, parseLandAsk } from "../src/landcheck";
import { readingGrade } from "../sandbox/messages";
describe("/landcheck", () => {
  it("reads the plot details", () => {
    expect(parseLandAsk("mouza Purbachal dag 3381")).toMatchObject({ mouza: "Purbachal", dag: "3381" });
    expect(parseLandAsk("khatian no. 1245")).toMatchObject({ khatian: "1245" });
    expect(parseLandAsk("project Sunvalley Housing")).toMatchObject({ project: "Sunvalley Housing" });
  });
  it("gives four free steps with the real sites, tailored to the dag", () => {
    const t = landcheckCommand("mouza Purbachal dag 3381").text;
    expect(t).toMatch(/^Here's how to check mouza Purbachal, dag 3381 for free\./);
    expect(t).toMatch(/dlrms\.land\.gov\.bd/);
    expect(t).toMatch(/masterplan\.rajuk\.gov\.bd/);
    expect(t).toMatch(/search dag 3381/);
    expect(look(t)).toMatch(/^<b>/);
    expect(readingGrade(t)).toBeLessThanOrEqual(8);
  });
  it("points a project check to RAJUK's lists", () => {
    const t = landcheckCommand("project Sunvalley").text;
    expect(t).toMatch(/approved private housing projects/);
    expect(t).toMatch(/rajuk\.gov\.bd/);
  });
  it("is a cloud command with a button", () => {
    expect(parseCloudCommand("/khatian 1245")).toEqual({ op: "landcheck", arg: "1245" });
    expect(JSON.stringify(PROPERTY_KEYBOARD)).toContain("Check land records");
  });
});

import { isLandDocCaption, landDocQuestion } from "../src/landcheck";
describe("reading a land record or DAP report", () => {
  it("knows the captions", () => {
    for (const c of ["khatian", "Khatian owner Abdul Karim", "dap", "porcha", "খতিয়ান", "land record"]) expect(isLandDocCaption(c), c).toBe(true);
    for (const c of ["what is this", "floor plan", "dapper"]) expect(isLandDocCaption(c), c).toBe(false);
  });
  it("asks the reader to compare with the deed details and answer plainly", () => {
    const q = landDocQuestion("khatian owner Abdul Karim, dag 3381, 8.25 decimal");
    expect(q).toMatch(/The buyer was told: owner Abdul Karim, dag 3381, 8\.25 decimal/);
    expect(q).toMatch(/never guess/);
    expect(q).toMatch(/Next step:/);
    expect(landDocQuestion("dap")).toMatch(/flood flow zone/);
  });
});
