import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";
import { allMask, captionScreen, mediaMessage, platformsScreen, scheduleArg, whenScreen, wizScreen, type Draft } from "../src/postwiz";
import { captionMessages, cleanCaption, parseCaptions, VOICE_REPLY } from "../src/voice";
import { CHECKLIST_LINK, CHECKLIST_REPLY, parseIgCommand, triggerWord } from "../src/instagram";
import { DRAFT_SYSTEM } from "../src/instagram";
import { cloudRoute } from "../src/extras";

const video: Draft = { kind: "video", message: { message_id: 1, video: { file_id: "V" } }, text: "BUYING COSTS. RATED BY SURPRISE.", mask: 0, at: 0 };
const photo: Draft = { ...video, kind: "photo", message: { message_id: 2, photo: [{ file_id: "P" }] } };
const datas = (r: any) => ((r.markup?.inline_keyboard ?? []) as any[][]).flat().map((b) => b.callback_data as string);
const labels = (r: any) => ((r.markup?.inline_keyboard ?? []) as any[][]).flat().map((b) => b.text as string);

describe("posting by tapping (postwiz)", () => {
  it("asks where with 3 choices, then ticks platforms 3 to a page, and only goes on once one is picked", () => {
    const first = platformsScreen(video, 0);
    expect(labels(first)).toEqual(["All of them", "Facebook and Instagram", "Let me pick", "✖ Cancel"]);
    expect(datas(first)).toEqual(["t:w:c:31", "t:w:c:3", "t:w:p:0:0", "t:w:x"]);
    const none = wizScreen("p:0:0", video);
    expect(labels(none)).toEqual(["▫️ Facebook", "▫️ Instagram", "▫️ Threads", "‹ Back", "Next ›", "✖ Cancel"]);
    expect(datas(none)).toContain("t:w:p:0:1"); // Next shows YouTube and TikTok
    expect(labels(wizScreen("p:0:1", video))).toEqual(expect.arrayContaining(["▫️ YouTube", "▫️ TikTok"]));
    expect(datas(wizScreen("p:0:1", video))).not.toContain("t:w:c:0"); // nothing ticked: no Next
    const fb = wizScreen("p:1", video);
    expect(labels(fb)).toContain("✅ Facebook");
    expect(datas(fb)).toContain("t:w:p:0:0"); // tapping a ticked one unticks it
    expect(datas(wizScreen("p:1:1", video))).toContain("t:w:c:1");
    for (const r of [first, none, fb, wizScreen("p:1:1", video)]) expect(labels(r).filter((l) => !["‹ Back", "Next ›", "✖ Cancel"].includes(l)).length).toBeLessThanOrEqual(3);
  });
  it("a photo can't go to YouTube or TikTok", () => {
    expect(labels(platformsScreen(photo, 0)).join(" ")).not.toMatch(/YouTube|TikTok/);
    expect(allMask(photo)).toBe(7);
    expect(wizScreen("g:31:m:0", photo)).toMatchObject({ kind: "go", mask: 7 });
  });
  it("asks for words when there are none, and never makes posts without any", () => {
    const empty = { ...video, text: "" };
    expect(datas(captionScreen(empty, 3))).toEqual(expect.arrayContaining(["t:w:c:3:idea", "t:w:c:3:type"]));
    expect(wizScreen("c:3:type", empty)).toEqual({ kind: "prompt", which: "postcaption" });
    expect(wizScreen("c:3:idea", empty)).toEqual({ kind: "prompt", which: "postidea" });
    expect(wizScreen("g:3:m:0", empty).kind).toBe("screen");
  });
  it("with his text: as it is or MRA captions, then when; the last tap says what to make", () => {
    expect(datas(captionScreen(video, 3))).toEqual(expect.arrayContaining(["t:w:n:3:m", "t:w:n:3:a"]));
    expect(datas(whenScreen(video, 3, "a"))).toEqual(["t:w:g:3:a:0", "t:w:g:3:a:2", "t:w:n:3:a:1", "t:w:c:3", "t:w:x"]);
    expect(datas(wizScreen("n:3:a:1", video))).toEqual(expect.arrayContaining(["t:w:g:3:a:1", "t:w:g:3:a:3"]));
    expect(wizScreen("g:3:a:2", video)).toEqual({ kind: "go", mask: 3, mode: "a", when: "tomorrow 9:00", whenLabel: "Tomorrow 9 AM" });
    expect(wizScreen("x", video)).toEqual({ kind: "cancel" });
  });
  it("every button fits Telegram's 64 bytes", () => {
    for (const r of [platformsScreen(video, 31), captionScreen(video, 31), captionScreen({ ...video, text: "" }, 31), whenScreen(video, 31, "a")]) for (const d of datas(r)) expect(new TextEncoder().encode(d).length).toBeLessThanOrEqual(64);
  });
  it("keeps only the file ids of the message, and builds the /schedule argument", () => {
    expect(mediaMessage({ message_id: 3, date: 9, video: { file_id: "V" }, caption: "x", from: { id: 42, first_name: "A" } })).toEqual({ message_id: 3, date: 9, video: { file_id: "V" } });
    expect(scheduleArg("now", ["fb", "threads"], " Hello \n")).toBe("now fb threads\nHello");
  });
  it("a video with no command opens the buttons; notes recordings and /commands go on as before", () => {
    const inc = (text: string) => ({ text, forwarded: false, edited: false, media: "video", callback: null });
    expect(cloudRoute(inc(""))).toEqual({ kind: "video" });
    expect(cloudRoute(inc("Buying costs"))).toEqual({ kind: "video" });
    expect(cloudRoute(inc("notes"))).toBeNull();
    expect(cloudRoute(inc("/edit tighten it"))).toBeNull();
    expect(cloudRoute(inc("/schedule now fb Hi"))).toMatchObject({ kind: "cloud", cmd: { op: "schedule" } });
  });
});

describe("MRA's voice", () => {
  it("the caption writer asks only for the platforms picked, with each one's rules", () => {
    const sys = captionMessages("Stamp duty idea", ["facebook", "youtube"])[0].content as string;
    expect(sys).toContain("[FACEBOOK]");
    expect(sys).toContain("[YOUTUBE]");
    expect(sys).not.toContain("[TIKTOK]");
    expect(sys).toMatch(/ALL CAPS/);
    expect(sys).toMatch(/No emoji, no exclamation marks/);
    expect(sys).not.toMatch(/At most one emoji/);
    expect(sys).toMatch(/Rules can change\. Verify before you pay\./);
    expect(captionMessages("Stamp duty idea", ["facebook"])[1].content).toBe("<<<\nStamp duty idea\n>>>");
  });
  it("follows the owner's Caption Rulebook on every caption (26 Dec 2026)", () => {
    const all = captionMessages("idea", ["facebook", "instagram", "threads", "youtube", "tiktok"])[0].content as string;
    // method
    expect(all).toMatch(/Full English, simple words, short sentences, no Banglish/);
    expect(all).toMatch(/Find the one idea/);
    expect(all).toMatch(/from the script only\. Add nothing the script does not support/);
    expect(all).toMatch(/one main keyword phrase[^\n]*one place word[^\n]*first line of every caption/);
    expect(all).toMatch(/Follow the script's order/);
    expect(all).toMatch(/8 words or fewer in ALL CAPS, holding the keyword/);
    expect(all).toMatch(/long-tail phrases a buyer would type/);
    expect(all).toMatch(/No keyword stuffing/);
    expect(all).toMatch(/"terms vary"/);
    expect(all).toMatch(/Every caption on every platform ends with a call to action\. When the script names a trigger word, every caption uses that same word/);
    expect(all).toMatch(/short loop of about 5 seconds/);
    // hard rules
    expect(all).toMatch(/No em dashes/);
    expect(all).toMatch(/"same road"/);
    expect(all).toMatch(/Never frame developers negatively[^\n]*read the installment sheet/);
    expect(all).toMatch(/No tax, stamp duty, fee or legal rate that is not in the owner's text/);
    expect(all).toMatch(/no guaranteed returns, no price predictions, no price claims beyond the script/);
    expect(all).toMatch(/does not offer general residential rentals\. Only luxury residential rentals and full building leases/);
    // platforms
    expect(all).toMatch(/FACEBOOK: the full structure spelled out in plain sentences[^\n]*opening line states the topic, then the points, then one safety rule, then the call to action/);
    expect(all).toMatch(/INSTAGRAM:[^\n]*payoff line[^\n]*save it and send it to someone[^\n]*"link in bio" only, never a raw link[^\n]*5 to 7 hashtags in layers: broad topic, local, intent, brand/);
    expect(all).toMatch(/THREADS: 3 to 5 short conversational lines, each on its own line, under 500 characters\. End with a question, then the call to action\. No hashtags/);
    expect(all).toMatch(/YOUTUBE: line 1 is the Shorts title, short, keyword first[^\n]*mrarealestatebd\.com[^\n]*about 4 hashtags including #Shorts/);
    expect(all).toMatch(/TIKTOK: very short[^\n]*surprise as a question only; the video carries the rest[^\n]*"link in bio", never a raw link[^\n]*about 5 hashtags/);
    expect(all).not.toMatch(/LINKEDIN|\[X\]/);
    // found in the first live test (26 Dec 2026): Instagram dropped the trigger word, questions ended in "."
    expect(all).toMatch(/INSTAGRAM:[^\n]*still end with the trigger word call to action/);
    expect(all).toMatch(/A question always ends with a question mark/);
    expect(all).toMatch(/THREADS: 3 to 5 short conversational lines, each on its own line/);
  });
  it("takes out any em dash the writer still adds", () => {
    expect(cleanCaption("Price checked \u2014 papers checked.")).toBe("Price checked, papers checked.");
    expect(cleanCaption("3\u20135 lines")).toBe("3\u20135 lines");
    expect(parseCaptions("[THREADS]\nOne\u2014two", ["threads"])).toEqual({ threads: "One, two" });
  });
  it("reads the writer's answer per platform and cleans each caption", () => {
    const got = parseCaptions("[FACEBOOK]\nBUYING COSTS.\nLine two\n\n[THREADS]\n```\nShort one\n```\n[TIKTOK]\n", ["facebook", "threads", "tiktok"]);
    expect(got).toEqual({ facebook: "BUYING COSTS.\nLine two", threads: "Short one" });
    expect(parseCaptions("[INSTAGRAM]\nnot asked", ["facebook"])).toEqual({});
    expect(cleanCaption('Caption: "Hi there"')).toBe("Hi there");
  });
  it("reply drafts carry MRA's reply voice and keep every safety rule, without caption habits", () => {
    expect(DRAFT_SYSTEM).toContain(VOICE_REPLY);
    expect(DRAFT_SYSTEM).toMatch(/Use only facts from the owner's notes/);
    expect(DRAFT_SYSTEM).toMatch(/<<< and >>>/);
    expect(DRAFT_SYSTEM).toMatch(/Bangla script/);
    expect(VOICE_REPLY).not.toMatch(/link in bio|ALL CAPS|#DhakaRealEstate|check your DM/i);
  });
});

describe("posting by tapping, through the whole Worker", () => {
  afterEach(() => vi.unstubAllGlobals());
  it("video -> Facebook and Threads -> his text -> now: one post card waiting for Approve, nothing published", async () => {
    const worker = (await import("../src/index")).default;
    const DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    const kv = new Map<string, { v: ArrayBuffer; meta: any }>();
    const MEDIA_KV = {
      put: async (k: string, v: ArrayBuffer, o: any) => void kv.set(k, { v, meta: o?.metadata }),
      getWithMetadata: async (k: string) => (kv.has(k) ? { value: kv.get(k)!.v, metadata: kv.get(k)!.meta } : { value: null, metadata: null }),
      delete: async (k: string) => void kv.delete(k),
    };
    const tg: Array<{ method: string; body: any }> = [];
    const outside: string[] = [];
    vi.stubGlobal("fetch", async (url: string, init: any) => {
      const u = String(url);
      if (u.startsWith("https://tg.example/file/")) return new Response(new Uint8Array([0, 0, 0, 24, 102, 116]), { status: 200 });
      if (!u.startsWith("https://tg.example/")) {
        outside.push(u); // a platform or an AI engine: must not be called by these taps
        return new Response("{}", { status: 500 });
      }
      const method = u.split("/").pop()!;
      tg.push({ method, body: JSON.parse(init.body) });
      if (method === "getFile") return new Response(JSON.stringify({ ok: true, result: { file_path: "videos/v.mp4" } }), { status: 200 });
      return new Response(JSON.stringify({ ok: true, result: { message_id: 77 } }), { status: 200 });
    });
    const env: any = {
      DB, MEDIA_KV, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example",
      PUBLIC_URL: "https://zb.example.workers.dev", FB_PAGE_ID: "1", FB_PAGE_TOKEN: "x", THREADS_USER_ID: "2", THREADS_TOKEN: "y",
    };
    const run = async (body: object) => {
      const waits: Promise<unknown>[] = [];
      await worker.fetch(new Request("https://zb.example.workers.dev/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify(body) }) as any, env, { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any);
      await Promise.all(waits);
    };
    const chat = { id: 42, type: "private" };
    let id = 1;
    const press = (data: string) => run({ update_id: id++, callback_query: { id: `cq${id}`, from: { id: 42 }, message: { message_id: 5, chat }, data } });
    const sends = () => tg.filter((c) => c.method === "sendMessage" || c.method === "editMessageText");
    const said = () => sends().map((c) => String(c.body.text)).join("\n");
    const step = async (f: () => Promise<void>) => {
      tg.length = 0;
      await f();
    };

    await step(() => run({ update_id: id++, message: { message_id: 50, from: { id: 42 }, chat, date: 1, caption: "BUYING COSTS. RATED BY SURPRISE.\nAsk for all three before you sign.", video: { file_id: "VID1", file_size: 6, mime_type: "video/mp4" } } }));
    expect(said()).toMatch(/Where should this video go\?/);
    await press("t:w:p:1");
    await step(() => press("t:w:p:5")); // Facebook + Threads
    expect(said()).toMatch(/Picked: Facebook, Threads/);
    await step(() => press("t:w:c:5"));
    expect(said()).toMatch(/Use it as it is/);
    await step(() => press("t:w:n:5:m"));
    expect(said()).toMatch(/When\?/);
    tg.length = 0;
    await press("t:w:g:5:m:0");

    const posts = DB.raw.prepare("SELECT id, platforms, caption, state FROM sched_posts").all() as any[];
    expect(posts).toHaveLength(1);
    expect(posts[0]).toMatchObject({ platforms: "facebook,threads", state: "review" });
    expect(posts[0].caption).toBe("BUYING COSTS. RATED BY SURPRISE.\nAsk for all three before you sign.");
    expect((DB.raw.prepare("SELECT COUNT(*) AS n FROM sched_results").get() as any).n).toBe(0);
    expect(DB.raw.prepare("SELECT kind, r2_key FROM sched_media").get()).toMatchObject({ kind: "video" });
    expect([...kv.keys()][0]).toMatch(/^sched\//);
    const card = tg.find((c) => c.method === "sendMessage" && JSON.stringify(c.body.reply_markup ?? {}).includes(`/queue ok ${posts[0].id}`));
    expect(card, "the post card with its Approve button").toBeTruthy();
    expect(said()).toMatch(/1 post card above[\s\S]*Approve/);
    expect(outside).toEqual([]);

    // MRA captions with no AI engine reachable: no post is made, and he is told; the video waits for another try
    await run({ update_id: id++, message: { message_id: 60, from: { id: 42 }, chat, date: 2, caption: "an idea", video: { file_id: "VID2", file_size: 6, mime_type: "video/mp4" } } });
    tg.length = 0;
    await press("t:w:g:1:a:0");
    expect((DB.raw.prepare("SELECT COUNT(*) AS n FROM sched_posts").get() as any).n).toBe(1);
    expect(said()).toMatch(/couldn't write the caption for Facebook/);

    // cancel forgets the video
    await press("t:w:x");
    tg.length = 0;
    await press("t:w:p:1");
    expect(said()).toMatch(/Send the photo or video again/);

    // a caption that asks people to comment a word, with no reply for it yet: one tap sets up the checklist reply
    await run({ update_id: id++, message: { message_id: 70, from: { id: 42 }, chat, date: 3, caption: "BUYING A FLAT IN DHAKA? RATED.\nComment FLAT and we'll send you the checklist.", video: { file_id: "VID3", file_size: 6, mime_type: "video/mp4" } } });
    tg.length = 0;
    await press("t:w:g:1:m:0");
    expect(said()).toMatch(/comment FLAT\. Nothing answers FLAT yet/);
    const offer = sends().find((c) => JSON.stringify(c.body.reply_markup ?? {}).includes("c:/ig checklist FLAT"));
    expect(offer, "the one-tap checklist reply button").toBeTruthy();
    tg.length = 0;
    await press("c:/ig checklist FLAT");
    expect(DB.raw.prepare("SELECT keyword, reply, link, active FROM ig_rules").all()).toEqual([
      { keyword: "FLAT", reply: CHECKLIST_REPLY, link: CHECKLIST_LINK, active: 1 },
    ]);
    expect(said()).toMatch(/Keyword "FLAT" is on/);
    // the next post with FLAT doesn't ask again
    await run({ update_id: id++, message: { message_id: 80, from: { id: 42 }, chat, date: 4, caption: "Again.\nComment FLAT for the checklist.", video: { file_id: "VID4", file_size: 6, mime_type: "video/mp4" } } });
    tg.length = 0;
    await press("t:w:g:1:m:0");
    expect(said()).toMatch(/post card above/);
    expect(said()).not.toMatch(/Nothing answers FLAT/);
    expect(outside).toEqual([]);
  });
});

describe("an album of photos through the whole Worker", () => {
  afterEach(() => vi.unstubAllGlobals());
  it("one set of buttons for the album; each platform's post gets all its photos, each photo downloaded once", async () => {
    const worker = (await import("../src/index")).default;
    const DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    const kv = new Map<string, { v: ArrayBuffer; meta: any }>();
    const MEDIA_KV = {
      put: async (k: string, v: ArrayBuffer, o: any) => void kv.set(k, { v, meta: o?.metadata }),
      getWithMetadata: async (k: string) => (kv.has(k) ? { value: kv.get(k)!.v, metadata: kv.get(k)!.meta } : { value: null, metadata: null }),
      delete: async (k: string) => void kv.delete(k),
    };
    const tg: Array<{ method: string; body: any }> = [];
    const outside: string[] = [];
    let downloads = 0;
    vi.stubGlobal("fetch", async (url: string, init: any) => {
      const u = String(url);
      if (u.startsWith("https://tg.example/file/")) return (downloads++, new Response(new Uint8Array([255, 216, 255, 224]), { status: 200 }));
      if (!u.startsWith("https://tg.example/")) {
        outside.push(u);
        return new Response("{}", { status: 500 });
      }
      const method = u.split("/").pop()!;
      tg.push({ method, body: JSON.parse(init.body) });
      if (method === "getFile") return new Response(JSON.stringify({ ok: true, result: { file_path: "photos/p.jpg" } }), { status: 200 });
      return new Response(JSON.stringify({ ok: true, result: { message_id: 77 } }), { status: 200 });
    });
    const env: any = {
      DB, MEDIA_KV, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example",
      PUBLIC_URL: "https://zb.example.workers.dev", FB_PAGE_ID: "1", FB_PAGE_TOKEN: "x", THREADS_USER_ID: "2", THREADS_TOKEN: "y", IG_USER_ID: "3", IG_ACCESS_TOKEN: "z",
    };
    const run = async (body: object) => {
      const waits: Promise<unknown>[] = [];
      await worker.fetch(new Request("https://zb.example.workers.dev/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify(body) }) as any, env, { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any);
      await Promise.all(waits);
    };
    const chat = { id: 42, type: "private" };
    let id = 1;
    const press = (data: string) => run({ update_id: id++, callback_query: { id: `cq${id}`, from: { id: 42 }, message: { message_id: 5, chat }, data } });
    const said = () => tg.filter((c) => c.method === "sendMessage" || c.method === "editMessageText").map((c) => String(c.body.text)).join("\n");
    const photo = (n: number) => ({ update_id: id++, message: { message_id: 100 + n, media_group_id: "ALB1", from: { id: 42 }, chat, date: 1, photo: [{ file_id: `P${n}`, file_size: 4, width: 9, height: 9 }] } });

    for (const n of [1, 2, 3]) await run(photo(n));
    const albumNotes = tg.filter((c) => c.method === "sendMessage" && /An album/.test(String(c.body.text)));
    expect(albumNotes, "only the first photo of the album answers").toHaveLength(1);
    expect(tg.filter((c) => c.method === "sendMessage" && !/Your buttons are new/.test(String(c.body.text))), "nothing else is sent for the other photos").toHaveLength(1);
    tg.length = 0;
    await press("t:w:p:0");
    expect(said()).toMatch(/these photos \(one post with all of them\)/);
    expect(said()).not.toMatch(/▫️ YouTube|▫️ TikTok/);
    await press("t:w:cap Three photos of the Bashundhara flat.");
    tg.length = 0;
    await press("t:w:g:7:m:0"); // Facebook + Instagram + Threads, his text, now
    const posts = DB.raw.prepare("SELECT id, platforms, state FROM sched_posts").all() as any[];
    expect(posts).toEqual([expect.objectContaining({ platforms: "facebook,instagram,threads", state: "review" })]);
    const media = DB.raw.prepare("SELECT kind FROM sched_media WHERE post_id = ?").all(posts[0].id) as any[];
    expect(media.map((m) => m.kind)).toEqual(["image", "image", "image"]);
    expect(said()).toMatch(/3 items|3 photos/);
    expect((DB.raw.prepare("SELECT COUNT(*) AS n FROM sched_results").get() as any).n).toBe(0);
    expect(downloads).toBe(3);
    expect((DB.raw.prepare("SELECT COUNT(*) AS n FROM kv WHERE k LIKE 'album:%'").get() as any).n).toBe(0);
    expect(outside).toEqual([]);

  });
});

describe("trigger word replies (the in-house ManyChat)", () => {
  it("finds the trigger word in a script or a caption", () => {
    expect(triggerWord(["Script ... Trigger word: costs."])).toBe("COSTS");
    expect(triggerWord(["Hook\nComment FLAT and we'll send you the checklist."])).toBe("FLAT");
    expect(triggerWord(["Leave a comment below."])).toBeNull();
    expect(triggerWord(["Comment below if you agree"])).toBeNull();
  });
  it("/ig checklist WORD saves the checklist reply; a bad word gets help", () => {
    expect(parseIgCommand("checklist flat")).toEqual({ op: "add", keyword: "FLAT", reply: CHECKLIST_REPLY, link: CHECKLIST_LINK });
    expect(parseIgCommand("checklist").op).toBe("usage");
    expect(parseIgCommand("checklist two words!").op).toBe("add");
    expect(parseIgCommand("checklist !!").op).toBe("usage");
    expect(CHECKLIST_LINK).toBe("https://mrarealestatebd.com/checklist-gate.html?checklist=flat");
    expect(`c:/ig checklist ${"A".repeat(20)}`.length).toBeLessThanOrEqual(64);
  });
});
