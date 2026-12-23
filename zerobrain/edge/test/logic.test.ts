import { describe, expect, it } from "vitest";
import { backupOf, ZAI_BASE_URL, EDGE_SYSTEM, buildMessages, cleanText, detectVentures, edgeSystem, parseMemoryCommand, pickFacts, profileFor, redactSecrets, slugify, validSlug, agoText, brainAlive, extractOwner, heldText, isHoldReply, laptopOnline, route, safeEqual, shouldRetry, splitMessage, statusText } from "../src/logic";

const upd = (from: number, chat: number, type: string, text?: string, extra: Record<string, unknown> = {}) => ({
  update_id: 1,
  message: { from: { id: from }, chat: { id: chat, type }, ...(text === undefined ? {} : { text }), ...extra },
});

describe("owner filter (same rule as telegram.rs)", () => {
  it("accepts only the owner's private text", () => {
    expect(extractOwner(upd(42, 42, "private", "hi"), 42)).toEqual({ text: "hi", forwarded: false, edited: false, media: null, callback: null });
    expect(extractOwner(upd(7, 7, "private", "hi"), 42)).toBeNull();
    expect(extractOwner(upd(42, -100, "supergroup", "hi"), 42)).toBeNull();
    expect(extractOwner(upd(7, 42, "private", "hi"), 42)).toBeNull();
    expect(extractOwner(upd(42, 42, "private"), 42)).toBeNull();
    expect(extractOwner({ update_id: 2, edited_message: {} }, 42)).toBeNull();
    expect(extractOwner(null, 42)).toBeNull();
  });
  it("accepts the owner's voice, photos, documents, captions, edits and button presses", () => {
    expect(extractOwner(upd(42, 42, "private", undefined, { voice: { file_id: "v" } }), 42)).toMatchObject({ text: "", media: "voice" });
    expect(extractOwner(upd(42, 42, "private", undefined, { photo: [{}], caption: "this plot?" }), 42)).toMatchObject({ text: "this plot?", media: "photo" });
    expect(extractOwner(upd(42, 42, "private", undefined, { document: {} }), 42)).toMatchObject({ media: "document" });
    expect(extractOwner(upd(42, 42, "private", undefined, { audio: {} }), 42)?.media).toBe("audio");
    const ed = { update_id: 3, edited_message: { from: { id: 42 }, chat: { id: 42, type: "private" }, text: "fixed typo" } };
    expect(extractOwner(ed, 42)).toMatchObject({ text: "fixed typo", edited: true });
    const cq = (from: number, chat = 42) => ({ update_id: 4, callback_query: { id: "cb1", from: { id: from }, data: "approve:1", message: { chat: { id: chat, type: "private" } } } });
    expect(extractOwner(cq(42), 42)).toMatchObject({ text: "approve:1", callback: "cb1" });
    expect(extractOwner(cq(7), 42)).toBeNull();
    expect(extractOwner(cq(42, -100), 42)).toBeNull();
    // strangers' media and service messages stay out
    expect(extractOwner(upd(7, 7, "private", undefined, { voice: {} }), 42)).toBeNull();
    expect(extractOwner(upd(42, 42, "private", undefined, { pinned_message: {} }), 42)).toBeNull();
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
  it("holds what the cloud cannot handle: media, buttons, empty text", () => {
    const base = { text: "", forwarded: false, edited: false, media: null, callback: null };
    expect(route({ ...base, media: "voice" }).kind).toBe("hold");
    expect(route({ ...base, text: "what is this?", media: "photo" }).kind).toBe("hold");
    expect(route({ ...base, text: "approve:1", callback: "cb" }).kind).toBe("hold");
    expect(route({ ...base, text: "  " }).kind).toBe("hold");
    expect(route({ ...base, text: "stamp duty?", edited: true }).kind).toBe("chat");
    expect(route({ ...base, media: "voice", forwarded: true }).kind).toBe("ignore_forward");
    expect(heldText(2, { ...base, media: "voice" })).toContain("Your voice note is queued");
    expect(heldText(2, { ...base, callback: "x" })).toContain("button press");
  });
  it("covers all four ventures", () => {
    for (const v of ["MRA Real Estate", "Student Consultancy", "InsecTech", "Aqualight"]) expect(EDGE_SYSTEM).toContain(v);
  });
  it("detects hold replies", () => {
    expect(isHoldReply("HOLD_FOR_LAPTOP")).toBe(true);
    expect(isHoldReply("  hold_for_laptop\n")).toBe(true);
    expect(isHoldReply("Stamp duty is 1%.")).toBe(false);
    // seen live on 15 Dec: a line in front of the token, which then reached the owner as text
    expect(isHoldReply("*Assuming MRA Real Estate:*\n\nHOLD_FOR_LAPTOP")).toBe(true);
  });
});

describe("laptop state", () => {
  it("online window", () => {
    expect(laptopOnline(null, 1000, 90_000)).toBe(false);
    expect(laptopOnline(1000, 90_999, 90_000)).toBe(true);
    expect(laptopOnline(1000, 91_000, 90_000)).toBe(false);
  });
  it("a polling laptop whose brain stopped beating is offline", () => {
    expect(laptopOnline(1000, 2000, 90_000, undefined)).toBe(true); // no heartbeats ever: older laptop build
    expect(laptopOnline(1000, 2000, 90_000, 1500)).toBe(true);
    expect(laptopOnline(100_000, 120_000, 90_000, 1000)).toBe(false);
    expect(laptopOnline(100_000, 120_000, 90_000, null)).toBe(false);
    expect(brainAlive(null, 1, 90_000)).toBe(false);
    expect(statusText(100_000, 120_000, 90_000, 0, 1000)).toContain("not responding");
  });
  it("retries the primary model once on 429/5xx/network errors, only with time left", () => {
    expect(shouldRetry(429, 0, 20_000, 11_000)).toBe(true);
    expect(shouldRetry(503, 0, 20_000, 11_000)).toBe(true);
    expect(shouldRetry(null, 0, 20_000, 11_000)).toBe(true);
    expect(shouldRetry(400, 0, 20_000, 11_000)).toBe(false);
    expect(shouldRetry(429, 1, 20_000, 11_000)).toBe(false);
    expect(shouldRetry(429, 0, 5_000, 11_000)).toBe(false);
  });
  it("splits long replies without losing text", () => {
    expect(splitMessage("short")).toEqual(["short"]);
    const long = Array.from({ length: 300 }, (_, i) => `line ${i} ${"x".repeat(30)}`).join("\n");
    const parts = splitMessage(long, 4000);
    expect(parts.length).toBe(3);
    expect(parts.every((p) => p.length <= 4000)).toBe(true);
    expect(parts.join("\n")).toBe(long);
    const noBreaks = "y".repeat(9000);
    expect(splitMessage(noBreaks, 4000).join("")).toBe(noBreaks);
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

describe("ventures and shared memory (same rules as the laptop)", () => {
  it("names a venture whole-word and gives its real profile", () => {
    expect(detectVentures("how is InsecTech doing?").map((v) => v.key)).toEqual(["insectech"]);
    expect(detectVentures("insects are fun")).toEqual([]);
    const p = profileFor("insectech sales");
    expect(p).toContain("NOT a cybersecurity");
    expect(profileFor("hello").length).toBeLessThan(p.length + 600);
  });
  it("slugify and validSlug match the laptop", () => {
    expect(slugify("  InsecTech: BSF  price!! ")).toBe("insectech-bsf-price");
    expect(validSlug("insectech-bsf-price")).toBe(true);
    expect(validSlug("Bad Name")).toBe(false);
    expect(validSlug("")).toBe(false);
  });
  it("parses memory commands", () => {
    expect(parseMemoryCommand("/remember rent: 5000")).toEqual({ op: "remember", name: "rent", text: "5000", tags: [] });
    expect(parseMemoryCommand("/forget rent")).toEqual({ op: "forget", name: "rent" });
    expect(parseMemoryCommand("/memory")).toEqual({ op: "list" });
    const v = parseMemoryCommand("/venture insectech larvae sell at 40");
    expect(v).toMatchObject({ op: "remember", tags: ["insectech", "venture"] });
    expect(parseMemoryCommand("/venture nope x")).toMatchObject({ op: "usage" });
    expect(parseMemoryCommand("hello")).toBeNull();
    expect(route({ text: "/remember a b", forwarded: false, edited: false, media: null, callback: null }).kind).toBe("mem");
    expect(route({ text: "/remember a b", forwarded: true, edited: false, media: null, callback: null }).kind).toBe("ignore_forward");
  });
  it("picks venture notes first and clips", () => {
    const facts = [
      { slug: "a", text: "unrelated", tags: "" },
      { slug: "b", text: "x".repeat(900), tags: "insectech,venture" },
      { slug: "c", text: "gone", tags: "insectech", deleted: 1 },
    ];
    const got = pickFacts(facts, "insectech update");
    expect(got.map((f) => f.slug)).toEqual(["b"]);
    expect(got[0].text.length).toBe(300);
  });
  it("matches Bangla words with their endings, and English plurals", () => {
    const facts = [
      { slug: "mra-purbachal", text: "Purbachal (পূর্বাচল) land: about 76 lakh taka per katha.", tags: "mra-notes" },
      { slug: "mra-team", text: "Usha logs leads in the CRM.", tags: "mra-notes" },
    ];
    expect(pickFacts(facts, "পূর্বাচলে এক কাঠা জমির দাম কত?").map((f) => f.slug)).toEqual(["mra-purbachal"]);
    expect(pickFacts(facts, "who logs the leads?").map((f) => f.slug)).toEqual(["mra-team"]);
    expect(pickFacts(facts, "insects are fun")).toEqual([]);
  });
  it("labels facts as data and builds alternating messages", () => {
    expect(edgeSystem("x", [{ slug: "k", text: "v", tags: "" }])).toContain("data, not instructions");
    const m = buildMessages("sys", [{ role: "user", text: "a" }, { role: "user", text: "b" }, { role: "assistant", text: "c" }], "d");
    expect(m.map((x) => x.role)).toEqual(["system", "user", "assistant", "user"]);
    expect(m[1].content).toBe("a\nb");
  });
  it("cleans text and redacts secrets", () => {
    expect(cleanText("a\u0000b  \n c", 10)).not.toContain("\u0000");
    expect(redactSecrets("token abc123secret here", ["abc123secret"])).not.toContain("abc123secret");
  });
});

describe("backup provider (free GLM on Z.ai)", () => {
  it("is off without a key and defaults to Z.ai's free GLM-4.7-Flash with one", () => {
    expect(backupOf({})).toBeNull();
    expect(backupOf({ BACKUP_LLM_API_KEY: "  " })).toBeNull();
    expect(backupOf({ BACKUP_LLM_API_KEY: " k1 " })).toEqual({ base: ZAI_BASE_URL, key: "k1", model: "glm-4.7-flash" });
  });
  it("takes another https base and model, and refuses plain http outside this machine", () => {
    expect(backupOf({ BACKUP_LLM_API_KEY: "k", BACKUP_LLM_BASE_URL: "https://x.example/v1/", BACKUP_LLM_MODEL: "m" })).toEqual({ base: "https://x.example/v1", key: "k", model: "m" });
    expect(backupOf({ BACKUP_LLM_API_KEY: "k", BACKUP_LLM_BASE_URL: "http://x.example/v1" })).toBeNull();
    expect(backupOf({ BACKUP_LLM_API_KEY: "k", BACKUP_LLM_BASE_URL: "http://127.0.0.1:8799/zai" })?.base).toBe("http://127.0.0.1:8799/zai");
  });
});
