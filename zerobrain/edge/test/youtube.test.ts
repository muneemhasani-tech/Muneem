// YouTube in the post queue (youtube.ts through scheduler.ts), against a real SQLite stand-in for D1 and a recorded
// fetch: the checks before queueing, the privacy setting on the card, his ✅ Approve tap and the stop switch, the
// resumable upload by exact URL, header and body, never uploading twice when an answer is unclear, the quota wait,
// the 7-day sign-in ending, /queue check, and no secret in any message, log or URL.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { bodyOf, mockFetch, res, type Call } from "./fetchmock";
import { tzOffsetMinutes } from "../src/extras";
import { Budget } from "../src/instagram";
import { AUTO, checkPost, missingLine, parseSchedule, postingCheck, queueCommand, schedSchema, schedTick, scheduleCommand, type SchedDeps, type SchedEnv } from "../src/scheduler";
import { YT_DAILY_CAP, nextQuotaReset, ytCheckPost, ytStep, ytTitleDesc } from "../src/youtube";

const CLIENT_ID = "1234-client.apps.googleusercontent.com";
const CLIENT_SECRET = "GOCSPX-test_secret_0001";
const REFRESH = "1//refresh_test_0002xyz";
const ACCESS = "ya29.access_test_0003xyz";
const SESSION = "https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status&upload_id=SESSION_test_0004";
const SECRETS = [CLIENT_SECRET, REFRESH, ACCESS, "SESSION_test_0004"];
const ENV: SchedEnv = { YT_CLIENT_ID: CLIENT_ID, YT_CLIENT_SECRET: CLIENT_SECRET, YT_REFRESH_TOKEN: REFRESH, WEBHOOK_SECRET: "whsec_test_abcdef" };
const TOKEN = "POST https://oauth2.googleapis.com/token";
const OPEN = "POST https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable";
const PUT = `PUT ${SESSION}`;
const VID = "https://cdn.example.com/tour.mp4";
const BYTES = new Uint8Array([0, 0, 0, 24, 102, 116, 121, 112]); // 8 bytes of "mp4"
const T0 = Date.UTC(2026, 11, 24, 6, 0); // Thursday 24 Dec 2026, 12:00 in Dhaka
const OFF = tzOffsetMinutes("+06:00");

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
    return v ? { body: v.bytes, size: v.bytes.byteLength, httpMetadata: { contentType: v.type }, arrayBuffer: async () => v.bytes.slice().buffer } : null;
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
    tgFile: async () => BYTES,
    origin: async () => "https://zb.example.workers.dev",
  };
}
async function tick(d = deps()) {
  await schedTick(d);
  T += 60_000;
}
async function scheduleOk(d: SchedDeps, arg: string, update: any = null) {
  const out = await scheduleCommand(d, arg, update);
  const id = out.text.match(/^🗓 #(\d+)/)?.[1];
  expect(id, out.text).toBeTruthy();
  expect((await queueCommand(d, `ok ${id}`)).text).toContain(`✅ Approved. Post #${id}`);
  return out;
}
const result = async () => DB.prepare("SELECT * FROM sched_results WHERE platform = 'youtube'").first();
const google = (calls: Call[]) => calls.filter((c) => c.url.includes("googleapis.com"));
function noLeaks(calls: Call[]) {
  for (const s of sent) for (const t of SECRETS) expect(s.text + JSON.stringify(s.markup ?? {})).not.toContain(t);
  for (const l of logs) for (const t of SECRETS) expect(l).not.toContain(t);
  // the secrets go to Google's token endpoint in the form body only; the access token only in the Authorization header
  for (const c of calls) for (const t of [CLIENT_SECRET, REFRESH, ACCESS]) expect(c.url).not.toContain(t);
  for (const c of calls) if (c.url !== "https://oauth2.googleapis.com/token") for (const t of [CLIENT_SECRET, REFRESH]) expect(c.body).not.toContain(t);
}
const video = () => new Response(BYTES, { status: 200, headers: { "content-type": "video/mp4", "content-length": String(BYTES.byteLength) } });
const tokenOk = () => res({ access_token: ACCESS, expires_in: 3599, scope: "https://www.googleapis.com/auth/youtube.upload https://www.googleapis.com/auth/youtube.readonly", token_type: "Bearer" });
const opened = () => new Response(null, { status: 200, headers: { location: SESSION } });
const uploaded = (privacy = "private") => res({ kind: "youtube#video", id: "VID123", status: { uploadStatus: "uploaded", privacyStatus: privacy } }, 201);
const quotaErr = (reason: string) => res({ error: { code: 403, message: "The request cannot be completed because you have exceeded your quota.", errors: [{ reason, domain: "youtube.quota" }] } }, 403);

describe("reading and checking a YouTube post before it is queued", () => {
  it("yt and youtube name it; all leaves it out; the title is the first line", () => {
    expect(parseSchedule(`tomorrow 9am yt\nFlat tour in Gulshan\nThree beds, south facing.\n${VID}`, T0, OFF)).toMatchObject({ platforms: ["youtube"], caption: "Flat tour in Gulshan\nThree beds, south facing.", urls: [VID] });
    expect(parseSchedule("tomorrow 9am youtube ig Tour", T0, OFF)).toMatchObject({ platforms: ["youtube", "instagram"] });
    expect(AUTO).not.toContain("youtube");
    expect(ytTitleDesc("  Title here \nline two\nline three")).toEqual({ title: "Title here", description: "line two\nline three" });
  });
  it("refuses photos, text, no title, long titles, angle brackets and missing secrets, saying how to fix", () => {
    expect(ytCheckPost("Title", [{ kind: "image" }])).toContain("YouTube takes exactly one video (no photos).");
    expect(ytCheckPost("Title", [])).toContain("YouTube takes exactly one video (no photos).");
    expect(ytCheckPost("Title", [{ kind: "video" }, { kind: "video" }])).toContain("YouTube takes exactly one video (no photos).");
    expect(ytCheckPost("", [{ kind: "video" }])).toContain("YouTube needs a title: the first line of the caption.");
    expect(ytCheckPost("x".repeat(101), [{ kind: "video" }])[0]).toContain("at most 100 characters; the first line has 101");
    expect(ytCheckPost("Best <deal>", [{ kind: "video" }])).toContain("YouTube doesn't allow < or > in the title or description.");
    expect(ytCheckPost(`T\n${"ক".repeat(1700)}`, [{ kind: "video" }])[0]).toContain("at most 5000 bytes");
    expect(ytCheckPost("Fine title\nFine text", [{ kind: "video" }])).toEqual([]);
    const miss = missingLine("youtube", { YT_CLIENT_ID: CLIENT_ID });
    expect(miss).toContain("YouTube needs YT_CLIENT_SECRET, YT_REFRESH_TOKEN");
    expect(miss).toContain("npx wrangler secret put YT_CLIENT_SECRET -c wrangler.live.toml");
    expect(missingLine("youtube", ENV)).toBeNull();
    expect(checkPost(["youtube"], "Tour", [{ kind: "video" }], {})[0]).toContain("YouTube needs YT_CLIENT_ID");
  });
  it("the card shows the title and the privacy, private until he chooses; nothing is queued that YouTube would refuse", async () => {
    const out = await scheduleCommand(deps(), `tomorrow 9am yt\nFlat tour in Gulshan\nThree beds.\n${VID}`, null);
    expect(out.text).toContain('YouTube: title "Flat tour in Gulshan", uploaded as private (only you can see it).');
    expect(out.text).toContain("Nothing goes out until you tap ✅ Approve.");
    const photo = await scheduleCommand(deps(), "tomorrow 9am yt\nTitle\nhttps://cdn.example.com/a.jpg", null);
    expect(photo.text).toContain("Not queued:\nYouTube takes exactly one video (no photos).");
  });
  it("/queue youtube shows and changes the privacy", async () => {
    expect((await queueCommand(deps(), "youtube")).text).toContain("go up as private (only you can see it)");
    expect((await queueCommand(deps(), "yt loud")).text).toContain("Choose one:");
    expect((await queueCommand(deps(), "yt unlisted")).text).toContain("From now on YouTube videos go up as unlisted");
    expect((await queueCommand(deps(), "youtube")).text).toContain("go up as unlisted");
  });
});

describe("the upload, behind his Approve tap and the stop switch", () => {
  it("nothing is uploaded without his ✅ Approve tap", async () => {
    const calls = mockFetch([]);
    await scheduleCommand(deps(), `now yt\nTour\n${VID}`, null);
    await tick();
    await tick();
    expect(google(calls)).toEqual([]);
    // a "now" post gets no extra reminder: its card already says it waits for Approve
    expect(sent.some((s) => s.text.includes("you haven't approved it"))).toBe(false);
  });
  it("nothing is uploaded while everything is paused", async () => {
    const calls = mockFetch([]);
    await scheduleOk(deps(), `now yt\nTour\n${VID}`);
    await queueCommand(deps(), "pause");
    await tick();
    expect(calls).toEqual([]);
  });
  it("a link: token, one session with the exact metadata, the bytes; the link comes back with YouTube's privacy", async () => {
    const calls = mockFetch([
      [`GET ${VID}`, video],
      [TOKEN, tokenOk],
      [OPEN, opened],
      [PUT, () => uploaded()],
    ]);
    await scheduleOk(deps(), `now yt\nFlat tour in Gulshan\nThree beds, south facing.\n${VID}`);
    await tick();
    const tok = calls.find((c) => `${c.method} ${c.url}` === TOKEN)!;
    expect(bodyOf(tok)).toEqual({ client_id: CLIENT_ID, client_secret: CLIENT_SECRET, refresh_token: REFRESH, grant_type: "refresh_token" });
    const open = calls.find((c) => `${c.method} ${c.url}`.startsWith(OPEN))!;
    expect(open.url).toBe("https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status");
    expect(open.headers.authorization).toBe(`Bearer ${ACCESS}`);
    expect(open.headers["x-upload-content-length"]).toBe("8");
    expect(open.headers["x-upload-content-type"]).toBe("video/mp4");
    expect(bodyOf({ ...open, headers: {} })).toEqual({
      snippet: { title: "Flat tour in Gulshan", description: "Three beds, south facing.", categoryId: "22" },
      status: { privacyStatus: "private", selfDeclaredMadeForKids: false },
    });
    const put = calls.filter((c) => c.method === "PUT");
    expect(put).toHaveLength(1);
    expect(put[0].body).toBe("(bytes 8)");
    expect(put[0].headers.authorization).toBe(`Bearer ${ACCESS}`);
    expect(await result()).toMatchObject({ step: "done", ext_id: "VID123", permalink: "https://youtu.be/VID123 (private)" });
    expect(sent.at(-1)!.text).toContain("✅ YouTube: https://youtu.be/VID123 (private)");
    noLeaks(calls);
  });
  it("a file he sent in Telegram goes from R2, with its own type, and the privacy he chose", async () => {
    const calls = mockFetch([
      [TOKEN, tokenOk],
      [OPEN, opened],
      [PUT, () => uploaded("public")],
    ]);
    await queueCommand(deps(), "youtube public");
    const update = { message: { video: { file_id: "F1", file_size: 8, mime_type: "video/quicktime", file_name: "tour.mov" } } };
    await scheduleOk(deps({ MEDIA }), "now yt Short tour", update);
    await tick(deps({ MEDIA }));
    expect(calls.some((c) => c.url.includes("cdn.example.com"))).toBe(false);
    const open = calls.find((c) => c.method === "POST" && c.url.startsWith("https://www.googleapis.com/upload/"))!;
    expect(open.headers["x-upload-content-type"]).toBe("video/quicktime");
    expect(bodyOf({ ...open, headers: {} }).status.privacyStatus).toBe("public");
    expect(await result()).toMatchObject({ step: "done", permalink: "https://youtu.be/VID123 (public)" });
    noLeaks(calls);
  });
  it("test mode: a post approved as a test uploads private even when he chose public", async () => {
    const calls = mockFetch([
      [TOKEN, tokenOk],
      [OPEN, opened],
      [PUT, () => uploaded("private")],
    ]);
    await queueCommand(deps(), "youtube public");
    await queueCommand(deps(), "test on");
    const update = { message: { video: { file_id: "F1", file_size: 8, mime_type: "video/mp4", file_name: "tour.mp4" } } };
    await scheduleOk(deps({ MEDIA }), "now yt Short tour", update);
    await queueCommand(deps(), "test off");
    await tick(deps({ MEDIA }));
    const open = calls.find((c) => c.method === "POST" && c.url.startsWith("https://www.googleapis.com/upload/"))!;
    expect(bodyOf({ ...open, headers: {} }).status.privacyStatus).toBe("private");
  });
  it("asked public but YouTube kept it private: he is told why it may be", async () => {
    mockFetch([
      [`GET ${VID}`, video],
      [TOKEN, tokenOk],
      [OPEN, opened],
      [PUT, () => uploaded("private")],
    ]);
    await queueCommand(deps(), "yt public");
    await scheduleOk(deps(), `now yt\nTour\n${VID}`);
    await tick();
    expect(sent.some((s) => s.text.includes("YouTube made video VID123 private, not public") && s.text.includes("Google's audit"))).toBe(true);
  });
});

describe("never twice: an unclear answer is checked on the same session", () => {
  it("the send times out: the session says what arrived, only the rest is sent, one video", async () => {
    let puts = 0;
    const calls = mockFetch([
      [`GET ${VID}`, video],
      [TOKEN, tokenOk],
      [OPEN, opened],
      [
        PUT,
        (c) => {
          puts++;
          if (puts === 1) return res({ error: { code: 503, message: "Backend Error" } }, 503);
          if (c.headers["content-range"] === "bytes */8") return new Response(null, { status: 308, headers: { range: "bytes=0-2" } });
          return uploaded();
        },
      ],
    ]);
    await scheduleOk(deps(), `now yt\nTour\n${VID}`);
    await tick();
    expect(await result()).toMatchObject({ step: "verify", container_id: SESSION });
    await tick();
    const put = calls.filter((c) => c.method === "PUT");
    expect(put.map((c) => [c.headers["content-range"] ?? "", c.body])).toEqual([
      ["", "(bytes 8)"],
      ["bytes */8", "(bytes 0)"],
      ["bytes 3-7/8", "(bytes 5)"],
    ]);
    expect(calls.filter((c) => `${c.method} ${c.url}`.startsWith(OPEN))).toHaveLength(1);
    expect(await result()).toMatchObject({ step: "done", ext_id: "VID123" });
    noLeaks(calls);
  });
  it("the answer was lost but the upload finished: the check finds the video and nothing is sent again", async () => {
    let puts = 0;
    const calls = mockFetch([
      [`GET ${VID}`, video],
      [TOKEN, tokenOk],
      [OPEN, opened],
      [PUT, () => (++puts === 1 ? res("", 502) : uploaded())],
    ]);
    await scheduleOk(deps(), `now yt\nTour\n${VID}`);
    await tick();
    await tick();
    expect(calls.filter((c) => c.method === "PUT").map((c) => c.headers["content-range"] ?? "")).toEqual(["", "bytes */8"]);
    expect(await result()).toMatchObject({ step: "done", ext_id: "VID123" });
  });
  it("the session is gone after a send was tried: unsure, he checks YouTube Studio, Retry opens a new one", async () => {
    let puts = 0;
    const calls = mockFetch([
      [`GET ${VID}`, video],
      [TOKEN, tokenOk],
      [OPEN, opened],
      [PUT, () => (++puts === 1 ? res("", 500) : res({ error: { code: 404, message: "Not Found" } }, 404))],
    ]);
    await scheduleOk(deps(), `now yt\nTour\n${VID}`);
    await tick();
    await tick();
    expect(await result()).toMatchObject({ step: "unsure" });
    const report = sent.at(-1)!;
    expect(report.text).toContain("❓ YouTube: YouTube closed the upload before I heard it finish. Check YouTube Studio before you tap Retry.");
    expect(JSON.stringify(report.markup)).toContain("/queue retry 1 youtube");
    expect(calls.filter((c) => `${c.method} ${c.url}`.startsWith(OPEN))).toHaveLength(1);
    noLeaks(calls);
  });
});

describe("limits, quota and the sign-in", () => {
  it("the sign-in ended (Testing mode, 7 days): failed with how to fix it, no upload opened", async () => {
    const calls = mockFetch([
      [`GET ${VID}`, video],
      [TOKEN, () => res({ error: "invalid_grant", error_description: `Token has been expired or revoked. ${REFRESH}` }, 400)],
    ]);
    await scheduleOk(deps(), `now yt\nTour\n${VID}`);
    await tick();
    const r = await result();
    expect(r.step).toBe("failed");
    expect(r.err).toContain("Google refused the YouTube sign-in (Token has been expired or revoked. [hidden])");
    expect(r.err).toContain("npx wrangler secret put YT_REFRESH_TOKEN -c wrangler.live.toml");
    expect(r.err).toContain("7 days");
    expect(calls.some((c) => c.url.startsWith("https://www.googleapis.com/"))).toBe(false);
    noLeaks(calls);
  });
  it("the daily quota is used up: it waits for the Pacific-midnight reset, then goes", async () => {
    let n = 0;
    mockFetch([
      [`GET ${VID}`, video],
      [TOKEN, tokenOk],
      [OPEN, () => (++n === 1 ? quotaErr("quotaExceeded") : opened())],
      [PUT, () => uploaded()],
    ]);
    await scheduleOk(deps(), `now yt\nTour\n${VID}`);
    await tick();
    const r = await result();
    expect(r.step).toBe("start");
    expect(r.next_at).toBe(Date.UTC(2026, 11, 24, 8, 5));
    expect(r.err).toContain("resets at midnight Pacific time");
    T = Date.UTC(2026, 11, 24, 8, 5);
    await tick();
    expect(await result()).toMatchObject({ step: "done" });
    expect(nextQuotaReset(Date.UTC(2026, 11, 24, 9, 0))).toBe(Date.UTC(2026, 11, 25, 8, 5));
  });
  it(`at most ${YT_DAILY_CAP} videos in 24 hours: the next waits, nothing is called`, async () => {
    const calls = mockFetch([]);
    for (let i = 0; i < YT_DAILY_CAP; i++) await DB.prepare("INSERT INTO sched_results (post_id, platform, step, done_at) VALUES (?, 'youtube', 'done', ?)").bind(900 + i, T - 3_600_000).run();
    await scheduleOk(deps(), `now yt\nTour\n${VID}`);
    await tick();
    const r = await DB.prepare("SELECT * FROM sched_results WHERE platform = 'youtube' AND post_id < 900").first();
    expect(r).toMatchObject({ step: "start" });
    expect(r.err).toContain(`${YT_DAILY_CAP} YouTube videos in the last 24 hours`);
    expect(calls).toEqual([]);
  });
  it("too few calls left in this tick: the step waits whole for the next", async () => {
    const calls = mockFetch([]);
    const row = { platform: "youtube", step: "start" as const, container_id: null, ext_id: null, permalink: null, attempts: 0, next_at: null, err: null };
    const out = await ytStep({ DB, env: ENV, now: T, budget: new Budget(3), caption: "Tour", media: [{ url: VID, r2_key: null, mime: "", public: VID }], send: async () => true }, row);
    expect(out).toEqual(row);
    expect(calls).toEqual([]);
  });
});

describe("/queue check for YouTube: creates nothing", () => {
  const only = { FB_PAGE_TOKEN: "", IG_ACCESS_TOKEN: "", THREADS_TOKEN: "" };
  it("connected: names the channel and the privacy; the only POST is the sign-in, every YouTube call is a GET", async () => {
    const calls = mockFetch([
      [TOKEN, tokenOk],
      ["GET https://www.googleapis.com/youtube/v3/channels?part=snippet&mine=true", () => res({ items: [{ id: "UC1", snippet: { title: "MRA Real Estate" } }] })],
    ]);
    const text = await postingCheck(deps(only));
    expect(text).toContain('✅ YouTube: connected to "MRA Real Estate". Videos go up as private (only you can see it); at most 6 a day.');
    expect(text).toContain("Nothing was posted.");
    for (const c of calls) expect(c.url.startsWith("https://www.googleapis.com/") ? c.method : c.url).toBe(c.url.startsWith("https://www.googleapis.com/") ? "GET" : "https://oauth2.googleapis.com/token");
    noLeaks(calls);
  });
  it("not connected, a sign-in that ended, a key that can't upload", async () => {
    expect(await postingCheck(deps({ ...only, YT_REFRESH_TOKEN: "" }))).toContain("⚪ YouTube: not connected yet (docs/connect-youtube.md).");
    mockFetch([[TOKEN, () => res({ error: "invalid_grant", error_description: "Token has been expired or revoked." }, 400)]]);
    expect(await postingCheck(deps(only))).toContain("❌ YouTube: Google refused the sign-in (Token has been expired or revoked.)");
    mockFetch([
      [TOKEN, () => res({ access_token: ACCESS, scope: "https://www.googleapis.com/auth/youtube.readonly" })],
      ["GET https://www.googleapis.com/youtube/v3/channels?", () => res({ items: [{ snippet: { title: "MRA Real Estate" } }] })],
    ]);
    expect(await postingCheck(deps(only))).toContain("the key can't upload (it needs youtube.upload)");
  });
});
