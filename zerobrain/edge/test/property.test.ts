import { beforeEach, describe, expect, it } from "vitest";
import { d1 } from "./d1";
import {
  DEFAULT_RATES,
  costCommand,
  docsCommand,
  emi,
  emiCommand,
  feeCommand,
  listingCommand,
  parseCost,
  parseTaka,
  rateCommand,
  registrationCost,
  rentalYield,
  resetPropertySchema,
  taka,
  takeTaka,
  unitsCommand,
  yieldCommand,
  type PropDeps,
} from "../src/property";
import { parseCloudCommand } from "../src/extras";
import { PROMPTS, PROPERTY_KEYBOARD, rewriteTaps } from "../src/buttons";

let deps: PropDeps;
beforeEach(() => {
  resetPropertySchema();
  deps = { DB: d1(), now: () => Date.UTC(2026, 11, 22, 18) };
});

describe("money", () => {
  it("reads taka the way people write it", () => {
    expect(parseTaka("1.2cr")).toBe(12_000_000);
    expect(parseTaka("85lakh")).toBe(8_500_000);
    expect(parseTaka("85L")).toBe(8_500_000);
    expect(parseTaka("৳85,00,000")).toBe(8_500_000);
    expect(parseTaka("45k")).toBe(45_000);
    expect(parseTaka("1.25crore")).toBe(12_500_000);
    expect(parseTaka("Tk.5000")).toBe(5000);
    expect(parseTaka("flat")).toBeNaN();
    expect(takeTaka(["80", "lakh", "11%", "20y"])).toEqual({ amount: 8_000_000, rest: ["11%", "20y"] });
    expect(takeTaka(["flat", "1.2cr"])).toEqual({ amount: 12_000_000, rest: ["flat"] });
  });
  it("says taka the way people say it", () => {
    expect(taka(12_500_000)).toBe("৳1.25 crore");
    expect(taka(8_500_000)).toBe("৳85 lakh");
    expect(taka(45_000)).toBe("৳45,000");
    expect(taka(1_234_567)).toBe("৳12.35 lakh");
  });
});

describe("registration cost", () => {
  it("adds up a developer flat in a city corporation", () => {
    const c = registrationCost({ price: 1e7, kind: "flat", sqft: 1500, developer: true, area: "city" }, DEFAULT_RATES);
    // the Data Center's rates (23 Dec 2026): 1.5% stamp + 1% fee + 2% local tax + 1% VAT up to 1,600 sqft + ৳20,000
    expect(c.total).toBe(150000 + 100000 + 200000 + 100000 + 20000);
    expect(c.share).toBeCloseTo(5.7, 5);
    const vat = (sqft: number) => registrationCost({ price: 1e7, kind: "flat", sqft, developer: true, area: "city" }, DEFAULT_RATES).lines.find((l) => l.name.startsWith("VAT"))!;
    expect(vat(1800).amount).toBe(200000); // 2% for 1,601-2,400 sqft
    expect(vat(1800).note).toContain("1601 to 2400");
    expect(vat(2500).amount).toBe(300000); // 3% above 2,400
  });
  it("land adds mutation and no VAT, and the area sets the local tax", () => {
    const c = registrationCost({ price: 5e6, kind: "land", developer: false, area: "union" }, DEFAULT_RATES);
    expect(c.lines.map((l) => l.name)).toEqual(["Stamp duty", "Registration fee", "Local government tax", "Deed writing and small fees", "Mutation (e-namjari)"]);
    expect(c.lines[2].amount).toBe(150000); // 3% in a union parishad
  });
  it("parses the words", () => {
    expect(parseCost("1.2cr flat 1450 sqft developer")).toEqual({ price: 12e6, kind: "flat", sqft: 1450, developer: true, area: "city" });
    expect(parseCost("85 lakh land pourashava")).toEqual({ price: 85e5, kind: "land", sqft: undefined, developer: false, area: "town" });
    expect(parseCost("2cr 1700sqft new")).toMatchObject({ sqft: 1700, developer: true });
    expect(parseCost("flat")).toHaveProperty("error");
  });
  it("answers, keeps rates the owner sets, and resets", async () => {
    const a = (await costCommand(deps, "1cr flat 1500 sqft developer")).text;
    expect(a).toContain("about ৳5.7 lakh (5.7%) for the buyer");
    expect(a).toContain("• Stamp duty: ৳1.5 lakh (1.5%)");
    expect(a).toContain("2026 defaults");
    expect((await costCommand(deps, "set stamp 1")).text).toContain("Stamp duty (%) is now 1");
    const b = (await costCommand(deps, "1cr flat 1500 sqft developer")).text;
    expect(b).toContain("• Stamp duty: ৳1 lakh (1%)");
    expect(b).toContain("Rates as you set them on 2026-12-22");
    expect((await costCommand(deps, "rates")).text).toContain("Stamp duty (%): 1 ");
    expect((await costCommand(deps, "set stamp 99")).text).toContain("doesn't look right");
    expect((await costCommand(deps, "set nonsense 1")).text).toContain("Which rate?");
    expect((await costCommand(deps, "set fixed 25k")).text).toContain("৳25,000");
    await costCommand(deps, "reset");
    expect((await costCommand(deps, "1cr flat")).text).toContain("• Stamp duty: ৳1.5 lakh");
    expect((await costCommand(deps, "1cr flat developer")).text).toContain("give the size");
  });
});

describe("loan, yield, units, rate, fee", () => {
  it("works out a loan payment", () => {
    const e = emi(1e6, 12, 10);
    expect(e.monthly).toBeCloseTo(14347.09, 1);
    expect(emi(120000, 0, 1).monthly).toBe(10000);
    const t = emiCommand("80 lakh 11% 20y down 20%").text;
    expect(t).toMatch(/^🏦 ৳66,0\d\d a month for 20 years at 11% on a loan of ৳64 lakh\./);
    expect(t).toContain("• Down payment: ৳16 lakh");
    expect(emiCommand("80 lakh 11% 20 years").text).toContain("on a loan of ৳80 lakh");
    expect(emiCommand("80 lakh").text).toContain("for example");
    expect(emiCommand("80 lakh 11% 20y down 90 lakh").text).toContain("less than the price");
    expect(emiCommand("80 lakh 11% 20y down 16 lakh").text).toContain("on a loan of ৳64 lakh");
  });
  it("works out rental yield", () => {
    const y = rentalYield(12e6, 45000, 5000, 1);
    expect(y.gross).toBeCloseTo(4.5, 5);
    expect(y.netYear).toBe(45000 * 11 - 60000);
    expect(yieldCommand("1.2cr 45k service 5k vacant 1").text).toContain("Gross yield 4.5%, net 3.63%");
    // net is after costs: with nothing said, 1 empty month a year, and it says so (owner's test, 30 Dec: net was the same as gross)
    expect(yieldCommand("1.2cr 45k").text).toContain("Gross yield 4.5%, net 4.13%");
    expect(yieldCommand("1.2cr 45k").text).toContain("24.2 years");
    expect(yieldCommand("1.2cr 45k").text).toContain("1 empty month a year");
    expect(yieldCommand("1.2cr 45k vacant 0").text).toContain("22.2 years");
    expect(yieldCommand("1.2cr 45k vacant 0").text).not.toContain("empty month a year");
    expect(yieldCommand("45k 1.2cr").text).toContain("for example");
  });
  it("converts Dhaka area units", () => {
    const t = unitsCommand("5 katha").text;
    expect(t).toContain("5 katha is 3,600 sqft");
    expect(t).toContain("• 8.26 decimal (shatak)");
    expect(t).toContain("• 0.25 bigha");
    expect(unitsCommand("1 bigha").text).toContain("• 20 katha");
    expect(unitsCommand("33 decimals").text).toContain("14,375 sqft");
    expect(unitsCommand("five katha").text).toContain("for example");
  });
  it("gives price per unit against his own figures", () => {
    const t = rateCommand("1.2cr 1450 sqft bashundhara").text;
    expect(t).toContain("৳8,276 per sqft");
    expect(t).toContain("Your own Bashundhara figure for flats is ৳9,000 to ৳11,000 per sqft: this is below it");
    expect(rateCommand("3.8cr 5 katha purbachal").text).toContain("৳76 lakh per katha (5 katha at ৳3.8 crore)");
    expect(rateCommand("3.8cr 5 katha purbachal").text).toContain("this is inside it");
    expect(rateCommand("1cr 1000 sqft gulshan").text).not.toContain("Your own");
    expect(rateCommand("1cr").text).toContain("for example");
  });
  it("prices MRA's fee", () => {
    expect(feeCommand("1cr").text).toContain("৳2.75 lakh in all");
    expect(feeCommand("1cr nrb").text).toContain("৳3 lakh to ৳3.5 lakh");
  });
});

describe("papers and listings", () => {
  it("lists the papers to check", () => {
    const land = docsCommand("land").text;
    expect(land).toContain("khatian No. 1 is government (khas) land");
    expect(docsCommand("plot").text).toBe(land);
    expect(docsCommand("flat").text).toContain("Occupancy certificate");
    expect(docsCommand("under").text).toContain("REHAB");
    expect(docsCommand("").text).toContain("Which kind?");
  });
  it("writes a listing from the facts only", async () => {
    let seen: string[] = [];
    deps.write = async (system, prompt) => ((seen = [system, prompt]), "3 bed flat in Bashundhara\n\n• 1,650 sqft\n\nMessage MRA Real Estate to book a visit.");
    const t = (await listingCommand(deps, "3 bed flat, Bashundhara Block D, 1,650 sqft, 1.4cr")).text;
    expect(t).toContain("• 1,650 sqft");
    expect(t).toContain("Check each line before you post");
    expect(seen[0]).toContain("Use only the facts given");
    expect(seen[1]).toBe("Facts: 3 bed flat, Bashundhara Block D, 1,650 sqft, 1.4cr");
    expect((await listingCommand(deps, "flat")).text).toContain("for example");
    deps.write = async () => "";
    expect((await listingCommand(deps, "3 bed flat, Gulshan 2, 2,000 sqft")).text).toContain("No engine answered");
  });
});

describe("commands and buttons", () => {
  it("parses every property command", () => {
    expect(parseCloudCommand("/property")).toEqual({ op: "property" });
    expect(parseCloudCommand("/cost 1cr flat")).toEqual({ op: "cost", arg: "1cr flat" });
    expect(parseCloudCommand("/loan 80 lakh 11% 20y")).toEqual({ op: "emi", arg: "80 lakh 11% 20y" });
    expect(parseCloudCommand("/yield 1cr 40k")).toEqual({ op: "yield", arg: "1cr 40k" });
    expect(parseCloudCommand("/units 5 katha")).toEqual({ op: "units", arg: "5 katha" });
    expect(parseCloudCommand("/rate 1cr 1000 sqft")).toEqual({ op: "rate", arg: "1cr 1000 sqft" });
    expect(parseCloudCommand("/fee 1cr")).toEqual({ op: "fee", arg: "1cr" });
    expect(parseCloudCommand("/docs land")).toEqual({ op: "docs", arg: "land" });
    expect(parseCloudCommand("/listing 3 bed")).toEqual({ op: "listing", arg: "3 bed" });
  });
  it("has buttons, and a reply to a prompt becomes the command", () => {
    const m: any = { message: { text: "🏠 Property" } };
    expect(rewriteTaps(m)).toBe(true);
    expect(m.message.text).toBe("/tap a:property");
    const kb = JSON.stringify(PROPERTY_KEYBOARD);
    for (const p of ["p:cost", "p:emi", "p:yield", "p:rate", "p:units", "p:fee", "p:listing", "c:/docs land"]) expect(kb).toContain(`"${p}"`);
    const u: any = { message: { text: "1.2cr flat 1450 sqft", reply_to_message: { from: { is_bot: true }, text: PROMPTS.cost.text } } };
    expect(rewriteTaps(u)).toBe(true);
    expect(u.message.text).toBe("/cost 1.2cr flat 1450 sqft");
  });
});
