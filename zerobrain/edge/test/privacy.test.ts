// The privacy filter (privacy.ts). Every value here is fake: 01700-000000 style numbers, example.com mail,
// "Testname Placeholder" names.
import { describe, expect, it } from "vitest";
import { PrivacyBlock, dataClassOfAsk, engineAllowed, guardMessages, isPrivacyBlock, looksLikeContactList, privateEngineIds, scrub } from "../src/privacy";

const s = (t: string) => scrub(t).text;

describe("scrub: phones, links, emails and names go", () => {
  it("P1 a local mobile number", () => expect(s("call 01700000001 today")).toBe("call [PHONE] today"));
  it("P2 +880 with spaces and dashes", () => expect(s("+880 1700-000-001")).toBe("[PHONE]"));
  it("P3 Bangla digits", () => expect(s("০১৭০০০০০০০১")).toBe("[PHONE]"));
  it("P3b Bangla digits inside a Bangla sentence", () => expect(s("ফোন করুন ০১৭০০-০০০০০১ এ")).toBe("ফোন করুন [PHONE] এ"));
  it("P4 spaced in pairs", () => expect(s("017 00 00 00 01")).toBe("[PHONE]"));
  it("P4b dashed", () => expect(s("number 01700-000-001.")).toBe("number [PHONE]."));
  it("880 without the plus, and 00880", () => {
    expect(s("8801700000001")).toBe("[PHONE]");
    expect(s("dial 008801900000002")).toBe("dial [PHONE]");
  });
  it("a bare 10-digit number only after a phone word", () => {
    expect(s("WhatsApp: 1700000001")).toBe("WhatsApp: [PHONE]");
    expect(s("price 1500000000 taka")).toBe("price 1500000000 taka");
  });
  it("a Dhaka landline only after a phone word", () => {
    expect(s("phone 02-9000001")).toBe("phone [PHONE]");
    expect(s("area 2 9000001 sqft")).toBe("area 2 9000001 sqft");
  });
  it("P5 wa.me links", () => expect(s("wa.me/8801700000001")).toBe("[CONTACT]"));
  it("WhatsApp send links, tel: and viber://", () => {
    expect(s("https://api.whatsapp.com/send?phone=8801700000001&text=hi")).toBe("[CONTACT]");
    expect(s("tap tel:+8801700000001 now")).toBe("tap [CONTACT] now");
    expect(s("viber://chat?number=8801700000001")).toBe("[CONTACT]");
  });
  it("zero-width marks hidden inside a number do not let it through", () => expect(s("0170\u200B0000001")).toBe("[PHONE]"));
  it("full-width digits", () => expect(s("０１７０００００００１")).toBe("[PHONE]"));
  it("P6 Md. + name", () => expect(s("Md. Testname Placeholder sells")).toBe("[NAME] sells"));
  it("Mr. and Mrs. + name", () => {
    expect(s("Meet Mr. Testname at 5")).toBe("Meet [NAME] at 5");
    expect(s("Mrs Fakename Example called")).toBe("[NAME] called");
  });
  it("P7 Bangla honorific", () => expect(s("জনাব টেস্ট নাম")).toBe("[NAME]"));
  it("a Bangla title after the name", () => expect(s("টেস্ট সাহেব আসবেন")).toBe("[NAME] আসবেন"));
  it("P8 email", () => expect(s("x@example.com")).toBe("[EMAIL]"));
  it("exact names from the request's own fields", () => expect(scrub("ask testperson about the flat", ["Testperson"]).text).toBe("ask [NAME] about the flat"));
  it("counts what it scrubbed, and never returns the text itself in the counts", () => {
    const r = scrub("call 01700000001 or x@example.com, Md. Testname");
    expect(r.hits).toEqual({ phone: 1, contact: 0, email: 1, name: 1 });
    expect(JSON.stringify(r.hits)).not.toContain("0170");
  });
});

describe("scrub: property figures stay exactly as they were", () => {
  const same = (t: string) => expect(s(t)).toBe(t);
  it("P9 crore and sqft", () => same("1.2 crore, 1450 sqft"));
  it("P10 dag, khatian, mouza", () => same("dag 3381 khatian 1245 mouza X"));
  it("P11 a price in taka", () => same("BDT 12000000"));
  it("P12 plot, road, sector", () => same("plot 12 road 7 sector 3"));
  it("P13 dates", () => same("2026-12-30 and 30/12/2026"));
  it("a list of prices and sizes", () => same("17 500 000 taka for 1450 sqft; 8 500 000 for 900 sqft; 3 katha at 2 crore 50 lakh"));
  it("Bangla-digit prices stay in Bangla digits", () => same("দাম ১২০০০০০০ টাকা, ১৪৫০ বর্গফুট"));
  it("RS/BS dag and plot numbers", () => same("RS dag 1245/3381, BS plot 00123, holding 17/2"));
  it("a sector, road and house line", () => same("Sector 13, Road 17, House 01, Uttara"));
  it("roads and places named after people are addresses, not names", () => {
    same("Flat near Begum Rokeya Sarani, Mirpur");
    same("2 km from Sheikh Fakename Road");
    same("opposite Dr. Placeholder Hospital");
  });
});

describe("fail closed", () => {
  it("P14 restricted data is refused for every free engine", () => {
    const none = privateEngineIds({});
    for (const cls of ["lead", "seller", "customer", "buyer", "applicant"] as const) {
      expect(engineAllowed({ id: "gemini-flash-lite", free: true }, cls, none)).toBe(false);
      expect(engineAllowed({ id: "groq-gpt-oss", free: true }, cls, none)).toBe(false);
      expect(engineAllowed({ id: "workers-ai-llama" }, cls, none)).toBe(false); // no "free" field counts as free
    }
    expect(engineAllowed({ id: "gemini-flash-lite", free: true }, "general", none)).toBe(true);
    expect(engineAllowed({ id: "glm-flash", free: true }, "applicant", privateEngineIds({ PRIVATE_ENGINES: "glm-flash, groq-qwen" }))).toBe(true);
  });
  it("text that still looks like a contact list is refused", () => {
    expect(looksLikeContactList("1700000001 1800000002 1900000003")).toBe(true);
    expect(looksLikeContactList("12000000 and 15000000 and 9000000")).toBe(false);
    expect(() => guardMessages([{ role: "user", content: "list: 1700000001, 1800000002, 1900000003" }])).toThrow(PrivacyBlock);
  });
  it("pictures pass untouched, only text parts are scrubbed", () => {
    const img = { type: "image_url", image_url: { url: "data:image/jpeg;base64,MDE3MDAwMDAwMDAx" } };
    const r = guardMessages([{ role: "user", content: [{ type: "text", text: "Md. Testname 01700000001" }, img] }]);
    expect((r.messages[0].content as any)[0].text).toBe("[NAME] [PHONE]");
    expect((r.messages[0].content as any)[1]).toEqual(img);
    expect(r.hits.phone + r.hits.name).toBe(2);
  });
  it("isPrivacyBlock knows the refusal", () => {
    expect(isPrivacyBlock(new PrivacyBlock("x"))).toBe(true);
    expect(isPrivacyBlock(new Error("x"))).toBe(false);
  });
});

describe("data class of a cloud job's ask", () => {
  it("the Follow up quiet buyers chip is buyer data", () => expect(dataClassOfAsk("draft follow ups for buyers who went quiet")).toBe("buyer"));
  it("other people's data", () => {
    expect(dataClassOfAsk("message the seller about the plot")).toBe("seller");
    expect(dataClassOfAsk("rank this week's leads")).toBe("lead");
    expect(dataClassOfAsk("remind my client")).toBe("customer");
    expect(dataClassOfAsk("shortlist the applicants")).toBe("applicant");
  });
  it("his own plans are not", () => {
    expect(dataClassOfAsk("plan next week's site visits")).toBe("general");
    expect(dataClassOfAsk("write this week's Dhaka market report")).toBe("general");
    expect(dataClassOfAsk("why rising rates leads to lower prices")).toBe("general");
  });
});
