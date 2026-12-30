import { describe, expect, it } from "vitest";
import { createRequire } from "module";
import { KB, kbBlock, parseLearned, pickKb, type KbSection } from "../src/kb";
import { edgeSystem } from "../src/logic";
import { parseMirror } from "../src/offline";
import pack from "../../kb/kb.json";

const require = createRequire(import.meta.url);
const top = (q: string) => pickKb(q)[0]?.heading ?? "";

describe("MRA fact notes", () => {
  it("kb.json matches the notes (run node zerobrain/kb/build.cjs after editing a note)", () => {
    const { build } = require("../../kb/build.cjs");
    expect(build()).toEqual(pack);
  });

  it("has the main subjects", () => {
    const notes = new Set(KB.map((s) => s.note));
    for (const n of ["taxes-and-fees", "land-records-and-mutation", "rajuk-planning", "area-layouts", "compliance-aml", "market-data", "laws"]) expect(notes.has(n)).toBe(true);
  });

  it("picks the right part for common questions", () => {
    expect(top("What is the stamp duty on a flat?")).toBe("Stamp duty");
    expect(top("Check my NotebookLM: what is the namjari fee?")).toContain("e-Mutation");
    expect(top("How many plots are in Gulshan Model Town?")).toContain("Gulshan");
    expect(top("What FAR does Mirpur get under the DAP?")).toContain("DAP");
    expect(top("VAT on a 1,800 sq ft flat from a developer")).toBe("VAT on flats and plots");
    expect(top("cash transaction report limit BFIU")).toContain("BFIU");
    expect(top("household income in Dhaka division HIES")).toContain("HIES");
  });

  it("loads nothing for small talk or other subjects", () => {
    expect(pickKb("hello, how are you?")).toEqual([]);
    expect(pickKb("Book a table for dinner on Friday")).toEqual([]);
    expect(kbBlock("thanks")).toBe("");
  });

  it("stays small: at most 3 parts and about 2,600 characters", () => {
    const p = pickKb("stamp duty registration fee vat source tax capital gains mutation khatian rajuk far plots");
    expect(p.length).toBeLessThanOrEqual(3);
    expect(kbBlock("stamp duty registration fee vat source tax").length).toBeLessThan(3200);
  });

  it("goes into the cloud's prompt with its source and the facts-only rule", () => {
    const s = edgeSystem("What is the stamp duty on a flat?");
    expect(s).toContain("## MRA fact notes");
    expect(s).toContain("1.5% of deed value");
    expect(s).toContain("never guess");
  });

  it("reads what the laptop learned from NotebookLM, and scores it the same way", () => {
    const learned: KbSection = { note: "land-records-and-mutation", title: "Learned from NotebookLM", heading: "How long does a mutation hearing take?", text: "- The hearing is set within 28 working days. (NotebookLM, Land notebook, 2026-12-31)", keywords: ["mutation", "hearing"], as_of: "2026-12-31" };
    expect(pickKb("how long until the mutation hearing", [learned]).map((s) => s.heading)).toContain(learned.heading);
    const m = parseMirror({ at: 1, texts: {}, posts: null, kb: [learned, { heading: 5 }, { heading: "x", text: "" }] })!;
    expect(m.kb).toHaveLength(1);
    expect(parseLearned("nope")).toEqual([]);
    expect(parseLearned([{ heading: "h", text: "t".repeat(5000) }])[0].text.length).toBe(1500);
  });

  it("tells the cloud model a question the notes answer never goes to the laptop (31 Dec: it held the stamp duty question)", () => {
    const s = edgeSystem("What is the stamp duty on a flat?", [], []);
    expect(s).toContain("1.5%");
    expect(s).toMatch(/never reply HOLD_FOR_LAPTOP for it/);
  });
});
