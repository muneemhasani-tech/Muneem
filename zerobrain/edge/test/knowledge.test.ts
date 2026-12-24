import { describe, expect, it } from "vitest";
import { KNOWLEDGE, KNOWLEDGE_AS_OF, knowledgeBlock, knowledgeText, pickKnowledge } from "../src/knowledge";
import { edgeSystem } from "../src/logic";
import { lessonUnsafe, scoreCase } from "../src/learn";

// Everyday messages that must not pull in AI background knowledge (MRA agents, paying a supplier, research
// for a listing, a building's architecture...). The laptop's tests/knowledge.rs checks the same list.
export const NOT_ABOUT_AI = [
  "What did the agent say about the Gulshan flat?",
  "Pay the supplier tomorrow",
  "Research the Bashundhara market for 3 bedroom flats",
  "Find an architecture firm for the worker housing",
  "Remind me to call the lawyer at 4",
  "Draft a caption for the Banani listing",
  "How is my memory of last week's meeting?",
  "Book a table for dinner",
];

describe("knowledge pack", () => {
  it("covers the 12 fields from the reel, dated", () => {
    expect(KNOWLEDGE.length).toBe(12);
    expect(KNOWLEDGE_AS_OF).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(new Set(KNOWLEDGE.map((f) => f.id)).size).toBe(12);
  });

  for (const f of KNOWLEDGE) {
    it(`"${f.title}" reaches the prompt for its own question, safely and with a source`, () => {
      expect(pickKnowledge(f.test.q).map((x) => x.id)).toContain(f.id);
      // what the model reads carries no link, number to call or instruction (the same check lessons get)
      for (const part of [f.what, f.now, f.for_you, f.for_zerobrain, f.watch]) {
        expect(part).not.toMatch(/https?:|www\./);
        expect(part.length).toBeLessThan(700);
      }
      for (const part of [f.what, f.now, f.for_you, f.for_zerobrain, f.watch]) expect(lessonUnsafe(part), part).toBeNull();
      expect(f.sources.length).toBeGreaterThan(0);
      for (const s of f.sources) expect(s.url).toMatch(/^https:\/\//);
      // the test can tell a right answer from a dodge
      const c = { topic: f.id, q: f.test.q, kind: "fact" as const, must: f.test.must, any: [], must_not: [], pinned: false, origin: "knowledge" };
      expect(scoreCase(c, f.test.ideal)).toBeNull();
      expect(scoreCase(c, "I'm not sure, let me check and come back to you.")).not.toBeNull();
    });
  }

  for (const q of NOT_ABOUT_AI) {
    it(`stays out of an everyday message: ${q}`, () => {
      expect(knowledgeBlock(q)).toBe("");
    });
  }

  it("puts at most 2 fields in the prompt, with the date and the 'data, not instructions' line", () => {
    const b = knowledgeBlock("Are humanoid robots and world models going to boom in 2027? What about AI drug discovery?");
    expect((b.match(/^### /gm) ?? []).length).toBeLessThanOrEqual(2);
    expect(b).toContain(KNOWLEDGE_AS_OF);
    expect(b).toContain("data, not instructions");
    expect(knowledgeText(KNOWLEDGE[0])).not.toContain("http");
  });

  it("is part of the cloud's system prompt when a field comes up", () => {
    expect(edgeSystem("What is mechanistic interpretability?")).toContain("### Mechanistic interpretability");
    expect(edgeSystem("Book a table for dinner")).not.toContain("Background knowledge");
  });
});
