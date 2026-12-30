// The post queue (scheduler.ts) against a real SQLite stand-in for D1 and a recorded fetch: schedule parsing in
// his time zone, each platform's publish flow by exact URL and body, limits, errors, and the /queue buttons.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { bodyOf, graphErr, mockFetch, res, type Call } from "./fetchmock";
import { cloudRoute, parseCloudCommand, tzOffsetMinutes } from "../src/extras";
import { Budget, refreshToken } from "../src/instagram";
import { cleanEnv } from "../src/index";
import { KV_MAX_BYTES, KV_MEDIA_TTL_S, kvMedia } from "../src/kvmedia";
import {
  AUTO,
  R2_SETUP,
  checkPost,
  liEscape,
  missingLine,
  parseSchedule,
  queueCommand,
  schedSchema,
  schedTick,
  scheduleCommand,
  scheduleStored,
  storeDesign,
  postingCheck,
  serveMedia,
  albumPart,
  threadsLength,
  type SchedDeps,
  type SchedEnv,
} from "../src/scheduler";

const IG_TOKEN = "IGTOKEN_test_0001xyz";
const FB_TOKEN = "FBTOKEN_test_0002xyz";
const TH_TOKEN = "THTOKEN_test_0003xyz";
const LI_TOKEN = "LITOKEN_test_0004xyz";
const ENV: SchedEnv = {
  IG_ACCESS_TOKEN: IG_TOKEN,
  IG_USER_ID: "1789",
  FB_PAGE_ID: "PAGE1",
  FB_PAGE_TOKEN: FB_TOKEN,
  THREADS_USER_ID: "TH1",
  THREADS_TOKEN: TH_TOKEN,
  LINKEDIN_TOKEN: LI_TOKEN,
  LINKEDIN_PERSON_URN: "urn:li:person:abc123",
  WEBHOOK_SECRET: "whsec_test_abcdef",
};
const TOKENS = [IG_TOKEN, FB_TOKEN, TH_TOKEN, LI_TOKEN];
const IG = "https://graph.instagram.com/v25.0";
const FB = "https://graph.facebook.com/v25.0";
const TH = "https://graph.threads.com/v1.0"; // the host in Meta's Threads docs (24 Dec 2026)
const T0 = Date.UTC(2026, 11, 19, 6, 0); // Saturday 19 Dec 2026, 12:00 in Dhaka
const OFF = tzOffsetMinutes("+06:00");
const IMG = "https://cdn.example.com/listing.jpg";
const VID = "https://cdn.example.com/tour.mp4";

let DB: any;
let T: number;
let sent: Array<{ text: string; markup?: any }>;
let logs: string[];
let bucket: Map<string, { bytes: Uint8Array; type: string }>;

beforeEach(async () => {
  DB = d1();
  T = T0;
  sent = [];
  logs = [];
  bucket = new Map();
  vi.spyOn(console, "log").mockImplementation((...a: unknown[]) => void logs.push(a.map(String).join(" ")));
  await schedSchema(DB);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

const MEDIA = {
  put: async (k: string, bytes: Uint8Array, o: any) => void bucket.set(k, { bytes, type: o?.httpMetadata?.contentType }),
  get: async (k: string) => {
    const v = bucket.get(k);
    return v ? { body: v.bytes, httpMetadata: { contentType: v.type }, arrayBuffer: async () => v.bytes.buffer } : null;
  },
  delete: async (k: string) => void bucket.delete(k),
} as any;

function deps(over: Partial<SchedEnv> = {}): SchedDeps {
  return {
    DB,
    env: { ...ENV, ...over },
    now: () => T,
    off: OFF,
    send: async (text, markup) => (sent.push({ text, markup }), true),
    tgFile: async () => new Uint8Array([0xff, 0xd8, 0xff, 1, 2, 3]),
    origin: async () => "https://zb.example.workers.dev",
  };
}
const posts = (calls: Call[]) => calls.filter((c) => c.method === "POST");
function noLeaks(calls: Call[]) {
  for (const s of sent) for (const t of TOKENS) expect(s.text + JSON.stringify(s.markup ?? {})).not.toContain(t);
  for (const l of logs) for (const t of TOKENS) expect(l).not.toContain(t);
  // Meta and LinkedIn get tokens in a header; Threads, as its docs show, in the form body or the query of a GET
  for (const c of calls) if (c.method !== "GET" || !c.url.startsWith(TH)) for (const t of TOKENS) expect(c.url).not.toContain(t);
}
/** Run the cron at T, then move the clock one minute. */
async function tick(d = deps()) {
  await schedTick(d);
  T += 60_000;
}
/** /schedule, then his ✅ Approve tap, as he does it in Telegram. */
async function scheduleOk(d: SchedDeps, arg: string, update: any) {
  const out = await scheduleCommand(d, arg, update);
  const id = out.text.match(/^🗓 #(\d+)/)?.[1];
  if (id) expect((await queueCommand(d, `ok ${id}`)).text).toContain(`✅ Approved. Post #${id}`);
  return out;
}
const result = async (platform: string) => DB.prepare("SELECT * FROM sched_results WHERE platform = ?").bind(platform).first();

describe("reading /schedule in his time zone (Asia/Dhaka via TZ_OFFSET)", () => {
  it("tomorrow 9am, fri 18:30, in 2h, now; platforms; the caption on the same or the next line", () => {
    expect(OFF).toBe(360);
    expect(parseSchedule("tomorrow 9am ig fb New listing in Bashundhara", T0, OFF)).toEqual({ due: Date.UTC(2026, 11, 20, 3, 0), platforms: ["instagram", "facebook"], caption: "New listing in Bashundhara", urls: [] });
    expect(parseSchedule("fri 18:30 all\nLine one\nLine two", T0, OFF)).toEqual({ due: Date.UTC(2026, 11, 25, 12, 30), platforms: AUTO, caption: "Line one\nLine two", urls: [], all: true });
    expect(AUTO).toEqual(["instagram", "facebook", "threads"]); // no LinkedIn in "all", at his request
    expect(parseSchedule("in 2h threads, li: Short post", T0, OFF)).toMatchObject({ due: T0 + 2 * 3_600_000, platforms: ["threads", "linkedin"], caption: "Short post" });
    expect(parseSchedule("now x tiktok Caption", T0, OFF)).toMatchObject({ due: T0, platforms: ["x", "tiktok"] });
    expect(parseSchedule("tonight ig", T0, OFF)).toMatchObject({ due: Date.UTC(2026, 11, 19, 14, 0), caption: "" });
  });
  it("takes media links on their own line out of the caption; a page link stays in it", () => {
    const p = parseSchedule(`tomorrow 9am ig\nNew flat\nhttps://example.com/listing\n${IMG}\nmedia: ${VID}`, T0, OFF);
    expect(p).toMatchObject({ caption: "New flat\nhttps://example.com/listing", urls: [IMG, VID] });
  });
  it("explains what is wrong", () => {
    expect((parseSchedule("tomorrow 9am Caption only", T0, OFF) as any).error).toContain("Which platforms?");
    expect((parseSchedule("every day 9:00 ig x", T0, OFF) as any).error).toContain("once");
    expect((parseSchedule("", T0, OFF) as any).error).toContain("Usage: /schedule");
    expect((parseSchedule("banana ig", T0, OFF) as any).error).toContain("Usage: /schedule");
  });
  it("checks each platform's rules and secrets before anything is queued", () => {
    expect(checkPost(["instagram"], "hi", [], ENV)).toEqual(["Instagram needs a photo or a video."]);
    expect(checkPost(["threads"], "x".repeat(501), [], ENV)).toEqual(["Threads takes at most 500 characters; this caption has 501."]);
    expect(checkPost(["x", "tiktok"], "hi", [{ kind: "video" }], {})).toEqual([]); // copy-ready: no secret needed
    expect(missingLine("facebook", { FB_PAGE_ID: "1" })).toBe("Facebook needs FB_PAGE_TOKEN: in zerobrain/edge run npx wrangler secret put FB_PAGE_TOKEN -c wrangler.live.toml (a Page token with pages_manage_posts, from Graph API Explorer: a long-lived user token, then /me/accounts).");
    expect(missingLine("linkedin", ENV)).toBeNull();
    expect(liEscape("Call (now) #MRA")).toBe("Call \\(now\\) \\#MRA");
  });
});

describe("queueing from Telegram", () => {
  it("shows the exact text and time, and waits for Approve (then Post now / Move / Delete)", async () => {
    const out = await scheduleCommand(deps(), `tomorrow 9am ig fb\nNew listing, 3 beds.\n${IMG}`, null);
    expect(out.text).toBe("🗓 #1 Sun 20 Dec 09:00 (your time) on Instagram, Facebook. 1 photo.\nText, exactly as it will go:\nNew listing, 3 beds.\n\nNothing goes out until you tap ✅ Approve.");
    expect(out.markup.inline_keyboard[0].map((b: any) => b.callback_data)).toEqual(["c:/queue ok 1", "c:/queue move 1", "c:/queue del 1"]);
    const ok = await queueCommand(deps(), "ok 1");
    expect(ok.text).toBe("✅ Approved. Post #1 goes out Sun 20 Dec 09:00 (your time) on Instagram, Facebook.");
    expect(ok.markup.inline_keyboard[0].map((b: any) => b.callback_data)).toEqual(["c:/queue now 1", "c:/queue move 1", "c:/queue del 1"]);
  });
  it("refuses, in one line each, what can't go out", async () => {
    const out = await scheduleCommand(deps({ FB_PAGE_TOKEN: "" }), "tomorrow 9am ig fb Text only", null);
    expect(out.text).toBe(`Not queued:\nInstagram needs a photo or a video.\n${missingLine("facebook", { FB_PAGE_ID: "PAGE1" })}`);
    expect((await DB.prepare("SELECT COUNT(*) AS n FROM sched_posts").first()).n).toBe(0);
  });
  it("keeps a photo he sends in R2 (copied server-side) and serves it at a random /m/ link", async () => {
    const update = { message: { caption: "/schedule tomorrow 9am ig Sunset view", photo: [{ file_id: "small", file_size: 100 }, { file_id: "big", file_size: 2000 }] } };
    const noR2 = await scheduleCommand(deps(), "tomorrow 9am ig Sunset view", update);
    expect(noR2.text).toContain(R2_SETUP);
    const out = await scheduleCommand(deps({ MEDIA }), "tomorrow 9am ig Sunset view", update);
    expect(out.text).toContain("1 photo");
    const m = await DB.prepare("SELECT r2_key, kind, mime FROM sched_media").first();
    expect(m.r2_key).toMatch(/^[A-Za-z0-9_-]{32}$/);
    const r = await serveMedia({ MEDIA }, m.r2_key);
    expect(r.headers.get("content-type")).toBe("image/jpeg");
    expect([...new Uint8Array(await r.arrayBuffer())]).toEqual([0xff, 0xd8, 0xff, 1, 2, 3]);
    expect((await serveMedia({ MEDIA }, "../etc")).status).toBe(404);
  });
  it("a post scheduled for later that reaches its time unapproved gets one reminder; a 'now' post gets none", async () => {
    mockFetch([]);
    await scheduleCommand(deps(), "now fb Right away", null);
    await scheduleCommand(deps(), "now fb Later one", null);
    // make the second one a post that was scheduled 3 hours ahead and is now due
    await DB.prepare("UPDATE sched_posts SET created_at = ?, due_at = ? WHERE caption LIKE '%Later one%'").bind(T - 3 * 3_600_000, T - 1000).run();
    sent.length = 0;
    await tick();
    await tick();
    const nudges = sent.filter((s) => s.text.includes("you haven't approved it"));
    expect(nudges).toHaveLength(1);
    expect(nudges[0].text).toContain("#2");
    expect((await DB.prepare("SELECT COUNT(*) AS n FROM sched_results").first()).n).toBe(0);
  });

  it("without R2, the free KV store keeps the video he sends and serves it at the /m/ link (cleanEnv binds it)", async () => {
    const kv = new Map<string, { v: ArrayBuffer; meta: any; ttl?: number }>();
    const MEDIA_KV = {
      put: async (k: string, v: ArrayBuffer, o: any) => void kv.set(k, { v, meta: o?.metadata, ttl: o?.expirationTtl }),
      getWithMetadata: async (k: string) => (kv.has(k) ? { value: kv.get(k)!.v, metadata: kv.get(k)!.meta } : { value: null, metadata: null }),
      delete: async (k: string) => void kv.delete(k),
    } as any;
    const env = cleanEnv({ ...(ENV as any), MEDIA_KV }) as any;
    expect(env.MEDIA).toBeTruthy();
    const update = { message: { caption: "/schedule now fb Buying costs", video: { file_id: "V1", file_size: 6, mime_type: "video/mp4", file_name: "set3.mp4" } } };
    const out = await scheduleCommand({ ...deps(), env }, "now fb Buying costs", update);
    expect(out.text).not.toContain(R2_SETUP);
    const m = await DB.prepare("SELECT r2_key, kind FROM sched_media").first();
    expect(m.kind).toBe("video");
    const stored = kv.get(`sched/${m.r2_key}`)!;
    expect(stored.ttl).toBe(KV_MEDIA_TTL_S);
    const r = await serveMedia(env, m.r2_key);
    expect(r.headers.get("content-type")).toBe("video/mp4");
    expect([...new Uint8Array(await r.arrayBuffer())]).toEqual([0xff, 0xd8, 0xff, 1, 2, 3]);
    // an R2 bucket, when there is one, is used instead
    expect(cleanEnv({ ...(ENV as any), MEDIA, MEDIA_KV }).MEDIA).toBe(MEDIA);
  });

  it("the KV store refuses a file over KV's 25 MiB limit instead of storing part of it", async () => {
    const store = kvMedia({ put: async () => {}, getWithMetadata: async () => ({ value: null }), delete: async () => {} } as any);
    await expect(store.put("k", new Uint8Array(KV_MAX_BYTES + 1))).rejects.toThrow("too big");
    expect(await store.get("k")).toBeNull();
  });

  it("adds the other photos of an album to the post", async () => {
    const first = { message: { media_group_id: "G1", date: T0 / 1000, caption: "/schedule tomorrow 9am ig Two views", photo: [{ file_id: "a" }] } };
    await scheduleCommand(deps({ MEDIA }), "tomorrow 9am ig Two views", first);
    const out = await albumPart(deps({ MEDIA }), { message: { media_group_id: "G1", date: T0 / 1000, photo: [{ file_id: "b" }] } });
    expect((out as any).text).toBe("📎 Added to post #1 (2 items now).");
    expect(await albumPart(deps({ MEDIA }), { message: { media_group_id: "G9", date: T0 / 1000, photo: [{ file_id: "c" }] } })).toBe("wait");
    expect(await albumPart(deps({ MEDIA }), { message: { photo: [{ file_id: "d" }] } })).toBeNull();
  });
  it("photos sent before the posting buttons join the post; one album on several platforms is downloaded once", async () => {
    let downloads = 0;
    const d = { ...deps({ MEDIA }), tgFile: async () => (downloads++, new Uint8Array([0xff, 0xd8, 0xff, 1])), stored: new Map() };
    const more = [{ message: { photo: [{ file_id: "b" }] } }, { message: { photo: [{ file_id: "c" }] } }];
    await scheduleCommand(d, "tomorrow 9am ig\nCaption one", { message: { photo: [{ file_id: "a" }] } }, false, more);
    await scheduleCommand(d, "tomorrow 9am fb\nCaption two", { message: { photo: [{ file_id: "a" }] } }, false, more);
    const rows = DB.raw.prepare("SELECT post_id, r2_key, kind FROM sched_media ORDER BY id").all() as any[];
    expect(rows.map((r) => r.post_id)).toEqual([1, 1, 1, 2, 2, 2]);
    expect(rows.slice(0, 3).map((r) => r.r2_key)).toEqual(rows.slice(3).map((r) => r.r2_key));
    expect(downloads).toBe(3);
    // an 11-photo album on Instagram is refused before anything is kept
    const eleven = Array.from({ length: 10 }, (_, i) => ({ message: { photo: [{ file_id: `x${i}` }] } }));
    expect((await scheduleCommand(d, "tomorrow 9am ig\nToo many", { message: { photo: [{ file_id: "x" }] } }, false, eleven)).text).toMatch(/at most 10/);
  });
  it("a photo still in a later post is not cleaned up with a finished post that shares it", async () => {
    const d = { ...deps({ MEDIA }), stored: new Map() };
    await scheduleCommand(d, "tomorrow 9am ig\nOne", { message: { photo: [{ file_id: "a" }] } });
    await scheduleCommand(d, "tomorrow 9am fb\nTwo", { message: { photo: [{ file_id: "a" }] } });
    DB.raw.prepare("UPDATE sched_posts SET state = 'done', done_at = ? WHERE id = 1").run(T - 3 * 86_400_000);
    DB.raw.prepare("UPDATE sched_posts SET state = 'queued' WHERE id = 2").run();
    const key = (DB.raw.prepare("SELECT r2_key FROM sched_media WHERE post_id = 1").get() as any).r2_key;
    await schedTick(deps({ MEDIA }));
    expect((DB.raw.prepare("SELECT r2_key FROM sched_media WHERE post_id = 1").get() as any).r2_key).toBe(key);
    // once the other post is finished too, the photo goes
    DB.raw.prepare("UPDATE sched_posts SET state = 'done', done_at = ? WHERE id = 2").run(T - 3 * 86_400_000);
    await schedTick(deps({ MEDIA }));
    expect((DB.raw.prepare("SELECT r2_key FROM sched_media WHERE post_id = 1").get() as any).r2_key).toBeNull();
  });
  it("an album photo is answered at once unless he is scheduling an album right now", async () => {
    expect(await albumPart(deps({ MEDIA }), { message: { media_group_id: "G5", date: T0 / 1000, photo: [{ file_id: "x" }] } })).toBeNull();
  });
  it("routes /schedule (also as a photo or video caption), /queue and /ig to the cloud, laptop on or off", () => {
    expect(parseCloudCommand("/ig rules")).toEqual({ op: "ig", arg: "rules" });
    expect(parseCloudCommand("/queue move 3 in 1h")).toEqual({ op: "queue", arg: "move 3 in 1h" });
    const inc = (o: object) => ({ text: "", forwarded: false, edited: false, media: null, callback: null, ...o });
    expect(cloudRoute(inc({ media: "photo", text: "/schedule now ig Hi" }))).toEqual({ kind: "cloud", cmd: { op: "schedule", arg: "now ig Hi" } });
    expect(cloudRoute(inc({ media: "video", text: "/schedule now ig Tour" }))).toEqual({ kind: "cloud", cmd: { op: "schedule", arg: "now ig Tour" } });
    expect(cloudRoute(inc({ media: "photo", text: "what is this?" }))).toEqual({ kind: "photo" });
    // since 25 Dec 2026 a video with no command opens the posting buttons in the cloud (postwiz.ts); "notes"
    // recordings and other commands still go to the laptop
    expect(cloudRoute(inc({ media: "video", text: "" }))).toEqual({ kind: "video" });
    expect(cloudRoute(inc({ media: "video", text: "notes" }))).toBeNull();
    expect(cloudRoute(inc({ media: "video", text: "/edit tighten" }))).toBeNull();
    expect(cloudRoute(inc({ callback: "1", text: "c:/queue now 4" }))).toEqual({ kind: "cloud", cmd: { op: "queue", arg: "now 4" } });
  });
  it("/queue lists with buttons; Move offers times and moves; Delete stops it going out", async () => {
    await scheduleOk(deps(), `tomorrow 9am ig\nFirst\n${IMG}`, null);
    await scheduleOk(deps(), "fri 18:30 x Second", null);
    const list = await queueCommand(deps(), "");
    expect(list.text).toContain("#1 Sun 20 Dec 09:00 · Instagram · image");
    expect(list.text).toContain("#2 Fri 25 Dec 18:30 · X · text");
    expect(list.markup.inline_keyboard.map((r: any) => r.map((b: any) => b.callback_data))).toEqual([
      ["c:/queue now 1", "c:/queue move 1", "c:/queue del 1", "c:/queue 1"],
      ["c:/queue now 2", "c:/queue move 2", "c:/queue del 2", "c:/queue 2"],
    ]);
    const move = await queueCommand(deps(), "move 1");
    expect(move.markup.inline_keyboard[0].map((b: any) => b.callback_data)).toEqual(["c:/queue move 1 in 1h", "c:/queue move 1 tonight 20:00", "c:/queue move 1 tomorrow 9:00"]);
    expect((await queueCommand(deps(), "move 1 tonight 20:00")).text).toBe("🕓 Post #1 now goes out Sat 19 Dec 20:00 (your time).");
    expect((await queueCommand(deps(), "move 1 banana")).text).toContain("couldn't read that time");
    expect((await queueCommand(deps(), "del 2")).text).toBe("🗑 Post #2 deleted. Nothing was published.");
    T = Date.UTC(2026, 11, 26, 0, 0);
    const calls = mockFetch([[/./, () => res({ data: [{ quota_usage: 0, config: { quota_total: 100 } }], id: "C1" })]]);
    await tick();
    expect(sent.some((s) => s.text.includes("post on X"))).toBe(false); // the deleted one never went out
    expect(posts(calls).every((c) => c.url.startsWith(IG))).toBe(true);
  });
  it("Post now brings it forward to this minute", async () => {
    await scheduleOk(deps(), "fri 18:30 x Now please", null);
    expect((await queueCommand(deps(), "now 1")).text).toContain("goes out within a minute");
    await tick();
    expect(sent.find((s) => s.text.startsWith("📋 Time to post on X"))).toBeTruthy();
  });
});

describe("publishing at the time", () => {
  it("Instagram photo: limit check, container, status polling, then media_publish and the link", async () => {
    await scheduleOk(deps(), `now ig\nNew listing\n${IMG}`, null);
    let status = "IN_PROGRESS";
    const calls = mockFetch([
      [`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 3, config: { quota_total: 100, quota_duration: 86400 } }] })],
      [`POST ${IG}/1789/media_publish`, () => res({ id: "IGPOST1" })],
      [`POST ${IG}/1789/media`, () => res({ id: "CONT1" })],
      [`GET ${IG}/CONT1?`, () => res({ status_code: status, id: "CONT1" })],
      [`GET ${IG}/IGPOST1?`, () => res({ permalink: "https://www.instagram.com/p/abc/", id: "IGPOST1" })],
    ]);
    await tick();
    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([`GET ${IG}/1789/content_publishing_limit?fields=quota_usage%2Cconfig`, `POST ${IG}/1789/media`]);
    expect(bodyOf(calls[1])).toEqual({ image_url: IMG, caption: "New listing" });
    expect(calls.every((c) => c.headers.authorization === `Bearer ${IG_TOKEN}`)).toBe(true);
    await tick(); // still processing
    expect(calls.at(-1)!.url).toBe(`${IG}/CONT1?fields=status_code%2Cstatus`);
    expect(posts(calls)).toHaveLength(1);
    status = "FINISHED";
    await tick();
    expect(calls.slice(-2).map((c) => `${c.method} ${c.url}`)).toEqual([`POST ${IG}/1789/media_publish`, `GET ${IG}/IGPOST1?fields=permalink`]);
    expect(bodyOf(calls.at(-2)!)).toEqual({ creation_id: "CONT1" });
    expect(sent.at(-1)!.text).toBe("📣 Post #1 (Sat 19 Dec 12:00):\n✅ Instagram: https://www.instagram.com/p/abc/");
    expect((await DB.prepare("SELECT state FROM sched_posts").first()).state).toBe("done");
    await tick();
    expect(posts(calls)).toHaveLength(2); // never again
    noLeaks(calls);
  });

  it("Instagram through the Facebook Page key: the same steps at graph.facebook.com, with the Page key", async () => {
    const d = deps({ IG_ACCESS_TOKEN: "" }); // no Instagram key: the account is linked to the Page
    await scheduleOk(d, `now ig\nNew listing\n${IMG}`, null);
    const calls = mockFetch([
      [`GET ${FB}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 0, config: { quota_total: 100 } }] })],
      [`POST ${FB}/1789/media_publish`, () => res({ id: "IGPOST1" })],
      [`POST ${FB}/1789/media`, () => res({ id: "CONT1" })],
      [`GET ${FB}/CONT1?`, () => res({ status_code: "FINISHED", id: "CONT1" })],
      [`GET ${FB}/IGPOST1?`, () => res({ permalink: "https://www.instagram.com/p/abc/", id: "IGPOST1" })],
    ]);
    for (let i = 0; i < 3; i++) await tick(d);
    expect(posts(calls).map((c) => c.url)).toEqual([`${FB}/1789/media`, `${FB}/1789/media_publish`]);
    expect(calls.every((c) => c.url.startsWith("https://graph.facebook.com/"))).toBe(true);
    expect(calls.every((c) => c.headers.authorization === `Bearer ${FB_TOKEN}`)).toBe(true);
    expect(sent.at(-1)!.text).toContain("✅ Instagram: https://www.instagram.com/p/abc/");
    noLeaks(calls);
  });
  it("/queue check reads the Instagram account through the Page key, and never calls graph.instagram.com", async () => {
    const calls = mockFetch([
      [`GET ${FB}/me?fields=id,name`, () => res({ id: "PAGE1", name: "MRA Real Estate" })],
      [`GET ${FB}/debug_token?`, () => res({ data: { is_valid: true, expires_at: 0, scopes: ["pages_manage_posts"] } })],
      [`GET ${FB}/1789?fields=id,username`, () => res({ id: "1789", username: "mra.realestate" })],
    ]);
    const text = await postingCheck(deps({ IG_ACCESS_TOKEN: "", THREADS_TOKEN: "", LINKEDIN_TOKEN: "" }));
    expect(text).toContain("✅ Instagram: connected to @mra.realestate, through your Facebook Page key.");
    expect(calls.some((c) => c.url.includes("graph.instagram.com"))).toBe(false);
    expect(missingLine("instagram", { IG_USER_ID: "1789", FB_PAGE_ID: "PAGE1", FB_PAGE_TOKEN: FB_TOKEN })).toBeNull();
    expect(missingLine("instagram", { FB_PAGE_ID: "PAGE1", FB_PAGE_TOKEN: FB_TOKEN })).toContain("IG_USER_ID");
  });

  it("Instagram reel and carousel use the documented container parameters", async () => {
    await scheduleOk(deps(), `now ig\nTour\n${VID}`, null);
    await scheduleOk(deps(), `now ig\nTwo rooms\nmedia: ${IMG}, https://cdn.example.com/b.jpg`, null);
    let n = 0;
    const calls = mockFetch([
      [`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 0, config: { quota_total: 100 } }] })],
      [`POST ${IG}/1789/media`, () => res({ id: `K${++n}` })],
    ]);
    await tick();
    const bodies = posts(calls).map(bodyOf);
    expect(bodies).toEqual([
      { media_type: "REELS", video_url: VID, caption: "Tour" },
      { image_url: IMG, is_carousel_item: true },
      { image_url: "https://cdn.example.com/b.jpg", is_carousel_item: true },
      { media_type: "CAROUSEL", children: "K2,K3", caption: "Two rooms" },
    ]);
  });

  it("an unclear media_publish answer is checked on the container, never published blind", async () => {
    await scheduleOk(deps(), `now ig\nOnce only\n${IMG}`, null);
    let container = "FINISHED";
    const calls = mockFetch([
      [`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 0, config: { quota_total: 100 } }] })],
      [`POST ${IG}/1789/media_publish`, () => res("bad gateway", 502)],
      [`POST ${IG}/1789/media`, () => res({ id: "CONT1" })],
      [`GET ${IG}/CONT1?`, () => res({ status_code: container })],
    ]);
    await tick();
    await tick(); // FINISHED, publish answers 502
    expect((await result("instagram")).step).toBe("verify");
    container = "PUBLISHED"; // it did go out
    await tick();
    expect(posts(calls).filter((c) => c.url.endsWith("/media_publish"))).toHaveLength(1);
    expect((await result("instagram")).step).toBe("done");
  });

  it("respects Instagram's 24 hour limit: the post waits and is not created", async () => {
    await scheduleOk(deps(), `now ig\nWaits\n${IMG}`, null);
    const calls = mockFetch([[`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 50, config: { quota_total: 50 } }] })]]);
    await tick();
    expect(posts(calls)).toHaveLength(0);
    const r = await result("instagram");
    expect(r.step).toBe("start");
    expect(r.err).toContain("limit for the last 24 hours");
    expect(r.next_at).toBe(T0 + 30 * 60_000);
  });

  it("respects Threads' 250 a day from what this queue published", async () => {
    for (let i = 0; i < 250; i++) await DB.prepare("INSERT INTO sched_results (post_id, platform, step, done_at) VALUES (?, 'threads', 'done', ?)").bind(1000 + i, T0 - 3_600_000).run();
    await scheduleOk(deps(), "now threads Over the limit", null);
    const calls = mockFetch([]); // Threads' own limit read gets no answer, so this queue's count decides
    await tick();
    expect(calls.map((c) => c.url.split("?")[0])).toEqual([`${TH}/TH1/threads_publishing_limit`]);
    expect((await DB.prepare("SELECT err FROM sched_results WHERE post_id = 1").first()).err).toContain("limit");
  });

  it("Facebook, Threads and LinkedIn: each platform's result or error is reported, with Retry for failures", async () => {
    await scheduleOk(deps(), "now fb threads li Open house (Saturday) #MRA", null);
    const calls = mockFetch([
      [`POST ${FB}/PAGE1/feed`, () => graphErr(400, 100, "(#100) Invalid parameter")],
      [`GET ${TH}/TH1/threads_publishing_limit?`, () => res({ data: [{ quota_usage: 3, config: { quota_total: 250, quota_duration: 86400 } }] })],
      [`POST ${TH}/TH1/threads_publish`, () => res({ id: "THPOST1" })],
      [`POST ${TH}/TH1/threads`, () => res({ id: "THC1" })],
      [`GET ${TH}/THC1?`, () => res({ status: "FINISHED" })],
      [`GET ${TH}/THPOST1?`, () => res({ permalink: "https://www.threads.net/@x/post/1" })],
      ["POST https://api.linkedin.com/rest/posts", () => res("", 201, { "x-restli-id": "urn:li:share:777" })],
    ]);
    await tick();
    const fb = calls.find((c) => c.url.startsWith(FB))!;
    expect(fb.url).toBe(`${FB}/PAGE1/feed`);
    expect(fb.headers.authorization).toBe(`Bearer ${FB_TOKEN}`);
    expect(bodyOf(fb)).toEqual({ message: "Open house (Saturday) #MRA" });
    const th = calls.find((c) => c.url === `${TH}/TH1/threads`)!;
    expect(bodyOf(th)).toEqual({ media_type: "TEXT", text: "Open house (Saturday) #MRA", access_token: TH_TOKEN });
    const li = calls.find((c) => c.url.startsWith("https://api.linkedin.com"))!;
    expect(li.headers).toMatchObject({ authorization: `Bearer ${LI_TOKEN}`, "linkedin-version": "202610", "x-restli-protocol-version": "2.0.0", "content-type": "application/json" });
    expect(bodyOf(li)).toEqual({
      author: "urn:li:person:abc123",
      commentary: "Open house \\(Saturday\\) \\#MRA",
      visibility: "PUBLIC",
      distribution: { feedDistribution: "MAIN_FEED", targetEntities: [], thirdPartyDistributionChannels: [] },
      lifecycleState: "PUBLISHED",
      isReshareDisabledByAuthor: false,
    });
    await tick(); // Threads: FINISHED, publish
    expect(calls.find((c) => c.url === `${TH}/TH1/threads_publish`) && bodyOf(calls.find((c) => c.url === `${TH}/TH1/threads_publish`)!)).toEqual({ creation_id: "THC1", access_token: TH_TOKEN });
    const report = sent.at(-1)!;
    expect(report.text).toBe(
      "📣 Post #1 (Sat 19 Dec 12:00):\n❌ Facebook: (#100) Invalid parameter\n✅ Threads: https://www.threads.net/@x/post/1\n✅ LinkedIn: https://www.linkedin.com/feed/update/urn:li:share:777/",
    );
    expect(report.markup.inline_keyboard[0].map((b: any) => b.callback_data)).toEqual(["c:/queue retry 1 facebook"]);
    expect((await DB.prepare("SELECT state FROM sched_posts").first()).state).toBe("partial");
    // Retry runs only the failed platform again
    expect((await queueCommand(deps(), "retry 1 facebook")).text).toContain("Trying Facebook again");
    const again = mockFetch([[`POST ${FB}/PAGE1/feed`, () => res({ id: "PAGE1_99" })]]);
    await tick();
    expect(again).toHaveLength(1);
    expect(sent.at(-1)!.text).toContain("✅ Facebook: https://www.facebook.com/PAGE1_99");
    noLeaks([...calls, ...again]);
  });

  it("a LinkedIn or Facebook post with an unclear answer is marked unsure, not retried", async () => {
    await scheduleOk(deps(), "now li Hello", null);
    const calls = mockFetch([["POST https://api.linkedin.com/rest/posts", () => res({ message: "Internal error" }, 500)]]);
    await tick();
    await tick();
    expect(calls).toHaveLength(1);
    expect(sent.at(-1)!.text).toContain("❓ LinkedIn: LinkedIn did not answer clearly. Check whether it went up before you tap Retry.");
  });

  it("a refused LinkedIn token says how to make a new one, without the token", async () => {
    await scheduleOk(deps(), "now li Hello", null);
    mockFetch([["POST https://api.linkedin.com/rest/posts", () => res({ message: `Invalid access token ${LI_TOKEN}`, status: 401 }, 401)]]);
    await tick();
    const t = sent.at(-1)!.text;
    expect(t).toContain("npx wrangler secret put LINKEDIN_TOKEN -c wrangler.live.toml");
    expect(t).toContain("[hidden]");
    noLeaks([]);
  });

  it("LinkedIn image: initializeUpload, PUT the bytes, then the post points at the image", async () => {
    await scheduleOk(deps(), `now li\nNew office\n${IMG}`, null);
    const calls = mockFetch([
      ["POST https://api.linkedin.com/rest/images?action=initializeUpload", () => res({ value: { uploadUrl: "https://www.linkedin.com/dms-uploads/up1", image: "urn:li:image:IMG1" } })],
      [`GET ${IMG}`, () => new Response(new Uint8Array([1, 2, 3]))],
      ["PUT https://www.linkedin.com/dms-uploads/up1", () => res("", 201)],
      ["POST https://api.linkedin.com/rest/posts", () => res("", 201, { "x-restli-id": "urn:li:share:1" })],
    ]);
    await tick();
    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      "POST https://api.linkedin.com/rest/images?action=initializeUpload",
      `GET ${IMG}`,
      "PUT https://www.linkedin.com/dms-uploads/up1",
      "POST https://api.linkedin.com/rest/posts",
    ]);
    expect(bodyOf(calls[0])).toEqual({ initializeUploadRequest: { owner: "urn:li:person:abc123" } });
    expect(calls[2].body).toBe("(bytes 3)");
    expect(bodyOf(calls[3]).content).toEqual({ media: { id: "urn:li:image:IMG1" } });
  });

  it("Facebook photo and several photos (unpublished uploads, then one post)", async () => {
    await scheduleOk(deps(), `now fb\nOne\n${IMG}`, null);
    await scheduleOk(deps(), `now fb\nTwo\nmedia: ${IMG} https://cdn.example.com/b.jpg`, null);
    let n = 0;
    const calls = mockFetch([
      [`POST ${FB}/PAGE1/photos`, () => res({ id: `PH${++n}`, post_id: `PAGE1_${n}` })],
      [`POST ${FB}/PAGE1/feed`, () => res({ id: "PAGE1_50" })],
    ]);
    await tick();
    expect(posts(calls).map((c) => [c.url, bodyOf(c)])).toEqual([
      [`${FB}/PAGE1/photos`, { url: IMG, caption: "One" }],
      [`${FB}/PAGE1/photos`, { url: IMG, published: false }],
      [`${FB}/PAGE1/photos`, { url: "https://cdn.example.com/b.jpg", published: false }],
      [`${FB}/PAGE1/feed`, { message: "Two", attached_media: [{ media_fbid: "PH2" }, { media_fbid: "PH3" }] }],
    ]);
  });

  it("X and TikTok are not auto-posted: at the time he gets the caption ready to copy", async () => {
    await scheduleOk(deps(), `now x tiktok\nWatch the tour today\n${VID}`, null);
    const calls = mockFetch([]);
    await tick();
    expect(calls).toHaveLength(0);
    const x = sent.findIndex((s) => s.text.startsWith("📋 Time to post on X (post #1)"));
    expect(sent[x].markup.inline_keyboard[0][0]).toEqual({ text: "Open X", url: `https://x.com/intent/tweet?text=${encodeURIComponent("Watch the tour today")}` });
    expect(sent[x].text).toContain(`Media: ${VID}`);
    expect(sent[x + 1].text).toBe("Watch the tour today");
    expect(sent.some((s) => s.text.startsWith("📋 Time to post on TikTok (post #1)"))).toBe(true);
    expect(sent.at(-1)!.text).toBe("📣 Post #1 (Sat 19 Dec 12:00):\n📋 X: caption sent above for you to post\n📋 TikTok: caption sent above for you to post");
  });

  it("media he sent from Telegram reaches Meta as this Worker's /m/ link, never a Telegram link", async () => {
    const update = { message: { caption: "/schedule now ig Sunset", photo: [{ file_id: "big", file_size: 2000 }] } };
    await scheduleOk(deps({ MEDIA }), "now ig Sunset", update);
    const key = (await DB.prepare("SELECT r2_key FROM sched_media").first()).r2_key;
    const calls = mockFetch([
      [`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 0, config: { quota_total: 100 } }] })],
      [`POST ${IG}/1789/media`, () => res({ id: "C1" })],
    ]);
    await tick(deps({ MEDIA }));
    expect(bodyOf(posts(calls)[0]).image_url).toBe(`https://zb.example.workers.dev/m/${key}`);
  });
});

describe("guardrails: nothing is published without his Approve tap", () => {
  it("a post he did not approve is never published; at its time he is told once", async () => {
    await scheduleCommand(deps(), "now fb Not yet", null);
    // scheduled an hour ahead, and that time has come ("now" posts get no reminder: their card already says it)
    await DB.prepare("UPDATE sched_posts SET created_at = ? WHERE id = 1").bind(T - 3_600_000).run();
    const calls = mockFetch([[/./, () => res({ id: "SHOULD_NOT_HAPPEN" })]]);
    await tick();
    await tick();
    await tick();
    expect(posts(calls)).toHaveLength(0);
    const nudges = sent.filter((s) => s.text.startsWith("⏸ Post #1 was due now"));
    expect(nudges).toHaveLength(1);
    expect(nudges[0].markup.inline_keyboard[0][0].callback_data).toBe("c:/queue ok 1");
    expect((await DB.prepare("SELECT state FROM sched_posts WHERE id = 1").first()).state).toBe("review");
  });
  it("approving after its time sends it within a minute; Post now and Retry ask for the OK first", async () => {
    await scheduleCommand(deps(), "now fb Late approve", null);
    T += 10 * 60_000;
    expect((await queueCommand(deps(), "now 1")).text).toBe("Post #1 needs your OK first. Tap ✅ Approve to send it.");
    expect((await queueCommand(deps(), "retry 1 facebook")).text).toContain("never approved");
    expect((await queueCommand(deps(), "ok 1")).text).toBe("✅ Approved. Post #1 goes out within a minute (its time had passed) on Facebook.");
    expect((await queueCommand(deps(), "ok 1")).text).toBe("Post #1 is already approved.");
    const calls = mockFetch([[`POST ${FB}/PAGE1/feed`, () => res({ id: "PAGE1_9" })]]);
    await tick();
    expect(posts(calls)).toHaveLength(1);
    expect(sent.some((s) => s.text.includes("✅ Facebook: https://www.facebook.com/PAGE1_9"))).toBe(true);
    noLeaks(calls);
  });
  it("a row marked queued without an approval (old or tampered) is never published", async () => {
    await DB.prepare("INSERT INTO sched_posts (due_at, platforms, caption, created_at, state) VALUES (?, 'facebook', 'sneaky', ?, 'queued')").bind(T - 60_000, T).run();
    const calls = mockFetch([[/./, () => res({ id: "SHOULD_NOT_HAPPEN" })]]);
    await tick();
    await tick();
    expect(posts(calls)).toHaveLength(0);
  });
  it("pause stops even approved posts; resume lets them go", async () => {
    expect((await queueCommand(deps(), "pause")).text).toContain("Everything is paused");
    await scheduleOk(deps(), "now fb Paused one", null);
    const calls = mockFetch([[`POST ${FB}/PAGE1/feed`, () => res({ id: "PAGE1_7" })]]);
    await tick();
    expect(posts(calls)).toHaveLength(0);
    expect((await queueCommand(deps(), "")).text).toContain("⏸ Everything is paused");
    expect((await queueCommand(deps(), "resume")).text).toContain("Sending is on again");
    await tick();
    expect(posts(calls)).toHaveLength(1);
  });
  it("album photos can't be added after he approved the post", async () => {
    const first = { message: { media_group_id: "G2", date: T0 / 1000, caption: "/schedule tomorrow 9am ig Two views", photo: [{ file_id: "a" }] } };
    await scheduleCommand(deps({ MEDIA }), "tomorrow 9am ig Two views", first);
    await queueCommand(deps({ MEDIA }), "ok 1");
    const out = await albumPart(deps({ MEDIA }), { message: { media_group_id: "G2", date: T0 / 1000, photo: [{ file_id: "b" }] } });
    expect((out as any).text).toContain("already approved, so I didn't add this photo");
    expect((await DB.prepare("SELECT COUNT(*) AS n FROM sched_media WHERE post_id = 1").first()).n).toBe(1);
  });
  it("/queue lists posts waiting for his OK with an OK button", async () => {
    await scheduleCommand(deps(), "tomorrow 9am fb Waiting", null);
    const list = await queueCommand(deps(), "");
    expect(list.text).toContain("· waiting for your OK");
    expect(list.markup.inline_keyboard[0].map((b: any) => b.callback_data)).toEqual(["c:/queue ok 1", "c:/queue move 1", "c:/queue del 1", "c:/queue 1"]);
    expect((await queueCommand(deps(), "del 1")).text).toBe("🗑 Post #1 deleted. Nothing was published.");
  });
});

describe("/queue check: tests the keys, posts nothing", () => {
  const only = { IG_ACCESS_TOKEN: "", IG_USER_ID: "", THREADS_TOKEN: "", LINKEDIN_TOKEN: "" };
  it("a good Page key: connected, can post, never expires; only GET requests, no key in any text or URL", async () => {
    const calls = mockFetch([
      [`GET ${FB}/me?fields=id,name`, () => res({ id: "PAGE1", name: "MRA Real Estate" })],
      [`GET ${FB}/debug_token?`, () => res({ data: { is_valid: true, type: "PAGE", expires_at: 0, scopes: ["pages_manage_posts", "pages_show_list"] } })],
    ]);
    const text = await postingCheck(deps(only));
    expect(text).toContain("Nothing was posted.");
    expect(text).toContain('✅ Facebook: connected to the Page "MRA Real Estate". It can post. The key never expires.');
    expect(text).toContain("⚪ Instagram: not connected yet.");
    expect(text).toContain("⚪ Threads: not connected yet.");
    expect(text).toContain("Every post waits for your ✅ Approve tap.");
    expect(calls.every((c) => c.method === "GET")).toBe(true);
    // the key goes in the Authorization header; debug_token also needs it as input_token, as Meta's docs show, and only to Meta
    for (const c of calls) if (!c.url.startsWith(`${FB}/debug_token?`)) expect(c.url).not.toContain(FB_TOKEN);
    for (const c of calls) expect(c.url.startsWith("https://graph.facebook.com/")).toBe(true);
    expect(text).not.toContain(FB_TOKEN);
    expect((await queueCommand(deps(only), "check")).text).toBe(text);
  });
  it("a personal key instead of the Page's: says which and how to fix", async () => {
    mockFetch([[`GET ${FB}/me?`, () => res({ id: "999", name: "Abdul" })]]);
    expect(await postingCheck(deps(only))).toContain('❌ Facebook: this key belongs to "Abdul", not your Page.');
  });
  it("a key that can't post, or that expires, says so", async () => {
    mockFetch([
      [`GET ${FB}/me?`, () => res({ id: "PAGE1", name: "MRA Real Estate" })],
      [`GET ${FB}/debug_token?`, () => res({ data: { expires_at: Date.UTC(2027, 1, 20, 6, 0) / 1000, scopes: ["pages_show_list"] } })],
    ]);
    const text = await postingCheck(deps(only));
    expect(text).toContain("the key can't post (it needs pages_manage_posts)");
    expect(text).toContain("The key expires Sat 20 Feb");
  });
  it("a refused key, and every platform checked when all are set", async () => {
    const calls = mockFetch([
      [`GET ${FB}/me?`, () => graphErr(400, 190, `Error validating access token ${FB_TOKEN}`)],
      [`GET ${IG}/me?`, () => res({ user_id: "1789", username: "mra.realestate" })],
      [`GET ${TH}/me?`, () => res({ id: "TH1", username: "mra.threads" })],
      [`GET ${TH}/TH1/threads_publishing_limit?`, () => res({ data: [{ quota_usage: 2, config: { quota_total: 250 } }] })],
      ["GET https://api.linkedin.com/v2/userinfo", () => res({ name: "MRA" })],
    ]);
    const text = await postingCheck(deps());
    expect(text).toContain("❌ Facebook: the key was refused (expired or wrong). Make a new one.");
    expect(text).toContain("✅ Instagram: connected to @mra.realestate.");
    expect(text).toContain("✅ Threads: connected to @mra.threads.");
    expect(text).toContain("✅ LinkedIn: connected as MRA.");
    for (const t of TOKENS) expect(text).not.toContain(t);
    expect(calls.every((c) => c.method === "GET")).toBe(true);
  });
});

describe("all = the connected platforms, LinkedIn left out", () => {
  it("drops what is not connected and says so; refuses when nothing is", async () => {
    const out = await scheduleCommand(deps({ IG_ACCESS_TOKEN: "", IG_USER_ID: "", THREADS_TOKEN: "" }), "tomorrow 9am all Open house Saturday", null);
    expect(out.text).toContain("on Facebook. text only.");
    expect(out.text).toContain("(Not connected, so left out: Instagram, Threads.)");
    expect(out.text).not.toContain("LinkedIn");
    const none = await scheduleCommand(deps({ IG_ACCESS_TOKEN: "", IG_USER_ID: "", THREADS_TOKEN: "", FB_PAGE_TOKEN: "" }), "tomorrow 9am all Hi", null);
    expect(none.text).toBe("Not queued: none of your platforms is connected yet. /queue check shows what is.");
  });
  it("the check leaves LinkedIn out unless it is connected, and says when it can't confirm the key", async () => {
    mockFetch([
      [`GET ${FB}/me?`, () => res({ id: "PAGE1", name: "MRA Real Estate" })],
      [`GET ${FB}/debug_token?`, () => graphErr(500, 2, "Service temporarily unavailable")],
    ]);
    const text = await postingCheck(deps({ IG_ACCESS_TOKEN: "", IG_USER_ID: "", THREADS_TOKEN: "", LINKEDIN_TOKEN: "" }));
    expect(text).toContain(`🟡 Facebook: connected to the Page "MRA Real Estate", but I couldn't confirm it may post`);
    expect(text).not.toContain("LinkedIn");
  });
});

describe("Threads, checked against Meta's Threads docs (24 Dec 2026)", () => {
  const LIMIT_OK: [string, () => Response] = [`GET ${TH}/TH1/threads_publishing_limit?`, () => res({ data: [{ quota_usage: 0, config: { quota_total: 250 } }] })];
  const kindsOf = (calls: Call[]) => calls.map((c) => `${c.method} ${c.url.split("?")[0]}`);

  it("counts an emoji as its UTF-8 bytes toward the 500, and refuses more than 5 links", () => {
    expect(threadsLength("Open house")).toBe(10);
    expect(threadsLength("🏠")).toBe(4);
    expect(threadsLength("👍🏽")).toBe(8); // thumbs up plus a skin tone
    expect(threadsLength("ঢাকা")).toBe(4); // Bangla letters count one each
    expect(checkPost(["threads"], "x".repeat(496) + "🏠", [], ENV)).toEqual([]);
    expect(checkPost(["threads"], "x".repeat(497) + "🏠", [], ENV)).toEqual(["Threads takes at most 500 characters; this caption has 501 (Threads counts each emoji as 4 or more)."]);
    expect(checkPost(["instagram"], "x".repeat(497) + "🏠", [{ kind: "image" }], ENV)).toEqual([]); // only Threads counts this way
    const links = (n: number) => Array.from({ length: n }, (_, i) => `https://mra.example/p${i}`).join(" ");
    expect(checkPost(["threads"], `See ${links(5)} https://mra.example/p0`, [], ENV)).toEqual([]); // a repeated link counts once
    expect(checkPost(["threads"], `See ${links(6)}`, [], ENV)).toEqual(["Threads takes at most 5 links in a post; this caption has 6."]);
  });

  it("photo and video: the documented container parameters, then status, then threads_publish and the link", async () => {
    await scheduleOk(deps(), `now threads\nNew listing\n${IMG}`, null);
    await scheduleOk(deps(), `now threads\nTour\n${VID}`, null);
    let n = 0;
    const calls = mockFetch([
      LIMIT_OK,
      [`POST ${TH}/TH1/threads_publish`, (c) => res({ id: `P${new URLSearchParams(c.body).get("creation_id")}` })],
      [`POST ${TH}/TH1/threads`, () => res({ id: `C${++n}` })],
      [`GET ${TH}/C`, () => res({ status: "FINISHED" })],
      [`GET ${TH}/PC`, (c) => res({ permalink: `https://www.threads.com/@mra/post/${c.url.split("?")[0].split("/").pop()}` })],
    ]);
    await tick();
    expect(posts(calls).map(bodyOf)).toEqual([
      { media_type: "IMAGE", image_url: IMG, text: "New listing", access_token: TH_TOKEN },
      { media_type: "VIDEO", video_url: VID, text: "Tour", access_token: TH_TOKEN },
    ]);
    await tick();
    expect(posts(calls).slice(2).map(bodyOf)).toEqual([
      { creation_id: "C1", access_token: TH_TOKEN },
      { creation_id: "C2", access_token: TH_TOKEN },
    ]);
    expect(sent.filter((s) => s.text.startsWith("📣")).map((s) => s.text.split("\n")[1])).toEqual(["✅ Threads: https://www.threads.com/@mra/post/PC1", "✅ Threads: https://www.threads.com/@mra/post/PC2"]);
    for (const c of calls) expect(c.url.startsWith(`${TH}/`)).toBe(true);
    noLeaks(calls);
  });

  it("carousel: items with is_carousel_item, then one CAROUSEL container with the caption", async () => {
    await scheduleOk(deps(), `now threads\nTwo rooms\nmedia: ${IMG}, https://cdn.example.com/b.jpg`, null);
    let n = 0;
    const calls = mockFetch([LIMIT_OK, [`POST ${TH}/TH1/threads`, () => res({ id: `K${++n}` })]]);
    await tick();
    await tick();
    expect(posts(calls).map(bodyOf)).toEqual([
      { media_type: "IMAGE", image_url: IMG, is_carousel_item: "true", access_token: TH_TOKEN },
      { media_type: "IMAGE", image_url: "https://cdn.example.com/b.jpg", is_carousel_item: "true", access_token: TH_TOKEN },
      { media_type: "CAROUSEL", children: "K1,K2", text: "Two rooms", access_token: TH_TOKEN },
    ]);
    expect(await result("threads")).toMatchObject({ step: "wait", container_id: "K3" });
  });

  it("a 20-item carousel with videos finishes across ticks instead of waiting forever for a big enough tick", async () => {
    const urls = Array.from({ length: 20 }, (_, i) => `https://cdn.example.com/v${i}.mp4`);
    await scheduleOk(deps(), `now threads\nBig tour\nmedia: ${urls.join(", ")}`, null);
    let n = 0;
    const calls = mockFetch([
      LIMIT_OK,
      [`POST ${TH}/TH1/threads_publish`, () => res({ id: "BIG1" })],
      [`POST ${TH}/TH1/threads`, (c) => res({ id: new URLSearchParams(c.body).get("media_type") === "CAROUSEL" ? "CAR" : `K${++n}` })],
      [`GET ${TH}/BIG1?`, () => res({ permalink: "https://www.threads.com/@mra/post/BIG1" })],
      [`GET ${TH}/`, () => res({ status: "FINISHED" })],
    ]);
    for (let i = 0; i < 8 && !sent.some((s) => s.text.startsWith("📣")); i++) await tick();
    const items = posts(calls).map(bodyOf).filter((b) => b.is_carousel_item);
    expect(items.map((b) => b.video_url)).toEqual(urls); // each made once, in order
    const car = posts(calls).map(bodyOf).find((b) => b.media_type === "CAROUSEL");
    expect(car.children.split(",")).toHaveLength(20);
    expect(posts(calls).filter((c) => c.url.endsWith("/threads_publish"))).toHaveLength(1);
    expect(sent.at(-1)!.text).toContain("✅ Threads: https://www.threads.com/@mra/post/BIG1");
  });

  it("a video that Threads can't process fails with Threads' own reason", async () => {
    await scheduleOk(deps(), `now threads\nTour\n${VID}`, null);
    mockFetch([LIMIT_OK, [`POST ${TH}/TH1/threads`, () => res({ id: "C1" })], [`GET ${TH}/C1?`, () => res({ status: "ERROR", error_message: "INVALID_DURATION" })]]);
    await tick();
    await tick();
    expect(sent.at(-1)!.text).toContain("❌ Threads: Threads could not use the post (INVALID_DURATION).");
  });

  it("an unclear threads_publish answer is checked on the container next tick, and never published twice", async () => {
    await scheduleOk(deps(), "now threads Text only", null);
    let status = "FINISHED";
    const calls = mockFetch([
      LIMIT_OK,
      [`POST ${TH}/TH1/threads_publish`, () => ((status = "PUBLISHED"), graphErr(500, 2, "Service temporarily unavailable"))],
      [`POST ${TH}/TH1/threads`, () => res({ id: "C1" })],
      [`GET ${TH}/C1?`, () => res({ status })],
    ]);
    await tick(); // container
    await tick(); // FINISHED, publish: no clear answer (but it went out)
    expect(await result("threads")).toMatchObject({ step: "verify" });
    await tick(); // the container says PUBLISHED
    expect(posts(calls).filter((c) => c.url.endsWith("/threads_publish"))).toHaveLength(1);
    expect(await result("threads")).toMatchObject({ step: "done" });
  });

  it("Threads' own count of the last 24 hours is asked first; a full quota waits and makes no container", async () => {
    await scheduleOk(deps(), "now threads Over Threads' limit", null);
    const calls = mockFetch([[`GET ${TH}/TH1/threads_publishing_limit?`, () => res({ data: [{ quota_usage: 250, config: { quota_total: 250 } }] })]]);
    await tick();
    expect(kindsOf(calls)).toEqual([`GET ${TH}/TH1/threads_publishing_limit`]);
    expect(new URL(calls[0].url).searchParams.get("fields")).toBe("quota_usage,config");
    expect((await result("threads")).err).toContain("limit");
  });

  it("guardrails: an unapproved or paused Threads post makes no Threads call at all", async () => {
    await scheduleCommand(deps(), "now threads Not approved", null);
    const calls = mockFetch([[/./, () => res({ id: "SHOULD_NOT_HAPPEN" })]]);
    await tick();
    await tick();
    expect(calls.filter((c) => c.url.startsWith(TH_HOST_URL))).toHaveLength(0);
    await queueCommand(deps(), "pause");
    await queueCommand(deps(), "ok 1");
    await tick();
    await tick();
    expect(calls.filter((c) => c.url.startsWith(TH_HOST_URL))).toHaveLength(0);
    expect((await DB.prepare("SELECT state FROM sched_posts WHERE id = 1").first()).state).toBe("queued");
  });

  it("the token is refreshed on graph.threads.com with th_refresh_token, a day after it is first seen", async () => {
    const d = deps();
    const calls = mockFetch([[`GET https://graph.threads.com/refresh_access_token?`, () => res({ access_token: "THTOKEN_fresh_0009abc", token_type: "bearer", expires_in: 5_184_000 })]]);
    await refreshToken(d, "threads", new Budget(5));
    expect(calls).toHaveLength(0);
    T += 86_400_000 + 1;
    await refreshToken(d, "threads", new Budget(5));
    expect(kindsOf(calls)).toEqual(["GET https://graph.threads.com/refresh_access_token"]);
    expect(new URL(calls[0].url).searchParams.get("grant_type")).toBe("th_refresh_token");
    expect(sent).toHaveLength(0);
  });

  describe("/queue check for Threads (GET requests only)", () => {
    const only = { IG_ACCESS_TOKEN: "", FB_PAGE_TOKEN: "", LINKEDIN_TOKEN: "" };
    it("the right account and a key that may post: says so, with the 24 hour count", async () => {
      const calls = mockFetch([
        [`GET ${TH}/me?`, () => res({ id: "TH1", username: "mra.threads" })],
        [`GET ${TH}/TH1/threads_publishing_limit?`, () => res({ data: [{ quota_usage: 4, config: { quota_total: 250, quota_duration: 86400 } }] })],
      ]);
      const text = await postingCheck(deps(only));
      expect(text).toContain("✅ Threads: connected to @mra.threads. It can post (4 of 250 posts used in the last 24 hours). I renew the key by myself every week.");
      expect(calls.every((c) => c.method === "GET" && c.url.startsWith(`${TH}/`))).toBe(true);
      expect(text).not.toContain(TH_TOKEN);
    });
    it("a key for another account: names the id to set", async () => {
      mockFetch([[`GET ${TH}/me?`, () => res({ id: "17841400000000001", username: "someone.else" })]]);
      const text = await postingCheck(deps(only));
      expect(text).toContain("❌ Threads: the key is for @someone.else, whose id is 17841400000000001, but THREADS_USER_ID is set to TH1.");
      expect(text).toContain("npx wrangler secret put THREADS_USER_ID -c wrangler.live.toml");
    });
    it("a key without threads_content_publish can't post; no answer means it can't confirm", async () => {
      mockFetch([
        [`GET ${TH}/me?`, () => res({ id: "TH1", username: "mra.threads" })],
        [`GET ${TH}/TH1/threads_publishing_limit?`, () => graphErr(403, 10, "Application does not have permission for this action")],
      ]);
      expect(await postingCheck(deps(only))).toContain("❌ Threads: connected to @mra.threads, but the key can't post (it needs threads_content_publish).");
      mockFetch([
        [`GET ${TH}/me?`, () => res({ id: "TH1", username: "mra.threads" })],
        [`GET ${TH}/TH1/threads_publishing_limit?`, () => graphErr(503, 2, "Service temporarily unavailable")],
      ]);
      expect(await postingCheck(deps(only))).toContain("🟡 Threads: connected to @mra.threads, but I couldn't confirm it may post");
    });
    it("a refused key says to make a new one", async () => {
      mockFetch([[`GET ${TH}/me?`, () => graphErr(400, 190, `Error validating access token ${TH_TOKEN}`)]]);
      const text = await postingCheck(deps(only));
      expect(text).toContain("❌ Threads: the key was refused (expired or wrong). Make a new one.");
      expect(text).not.toContain(TH_TOKEN);
    });
  });
});
const TH_HOST_URL = "https://graph.threads";

describe("setup messages name the live Worker", () => {
  it("every 'wrangler secret put' the bot tells him says -c wrangler.live.toml (plain wrangler.toml is another Worker)", async () => {
    const { readdirSync, readFileSync } = await import("node:fs");
    const dir = new URL("../src/", import.meta.url);
    const bad: string[] = [];
    for (const f of readdirSync(dir).filter((n) => n.endsWith(".ts")))
      for (const line of readFileSync(new URL(f, dir), "utf8").split("\n"))
        if (/secret put/.test(line) && !/-c wrangler\.live\.toml/.test(line)) bad.push(`${f}: ${line.trim().slice(0, 120)}`);
    expect(bad).toEqual([]);
    expect(missingLine("threads", {})).toContain("npx wrangler secret put THREADS_USER_ID -c wrangler.live.toml");
  });
});

describe("test mode (/queue test on): a post approved as a test never goes public", () => {
  it("Instagram, Threads and Facebook: processed or uploaded unpublished, never published; LinkedIn skipped", async () => {
    expect((await queueCommand(deps(), "test on")).text).toContain("Test mode is on");
    const card = await scheduleCommand(deps(), `now ig threads fb li\nBuying costs\n${VID}`, null);
    expect(card.text).toContain("🧪 Test mode is on");
    expect((await queueCommand(deps(), "ok 1")).text).toContain("🧪 As a test: nothing goes public");
    // turning test mode off after the approval does not make this post public
    await queueCommand(deps(), "test off");
    const calls = mockFetch([
      [`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 3, config: { quota_total: 100, quota_duration: 86400 } }] })],
      [`POST ${IG}/1789/media`, () => res({ id: "CONT1" })],
      [`GET ${IG}/CONT1?`, () => res({ status_code: "FINISHED" })],
      [`GET ${TH}/TH1/threads_publishing_limit?`, () => res({ data: [{ quota_usage: 3, config: { quota_total: 250, quota_duration: 86400 } }] })],
      [`POST ${TH}/TH1/threads`, () => res({ id: "THC1" })],
      [`GET ${TH}/THC1?`, () => res({ status: "FINISHED" })],
      ["POST https://graph-video.facebook.com/v25.0/PAGE1/videos", () => res({ id: "VID9" })],
    ]);
    for (let i = 0; i < 4; i++) await tick();
    const urls = calls.map((c) => `${c.method} ${c.url}`);
    expect(urls.some((u) => /\/(media_publish|threads_publish)$/.test(u))).toBe(false);
    expect(urls.some((u) => u.includes("linkedin"))).toBe(false);
    const fb = calls.find((c) => c.url.includes("/PAGE1/videos"))!;
    expect(bodyOf(fb)).toEqual({ file_url: VID, description: "Buying costs", published: false });
    const report = sent.find((s) => s.text.startsWith("📣 Post #1"))!.text;
    expect(report).toContain("✅ Instagram: 🧪 test passed");
    expect(report).toContain("✅ Threads: 🧪 test passed");
    expect(report).toContain("✅ Facebook: 🧪 test passed: uploaded unpublished");
    expect(report).toContain("📋 LinkedIn: caption sent above for you to post"); // LinkedIn can't take videos: he posts it himself
    noLeaks(calls);
  });

  it("a LinkedIn text post is skipped in test mode, also on retry (LinkedIn has no private posts)", async () => {
    await queueCommand(deps(), "test on");
    await scheduleOk(deps(), "now li Open house", null);
    const calls = mockFetch([]);
    await tick();
    expect(calls).toHaveLength(0);
    expect(sent.at(-1)!.text).toContain("❌ LinkedIn: skipped: this was a test post");
    await queueCommand(deps(), "test off");
    await queueCommand(deps(), "retry 1 linkedin");
    await tick();
    expect(calls).toHaveLength(0);
  });

  it("with test mode off, approval is for real, as before (no test line, media_publish runs)", async () => {
    expect((await queueCommand(deps(), "test")).text).toContain("Test mode is off");
    const card = await scheduleCommand(deps(), `now ig\nNew listing\n${IMG}`, null);
    expect(card.text).not.toContain("🧪");
    expect((await queueCommand(deps(), "ok 1")).text).not.toContain("🧪");
    const calls = mockFetch([
      [`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 3, config: { quota_total: 100, quota_duration: 86400 } }] })],
      [`POST ${IG}/1789/media_publish`, () => res({ id: "IGPOST1" })],
      [`POST ${IG}/1789/media`, () => res({ id: "CONT1" })],
      [`GET ${IG}/CONT1?`, () => res({ status_code: "FINISHED" })],
      [`GET ${IG}/IGPOST1?`, () => res({ permalink: "https://www.instagram.com/p/abc/" })],
    ]);
    await tick();
    await tick();
    expect(calls.some((c) => c.url.endsWith("/media_publish"))).toBe(true);
  });

  it("a post approved before test mode was turned on goes out for real", async () => {
    await scheduleOk(deps(), "in 2h fb Open house", null);
    await queueCommand(deps(), "test on");
    T += 2 * 3600_000;
    const calls = mockFetch([[`POST ${FB}/PAGE1/feed`, () => res({ id: "PAGE1_7" })]]);
    await tick();
    expect(bodyOf(calls[0])).toEqual({ message: "Open house" });
    expect(sent.at(-1)!.text).toContain("https://www.facebook.com/PAGE1_7");
  });
});

describe("designs the laptop made (static and carousel posts)", () => {
  const JPG = () => new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 9, 9, 9]);
  it("keeps only JPEGs, and a stored carousel waits for ✅ Approve like any post", async () => {
    const d = deps({ MEDIA } as any);
    await expect(storeDesign(d.env, new Uint8Array([0x89, 0x50, 0x4e, 0x47]))).rejects.toThrow("not a JPEG");
    const keys = [await storeDesign(d.env, JPG()), await storeDesign(d.env, JPG()), await storeDesign(d.env, JPG())];
    expect(keys.every((k) => /^[A-Za-z0-9_-]{32}$/.test(k))).toBe(true);
    expect(bucket.get(`sched/${keys[0]}`)!.type).toBe("image/jpeg");
    const out = await scheduleStored(d, "now ig\n5 papers to check before you buy", keys);
    expect(out.text).toContain("3 items");
    expect(out.text).toContain("Nothing goes out until you tap ✅ Approve.");
    expect(out.markup!.inline_keyboard[0][0].callback_data).toBe("c:/queue ok 1");
    // not approved: the cron publishes nothing
    const calls = mockFetch([[/./, () => res({ id: "X" })]]);
    await tick(d);
    expect(posts(calls)).toHaveLength(0);
    // approved: the carousel goes out with the Worker's own media links, in slide order
    expect((await queueCommand(d, "ok 1")).text).toContain("✅ Approved. Post #1");
    let n = 0;
    const calls2 = mockFetch([
      [`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 0, config: { quota_total: 100 } }] })],
      [`POST ${IG}/1789/media`, () => res({ id: `K${++n}` })],
    ]);
    await tick(d);
    const bodies = posts(calls2).map(bodyOf);
    expect(bodies.slice(0, 3).map((b: any) => b.image_url)).toEqual(keys.map((k) => `https://zb.example.workers.dev/m/${k}`));
    expect(bodies[3]).toMatchObject({ media_type: "CAROUSEL", children: "K1,K2,K3" });
  });
  it("refuses keys that are not stored designs", async () => {
    const d = deps({ MEDIA } as any);
    expect((await scheduleStored(d, "now ig\nHi", ["../../etc"])).text).toContain("the designs are missing");
    expect((await scheduleStored(d, "now ig\nHi", ["a".repeat(32)])).text).toContain("no longer stored");
  });
});

describe("Instagram trial reels (30 Dec 2026)", () => {
  const limit: [string, () => Response] = [`GET ${IG}/1789/content_publishing_limit?`, () => res({ data: [{ quota_usage: 0, config: { quota_total: 100 } }] })];
  it("a trial reel sends Meta's trial_params on the reel container; the card says so before Approve", async () => {
    const out = await scheduleCommand(deps(), `now ig\nTour\n${VID}`, null, false, [], { igTrial: "MANUAL" });
    expect(out.text).toContain("Instagram: a trial reel, shown to non-followers first. You share it with your followers yourself");
    const id = out.text.match(/^🗓 #(\d+)/)![1];
    expect(await DB.prepare("SELECT ig_trial FROM sched_posts WHERE id = ?").bind(id).first()).toEqual({ ig_trial: "MANUAL" });
    const calls = mockFetch([limit, [`POST ${IG}/1789/media`, () => res({ id: "K1" })]]);
    await tick();
    expect(posts(calls)).toHaveLength(0); // nothing before his Approve tap
    await queueCommand(deps(), `ok ${id}`);
    await tick();
    expect(posts(calls).map(bodyOf)).toEqual([{ media_type: "REELS", video_url: VID, caption: "Tour", trial_params: { graduation_strategy: "MANUAL" } }]);
    const auto = await scheduleCommand(deps(), `now ig\nAuto\n${VID}`, null, false, [], { igTrial: "SS_PERFORMANCE" });
    expect(auto.text).toContain("Instagram shares it with your followers by itself if it does well");
  });
  it("a trial for a photo, or a post not on Instagram, is a normal post", async () => {
    await scheduleCommand(deps(), `now ig\nPhoto\n${IMG}`, null, false, [], { igTrial: "MANUAL" });
    await scheduleCommand(deps(), `now fb\nFb only\n${VID}`, null, false, [], { igTrial: "MANUAL" });
    expect((await DB.prepare("SELECT ig_trial FROM sched_posts").all()).results).toEqual([{ ig_trial: null }, { ig_trial: null }]);
  });
  it("Meta refuses the trial: nothing goes out on Instagram, he is asked, and only his tap posts a normal reel", async () => {
    const out = await scheduleCommand(deps(), `now ig\nTour\n${VID}`, null, false, [], { igTrial: "MANUAL" });
    const id = out.text.match(/^🗓 #(\d+)/)![1];
    await queueCommand(deps(), `ok ${id}`);
    let trialRefused = true;
    const calls = mockFetch([
      limit,
      [`POST ${IG}/1789/media_publish`, () => res({ id: "IGPOST1" })],
      [`POST ${IG}/1789/media`, (c) => (trialRefused && JSON.parse(c.body).trial_params ? graphErr(400, 100, "(#100) Trial reels are not available for this account") : res({ id: "K9" }))],
      [`GET ${IG}/K9?`, () => res({ status_code: "FINISHED" })],
      [`GET ${IG}/IGPOST1?`, () => res({ permalink: "https://www.instagram.com/reel/x/" })],
    ]);
    await tick();
    expect(posts(calls)).toHaveLength(1); // only the refused trial container: no normal reel behind his back
    expect((await result("instagram")).step).toBe("failed");
    const ask = sent.find((s) => /refused the trial reel/.test(s.text))!;
    expect(ask.text).toContain("Nothing went out on Instagram");
    expect(JSON.stringify(ask.markup)).toContain(`/queue reel ${id}`);
    for (let i = 0; i < 3; i++) await tick();
    expect(posts(calls)).toHaveLength(1); // still nothing until he taps
    trialRefused = false;
    expect((await queueCommand(deps(), `reel ${id}`)).text).toContain("as a normal reel");
    for (let i = 0; i < 3; i++) await tick();
    const bodies = posts(calls).map(bodyOf);
    expect(bodies[1]).toEqual({ media_type: "REELS", video_url: VID, caption: "Tour" });
    expect((await result("instagram")).step).toBe("done");
  });
  it("a trial container that ends in ERROR, or a refused publish, asks him too", async () => {
    const out = await scheduleCommand(deps(), `now ig\nTour\n${VID}`, null, false, [], { igTrial: "SS_PERFORMANCE" });
    const id = out.text.match(/^🗓 #(\d+)/)![1];
    await queueCommand(deps(), `ok ${id}`);
    const calls = mockFetch([limit, [`POST ${IG}/1789/media`, () => res({ id: "K5" })], [`GET ${IG}/K5?`, () => res({ status_code: "ERROR", status: "trial not allowed" })]]);
    await tick();
    await tick();
    expect((await result("instagram")).step).toBe("failed");
    expect(posts(calls).filter((c) => c.url.endsWith("/media_publish"))).toHaveLength(0);
    expect(sent.some((s) => /refused the trial reel/.test(s.text) && JSON.stringify(s.markup).includes(`/queue reel ${id}`))).toBe(true);
  });
});
