import { describe, expect, it } from "vitest";
import { agoText, extractOwner, isHoldReply, laptopOnline, route, safeEqual, statusText } from "../src/logic";

const upd = (from: number, chat: number, type: string, text?: string, extra: Record<string, unknown> = {}) => ({
  update_id: 1,
  message: { from: { id: from }, chat: { id: chat, type }, ...(text === undefined ? {} : { text }), ...extra },
});

describe("owner filter (same rule as telegram.rs)", () => {
  it("accepts only the owner's private text", () => {
    expect(extractOwner(upd(42, 42, "private", "hi"), 42)).toEqual({ text: "hi", forwarded: false });
    expect(extractOwner(upd(7, 7, "private", "hi"), 42)).toBeNull();
    expect(extractOwner(upd(42, -100, "supergroup", "hi"), 42)).toBeNull();
    expect(extractOwner(upd(7, 42, "private", "hi"), 42)).toBeNull();
    expect(extractOwner(upd(42, 42, "private"), 42)).toBeNull();
    expect(extractOwner({ update_id: 2, edited_message: {} }, 42)).toBeNull();
    expect(extractOwner(null, 42)).toBeNull();
  });
  it("flags forwards", () => {
    expect(extractOwner(upd(42, 42, "private", "/code x", { forward_origin: {} }), 42)?.forwarded).toBe(true);
  });
});

describe("routing", () => {
  const r = (t: string, f = false) => route({ text: t, forwarded: f }).kind;
  it("routes commands", () => {
    expect(r("/status")).toBe("status");
    expect(r("/status@work_bot")).toBe("status");
    expect(r("/help")).toBe("help");
    expect(r("/start")).toBe("help");
    expect(r("/skill mra-written-posts")).toBe("hold");
    expect(r("/code fix the build")).toBe("hold");
    expect(r("what is stamp duty?")).toBe("chat");
    expect(r("/status", true)).toBe("ignore_forward");
  });
  it("detects hold replies", () => {
    expect(isHoldReply("HOLD_FOR_LAPTOP")).toBe(true);
    expect(isHoldReply("  hold_for_laptop\n")).toBe(true);
    expect(isHoldReply("Stamp duty is 1%.")).toBe(false);
  });
});

describe("laptop state", () => {
  it("online window", () => {
    expect(laptopOnline(null, 1000, 90_000)).toBe(false);
    expect(laptopOnline(1000, 90_999, 90_000)).toBe(true);
    expect(laptopOnline(1000, 91_000, 90_000)).toBe(false);
  });
  it("status text", () => {
    expect(statusText(null, 0, 90_000, 2)).toContain("cloud mode");
    expect(statusText(null, 0, 90_000, 2)).toContain("2 message(s)");
    expect(statusText(0, 1000, 90_000, 0)).toContain("Laptop online");
    expect(agoText(0, 3 * 3600_000)).toBe("3 h ago");
  });
  it("safeEqual", () => {
    expect(safeEqual("abc", "abc")).toBe(true);
    expect(safeEqual("abc", "abd")).toBe(false);
    expect(safeEqual("abc", "abcd")).toBe(false);
    expect(safeEqual("", "x")).toBe(false);
  });
});
