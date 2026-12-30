// MRA's one rulebook (rulebook.ts): every rule, both ways (breaks it / keeps it).
import { describe, expect, it } from "vitest";
import { check, ctaLine, DISCLAIMER, fixEasy, inventedPrices, inventedRates, isCapsLine, isSerious, rulesFor, triggerWordOf, type RuleId } from "../src/rulebook";

const rules = (t: string, o: Parameters<typeof check>[1] = {}) => check(t, o).map((b) => b.rule);
const has = (t: string, r: RuleId, o: Parameters<typeof check>[1] = {}) => rules(t, o).includes(r);

// a caption that keeps every rule on Facebook
const GOOD_FB = "BUYING A FLAT IN DHAKA? READ THIS FIRST\nRead the installment sheet before you sign.\nCheck the papers against the deed.\nSave this before your next site visit.";
const GOOD_IG = "BUYING A FLAT IN DHAKA? READ THIS FIRST\nRead the installment sheet before you sign.\nComment FLAT and we'll send you the checklist. Link in bio.\n#RealEstate #DhakaRealEstate #FlatInDhaka #BuyingAFlat #MRARealEstate";

describe("rulebook: a clean caption passes", () => {
  it("Facebook and Instagram examples break nothing", () => {
    expect(check(GOOD_FB, { platform: "facebook", kind: "caption" })).toEqual([]);
    expect(check(GOOD_IG, { platform: "instagram", kind: "caption" })).toEqual([]);
  });
  it("an empty text breaks the empty rule only", () => {
    expect(rules("  ")).toEqual(["empty"]);
  });
});

describe("rulebook: each hard rule", () => {
  it("no em dashes (en dashes too); fixEasy turns them into commas", () => {
    expect(has("Check the deed — always.", "em_dash")).toBe(true);
    expect(has("Check the deed – always.", "em_dash")).toBe(true);
    expect(has("Check the deed - always.", "em_dash")).toBe(false); // a hyphen is fine
    expect(fixEasy("Check the deed — always.")).toBe("Check the deed, always.");
  });
  it("banned words, by stem; the disclaimer's 'Verify' never trips 'verify'", () => {
    expect(has("A premium flat in Gulshan.", "banned")).toBe(true);
    expect(has("Returns are guaranteed.", "banned")).toBe(true); // stem of guarantee
    expect(has("It is RAJUK-approved.", "banned")).toBe(true);
    expect(has("Let's dive in.", "banned")).toBe(true);
    expect(has(`Stamp duty is 1.5%. ${DISCLAIMER}`, "banned", { source: "1.5%" })).toBe(false);
    expect(has("Please verify the deed.", "banned")).toBe(true);
  });
  it("never 'same road'", () => {
    expect(has("Two plots on the same road.", "same_road")).toBe(true);
    expect(has("Two plots on one road.", "same_road")).toBe(false);
  });
  it("developers described neutrally", () => {
    expect(has("Most developers hide the real cost.", "developer")).toBe(true);
    expect(has("Some builders cheat buyers on size.", "developer")).toBe(true);
    expect(has("Ask the developer for the installment sheet.", "developer")).toBe(false);
    expect(has("Hidden costs add up. Ask the developer for the sheet.", "developer")).toBe(false); // different sentences
  });
  it("no promises or price predictions", () => {
    expect(has("Prices will double by 2030.", "promise")).toBe(true);
    expect(has("A risk-free investment.", "promise")).toBe(true);
    expect(has("Prices in Purbachal are set to rise.", "promise")).toBe(true);
    expect(has("Prices can change. It depends on the area.", "promise")).toBe(false);
  });
  it("a tax, fee or rate needs the rates line (both spellings accepted)", () => {
    expect(has("Stamp duty is 1.5% of the deed value.", "rates_line", { source: "1.5%" })).toBe(true);
    expect(has(`Stamp duty is 1.5% of the deed value. ${DISCLAIMER}`, "rates_line", { source: "1.5%" })).toBe(false);
    expect(has("Stamp duty is 1.5% of the deed value. Rules can change. Verify before you pay.", "rates_line", { source: "1.5%" })).toBe(false);
    expect(has("Registration takes 3 days.", "rates_line")).toBe(true); // a legal figure
    expect(has("Check the registration papers.", "rates_line")).toBe(false); // no figure
  });
  it("no price or rate that is not in the owner's text", () => {
    expect(has("A 3 bed flat costs BDT 60 lakh in Uttara.", "invented_price", { source: "3 bed flat in Uttara" })).toBe(true);
    expect(has("A 3 bed flat costs BDT 60 lakh in Uttara.", "invented_price", { source: "3 bed flat in Uttara, 60 lakh" })).toBe(false);
    expect(inventedPrices("It was 1.2 crore. Then 1.4 crore.", "1.2cr")).toEqual(["Then 1.4 crore."]);
    expect(inventedRates(`Stamp duty is 2%. ${DISCLAIMER}`, "stamp duty 1.5%")).toEqual([2]);
    expect(has(`Stamp duty is 2%. ${DISCLAIMER}`, "invented_rate", { source: "stamp duty 1.5%" })).toBe(true);
    expect(has(`Stamp duty is 1.5%. ${DISCLAIMER}`, "invented_rate", { source: "stamp duty 1.5%" })).toBe(false);
  });
  it("no residential rentals of any kind; commercial leasing is fine", () => {
    // breaks it: any home offered for rent or lease, luxury included
    for (const t of ["Flats for rent in Mirpur.", "Luxury rentals in Gulshan.", "Flat to let in Uttara.", "A furnished 3 bed apartment on lease in Banani.", "We rent out family homes in Dhanmondi.", "Full building lease in Banani.", "Space for rent in Gulshan."]) expect(has(t, "rentals"), t).toBe(true);
    // keeps it: commercial space, or rent talked about without an offer
    for (const t of ["Office space for lease in Gulshan 2.", "Commercial building on lease in Banani.", "Shops for rent on the ground floor of a commercial building.", "Rental income on a Gulshan flat: what it earns a year.", "Check the rental yield before you buy a flat."]) expect(has(t, "rentals"), t).toBe(false);
    expect(isSerious(check("Luxury rentals in Gulshan."))).toBe(true);
  });
  it("no raw link on Instagram or TikTok; fine on Facebook", () => {
    expect(has("Check your price at mrarealestatebd.com", "raw_url", { platform: "instagram", kind: "caption" })).toBe(true);
    expect(has("Check your price: https://mrarealestatebd.com", "raw_url", { platform: "tiktok", kind: "caption" })).toBe(true);
    expect(has("Check your price at mrarealestatebd.com", "raw_url", { platform: "facebook", kind: "caption" })).toBe(false);
  });
  it("comment-a-word: fine in video captions, never on written posts, X or LinkedIn", () => {
    expect(triggerWordOf("Comment FLAT and we'll send it.")).toBe("FLAT");
    expect(triggerWordOf("Send this to a friend.")).toBeNull();
    expect(has(GOOD_IG, "keyword_here", { platform: "instagram", kind: "caption" })).toBe(false);
    expect(has("Comment FLAT for the list. mrarealestatebd.com", "keyword_here", { platform: "threads", kind: "post" })).toBe(true);
    expect(has("Comment FLAT for the list.", "keyword_here", { platform: "linkedin", kind: "caption" })).toBe(true);
  });
  it("the call to action is at the end (hashtag lines and the rates line don't count)", () => {
    expect(has("BUYING A FLAT?\nRead the sheet.\nPrices differ by block.", "cta_end", { kind: "caption" })).toBe(true);
    expect(ctaLine(`Save this before your visit.\n${DISCLAIMER}\n#Dhaka`)).toBe("Save this before your visit.");
    expect(has(`Stamp duty applies. Save this before your visit.\n${DISCLAIMER}`, "cta_end", { kind: "caption" })).toBe(false);
  });
  it("written posts name the site", () => {
    expect(has("Read the sheet first. Save this.", "no_site", { platform: "linkedin", kind: "post" })).toBe(true);
    expect(has("Read the sheet first. Check your price at mrarealestatebd.com", "no_site", { platform: "linkedin", kind: "post" })).toBe(false);
  });
  it("a written hook is 8 words or fewer in ALL CAPS; a caps first line obeys it too", () => {
    expect(has("THE FEE MOST DHAKA BUYERS PAY TWICE", "hook_long", { kind: "hook" })).toBe(false);
    expect(has("THE ONE FEE MOST DHAKA BUYERS END UP PAYING TWICE", "hook_long", { kind: "hook" })).toBe(true);
    expect(has("The fee buyers pay twice", "hook_caps", { kind: "hook" })).toBe(true);
    expect(isCapsLine("BUYING A FLAT? READ THIS")).toBe(true);
    expect(has("THE ONE FEE MOST DHAKA BUYERS END UP PAYING TWICE\nSave this.", "hook_long", { kind: "caption", platform: "facebook" })).toBe(true);
  });
  it("a spoken line is 12 words or fewer", () => {
    expect(has("Most buyers in Dhaka pay this fee twice.", "spoken_long", { kind: "spoken" })).toBe(false);
    expect(has("Most buyers in Dhaka end up paying this one small fee twice without knowing it.", "spoken_long", { kind: "spoken" })).toBe(true);
  });
  it("length and hashtags per platform", () => {
    expect(has(`${"Read the sheet. ".repeat(40)}Save this.`, "too_long", { platform: "threads", kind: "caption" })).toBe(true);
    expect(has("Read the sheet. Save this. #Dhaka", "hashtags", { platform: "threads", kind: "caption" })).toBe(true);
    expect(has("Read the sheet. Save this. Link in bio.\n#Dhaka", "hashtags", { platform: "instagram", kind: "caption" })).toBe(true); // 5 to 7
  });
  it("captions: no emoji, no exclamation marks", () => {
    expect(has("Read the sheet 🏠. Save this.", "emoji", { kind: "caption" })).toBe(true);
    expect(has("Read the sheet! Save this.", "exclaim", { kind: "caption" })).toBe(true);
  });
  it("serious rules are the trust and legal ones", () => {
    expect(isSerious(check("Prices will double. Save this."))).toBe(true);
    expect(isSerious(check("Read the sheet — save this."))).toBe(false);
  });
  it("the prompt block names every hard rule", () => {
    const p = rulesFor({ kind: "caption", platform: "instagram" });
    for (const w of ["em dashes", "same road", "neutrally", "guaranteed", DISCLAIMER, "commercial leasing", "link in bio", "8 words"]) expect(p).toContain(w);
  });
});
