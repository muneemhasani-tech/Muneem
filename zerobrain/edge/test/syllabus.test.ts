import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { lessonText, lessonUnsafe, parseReview, scoreCase, topicSlug, MAX_LESSONS } from "../src/learn";

// The syllabus the laptop's Claude Code teacher sends, one unit an evening. Every lesson must get through the
// Worker's own import checks unchanged, or the teacher would be teaching something the Worker throws away.
const syllabus = JSON.parse(readFileSync(new URL("../../syllabus.json", import.meta.url), "utf8"));
const lessons: any[] = syllabus.units.flatMap((u: any) => u.lessons);

describe("syllabus", () => {
  it("fits in the lesson store with room for his own corrections", () => {
    expect(lessons.length).toBeGreaterThan(10);
    expect(lessons.length).toBeLessThanOrEqual(MAX_LESSONS / 2);
    expect(new Set(lessons.map((l) => topicSlug(l.topic))).size).toBe(lessons.length);
  });

  for (const l of lessons) {
    it(`"${l.topic}" passes the Worker's safety and format checks, and its test can be passed`, () => {
      expect(lessonUnsafe(lessonText(l.rule, l.example_q, l.example_a))).toBeNull();
      const r = parseReview(JSON.stringify({ verdict: "bad", ...l }));
      expect("skip" in r).toBe(false);
      if ("skip" in r) return;
      expect(r.test, "a lesson without a test is thrown away").not.toBeNull();
      expect(r.text.length).toBeLessThanOrEqual(500);
      // the ideal answer passes, and an empty or off-topic one fails, so the test can tell them apart
      expect(scoreCase(r.test!, l.test.ideal)).toBeNull();
      expect(scoreCase(r.test!, "I'm not sure, let me check and come back to you.")).not.toBeNull();
    });
  }
});
