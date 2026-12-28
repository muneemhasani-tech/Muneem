// TikTok in the post queue (tiktok.ts through scheduler.ts), against a real SQLite stand-in for D1 and a recorded
// fetch: the inbox (draft) flow by exact URL and body, Direct Post only when turned on, the rotating refresh token,
// never twice, the approval and pause guardrails, and a GET-only /queue check. No network is used.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { bodyOf, mockFetch, res, type Call } from "./fetchmock";
import { tzOffsetMinutes } from "../src/extras";
import { Budget, kvGet, setPaused } from "../src/instagram";
import { checkPost, isManual, postingCheck, queueCommand, schedSchema, schedTick, scheduleCommand, type SchedDeps, type SchedEnv } from "../src/scheduler";
import { TT_API, ttAccessToken, ttCall, ttKeepAlive } from "../src/tiktok";

const CK = "ttclientkey_0001";
const CS = "ttclientsecret_0002xyz";
const RT1 = "rft.first_refresh_0003xyz";
const RT2 = "rft.second_refresh_0004xyz";
const RT3 = "rft.third_refresh_0005xyz";
const AT1 = "act.access_one_0006xyz";
const AT2 = "act.access_two_0007xyz";
const SECRETS = [CS, RT1, RT2, RT3, AT1, AT2];
const ENV: SchedEnv = { TIKTOK_CLIENT_KEY: CK, TIKTOK_CLIENT_SECRET: CS, TIKTOK_REFRESH_TOKEN: RT1, WEBHOOK_SECRET: "whsec_test_abcdef" };
const T0 = Date.UTC(2026, 11, 19, 6, 0); // Saturday 19 Dec 2026, 12:00 in Dhaka
const OFF = tzOffsetMinutes("+06:00");
const VID = "https://cdn.example.com/tour.mp4";
const IMG = "https://cdn.example.com/listing.jpg";
const UPLOAD = "https://open-upload.tiktokapis.com/upload/?upload_id=77&upload_token=abc";
const VIDEO_BYTES = new Uint8Array(1234);

const TOKEN = `POST ${TT_API}/v2/oauth/token/`;
const INBOX = `POST ${TT_API}/v2/post/publish/inbox/video/init/`;
const DIRECT = `POST ${TT_API}/v2/post/publish/video/init/`;
const CREATOR = `POST ${TT_API}/v2/post/publish/creator_info/query/`;
const STATUS = `POST ${TT_API}/v2/post/publish/status/fetch/`;
const USER = `GET ${TT_API}/v2/user/info/`;

let DB: any;
let T: number;
let sent: Array<{ text: string; markup?: any }>;
let logs: string[];

beforeEach(async () => {
  DB = d1();
  T = T0;
  sent = [];
  logs = [];
  vi.spyOn(console, "log").mockImplementation((...a: unknown[]) => void logs.push(a.map(String).join(" ")));
  await schedSchema(DB);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function deps(over: Partial<SchedEnv> = {}): SchedDeps {
  return {
    DB,
    env: { ...ENV, ...over },
    now: () => T,
    off: OFF,
    send: async (text, markup) => (sent.push({ text, markup }), true),
    tgFile: async () => new Uint8Array([1, 2, 3]),
    origin: async () => "https://zb.example.workers.dev",
  };
}
/** TikTok's envelope: data, plus error.code "ok" on success. */
const ok = (data: unknown) => res({ data, error: { code: "ok", message: "", log_id: "L1" } });
const ttErr = (status: number, code: string, message: string) => res({ data: {}, error: { code, message, log_id: "L2" } }, status);
/** The token endpoint hands back a new refresh token every time, as TikTok's docs say. */
function tokenRoute(pairs: Array<[string, string]>, rexpSec: number[] = [31536000]) {
  let i = 0;
  return () => {
    const n = i++;
    const [acc, ref] = pairs[Math.min(n, pairs.length - 1)];
    return res({ access_token: acc, expires_in: 86400, refresh_token: ref, refresh_expires_in: rexpSec[Math.min(n, rexpSec.length - 1)], open_id: "OPEN1", scope: "user.info.basic,video.upload,video.publish", token_type: "Bearer" });
  };
}
const video = (): [string, () => Response] => [`GET ${VID}`, () => new Response(VIDEO_BYTES, { status: 200, headers: { "content-type": "video/mp4" } })];
const tiktokCalls = (calls: Call[]) => calls.filter((c) => c.url.includes("tiktokapis.com"));
const publishCalls = (calls: Call[]) => calls.filter((c) => c.url.includes("/v2/post/publish/") || c.url.startsWith("https://open-upload"));
function noLeaks(calls: Call[]) {
  for (const s of sent) for (const t of SECRETS) expect(s.text + JSON.stringify(s.markup ?? {})).not.toContain(t);
  for (const l of logs) for (const t of SECRETS) expect(l).not.toContain(t);
  // tokens go in the Authorization header or the token form body, never in a URL
  for (const c of calls) for (const t of SECRETS) expect(c.url).not.toContain(t);
}
async function tick(d = deps()) {
  await schedTick(d);
  T += 60_000;
}
async function scheduleOk(d: SchedDeps, arg: string) {
  const out = await scheduleCommand(d, arg, null);
  const id = out.text.match(/^🗓 #(\d+)/)?.[1];
  expect(id, out.text).toBeTruthy();
  expect((await queueCommand(d, `ok ${id}`)).text).toContain(`✅ Approved. Post #${id}`);
  return out;
}
const result = async () => DB.prepare("SELECT * FROM sched_results WHERE platform = 'tiktok'").first();

describe("connected or not", () => {
  it("unconnected TikTok stays copy-ready; connected TikTok is posted by the queue", () => {
    expect(isManual("tiktok", "video", {})).toBe(true);
    expect(isManual("tiktok", "video", ENV)).toBe(false);
    expect(isManual("tiktok", "video")).toBe(true); // old callers keep the old behaviour
    expect(checkPost(["tiktok"], "hi", [{ kind: "video" }], {})).toEqual([]);
    expect(checkPost(["tiktok"], "hi", [{ kind: "video" }], ENV)).toEqual([]);
  });
  it("half set up: says exactly which secret is missing, with the live config", () => {
    const errs = checkPost(["tiktok"], "hi", [{ kind: "video" }], { TIKTOK_CLIENT_KEY: CK, WEBHOOK_SECRET: "whsec_test_abcdef" });
    expect(errs[0]).toContain("TikTok needs TIKTOK_CLIENT_SECRET, TIKTOK_REFRESH_TOKEN");
    expect(errs[0]).toContain("npx wrangler secret put TIKTOK_CLIENT_SECRET -c wrangler.live.toml");
  });
  it("without a key to seal the rotating refresh token, it refuses instead of losing it", () => {
    const errs = checkPost(["tiktok"], "hi", [{ kind: "video" }], { ...ENV, WEBHOOK_SECRET: "" });
    expect(errs[0]).toContain("SOCIAL_KEY");
  });
  it("TikTok still needs a video", () => {
    expect(checkPost(["tiktok"], "hi", [{ kind: "image" }], ENV)).toContain("TikTok needs a video.");
  });
  it("Direct Post needs his own privacy choice; there is no default", () => {
    expect(checkPost(["tiktok"], "hi", [{ kind: "video" }], { ...ENV, TIKTOK_POST_MODE: "direct" })[0]).toContain("TIKTOK_PRIVACY");
    expect(checkPost(["tiktok"], "hi", [{ kind: "video" }], { ...ENV, TIKTOK_POST_MODE: "direct", TIKTOK_PRIVACY: "SELF_ONLY" })).toEqual([]);
  });
  it("the approval card says it goes to his TikTok inbox as a draft", async () => {
    mockFetch([]);
    const out = await scheduleCommand(deps(), `now tiktok\nWatch the tour\n${VID}`, null);
    expect(out.text).toContain("TikTok: the video goes to your TikTok inbox as a draft");
    expect(out.text).toContain("Nothing goes out until you tap ✅ Approve.");
  });
});

describe("Upload to inbox (the default)", () => {
  it("renews the key, starts an inbox upload, PUTs the file whole, then reports the draft and sends the caption", async () => {
    const calls = mockFetch([
      [TOKEN, tokenRoute([[AT1, RT2]])],
      video(),
      [INBOX, () => ok({ publish_id: "v_inbox_1", upload_url: UPLOAD })],
      [`PUT ${UPLOAD}`, () => new Response("", { status: 201 })],
      [STATUS, () => ok({ status: "SEND_TO_USER_INBOX" })],
    ]);
    const d = deps();
    await scheduleOk(d, `now tiktok\nWatch the tour today\n${VID}`);
    await tick(d);
    const tok = calls.find((c) => `${c.method} ${c.url}` === TOKEN)!;
    expect(tok.headers["content-type"]).toBe("application/x-www-form-urlencoded");
    expect(bodyOf(tok)).toEqual({ client_key: CK, client_secret: CS, grant_type: "refresh_token", refresh_token: RT1 });
    const init = calls.find((c) => `${c.method} ${c.url}` === INBOX)!;
    expect(init.headers.authorization).toBe(`Bearer ${AT1}`);
    expect(bodyOf(init)).toEqual({ source_info: { source: "FILE_UPLOAD", video_size: 1234, chunk_size: 1234, total_chunk_count: 1 } });
    const put = calls.find((c) => c.method === "PUT")!;
    expect(put.headers["content-range"]).toBe("bytes 0-1233/1234");
    expect(put.headers["content-type"]).toBe("video/mp4");
    expect(put.headers.authorization).toBeUndefined();
    expect(calls.some((c) => c.url.includes("/video/init/") && !c.url.includes("inbox"))).toBe(false); // never Direct Post
    expect(await result()).toMatchObject({ step: "wait", container_id: "v_inbox_1", children: "inbox" });

    await tick(d);
    expect(bodyOf(calls.find((c) => `${c.method} ${c.url}` === STATUS)!)).toEqual({ publish_id: "v_inbox_1" });
    expect(sent.some((s) => s.text.startsWith("📥 TikTok (post #1): the video is in your TikTok inbox as a draft."))).toBe(true);
    expect(sent.some((s) => s.text === "Watch the tour today")).toBe(true);
    expect(sent.at(-1)!.text).toContain("✅ TikTok: in your TikTok inbox as a draft: open TikTok, paste the caption sent above, and post it");
    expect(await result()).toMatchObject({ step: "done" });
    noLeaks(calls);
    // the stored copy is sealed: no token in D1 in plain text
    const raw = String(await kvGet(DB, "tok_tiktok"));
    for (const t of SECRETS) expect(raw).not.toContain(t);
  });

  it("an unclear upload answer is checked through the status call, never uploaded twice", async () => {
    let puts = 0;
    const calls = mockFetch([
      [TOKEN, tokenRoute([[AT1, RT2]])],
      video(),
      [INBOX, () => ok({ publish_id: "v_inbox_2", upload_url: UPLOAD })],
      [`PUT ${UPLOAD}`, () => (puts++, new Response("", { status: 502 }))],
      [STATUS, () => ok({ status: "PROCESSING_UPLOAD" })],
    ]);
    const d = deps();
    await scheduleOk(d, `now tiktok\n${VID}`);
    await tick(d);
    expect(await result()).toMatchObject({ step: "wait", container_id: "v_inbox_2" });
    await tick(d);
    await tick(d);
    expect(puts).toBe(1);
    expect(calls.filter((c) => `${c.method} ${c.url}` === INBOX)).toHaveLength(1);
    expect(calls.filter((c) => `${c.method} ${c.url}` === STATUS).length).toBeGreaterThanOrEqual(2);
  });

  it("TikTok's own refusal comes back in plain words", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])], video(), [INBOX, () => ttErr(403, "unaudited_client_can_only_post_to_private_accounts", "x")]]);
    const d = deps();
    await scheduleOk(d, `now tiktok\n${VID}`);
    await tick(d);
    const r = await result();
    expect(r.step).toBe("failed");
    expect(r.err).toContain("TikTok only lets an app it has not audited post to a private account");
    expect(publishCalls(calls).filter((c) => c.method === "PUT")).toHaveLength(0);
  });

  it("5 drafts in 24 hours: the sixth waits instead of being refused", async () => {
    mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])], video()]);
    for (let i = 0; i < 5; i++)
      await DB.prepare("INSERT INTO sched_results (post_id, platform, step, done_at) VALUES (?, 'tiktok', 'done', ?)").bind(100 + i, T - 3_600_000).run();
    const d = deps();
    await scheduleOk(d, `now tiktok\n${VID}`);
    await tick(d);
    const r = await DB.prepare("SELECT * FROM sched_results WHERE platform = 'tiktok' AND post_id = 1").first();
    expect(r.step).toBe("start");
    expect(r.err).toContain("TikTok allows 5 drafts in 24 hours");
  });
});

describe("Direct Post (only when he turns it on)", () => {
  const DIRECT_ENV = { TIKTOK_POST_MODE: "direct", TIKTOK_PRIVACY: "SELF_ONLY" };
  it("asks creator info, posts with his privacy choice and the caption, and links the post", async () => {
    const calls = mockFetch([
      [TOKEN, tokenRoute([[AT1, RT2]])],
      video(),
      [CREATOR, () => ok({ creator_username: "mra.realestate", creator_nickname: "MRA", privacy_level_options: ["FOLLOWER_OF_CREATOR", "MUTUAL_FOLLOW_FRIENDS", "SELF_ONLY"], comment_disabled: false, duet_disabled: true, stitch_disabled: true, max_video_post_duration_sec: 600 })],
      [DIRECT, () => ok({ publish_id: "v_pub_1", upload_url: UPLOAD })],
      [`PUT ${UPLOAD}`, () => new Response("", { status: 201 })],
      [STATUS, () => ok({ status: "PUBLISH_COMPLETE", publicaly_available_post_id: [7123456789] })],
    ]);
    const d = deps(DIRECT_ENV);
    const out = await scheduleOk(d, `now tiktok\nNew flat in Bashundhara\n${VID}`);
    expect(out.text).toContain("TikTok: posted straight to your account");
    await tick(d);
    const init = bodyOf(calls.find((c) => `${c.method} ${c.url}` === DIRECT)!);
    expect(init.post_info).toEqual({ title: "New flat in Bashundhara", privacy_level: "SELF_ONLY", disable_comment: false, disable_duet: true, disable_stitch: true, brand_content_toggle: false, brand_organic_toggle: false });
    expect(init.source_info).toEqual({ source: "FILE_UPLOAD", video_size: 1234, chunk_size: 1234, total_chunk_count: 1 });
    expect(calls.some((c) => `${c.method} ${c.url}` === INBOX)).toBe(false);
    await tick(d);
    expect(await result()).toMatchObject({ step: "done", permalink: "https://www.tiktok.com/@mra.realestate/video/7123456789" });
    noLeaks(calls);
  });

  it("test mode: even with Direct Post on, a test post goes to his inbox as a draft", async () => {
    const calls = mockFetch([
      [TOKEN, tokenRoute([[AT1, RT2]])],
      video(),
      [INBOX, () => ok({ publish_id: "v_inbox_1", upload_url: UPLOAD })],
      [`PUT ${UPLOAD}`, () => new Response("", { status: 201 })],
      [STATUS, () => ok({ status: "SEND_TO_USER_INBOX" })],
    ]);
    const d = deps(DIRECT_ENV);
    await queueCommand(d, "test on");
    await scheduleOk(d, `now tiktok\nBuying costs\n${VID}`);
    await tick(d);
    await tick(d);
    expect(calls.some((c) => `${c.method} ${c.url}` === DIRECT)).toBe(false);
    expect(calls.some((c) => `${c.method} ${c.url}` === INBOX)).toBe(true);
  });

  it("a direct caption over 2200 characters is refused at /schedule, not cut", () => {
    const errs = checkPost(["tiktok"], "a".repeat(2201), [{ kind: "video" }], { ...ENV, ...DIRECT_ENV });
    expect(errs).toContain("TikTok takes at most 2200 characters; this caption has 2201.");
    expect(checkPost(["tiktok"], "a".repeat(2201), [{ kind: "video" }], ENV)).toEqual([]); // inbox: he pastes it himself
  });

  it("a privacy choice TikTok does not offer this account is refused before anything is sent", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])], video(), [CREATOR, () => ok({ creator_username: "u", privacy_level_options: ["SELF_ONLY"] })]]);
    const d = deps({ TIKTOK_POST_MODE: "direct", TIKTOK_PRIVACY: "PUBLIC_TO_EVERYONE" });
    await scheduleOk(d, `now tiktok\n${VID}`);
    await tick(d);
    expect((await result()).err).toContain("not PUBLIC_TO_EVERYONE");
    expect(calls.some((c) => `${c.method} ${c.url}` === DIRECT)).toBe(false);
  });

  it("an unclear direct start is 'unsure', never tried again blind", async () => {
    let inits = 0;
    mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])], video(), [CREATOR, () => ok({ creator_username: "u", privacy_level_options: ["SELF_ONLY"] })], [DIRECT, () => (inits++, ttErr(500, "internal_error", "oops"))]]);
    const d = deps(DIRECT_ENV);
    await scheduleOk(d, `now tiktok\n${VID}`);
    await tick(d);
    await tick(d);
    expect(inits).toBe(1);
    expect(await result()).toMatchObject({ step: "unsure" });
    expect(sent.at(-1)!.text).toContain("❓ TikTok: TikTok did not answer clearly.");
  });
});

describe("the rotating refresh token", () => {
  it("each renewal sends the newest refresh token, saved before anything else", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2], [AT2, RT3]])]]);
    const d = deps();
    expect(await ttAccessToken(d, new Budget(5))).toBe(AT1);
    expect(await ttAccessToken(d, new Budget(5))).toBe(AT1); // still good: no call
    T += 25 * 3_600_000; // past the 24-hour access token
    expect(await ttAccessToken(d, new Budget(5))).toBe(AT2);
    const sentRefresh = calls.filter((c) => `${c.method} ${c.url}` === TOKEN).map((c) => bodyOf(c).refresh_token);
    expect(sentRefresh).toEqual([RT1, RT2]);
  });

  it("a newly set TIKTOK_REFRESH_TOKEN secret wins over the stored copy", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2], [AT2, RT3]])]]);
    await ttAccessToken(deps(), new Budget(5));
    expect(await ttAccessToken(deps({ TIKTOK_REFRESH_TOKEN: "rft.brand_new_secret_99" }), new Budget(5))).toBe(AT2);
    expect(bodyOf(calls.filter((c) => `${c.method} ${c.url}` === TOKEN)[1]).refresh_token).toBe("rft.brand_new_secret_99");
  });

  it("while another tick is renewing, it does not spend the same refresh token", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])]]);
    await DB.prepare("INSERT INTO kv (k, v) VALUES ('tok_tiktok_claim', ?)").bind(String(T - 30_000)).run();
    expect(await ttAccessToken(deps(), new Budget(5))).toBeNull();
    expect(calls).toHaveLength(0);
    T += 3 * 60_000; // a claim left by a tick that died is ignored after 2 minutes
    expect(await ttAccessToken(deps(), new Budget(5))).toBe(AT1);
  });

  it("a failed renewal is told once a day, kept for /queue check, and not retried every minute", async () => {
    const calls = mockFetch([[TOKEN, () => res({ error: "invalid_grant", error_description: "Refresh token is invalid or expired.", log_id: "L" }, 400)]]);
    const d = deps();
    await ttKeepAlive(d, new Budget(5));
    T += 60_000;
    await ttKeepAlive(d, new Budget(5));
    expect(calls).toHaveLength(1);
    T += 11 * 60_000;
    await ttKeepAlive(d, new Budget(5));
    expect(calls).toHaveLength(2);
    expect(sent.filter((s) => s.text.startsWith("⚠️ I could not renew your TikTok key"))).toHaveLength(1);
    expect(sent[0].text).toContain("Refresh token is invalid or expired.");
    const check = await postingCheck(deps());
    expect(check).toContain("❌ TikTok: I could not renew the key: Refresh token is invalid or expired.");
    noLeaks(calls);
  });

  it("in the refresh token's last 30 days it renews at most once a day, and says so if renewing does not extend it", async () => {
    const twenty = 20 * 86400;
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2], [AT2, RT3]], [twenty, twenty - 25 * 3600])]]);
    await tick();
    await tick();
    await tick();
    expect(calls.filter((c) => `${c.method} ${c.url}` === TOKEN)).toHaveLength(1);
    T += 25 * 3_600_000;
    await tick();
    expect(calls.filter((c) => `${c.method} ${c.url}` === TOKEN)).toHaveLength(2);
    expect(sent.filter((s) => s.text.startsWith("⚠️ Your TikTok connection ends"))).toHaveLength(1);
    noLeaks(calls);
  });

  it("the tick renews right away when a new secret is set, then not again until near the refresh token's end", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2], [AT2, RT3]])]]);
    await tick();
    await tick();
    expect(calls.filter((c) => `${c.method} ${c.url}` === TOKEN)).toHaveLength(1);
  });
});

describe("never twice, even when a tick is slow or dies", () => {
  it("a second tick during a slow upload neither starts nor uploads again; the publish id is kept before the upload", async () => {
    let release!: () => void;
    let putStarted!: () => void;
    const putSeen = new Promise<void>((ok) => (putStarted = ok));
    let inits = 0;
    let puts = 0;
    const calls = mockFetch([
      [TOKEN, tokenRoute([[AT1, RT2]])],
      video(),
      [INBOX, () => (inits++, ok({ publish_id: "v_slow_1", upload_url: UPLOAD }))],
      [`PUT ${UPLOAD}`, () => (puts++, putStarted(), new Promise<Response>((ok2) => (release = () => ok2(new Response("", { status: 201 })))))],
      [STATUS, () => ok({ status: "PROCESSING_UPLOAD" })],
    ]);
    const d = deps();
    await scheduleOk(d, `now tiktok\n${VID}`);
    const first = schedTick(d); // not awaited: its upload hangs
    await putSeen;
    // if this tick died now, the next one would find the publish id and only check the status
    expect(await result()).toMatchObject({ step: "wait", container_id: "v_slow_1" });
    T += 60_000;
    await schedTick(d);
    T += 60_000;
    await schedTick(d);
    release();
    await first;
    expect(inits).toBe(1);
    expect(puts).toBe(1);
    expect(calls.filter((c) => `${c.method} ${c.url}` === STATUS).length).toBeGreaterThanOrEqual(1);
  });

  it("a video link over 64 MB is refused without reading it", async () => {
    mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])], [`GET ${VID}`, () => new Response("x", { status: 200, headers: { "content-length": String(70 * 1024 * 1024) } })]]);
    const d = deps();
    await scheduleOk(d, `now tiktok\n${VID}`);
    await tick(d);
    expect(await result()).toMatchObject({ step: "failed" });
    expect((await result()).err).toContain("over 64 MB");
  });
});

describe("guardrails", () => {
  it("a post he has not approved sends nothing to TikTok", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])], video()]);
    const d = deps();
    await scheduleCommand(d, `now tiktok\n${VID}`, null);
    await tick(d);
    await tick(d);
    expect(publishCalls(calls)).toHaveLength(0);
    expect(sent.some((s) => s.text.includes("you haven't approved it"))).toBe(false);
  });

  it("/queue pause stops TikTok like everything else, even approved posts", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])], video()]);
    const d = deps();
    await scheduleOk(d, `now tiktok\n${VID}`);
    await setPaused(DB, true);
    await tick(d);
    await tick(d);
    expect(publishCalls(calls)).toHaveLength(0);
    expect(tiktokCalls(calls).every((c) => c.url.endsWith("/v2/oauth/token/"))).toBe(true);
  });
});

describe("/queue check (GET only)", () => {
  it("before the first renewal: says it tests within a minute, and calls nothing", async () => {
    const calls = mockFetch([]);
    expect(await postingCheck(deps())).toContain("🟡 TikTok: keys are set. I test them within a minute");
    expect(calls).toHaveLength(0);
  });

  it("after the renewal: shows the account by a GET, and never renews or posts from the check", async () => {
    const calls = mockFetch([[TOKEN, tokenRoute([[AT1, RT2]])], [USER, () => ok({ user: { open_id: "OPEN1", display_name: "MRA Real Estate" } })]]);
    await tick();
    const before = calls.length;
    const text = await postingCheck(deps());
    const checkCalls = calls.slice(before);
    expect(checkCalls.every((c) => c.method === "GET")).toBe(true);
    expect(checkCalls).toHaveLength(1);
    expect(text).toContain("✅ TikTok: connected as MRA Real Estate. It sends videos to your TikTok inbox as drafts.");
    expect(text).not.toMatch(/\bX\b/); // X was dropped (24 Dec 2026): not offered any more
    noLeaks(calls);
  });

  it("not connected: the old line, unchanged", async () => {
    mockFetch([]);
    expect(await postingCheck(deps({ TIKTOK_CLIENT_KEY: "", TIKTOK_CLIENT_SECRET: "", TIKTOK_REFRESH_TOKEN: "" }))).toContain("📋 TikTok: I send you the text at the time, and you post it yourself.");
  });
});

describe("ttCall reads TikTok's envelope", () => {
  it('error.code "ok" is success; other codes are classified; secrets are scrubbed', async () => {
    mockFetch([
      ["GET https://t/ok", () => ok({ x: 1 })],
      ["GET https://t/rate", () => ttErr(429, "rate_limit_exceeded", "slow")],
      ["GET https://t/tok", () => ttErr(401, "access_token_invalid", `bad ${AT1}`)],
      ["GET https://t/down", () => ttErr(500, "internal_error", "down")],
    ]);
    expect((await ttCall("https://t/ok", {}, SECRETS)).ok).toBe(true);
    expect((await ttCall("https://t/rate", {}, SECRETS)).err?.kind).toBe("rate");
    const tok = await ttCall("https://t/tok", {}, SECRETS);
    expect(tok.err?.kind).toBe("token");
    expect(tok.err?.message).not.toContain(AT1);
    expect((await ttCall("https://t/down", {}, SECRETS)).err?.kind).toBe("transient");
  });
});

describe("photos are not sent to TikTok", () => {
  it("a photo post naming TikTok is refused at /schedule", async () => {
    mockFetch([]);
    const out = await scheduleCommand(deps(), `now tiktok\nHi\n${IMG}`, null);
    expect(out.text).toContain("TikTok needs a video.");
  });
});
