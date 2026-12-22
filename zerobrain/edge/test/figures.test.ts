import { describe, expect, it } from "vitest";
import { PRICE_NOTE, checkAnswer, guardPrices, hasMoney, stripThought } from "../src/figures";

// The live answers from Telegram on 2026-12-23 (laptop side; the cloud runs the same engines).
const UTTARA_Q = "What is the price per katha for land in Uttara Sector 15 right now?";
const UTTARA_A =
  "That price is not in your MRA notes.\n\n*Unverified general guidance:* Land prices in Uttara Sector 15 generally range from ৳50 lakh to ৳1.2 crore+ per katha depending on road width (e.g., 25ft vs 60ft) and exact block/plot position. *Rates can change. Verify before you pay.*";
const LISTING_Q = "Write a short listing for a 3-bed flat in Bashundhara Block D, 1,450 sqft, 4th floor, south facing, asking 1.45 crore.";
const NOTES = "## Remembered facts\n- bashundhara-flats: Bashundhara flats BDT 9,000–11,000/sqft";

describe("cloud price check", () => {
  it("reads money figures and leaves other numbers alone", () => {
    expect(hasMoney("from ৳50 lakh to ৳1.2 crore+ per katha")).toBe(true);
    expect(hasMoney("Last price is 1.70cr.")).toBe(true);
    expect(hasMoney("rent is Tk 40,000 a month")).toBe(true);
    expect(hasMoney("৫০ লাখ টাকা")).toBe(true);
    expect(hasMoney("1,450 sqft, 4th floor, 3 bedrooms, call at 10:00, 25ft road, stamp duty 1%")).toBe(false);
  });

  it("drops the live Uttara range and keeps the decline", () => {
    const r = guardPrices(UTTARA_A, [UTTARA_Q, NOTES], [UTTARA_Q]);
    expect(r.dropped).toBe(true);
    expect(r.text).not.toContain("50 lakh");
    expect(r.text).not.toContain("1.2 crore");
    expect(r.text).toContain("That price is not in your MRA notes.");
    expect(r.text.endsWith(PRICE_NOTE)).toBe(true);
  });

  it("keeps remembered figures, the owner's own, and arithmetic on them", () => {
    const a = "Bashundhara flats are BDT 9,000 to 11,000 per sqft.";
    expect(checkAnswer(a, "flat prices in bashundhara?", [], NOTES)).toBe(a);
    const l = "Asking ৳1.45 Crore (৳10,000/sqft). DM for viewing.";
    expect(checkAnswer(l, LISTING_Q, [], "")).toBe(l);
    expect(checkAnswer("300 taka.", "Thanks! What is 15% of 2,000 taka?", [], "")).toBe("300 taka.");
    expect(checkAnswer("2.5 crore taka.", "How much is 2 crore plus 50 lakh taka?", [], "")).toBe("2.5 crore taka.");
    expect(checkAnswer("Gulshan flat, asking 2.3 crore.", "make it shorter", ["The seller wants 2.3 crore for the Gulshan flat."], "")).toBe("Gulshan flat, asking 2.3 crore.");
  });

  it("his figure at a rate from the notes, and totals of supported figures", () => {
    const notes = "Registration costs: stamp duty 1.5%, registration fee 1%, local government tax 3%.";
    const q = "What would registration cost on a 1 crore flat?";
    const a = "Stamp duty 1.5% is BDT 1.5 lakh, the registration fee 1% is BDT 1 lakh, local tax 3% is BDT 3 lakh: about BDT 5.5 lakh in all.";
    expect(checkAnswer(a, q, [], notes)).toBe(a);
    expect(checkAnswer("Stamp duty 1.5% is BDT 1.5 lakh. In all about BDT 9 lakh.", q, [], notes)).toContain(PRICE_NOTE);
  });

  it("the notes' rate times his area is arithmetic; the notes alone license nothing new", () => {
    const notes = "- Bashundhara flats: BDT 9,000–11,000/sqft";
    const a = "At BDT 9,000 to 11,000 per sqft, a 1,450 sqft flat is about BDT 1.31 crore to 1.6 crore.";
    expect(checkAnswer(a, "What would a 1,450 sqft flat in Bashundhara cost?", [], notes)).toBe(a);
    expect(checkAnswer("A flat is about BDT 9.9 crore.", "Bashundhara flat prices?", [], notes)).toContain(PRICE_NOTE);
  });

  it("bare numbers (sector, floor, a rate read as a count) license no arithmetic", () => {
    const notes = "- Uttara land: about BDT 76 lakh per katha\n| Local government tax | 2% (DCC) | Verified |";
    expect(checkAnswer("Expect about BDT 11.4 crore.", "Land price in Uttara Sector 15?", [], notes)).toContain(PRICE_NOTE);
    expect(checkAnswer("That comes to BDT 2.4 crore.", "Local tax on a 1.2 crore flat?", [], notes)).toContain(PRICE_NOTE);
    expect(checkAnswer("Local government tax at 2% is BDT 2.4 lakh.", "Local tax on a 1.2 crore flat?", [], notes)).not.toContain(PRICE_NOTE);
  });

  it("an answer that was only a made-up price becomes the note; plain answers stay exactly", () => {
    expect(checkAnswer("Around ৳3 crore.", "price of a Gulshan plot?", [], "")).toBe(PRICE_NOTE);
    const t = "10:00 UTC is 16:00 (4:00 PM) in Dhaka (UTC+6).";
    expect(checkAnswer(t, "The call is 10:00 UTC. What time is that for me?", [], "")).toBe(t);
  });
});

describe("hidden thinking", () => {
  it("strips Gemma's unclosed <thought> plan (live) and closed blocks", () => {
    const live =
      "<thought>*   Property*   Property: 3-bed flat.\n    *   Location: Bashundhara Block D.\n\n    *   Use only provided details.\nBashundhara Block D\nSize: 1,450 sqft\nPrice: 1.45 Crore";
    expect(stripThought(live)).toBe("Bashundhara Block D\nSize: 1,450 sqft\nPrice: 1.45 Crore");
    expect(stripThought("<thought>plan</thought>\nHi")).toBe("Hi");
    expect(stripThought("<think>a\nb</think>\nHi")).toBe("Hi");
    expect(stripThought("Plain answer.")).toBe("Plain answer.");
  });
});
