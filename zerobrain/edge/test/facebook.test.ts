// Facebook Page replies (instagram.ts, channel "facebook") and the reply guardrails, against a real SQLite stand-in
// for D1 and a recorded fetch: Messenger messages and Page comments, off until he switches it on, every reply behind
// his Send tap in ask mode, the one stop switch, and no key in any text, log or URL.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { bodyOf, mockFetch, res, type Call } from "./fetchmock";
import { recordCall } from "../src/engines";
import { tzOffsetMinutes } from "../src/extras";
import { FB_SETUP, igCommand, igSchema, igTick, type IgDeps, type IgEnv } from "../src/instagram";
import { queueCommand, schedSchema, type SchedDeps } from "../src/scheduler";

const FB_TOKEN = "FBTOKEN_test_0002xyz";
const ENV: IgEnv = { FB_PAGE_ID: "PAGE1", FB_PAGE_TOKEN: FB_TOKEN, WEBHOOK_SECRET: "whsec_test_abcdef" };
const FB = "https://graph.facebook.com/v25.0";
const T0 = Date.UTC(2026, 11, 24, 6, 0); // 12:00 in Dhaka
const OFF = tzOffsetMinutes("+06:00");
const iso = (ms: number) => new Date(ms).toISOString().replace(/\.\d{3}Z$/, "+0000");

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
  await igSchema(DB);
  await DB.prepare("INSERT INTO ig_rules (keyword, reply, link, active, at) VALUES ('PRICE', 'Here is the price list', 'https://example.com/p', 1, 0)").run();
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function deps(over: Partial<IgEnv> = {}): IgDeps {
  return {
    DB,
    env: { ...ENV, ...over },
    now: () => T,
    off: OFF,
    send: async (text, markup) => (sent.push({ text, markup }), true),
    ask: async () => {
      const row = await recordCall(DB, { at: T, engine: "gemini-flash-lite", kind: "chat", in_tok: 10, out_tok: 10, est: 0, ms: 10, ok: 1, err: "" });
      return { text: "Thanks! He will confirm that for you personally today.", row, engine: { id: "gemini-flash-lite" } as any };
    },
    context: async () => "The owner's notes:\n- Office hours are 10am to 6pm.",
  };
}
const posts = (calls: Call[]) => calls.filter((c) => c.method === "POST");
function noLeaks(calls: Call[]) {
  for (const s of sent) expect(s.text + JSON.stringify(s.markup ?? {})).not.toContain(FB_TOKEN);
  for (const l of logs) expect(l).not.toContain(FB_TOKEN);
  for (const c of calls) {
    expect(c.url).not.toContain(FB_TOKEN);
    expect(c.headers.authorization).toBe(`Bearer ${FB_TOKEN}`);
  }
}

interface World {
  comments?: any[];
  messages?: any[];
  send?: (c: Call) => Response;
}
/** One post with comments, one Messenger conversation with messages; the conversation is "updated" at its newest. */
function world(w: World = {}) {
  const newest = Math.max(0, ...(w.messages ?? []).map((m) => Date.parse(m.created_time.replace("+0000", "Z"))));
  return mockFetch([
    [`GET ${FB}/PAGE1/posts?`, () => res({ data: [{ id: "PAGE1_P1", created_time: iso(T0 - 86_400_000) }] })],
    [`GET ${FB}/PAGE1_P1/comments?`, () => res({ data: w.comments ?? [] })],
    [`GET ${FB}/PAGE1/conversations?`, () => res({ data: w.messages?.length ? [{ id: "t_1", updated_time: iso(newest) }] : [] })],
    [`GET ${FB}/t_1/messages?`, () => res({ data: w.messages ?? [] })],
    [`POST ${FB}/PAGE1/messages`, w.send ?? (() => res({ recipient_id: "x", message_id: "mid.1" }))],
  ]);
}
/** /ig fb on|auto, with Facebook answering the read-only check that comes first. */
async function fbSwitch(mode: "on" | "auto") {
  mockFetch([
    [`GET ${FB}/PAGE1/conversations?`, () => res({ data: [] })],
    [`GET ${FB}/PAGE1/posts?`, () => res({ data: [] })],
  ]);
  return igCommand(deps(), `fb ${mode}`);
}
const comment = (id: string, message: string, at: number, extra: object = {}) => ({ id, message, created_time: iso(at), can_reply_privately: true, ...extra });
const dm = (id: string, message: string, at: number, from = { id: "PSID9", name: "Rahim" }) => ({ id, message, created_time: iso(at), from });

describe("Facebook replies are off until he switches them on", () => {
  it("with the Page key set (for posting), a tick reads nothing and sends nothing", async () => {
    const calls = world({ comments: [comment("C1", "PRICE please", T0)] });
    await igTick(deps());
    expect(calls).toHaveLength(0);
    const st = await igCommand(deps(), "");
    expect(st.text).toContain("Facebook: ⏸ off.");
    expect(st.text).not.toContain("/ig fb on"); // a button turns it on, nothing to type
    expect(JSON.stringify(st.markup)).toContain("c:/ig fb on");
  });
  it("needs the Page key to switch on, and says how in one line", async () => {
    // nothing connected: one line per channel saying what to set
    const none = await igCommand(deps({ FB_PAGE_TOKEN: "" }), "fb on");
    expect(none.text.split("\n")).toEqual([expect.stringContaining("Instagram needs"), FB_SETUP]);
    // Instagram connected but not Facebook: switching Facebook on says what Facebook needs
    expect((await igCommand(deps({ FB_PAGE_TOKEN: "", IG_ACCESS_TOKEN: "IGTOKEN_test_0001xyz", IG_USER_ID: "1789" }), "fb on")).text).toBe(FB_SETUP);
  });
  it("switching on answers only what comes after; older comments and messages are never answered", async () => {
    const on = await fbSwitch("on");
    expect(on.text).toContain("Facebook replies are on, in ask mode");
    const calls = world({ comments: [comment("OLD", "PRICE please", T0 - 60_000), comment("NEW", "PRICE please", T0 + 30_000)], messages: [dm("m_old", "PRICE?", T0 - 120_000)] });
    T = T0 + 60_000;
    await igTick(deps());
    const evs = (await DB.prepare("SELECT ext_id, state FROM ig_events ORDER BY ext_id").all()).results;
    expect(evs).toEqual([
      { ext_id: "fc:NEW", state: "draft" },
      { ext_id: "fc:OLD", state: "old" },
    ]);
    expect(posts(calls)).toHaveLength(0);
  });
});

describe("ask mode (the default): every reply waits for his Send", () => {
  it("a keyword comment becomes a card with his own reply; Send sends one private reply by comment id", async () => {
    await fbSwitch("on");
    const calls = world({ comments: [comment("C7", "What is the PRICE?", T0 + 30_000)] });
    T = T0 + 60_000;
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    const card = sent.find((s) => s.text.startsWith("✍️ Draft #1: Someone commented on Facebook"));
    expect(card?.text).toContain('Your reply for "PRICE":\nHere is the price list\nhttps://example.com/p');
    expect(card?.text).toContain("Nothing is sent until you tap Send.");
    expect(card?.markup.inline_keyboard[0][0].callback_data).toBe("c:/ig send 1");
    const out = await igCommand(deps(), "send 1");
    expect(out.text).toBe("✅ Sent to them on Facebook.");
    expect(posts(calls).map(bodyOf)).toEqual([{ recipient: { comment_id: "C7" }, message: { text: expect.stringContaining("Here is the price list") }, messaging_type: "RESPONSE" }]);
    expect((await igCommand(deps(), "send 1")).text).toContain("not waiting any more"); // a double tap sends once
    expect(posts(calls)).toHaveLength(1);
    const lead = await DB.prepare("SELECT channel, keyword, source FROM ig_leads").first();
    expect(lead).toEqual({ channel: "facebook", keyword: "PRICE", source: "comment" });
    noLeaks(calls);
  });
  it("a question in Messenger gets an AI draft card that names Facebook; nothing goes without Send", async () => {
    await fbSwitch("on");
    const calls = world({ messages: [dm("m1", "Do you have flats in Gulshan?", T0 + 30_000)] });
    T = T0 + 60_000;
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    expect(sent.some((s) => s.text.startsWith("✍️ Draft #1: Rahim sent a message on Facebook"))).toBe(true);
    await igCommand(deps(), "send 1");
    expect(posts(calls).map(bodyOf)).toEqual([{ recipient: { id: "PSID9" }, message: { text: "Thanks! He will confirm that for you personally today." }, messaging_type: "RESPONSE" }]);
  });
  it("Instagram is off by default too; /ig ig on puts it in ask mode, where a keyword comment waits for Send", async () => {
    const IG = "https://graph.instagram.com/v25.0";
    const ig = { FB_PAGE_TOKEN: "", IG_ACCESS_TOKEN: "IGTOKEN_test_0001xyz", IG_USER_ID: "1789" };
    const before = mockFetch([[/./, () => res({})]]);
    await igTick(deps(ig));
    expect(before).toHaveLength(0); // off: nothing is read at all
    expect((await igCommand(deps(ig), "ig on")).text).toContain("Instagram replies are on, in ask mode");
    const calls = mockFetch([
      [`GET ${IG}/me?`, () => res({ user_id: "1789", username: "mra" })],
      [`GET ${IG}/1789/media?`, () => res({ data: [{ id: "M1", timestamp: iso(T0) }] })],
      [`GET ${IG}/M1/comments?`, () => res({ data: [{ id: "IC1", text: "PRICE", timestamp: iso(T0 + 1000), username: "buyer", from: { id: "u1", username: "buyer" } }] })],
      [`GET ${IG}/me/conversations?`, () => res({ data: [] })],
      [/./, () => res({})],
    ]);
    T = T0 + 60_000;
    await igTick(deps(ig));
    expect(posts(calls)).toHaveLength(0);
    expect(sent.some((s) => s.text.startsWith("✍️ Draft #1: @buyer commented on Instagram"))).toBe(true);
  });
});

describe("auto mode: his keyword replies go by themselves; questions still wait", () => {
  it("a keyword message gets his reply at once, by Page-scoped id; STOP opts out; the Page's own messages are skipped", async () => {
    await fbSwitch("on");
    expect((await fbSwitch("auto")).text).toContain("keyword replies now go out by themselves");
    const calls = world({
      messages: [dm("m1", "PRICE please", T0 + 10_000), dm("m2", "price", T0 + 20_000, { id: "PAGE1", name: "MRA Real Estate" }), dm("m3", "stop", T0 + 30_000, { id: "PSID5", name: "Karim" })],
    });
    T = T0 + 60_000;
    await igTick(deps());
    expect(posts(calls).map(bodyOf)).toEqual([{ recipient: { id: "PSID9" }, message: { text: expect.stringContaining("Here is the price list") }, messaging_type: "RESPONSE" }]);
    const states = (await DB.prepare("SELECT ext_id, state FROM ig_events ORDER BY ext_id").all()).results;
    expect(states).toEqual([
      { ext_id: "fm:m1", state: "replied" },
      { ext_id: "fm:m3", state: "skipped" },
    ]);
    expect((await DB.prepare("SELECT opted_out FROM ig_users WHERE user_id = 'fb:PSID5'").first()).opted_out).toBe(1);
    noLeaks(calls);
  });
  it("a comment that can no longer get a private reply is not even read in", async () => {
    await fbSwitch("auto");
    const calls = world({ comments: [comment("C9", "PRICE", T0 + 10_000, { can_reply_privately: false })] });
    T = T0 + 60_000;
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    expect((await DB.prepare("SELECT COUNT(*) AS n FROM ig_events").first()).n).toBe(0);
  });
});

describe("the one stop switch blocks every reply and every post", () => {
  function sdeps(): SchedDeps {
    return { DB, env: ENV, now: () => T, off: OFF, send: async () => true, tgFile: async () => new Uint8Array(), origin: async () => null };
  }
  it("paused: an auto keyword reply is held and goes once after resume; a Send tap is kept, not sent", async () => {
    await fbSwitch("auto");
    expect((await igCommand(deps(), "pause")).text).toContain("Everything is paused");
    const calls = world({ messages: [dm("m1", "PRICE please", T0 + 10_000)] });
    T = T0 + 60_000;
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    expect((await DB.prepare("SELECT state FROM ig_events").first()).state).toBe("new");
    // the post queue sees the same switch
    await schedSchema(DB);
    expect((await queueCommand(sdeps(), "")).text).toContain("⏸ Everything is paused");
    expect((await igCommand(deps(), "resume")).text).toContain("Sending is on again");
    T += 60_000;
    await igTick(deps());
    T += 3 * 60_000;
    await igTick(deps());
    expect(posts(calls)).toHaveLength(1);
  });
  it("a draft tapped while paused stays waiting and nothing is sent", async () => {
    await fbSwitch("on");
    const calls = world({ messages: [dm("m1", "Is parking included?", T0 + 10_000)] });
    T = T0 + 60_000;
    await igTick(deps());
    await queueCommand(sdeps(), "pause");
    const out = await igCommand(deps(), "send 1");
    expect(out.text).toContain("Everything is paused");
    expect(out.text).toContain("Draft #1 is kept");
    expect(posts(calls)).toHaveLength(0);
    await queueCommand(sdeps(), "resume");
    expect((await igCommand(deps(), "send 1")).text).toBe("✅ Sent to Rahim on Facebook.");
    expect(posts(calls)).toHaveLength(1);
  });
  it("/ig fb off stops reading and sending at once", async () => {
    await fbSwitch("auto");
    expect((await igCommand(deps(), "fb off")).text).toBe("⏸ Facebook replies are off. Nothing is read or sent there.");
    const calls = world({ messages: [dm("m1", "PRICE", T0 + 10_000)] });
    T = T0 + 60_000;
    await igTick(deps());
    expect(calls).toHaveLength(0);
  });
});

describe("switching Facebook on checks the key first", () => {
  it("an old key without the reply permissions is refused in plain words, and replies stay off", async () => {
    const calls = mockFetch([[`GET ${FB}/PAGE1/conversations?`, () => res({ error: { message: "(#200) Requires pages_messaging permission", type: "OAuthException", code: 200 } }, 403)]]);
    const out = await igCommand(deps(), "fb on");
    expect(out.text).toContain("Facebook replies stay off: Facebook did not let ZeroBrain read your Page's messages");
    expect(out.text).toContain("Nothing was turned on.");
    expect(out.text).not.toMatch(/make a new|store it|pages_read_user_content/i); // no key-making steps in his chat (Meta's own words stay in brackets)
    expect(calls.every((c) => c.method === "GET")).toBe(true);
    expect((await igCommand(deps(), "")).text).toContain("Facebook: ⏸ off");
    noLeaks(calls);
  });
  it("comments refused: says which permission is missing", async () => {
    mockFetch([
      [`GET ${FB}/PAGE1/conversations?`, () => res({ data: [] })],
      [`GET ${FB}/PAGE1/posts?`, () => res({ error: { message: "(#10) Requires pages_read_user_content", type: "OAuthException", code: 10 } }, 403)],
    ]);
    expect((await igCommand(deps(), "fb on")).text).toContain("did not let ZeroBrain read comments on your posts");
  });
  it("a pause set before this version (posting_paused) still holds, and resume clears it", async () => {
    await DB.prepare("INSERT INTO kv (k, v) VALUES ('posting_paused', '1')").run();
    expect((await igCommand(deps(), "")).text).toContain("Everything is paused");
    await igCommand(deps(), "resume");
    expect((await igCommand(deps(), "")).text).not.toContain("Everything is paused");
  });
});
