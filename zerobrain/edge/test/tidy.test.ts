import { describe, expect, it } from "vitest";
import { HOUR, dueOnce } from "../src/tidy";
import { d1 } from "./d1";

describe("dueOnce (hourly clean-up claim)", () => {
  it("lets the first caller in, then nobody until the hour has passed", async () => {
    const DB = d1();
    const t = 1_800_000_000_000;
    expect(await dueOnce(DB, "tidy_x", HOUR, t)).toBe(true);
    expect(await dueOnce(DB, "tidy_x", HOUR, t + 60_000)).toBe(false);
    expect(await dueOnce(DB, "tidy_x", HOUR, t + HOUR - 1)).toBe(false);
    expect(await dueOnce(DB, "tidy_x", HOUR, t + HOUR)).toBe(true);
  });
  it("keeps separate jobs apart", async () => {
    const DB = d1();
    expect(await dueOnce(DB, "tidy_a", HOUR, 5 * HOUR)).toBe(true);
    expect(await dueOnce(DB, "tidy_b", HOUR, 5 * HOUR)).toBe(true);
  });
});
