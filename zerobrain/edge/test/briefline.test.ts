import { describe, expect, it } from "vitest";
import { d1 } from "./d1";
import { addBriefLine, cleanKey, cleanLine, takeBriefLines } from "../src/briefline";

describe("free-skill lines in the morning brief", () => {
  it("one plain line per skill, the newest wins, each shows once", async () => {
    const DB = d1();
    await addBriefLine(DB, "free:mra-keywords", "🆓 Keyword research: old", 1);
    await addBriefLine(DB, "free:mra-calendar", "🆓 Content calendar: 7 posts planned", 2);
    await addBriefLine(DB, "free:mra-keywords", "🆓 Keyword research: জমি খতিয়ান যাচাই", 3);
    expect(await takeBriefLines(DB)).toEqual(["🆓 Content calendar: 7 posts planned", "🆓 Keyword research: জমি খতিয়ান যাচাই"]);
    expect(await takeBriefLines(DB)).toEqual([]);
  });
  it("refuses phone numbers, links, bad keys and empty lines", () => {
    expect(cleanLine("call 01700-000000")).toBeNull();
    expect(cleanLine("see https://example.com")).toBeNull();
    expect(cleanLine("  ")).toBeNull();
    expect(cleanLine("a\nb")).toBe("a b");
    expect(cleanLine("x".repeat(300))!.length).toBe(200);
    expect(cleanKey("free:mra-keywords")).toBe("free:mra-keywords");
    expect(cleanKey("Free Key")).toBeNull();
  });
});
