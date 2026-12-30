import { describe, expect, it } from "vitest";
import { JOB_PREFIX, isJob, jobAsk, jobLabel, leadsText, parseEvery, plainEvery, tidyPlan } from "../src/cloud247";
import { parseCloudCommand } from "../src/extras";
import { parseMemoryCommand } from "../src/logic";
import { plainCommand } from "../src/plainwords";

const OFF = 360; // Dhaka
const NOW = Date.UTC(2026, 11, 30, 19, 0); // Thu 31 Dec 01:00 in Dhaka

describe("repeating cloud jobs", () => {
  it("reads every day / every weekday with a time and the ask", () => {
    const w = parseEvery("mon 9:00 summarise last week's new leads", NOW, OFF);
    expect("error" in w).toBe(false);
    if ("error" in w) return;
    expect(w.repeat).toBe("week");
    expect(w.ask).toBe("summarise last week's new leads");
    // Monday 4 Jan 2027, 9:00 in Dhaka = 03:00 UTC
    expect(new Date(w.due).toISOString()).toBe("2027-01-04T03:00:00.000Z");
    const d = parseEvery("every day 8am list today's land checks", NOW, OFF);
    expect("error" in d ? d.error : d.repeat).toBe("day");
  });
  it("refuses one-off times, missing times and empty asks", () => {
    expect("error" in parseEvery("tomorrow 9:00 do it", NOW, OFF)).toBe(true);
    expect("error" in parseEvery("mon summarise", NOW, OFF)).toBe(true);
    expect("error" in parseEvery("mon 9:00 ok", NOW, OFF)).toBe(true);
    expect("error" in parseEvery("", NOW, OFF)).toBe(true);
  });
  it("is a cloud command, and plain words become it", () => {
    expect(parseCloudCommand("/every mon 9:00 summarise the leads")).toEqual({ op: "every", arg: "mon 9:00 summarise the leads" });
    expect(plainCommand("every Monday 9 AM send me a summary of new leads")).toBe("/every Monday 9 AM send me a summary of new leads");
    expect(plainEvery("every day 8:00 remind me to drink water")).toBeNull();
    expect(plainCommand("every flat in Gulshan is expensive")).toBeNull();
  });
  it("marks a job inside a reminder", () => {
    const t = JOB_PREFIX + "summarise the leads";
    expect(isJob(t)).toBe(true);
    expect(isJob("call Rahim")).toBe(false);
    expect(jobAsk(t)).toBe("summarise the leads");
    expect(jobLabel(t)).toBe("🛠 job: summarise the leads");
  });
});

describe("cloud /tidy", () => {
  it("parses /tidy and /tidy restore", () => {
    expect(parseMemoryCommand("/tidy")).toEqual({ op: "tidy" });
    expect(parseMemoryCommand("/tidy restore rahim-budget")).toEqual({ op: "tidy", restore: "rahim-budget" });
  });
  it("merges copies into the longest, oldest fact and leaves different facts alone", () => {
    const plan = tidyPlan([
      { slug: "rahim-budget", text: "Rahim's budget is 1.5 crore for a Bashundhara flat.", rev: 3 },
      { slug: "rahim-budget-2", text: "rahim's budget is 1.5 crore for a bashundhara flat", rev: 9 },
      { slug: "rahim-short", text: "budget is 1.5 crore", rev: 10 },
      { slug: "karim", text: "Karim wants a plot in Purbachal", rev: 4 },
      { slug: "yes", text: "yes", rev: 5 },
    ]);
    expect(plan).toEqual([
      { drop: "rahim-budget-2", keep: "rahim-budget" },
      { drop: "rahim-short", keep: "rahim-budget" },
    ]);
  });
  it("finds nothing to do in tidy memory", () => {
    expect(tidyPlan([{ slug: "a", text: "one fact here", rev: 1 }, { slug: "b", text: "another fact there", rev: 2 }])).toEqual([]);
  });
});

describe("leads for cloud jobs", () => {
  it("counts by channel and keyword and never shows phone numbers", () => {
    const t = leadsText([
      { username: "rumi", keyword: "price", comment: "call me 01711 223344 please", channel: "instagram", status: "new", at: 2 },
      { username: null, keyword: "price", comment: "how much?", channel: "facebook", status: "new", at: 1 },
    ]);
    expect(t).toContain("2 leads in the last 7 days.");
    expect(t).toContain("instagram · price: 1");
    expect(t).toContain("facebook · price: 1");
    expect(t).not.toContain("01711");
    expect(t).toContain("[number]");
    expect(leadsText([])).toBe("No new leads in the last 7 days.");
  });
});
