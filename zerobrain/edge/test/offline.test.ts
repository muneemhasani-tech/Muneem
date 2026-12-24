import { describe, expect, it } from "vitest";
import { cloudPosts, isPostsAsk, mirrorReply, parseMirror, renderNotes, similarity, unbackedFigures, validatePost, wantsNotes, wrongAsFix, type PostsKit } from "../src/offline";

const at = Date.UTC(2026, 11, 23, 9, 42); // 3:42 PM in Dhaka
const kit = (over: Partial<PostsKit> = {}): PostsKit => ({
  skill: "mra-written-posts",
  brand: "MRA",
  platforms: [
    { key: "x", label: "X", count: 1, max_chars: 280, shape: "x", no_hashtags: true },
    { key: "linkedin", label: "LinkedIn", count: 1, max_chars: 3000, shape: "linkedin", no_hashtags: false },
  ],
  banned: ["leverage"],
  hedges: ["might"],
  allowed_phrases: [],
  disclaimer: null,
  cta_required: [],
  repeat_threshold: 0.6,
  messages: [{ role: "system", content: "rules" }, { role: "user", content: "write" }],
  sources: "A 1,200 sqft flat in Bashundhara is ৳1.2 crore. Stamp duty is 1.5%.",
  recent: [{ platform: "x", text: "Buying in Bashundhara this winter? Check the khatian before you pay a deposit." }],
  last_batch: null,
  ...over,
});
const li = "Check the khatian first.\n\nA clean khatian saves months of trouble at the registry.\n\nAsk us for the checklist.\n\n#Dhaka #RealEstate #MRA";

describe("laptop mirror", () => {
  const m = parseMirror({ at, texts: { "/tasks": "1. Call the bank", "/evil": "x" }, posts: null })!;
  it("keeps only the known commands", () => expect(Object.keys(m.texts)).toEqual(["/tasks"]));
  it("answers a mirrored command with when the laptop wrote it", () => {
    const r = mirrorReply(m, "/tasks", at + 60_000)!;
    expect(r).toContain("1. Call the bank");
    expect(r).toContain("today at 3:42 PM");
  });
  it("leaves commands with arguments and unknown ones to the laptop", () => {
    expect(mirrorReply(m, "/tasks done 1", at)).toBeNull();
    expect(mirrorReply(m, "/jobs", at)).toBeNull();
    expect(mirrorReply(null, "/tasks", at)).toBeNull();
  });
  it("rejects something that is not a mirror", () => expect(parseMirror({ texts: {} })).toBeNull());
});

describe("small offline commands", () => {
  it("/wrong is /fix", () => {
    expect(wrongAsFix("/wrong")).toBe("/fix");
    expect(wrongAsFix("/wrong the date was the 5th")).toBe("/fix the date was the 5th");
    expect(wrongAsFix("/wrongly")).toBeNull();
  });
  it("spots an ask for posts but not for pictures", () => {
    expect(isPostsAsk("give me posts for mra")).toBe(true);
    expect(isPostsAsk("/skill mra-written-posts")).toBe(true);
    expect(isPostsAsk("write instagram carousel posts")).toBe(false);
    expect(isPostsAsk("what posts did well last week")).toBe(false);
  });
});

describe("post checks", () => {
  const k = kit();
  it("passes a clean LinkedIn post", () => expect(validatePost(li, k.platforms[1], k)).toEqual([]));
  it("catches dashes, banned words, hedges and invented numbers", () => {
    const v = validatePost("We leverage data \u2014 prices might rise 20%.", k.platforms[0], k).join(" | ");
    expect(v).toMatch(/dash/);
    expect(v).toMatch(/leverage/);
    expect(v).toMatch(/might/);
    expect(v).toMatch(/statistic-like/);
  });
  it("finds repeats", () => expect(similarity(k.recent[0].text, "Buying in Bashundhara this winter? Check the khatian before you pay.")).toBeGreaterThan(0.6));
  it("backs figures only with the notes", () => {
    expect(unbackedFigures("A flat for ৳1.2 crore and 1.5% stamp duty.", k.sources)).toEqual([]);
    expect(unbackedFigures("Only ৳90 lakh and 2% duty.", k.sources)).toEqual(["BDT 9,000,000", "2%"]);
  });
});

describe("cloud posts", () => {
  it("hands out the laptop's batch once", async () => {
    const k = kit({ last_batch: { date: "2026-12-23", at, messages: ["X\n\n1. hi"] } });
    const first = await cloudPosts(k, { now: at + 3600_000, servedAt: 0, write: async () => null });
    expect(first.served).toBe(at);
    expect(first.messages[1]).toBe("X\n\n1. hi");
    const again = await cloudPosts(k, { now: at + 3600_000, servedAt: at, write: async () => null });
    expect(again.served).toBeUndefined();
  });
  it("writes new posts, drops the ones that break rules and asks again once", async () => {
    const replies = [
      JSON.stringify({ x: [{ topic: "a", text: "We leverage data." }], linkedin: [{ topic: "b", text: li }] }),
      JSON.stringify({ x: [{ topic: "c", text: "Registry week is quiet. A good time to check papers." }] }),
    ];
    let calls = 0;
    const r = await cloudPosts(kit(), { now: at, servedAt: 0, write: async () => replies[calls++] });
    expect(calls).toBe(2);
    expect(r.messages[0]).toContain("2 of 2 drafts passed");
    expect(r.messages.join("\n")).toContain("Registry week is quiet");
    expect(r.messages.join("\n")).not.toContain("leverage");
  });
  it("says so when nothing passes", async () => {
    const r = await cloudPosts(kit(), { now: at, servedAt: 0, write: async () => "no json" });
    expect(r.messages[0]).toMatch(/couldn't write posts/);
  });
});

describe("cloud meeting notes", () => {
  it("wants notes only for the caption notes", () => {
    expect(wantsNotes({ message: { voice: {}, caption: "notes" } })).toBe(true);
    expect(wantsNotes({ message: { voice: {}, caption: "remind me" } })).toBe(false);
  });
  it("lays out the notes", () => {
    const n = renderNotes('```json\n{"title":"REHAB stall","summary":["Stall 12 booked"],"decisions":["Take stall 12"],"action_items":[{"what":"Pay deposit","owner":"Me","due":"Friday"}]}\n```')!;
    expect(n).toContain("REHAB stall");
    expect(n).toContain("• Take stall 12");
    expect(n).toContain("Pay deposit (you), by Friday");
    expect(renderNotes("nothing")).toBeNull();
  });
});
