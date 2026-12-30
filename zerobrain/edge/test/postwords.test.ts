// Words typed or said while a video waits for its post buttons (30 Dec 2026). He sent a video twice, never tapped,
// and typed the messages below instead. They went to the laptop, which never had the video. Now they open the
// cloud's post buttons; nothing is posted without his ✅ Approve tap.
import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";
import { POST_WORDS_TTL_MS, allMask, captionScreen, platformsScreen, postWords, privateNote, trialNote, whenScreen, wizScreen, wordsMask, wordsScreen, type Draft } from "../src/postwiz";

const TODAY = ["Finish this task", "Post on private", "/code post the videoin all the connected channels", "This is the video file finish the task handed before", "Here is the video"];
const video: Draft = { kind: "video", message: { message_id: 1, video: { file_id: "V" } }, text: "BUYING COSTS.", mask: 0, at: 0 };
const photo: Draft = { ...video, kind: "photo", message: { message_id: 2, photo: [{ file_id: "P" }] } };

describe("words that mean posting (postWords)", () => {
  it("every message he typed on 30 Dec means posting", () => {
    for (const t of TODAY) expect(postWords(t), t).not.toBeNull();
    expect(postWords("Post on private")).toMatchObject({ private: true, all: false, mask: 0 });
    expect(postWords("/code post the videoin all the connected channels")).toMatchObject({ all: true, private: false });
    expect(postWords("Here is the video")).toMatchObject({ all: false, private: false, mask: 0 });
  });
  it("other ways he may say it", () => {
    for (const t of ["post it", "Publish", "upload it on youtube and tiktok", "post everywhere", "done", "go ahead", "Can you post it on all channels?", "post to every platform", "🎤 Post it on Facebook.", "private", "post it as a test"]) expect(postWords(t), t).not.toBeNull();
    expect(postWords("upload it on youtube and tiktok")!.mask).toBe(8 | 16);
    expect(postWords("post it fb and ig")!.mask).toBe(1 | 2);
    expect(postWords("post it as a test")!.private).toBe(true);
    expect(postWords("post it unlisted on yt")).toMatchObject({ private: true, mask: 8 });
  });
  it("questions, other jobs and other /commands are not posting words", () => {
    for (const t of [
      "What is the stamp duty on a 1200 sqft flat?",
      "how many posts went out this week",
      "write a post about stamp duty",
      "today's posts",
      "make a carousel on stamp duty",
      "edit the video, cut the first 3 seconds",
      "/code fix the parser",
      "/queue",
      "/schedule now fb Hi",
      "/post",
      "remind me at 5 to call the bank",
      "done with the khatian? what did it say about the dag",
      "publish the blog post",
      "upload the deed to drive",
      "reply to all the leads",
      "read all pages of the deed",
      "send the photo to the lawyer",
      "share the video with the buyer",
      "finish the report before the video call",
      "the",
      "on",
      "",
    ])
      expect(postWords(t), t).toBeNull();
  });
  it("all ticks every platform the draft allows; named ones tick those; a photo can't go to YouTube or TikTok", () => {
    expect(wordsMask(video, postWords("post in all the connected channels")!)).toBe(31);
    expect(wordsMask(photo, postWords("post on every channel")!)).toBe(allMask(photo));
    expect(wordsMask(photo, postWords("post it on youtube and fb")!)).toBe(1);
    expect(wordsMask({ ...video, mask: 3 }, postWords("Here is the video")!)).toBe(3); // keeps what he already ticked
  });
  it("leads to the existing screens, never straight to a post card", () => {
    const none = wordsScreen(video, postWords("Here is the video")!);
    expect(none).toEqual(platformsScreen(video, 0));
    const all = wordsScreen(video, postWords("post on all channels")!);
    expect(all).toEqual(captionScreen(video, 31));
  });
  it("private says what it means on each platform, and which have no private posts", () => {
    const p = { ...video, private: true };
    expect(privateNote(video, 31)).toBe("");
    const n = privateNote(p, 31);
    expect(n).toMatch(/YouTube goes up private/);
    expect(n).toMatch(/TikTok goes to your TikTok inbox as a draft/);
    expect(n).toMatch(/Facebook stays unpublished/);
    expect(n).toMatch(/Instagram and Threads have no private posts, so they are not published/);
    expect(privateNote(p, 8)).not.toMatch(/Instagram|Facebook/);
    expect(privateNote({ ...photo, private: true }, 2)).toMatch(/Private: Instagram has no private posts/);
    for (const s of [platformsScreen(p, 0), captionScreen(p, 31), whenScreen(p, 31, "m")]) expect((s as any).text).toMatch(/🔒 Private/);
  });
});

// ---------- through the whole Worker ----------

type Tg = Array<{ method: string; body: any }>;
async function harness(extra: Record<string, unknown> = {}) {
  const worker = (await import("../src/index")).default;
  const DB = d1();
  DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
  const kv = new Map<string, { v: ArrayBuffer; meta: any }>();
  const MEDIA_KV = {
    put: async (k: string, v: ArrayBuffer, o: any) => void kv.set(k, { v, meta: o?.metadata }),
    getWithMetadata: async (k: string) => (kv.has(k) ? { value: kv.get(k)!.v, metadata: kv.get(k)!.meta } : { value: null, metadata: null }),
    delete: async (k: string) => void kv.delete(k),
  };
  const tg: Tg = [];
  const outside: string[] = [];
  vi.stubGlobal("fetch", async (url: string, init: any) => {
    const u = String(url);
    if (u.startsWith("https://tg.example/file/")) return new Response(new Uint8Array([0, 0, 0, 24, 102, 116]), { status: 200 });
    if (!u.startsWith("https://tg.example/")) {
      outside.push(u); // a platform or an AI engine: must not be called
      return new Response("{}", { status: 500 });
    }
    const method = u.split("/").pop()!;
    tg.push({ method, body: JSON.parse(init.body) });
    if (method === "getFile") return new Response(JSON.stringify({ ok: true, result: { file_path: "videos/v.mp4" } }), { status: 200 });
    return new Response(JSON.stringify({ ok: true, result: { message_id: 77 } }), { status: 200 });
  });
  const env: any = {
    DB, MEDIA_KV, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example",
    PUBLIC_URL: "https://zb.example.workers.dev", FB_PAGE_ID: "1", FB_PAGE_TOKEN: "x", THREADS_USER_ID: "2", THREADS_TOKEN: "y", ...extra,
  };
  const run = async (body: object) => {
    const waits: Promise<unknown>[] = [];
    await worker.fetch(new Request("https://zb.example.workers.dev/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify(body) }) as any, env, { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any);
    await Promise.all(waits);
  };
  const chat = { id: 42, type: "private" };
  let id = 1;
  const laptopOn = () => {
    // the laptop polled a moment ago, so a message it should get stays queued for it
    DB.raw.prepare("INSERT INTO kv (k, v) VALUES ('laptop_seen', ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").run(String(Date.now()));
  };
  const sendVideo = (caption = "") => run({ update_id: id++, message: { message_id: 50 + id, from: { id: 42 }, chat, date: 1, ...(caption ? { caption } : {}), video: { file_id: `VID${id}`, file_size: 6, mime_type: "video/mp4" } } });
  const say = async (text: string) => {
    const uid = id++;
    await run({ update_id: uid, message: { message_id: 100 + uid, from: { id: 42 }, chat, date: 2, text } });
    return DB.raw.prepare("SELECT state, body FROM updates WHERE update_id = ?").get(uid) as { state: string; body: string };
  };
  const press = (data: string) => run({ update_id: id++, callback_query: { id: `cq${id}`, from: { id: 42 }, message: { message_id: 5, chat }, data } });
  const said = () => tg.filter((c) => c.method === "sendMessage" || c.method === "editMessageText").map((c) => String(c.body.text)).join("\n");
  const ageDraft = (ms: number) => {
    const d = JSON.parse((DB.raw.prepare("SELECT v FROM kv WHERE k = 'post_draft'").get() as any).v);
    d.at -= ms;
    DB.raw.prepare("UPDATE kv SET v = ? WHERE k = 'post_draft'").run(JSON.stringify(d));
  };
  return { DB, tg, outside, env, run, say, press, said, sendVideo, laptopOn, ageDraft, chat, nextId: () => id++ };
}

describe("typed words while a video waits, through the whole Worker", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("each of today's messages opens the post buttons in the cloud (laptop on), never the laptop", async () => {
    const h = await harness();
    h.laptopOn();
    await h.sendVideo();
    for (const t of TODAY) {
      h.tg.length = 0;
      const row = await h.say(t);
      expect(row.state, t).toBe("edge_done");
      expect(JSON.parse(row.body).message.text, t).toBe(`/tap w:say ${t}`);
      expect(h.said(), t).toMatch(/Where should this video go\?|Use it as it is|What should the post say\?/);
      expect(h.said(), t).not.toMatch(/Queued for the laptop/);
    }
    expect(h.DB.raw.prepare("SELECT COUNT(*) AS n FROM sched_posts").get()).toEqual({ n: 0 }); // words never make a post
    expect(h.outside).toEqual([]);
  });

  it("all channels ticks all five and goes to the next step; private carries on to an Approve card that stays private", async () => {
    const h = await harness();
    h.laptopOn();
    await h.sendVideo("BUYING COSTS. RATED BY SURPRISE.");
    h.tg.length = 0;
    await h.say("/code post the videoin all the connected channels");
    expect(h.said()).toMatch(/Facebook, Instagram, Threads, YouTube, TikTok/);
    expect(h.said()).toMatch(/Use it as it is/);
    h.tg.length = 0;
    await h.say("Post on private");
    expect(h.said()).toMatch(/Private: YouTube goes up private, TikTok goes to your TikTok inbox as a draft, Facebook stays unpublished/);
    expect(h.said()).toMatch(/Instagram and Threads have no private posts/);
    // his taps from here: Facebook + Threads (connected in this test), his text, now
    await h.press("t:w:g:5:m:0");
    const post = h.DB.raw.prepare("SELECT id, platforms, state, test FROM sched_posts").get() as any;
    expect(post).toMatchObject({ platforms: "facebook,threads", state: "review", test: 2 });
    expect(h.said()).toMatch(/Private post: nothing of it goes public/);
    expect(h.DB.raw.prepare("SELECT COUNT(*) AS n FROM sched_results").get()).toEqual({ n: 0 }); // nothing before Approve
    // Approve with test mode off: the post stays private
    h.tg.length = 0;
    await h.press(`c:/queue ok ${post.id}`);
    expect(h.DB.raw.prepare("SELECT state, test FROM sched_posts WHERE id = ?").get(post.id)).toEqual({ state: "queued", test: 2 });
    expect(h.said()).toMatch(/Approved[\s\S]*Private post: nothing/);
    expect(h.outside).toEqual([]);
  });

  it("a draft older than 30 minutes, no draft, or a finished draft: the words go to the laptop as before", async () => {
    const h = await harness();
    h.laptopOn();
    expect((await h.say("Here is the video")).state).toBe("queued"); // no draft at all
    await h.sendVideo();
    h.ageDraft(POST_WORDS_TTL_MS + 60_000);
    const stale = await h.say("Post on private");
    expect(stale.state).toBe("queued");
    expect(JSON.parse(stale.body).message.text).toBe("Post on private");
    await h.sendVideo();
    await h.press("t:w:x"); // cancelled
    expect((await h.say("post it")).state).toBe("queued");
  });

  it("a swipe-reply 'post it' to the video or to its buttons opens the buttons; a reply to another prompt does not", async () => {
    const h = await harness();
    h.laptopOn();
    await h.sendVideo();
    const reply = async (text: string, to: object) => {
      const uid = h.nextId();
      await h.run({ update_id: uid, message: { message_id: 300 + uid, from: { id: 42 }, chat: h.chat, date: 5, text, reply_to_message: to } });
      return h.DB.raw.prepare("SELECT state, body FROM updates WHERE update_id = ?").get(uid) as { state: string; body: string };
    };
    const toVideo = { message_id: 51, from: { id: 42 }, chat: h.chat, date: 1, video: { file_id: "VIDx" } };
    const toButtons = { message_id: 77, from: { id: 1, is_bot: true }, chat: h.chat, date: 1, text: "Where should this video go? Tap to tick, then Next.", reply_markup: { inline_keyboard: [[{ text: "▫️ Facebook", callback_data: "t:w:p:1" }]] } };
    const toOther = { message_id: 78, from: { id: 1, is_bot: true }, chat: h.chat, date: 1, text: "Something else. Reply here." };
    expect((await reply("post it", toVideo)).state).toBe("edge_done");
    expect((await reply("post it on all channels", toButtons)).state).toBe("edge_done");
    const other = await reply("post it", toOther);
    expect(other.state).toBe("queued");
    expect(JSON.parse(other.body).message.text).toBe("post it");
  });

  it("an unrelated question or other words while a draft is open go to the laptop", async () => {
    const h = await harness();
    h.laptopOn();
    await h.sendVideo();
    for (const t of ["What is the stamp duty on a 1200 sqft flat?", "write a post about stamp duty for tomorrow", "/code fix the parser", "publish the blog post", "upload the deed to drive", "reply to all the leads", "read all pages of the deed", "send the photo to the lawyer", "finish the report before the video call", "the"]) {
      const row = await h.say(t);
      expect(row.state, t).toBe("queued");
      expect(JSON.parse(row.body).message.text, t).toBe(t);
    }
  });

  it("POST_WORDS=off switches it off: the words go to the laptop as before", async () => {
    const h = await harness({ POST_WORDS: "off" });
    h.laptopOn();
    await h.sendVideo();
    const row = await h.say("Post on private");
    expect(row.state).toBe("queued");
    expect(JSON.parse(row.body).message.text).toBe("Post on private");
  });

  it("a voice note that says 'post it' while a video waits: the cloud's buttons answer, laptop on", async () => {
    const ai = { run: async () => ({ text: "Post it on YouTube." }) };
    const h = await harness({ AI: ai });
    h.laptopOn();
    await h.sendVideo();
    const uid = h.nextId();
    h.tg.length = 0;
    await h.run({ update_id: uid, message: { message_id: 400, from: { id: 42 }, chat: h.chat, date: 3, voice: { file_id: "VOICE1", file_size: 6, mime_type: "audio/ogg", duration: 2 } } });
    const row = h.DB.raw.prepare("SELECT state, body FROM updates WHERE update_id = ?").get(uid) as any;
    expect(row.state).toBe("edge_done");
    expect(JSON.parse(row.body).message.text).toBe("/tap w:say 🎤 Post it on YouTube.");
    expect(h.said()).toMatch(/I heard/);
    expect(h.said()).toMatch(/<b>YouTube<\/b>[\s\S]*What should the post say\?/);
    // a voice note about something else still goes to the laptop
    const ai2 = { run: async () => ({ text: "What is the EMI on 50 lakh?" }) };
    h.env.AI = ai2;
    const uid2 = h.nextId();
    await h.run({ update_id: uid2, message: { message_id: 401, from: { id: 42 }, chat: h.chat, date: 4, voice: { file_id: "VOICE2", file_size: 6, mime_type: "audio/ogg", duration: 2 } } });
    expect((h.DB.raw.prepare("SELECT state FROM updates WHERE update_id = ?").get(uid2) as any).state).toBe("queued");
  });
});

describe("Instagram trial reels in the video buttons (30 Dec 2026)", () => {
  afterEach(() => vi.unstubAllGlobals());
  const labels = (r: any) => ((r.markup?.inline_keyboard ?? []) as any[][]).flat().map((b) => b.text as string);
  const datas = (r: any) => ((r.markup?.inline_keyboard ?? []) as any[][]).flat().map((b) => b.callback_data as string);
  it("with Instagram ticked on a video: Reel or a trial reel, one button on the same screen (3-choice look)", () => {
    expect(labels(platformsScreen(video, 1)).join(" ")).not.toMatch(/Trial|Reel/); // no Instagram, no choice
    const s = platformsScreen(video, 2);
    // one button cycles Reel -> trial reel (non-followers first) -> trial reel shared if it does well -> Reel
    expect(labels(s)).toContain("Instagram: Reel (tap to change)");
    expect(datas(s)).toContain("t:w:r:2:m");
    const m = platformsScreen({ ...video, igTrial: "MANUAL" }, 3);
    expect(labels(m)).toContain("Instagram: Trial reel, non-followers first");
    expect(datas(m)).toContain("t:w:r:3:a");
    expect(datas(platformsScreen({ ...video, igTrial: "SS_PERFORMANCE" }, 3))).toContain("t:w:r:3:n");
    expect(labels(platformsScreen(photo, 2)).join(" ")).not.toMatch(/Trial|Reel/); // photos have no reels
    expect(wizScreen("r:3:m", video)).toEqual(platformsScreen(video, 3));
    expect(platformsScreen({ ...video, igTrial: "MANUAL" }, 3).text).toMatch(/trial reel, shown to non-followers first/);
    for (const d of datas(platformsScreen(video, 31))) expect(new TextEncoder().encode(d).length).toBeLessThanOrEqual(64);
    expect(trialNote({ ...video, igTrial: "MANUAL" }, 3)).toMatch(/trial reel, shown to non-followers first/);
    expect(trialNote({ ...video, igTrial: "MANUAL" }, 1)).toBe("");
  });
  it("his words: 'facebook instagram trial reel' ticks both and picks a trial reel", () => {
    expect(postWords("facebook instagram trial reel")).toEqual({ mask: 3, all: false, private: false, trial: "MANUAL" });
    expect(postWords("trial reel, auto")!.trial).toBe("SS_PERFORMANCE");
    expect(postWords("facebook and instagram")).toMatchObject({ mask: 3, trial: null });
    expect(postWords("post it on instagram")!.trial).toBeNull();
  });
  it("video -> 'facebook instagram trial reel' -> his text, now: one card, Instagram as a trial reel, waiting for Approve", async () => {
    const h = await harness({ IG_USER_ID: "3", IG_ACCESS_TOKEN: "z" });
    h.laptopOn();
    await h.sendVideo("BUYING COSTS. RATED BY SURPRISE.");
    h.tg.length = 0;
    await h.say("facebook instagram trial reel");
    expect(h.said()).toMatch(/Facebook, Instagram[\s\S]*Use it as it is[\s\S]*trial reel, shown to non-followers first/);
    h.tg.length = 0;
    await h.press("t:w:g:3:m:0");
    const post = h.DB.raw.prepare("SELECT platforms, state, ig_trial, test FROM sched_posts").get();
    expect(post).toEqual({ platforms: "facebook,instagram", state: "review", ig_trial: "MANUAL", test: 0 });
    expect(h.said()).toMatch(/Instagram: a trial reel, shown to non-followers first/);
    expect(h.DB.raw.prepare("SELECT COUNT(*) AS n FROM sched_results").get()).toEqual({ n: 0 });
    expect(h.outside).toEqual([]);
  });
  it("tapping Trial reel keeps it on the draft; tapping Reel takes it off", async () => {
    const h = await harness({ IG_USER_ID: "3", IG_ACCESS_TOKEN: "z" });
    await h.sendVideo("Caption");
    await h.press("t:w:r:2:m");
    expect(JSON.parse((h.DB.raw.prepare("SELECT v FROM kv WHERE k = 'post_draft'").get() as any).v)).toMatchObject({ mask: 2, igTrial: "MANUAL" });
    await h.press("t:w:r:2:n");
    expect(JSON.parse((h.DB.raw.prepare("SELECT v FROM kv WHERE k = 'post_draft'").get() as any).v)).toMatchObject({ mask: 2, igTrial: null });
  });
});
