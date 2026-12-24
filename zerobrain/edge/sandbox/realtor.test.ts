import { afterAll, describe, expect, it } from "vitest";
import { writeFileSync } from "node:fs";
import { look } from "../src/style";
import { haversineKm } from "../src/spatial";
import { taka } from "../src/property";
import { areaPrices, checkLand, dealStatus, marketReport, matchBuyers, nudges, photoListing, planVisits, priceVerdict, rentVsBuy, voiceToLead } from "./realtor";
import { JARGON, readingGrade, sayDeals, sayInvest, sayLand, sayLead, sayMatches, sayNudges, sayPrice, sayRoute } from "./messages";
import { BUYERS, DEALS, DEED, LEADS, OFFICE, RECORD_BAD, RECORD_OK, VISITS, VOICE, sampleListings } from "./samples";

const L = sampleListings("2026-12-23"), LAST = sampleListings("2026-12-16", -0.02);
const nice = (iso: string) => new Date(iso).toLocaleDateString("en-GB", { day: "numeric", month: "short" });
const messages: Record<string, string> = {};

describe("1 area price check", () => {
  const p = areaPrices(L, "Bashundhara")!;
  it("gives a range inside the sample band and sets the far-off listing aside", () => {
    expect(p.low).toBeGreaterThan(9000);
    expect(p.high).toBeLessThan(14500);
    expect(p.outliers).toContain("L-odd");
  });
  it("works for land per katha", () => expect(areaPrices(L, "Purbachal", "land")!.unit).toBe("katha"));
  it("says when there is too little data", () => expect(areaPrices(L, "Wari")).toBeNull());
  messages.price = sayPrice(p, "Bashundhara", priceVerdict(p, 16_000_000, 1450));
});

describe("2 buyer matching", () => {
  const ms = matchBuyers(BUYERS, L);
  it("finds buyers only in their areas and near their budget", () => {
    expect(ms.length).toBeGreaterThan(0);
    for (const m of ms) {
      const b = BUYERS.find((x) => x.name === m.buyer)!, l = L.find((x) => x.id === m.listing)!;
      expect(b.areas).toContain(l.area);
      expect(l.price).toBeLessThanOrEqual(b.budget * 1.1);
    }
  });
  it("shows each buyer once", () => expect(sayMatches(ms, (id) => id).split("\n").filter((l) => l.startsWith("• Rahim")).length).toBe(1));
  it("matches Karim to a Purbachal plot", () => expect(ms.some((m) => m.buyer === "Karim Chowdhury" && m.listing.startsWith("P"))).toBe(true));
  const name = (id: string) => { const l = L.find((x) => x.id === id)!; return `${l.type === "flat" ? `${l.beds} bed flat` : `${l.katha} katha plot`} in ${l.area}, ${taka(l.price)}`; };
  messages.match = sayMatches(ms, name);
});

describe("3 follow-up nudges", () => {
  const ns = nudges(LEADS, "2026-12-23");
  it("lists quiet leads, longest first, and skips lost ones", () => {
    expect(ns.map((n) => n.name)).toEqual(["Tanvir Hasan", "Rahim Uddin", "Imran Kabir"]);
  });
  it("drafts a message that fits the stage", () => expect(ns[0].draft).toMatch(/offer/));
  messages.nudge = sayNudges(ns);
});

describe("4 land paper check", () => {
  it("passes a matching record even when names have Md. and Mst.", () => expect(checkLand(DEED, RECORD_OK)).toEqual([]));
  const f = checkLand(DEED, RECORD_BAD);
  it("flags the wrong dag, a different owner and a smaller area", () => expect(f.map((x) => x.field).sort()).toEqual(["area", "dag", "owner"]));
  messages.land = sayLand(f);
});

describe("5 voice note to CRM", () => {
  const lead = voiceToLead(VOICE);
  it("pulls out the lead", () => expect(lead).toMatchObject({ name: "Mr Hasan Mahmud", phone: "01712345678", budget: 16_000_000, area: "Bashundhara", beds: 3, type: "flat" }));
  it("keeps the next step", () => expect(lead.nextStep).toMatch(/Saturday at 11/));
  it("asks for what it missed", () => expect(sayLead(voiceToLead("Call with Ms Rina about a plot in Purbachal"))).toMatch(/didn't catch the phone/));
  messages.voice = sayLead(lead);
});

describe("6 site visit planner", () => {
  const r = planVisits(OFFICE, VISITS);
  it("visits every place once", () => expect([...r.order].sort()).toEqual(VISITS.map((v) => v.name).sort()));
  it("is shorter than visiting in the order given", () => {
    const pts = [OFFICE, ...VISITS];
    const given = pts.slice(1).reduce((s, x, i) => s + haversineKm(pts[i], x) * 1.4, 0);
    expect(r.totalKm).toBeLessThan(given);
  });
  messages.route = sayRoute(r, "10:00 AM");
});

describe("7 photo to listing", () => {
  const p = photoListing({ area: "Bashundhara", beds: 3, baths: 3, sqft: 1650, price: 14_000_000, floor: 6, facing: "south", seen: ["balcony", "lift", "parking", "modern kitchen", "a cat"] });
  it("writes English and Bangla with Bangla numbers", () => {
    expect(p.en).toMatch(/3 bed flat for sale in Bashundhara/);
    expect(p.bn).toMatch(/বসুন্ধরায়/);
    expect(p.bn).toMatch(/দক্ষিণমুখী/);
    expect(p.bn).toMatch(/৳১.৪ কোটি/);
  });
  it("says only what it knows how to say", () => expect(p.leftOut).toEqual(["a cat"]));
  messages.photo = `${p.en}\n\n${p.bn}`;
});

describe("8 investment view", () => {
  const i = rentVsBuy({ price: 14_000_000, downPct: 30, ratePct: 11, loanYears: 20, rentNow: 45_000, rentGrowthPct: 5, growthPct: 6, serviceMonthly: 5000, buyCostPct: 7, returnPct: 9, years: 10 });
  it("gives 10 years and a loan payment", () => {
    expect(i.rows).toHaveLength(10);
    expect(i.monthly).toBeGreaterThan(90_000);
    expect(i.monthly).toBeLessThan(110_000);
  });
  it("buying wins with strong price growth, renting wins with none", () => {
    const flat = rentVsBuy({ price: 14_000_000, downPct: 30, ratePct: 11, loanYears: 20, rentNow: 45_000, rentGrowthPct: 5, growthPct: 0, serviceMonthly: 5000, buyCostPct: 7, returnPct: 9, years: 10 });
    const boom = rentVsBuy({ price: 14_000_000, downPct: 30, ratePct: 11, loanYears: 20, rentNow: 45_000, rentGrowthPct: 5, growthPct: 12, serviceMonthly: 5000, buyCostPct: 7, returnPct: 9, years: 10 });
    expect(flat.breakEven).toBeNull();
    expect(boom.breakEven).not.toBeNull();
  });
  messages.invest = sayInvest(i.rows, i.breakEven, i.monthly, 10, "This assumes the flat gains 6% a year, rent rises 5% a year and savings earn 9%.");
});

describe("9 client market report", () => {
  const r = marketReport("Uttara", L, LAST, "21 Dec");
  it("gives this week's range, the change and the best value", () => {
    expect(r).toMatch(/Uttara market note, week of 21 Dec/);
    expect(r).toMatch(/up \d+\.\d% on last week/);
    expect(r).toMatch(/Best value seen/);
    expect(r).toMatch(/asking prices/);
  });
  messages.report = r;
});

describe("10 deal tracker", () => {
  const ds = dealStatus(DEALS, "2026-12-23");
  it("puts late deals first and names missing papers", () => {
    expect(ds[0]).toMatchObject({ client: "Rahim Uddin", late: true });
    expect(ds[0].next).toMatch(/mutation/);
  });
  it("skips the loan stage when there is no loan", () => expect(dealStatus([{ id: "x", client: "A", stage: "bayna (agreement)", since: "2026-12-20", papers: ["bayna deed", "advance receipt"] }], "2026-12-23")[0].next).toBe("Move to registration"));
  messages.deals = sayDeals(ds, nice);
});

describe("every message is easy to read and looks like ZeroBrain", () => {
  it.each(Object.keys(messages).filter((k) => k !== "photo"))("%s: 8th grade or easier, no jargon, short lines", (k) => {
    const m = messages[k];
    expect(readingGrade(m)).toBeLessThanOrEqual(8);
    expect(m).not.toMatch(JARGON);
    expect(m.split("\n")[0].length).toBeLessThanOrEqual(80);
    expect(m.split("\n").length).toBeLessThanOrEqual(14);
    expect(look(m)).toMatch(/^<b>/); // the point comes first, in bold
  });
});

afterAll(() => writeFileSync(new URL("./preview.json", import.meta.url), JSON.stringify(Object.entries(messages).map(([k, m]) => ({ k, html: look(m), grade: Number(readingGrade(m).toFixed(1)) })))));
afterAll(() => writeFileSync(new URL("./preview.txt", import.meta.url), Object.entries(messages).map(([k, m]) => `===== ${k} (reading grade ${readingGrade(m).toFixed(1)}) =====\n${m}`).join("\n\n") + "\n"));
