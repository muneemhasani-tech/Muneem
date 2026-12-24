import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { lessonText, lessonUnsafe, parseReview, pickLessons, scoreCase, syllabusCases, topicSlug, MAX_LESSONS, LESSON_PREFIX } from "../src/learn";
import { mergeFails } from "../src/learnloop";

// The syllabus the laptop's Claude Code teacher sends, one unit an evening. Every lesson must get through the
// Worker's own import checks unchanged, or the teacher would be teaching something the Worker throws away.
const syllabus = JSON.parse(readFileSync(new URL("../../syllabus.json", import.meta.url), "utf8"));
const lessons: any[] = syllabus.units.flatMap((u: any) => u.lessons);

describe("syllabus", () => {
  it("fits in the lesson store with room for his own corrections", () => {
    expect(lessons.length).toBeGreaterThan(10);
    expect(lessons.length).toBeLessThanOrEqual(MAX_LESSONS - 16); // at least 16 places left for his own corrections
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

  // With every lesson learned, each one must still reach the prompt for its own test question, or the nightly
  // test of that lesson would fail for good and the teacher would keep re-teaching it for nothing.
  const all = lessons.map((l) => ({ slug: LESSON_PREFIX + topicSlug(l.topic), topic: topicSlug(l.topic), text: lessonText(l.rule, l.example_q, l.example_a) }));
  for (const l of lessons) {
    it(`"${l.topic}" is picked for its own test question`, () => {
      expect(pickLessons(all, l.test.q).map((x) => x.topic)).toContain(topicSlug(l.topic));
    });
  }

  it("becomes one nightly test per lesson, marked as a syllabus test", () => {
    const cases = syllabusCases(syllabus);
    expect(cases.length).toBe(lessons.length);
    for (const c of cases) {
      expect(c.origin).toBe("syllabus");
      expect(c.pinned).toBe(false);
    }
  });
});

describe("failed-test list", () => {
  it("keeps failures from tests not run tonight, clears passes, adds new failures", () => {
    expect(mergeFails([1, 2, 3], [2, 3, 4], [3, 4])).toEqual([1, 3, 4]);
    expect(mergeFails([], [1], [])).toEqual([]);
  });
});
