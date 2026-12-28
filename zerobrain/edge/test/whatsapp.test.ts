// WhatsApp Cloud API replies (whatsapp.ts + the shared engine in instagram.ts), against a real SQLite stand-in for
// D1 and a recorded fetch: Meta's webhook check, signatures, dedupe on the message id, off by default, every reply
// behind his Send tap in ask mode, the 24 hour window, and the one stop switch. All numbers here are fake.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { bodyOf, graphErr, mockFetch, res, type Call } from "./fetchmock";
import { recordCall } from "../src/engines";
import { tzOffsetMinutes } from "../src/extras";
import { igCommand, igSchema, igTick, WA_FREE_PER_MONTH, WA_SETUP, type IgDeps, type IgEnv } from "../src/instagram";
import { parseWaWebhook, waReceive, waSignature, waVerify } from "../src/whatsapp";

const WA_TOKEN = "WATOKEN_test_0003xyz";
const APP_SECRET = "appsecret_test_0004xyz";
const VERIFY = "verify_word_test_0005";
const PHONE_ID = "100200300400";
const ENV: IgEnv = { WA_TOKEN, WA_PHONE_NUMBER_ID: PHONE_ID, WA_APP_SECRET: APP_SECRET, WA_VERIFY_TOKEN: VERIFY, WEBHOOK_SECRET: "whsec_test_abcdef" };
const FB = "https://graph.facebook.com/v25.0";
const T0 = Date.UTC(2026, 11, 24, 6, 0); // 12:00 in Dhaka
const OFF = tzOffsetMinutes("+06:00");
const CUSTOMER = "15550001111"; // a fake number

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

/** A webhook body the way Meta sends one inbound text message. */
function inbound(id: string, text: string, at: number, o: { from?: string; phoneId?: string; type?: string } = {}) {
  const from = o.from ?? CUSTOMER;
  return {
    object: "whatsapp_business_account",
    entry: [
      {
        id: "WABA1",
        changes: [
          {
            field: "messages",
            value: {
              messaging_product: "whatsapp",
              metadata: { display_phone_number: "15550009999", phone_number_id: o.phoneId ?? PHONE_ID },
              contacts: [{ profile: { name: "Karim" }, wa_id: from }],
              messages: [{ from, id, timestamp: String(Math.floor(at / 1000)), type: o.type ?? "text", ...(o.type && o.type !== "text" ? {} : { text: { body: text } }) }],
            },
          },
        ],
      },
    ],
  };
}
/** POST /wa/webhook with Meta's signature over the exact bytes (or a given signature). */
async function post(body: unknown, sig?: string | null): Promise<Response> {
  const raw = JSON.stringify(body);
  const headers: Record<string, string> = { "content-type": "application/json" };
  const s = sig === undefined ? await waSignature(APP_SECRET, new TextEncoder().encode(raw)) : sig;
  if (s !== null) headers["x-hub-signature-256"] = s;
  return waReceive(new Request("https://edge.example/wa/webhook", { method: "POST", headers, body: raw }), deps());
}
const posts = (calls: Call[]) => calls.filter((c) => c.method === "POST");
const sendRoute = (h: (c: Call) => Response = () => res({ messaging_product: "whatsapp", contacts: [{ wa_id: CUSTOMER }], messages: [{ id: "wamid.out1" }] })) =>
  mockFetch([
    [`GET ${FB}/${PHONE_ID}?`, () => res({ display_phone_number: "15550009999", verified_name: "Test Biz", id: PHONE_ID })],
    [`POST ${FB}/${PHONE_ID}/messages`, h],
  ]);
async function waOn(mode: "on" | "auto" = "on") {
  sendRoute();
  const out = await igCommand(deps(), `wa ${mode}`);
  vi.unstubAllGlobals();
  return out;
}
const events = async () => (await DB.prepare("SELECT ext_id, state, user_id, username FROM ig_events ORDER BY id").all()).results;
function noLeaks(calls: Call[]) {
  for (const s of sent) for (const secret of [WA_TOKEN, APP_SECRET, VERIFY]) expect(s.text + JSON.stringify(s.markup ?? {})).not.toContain(secret);
  for (const l of logs) for (const secret of [WA_TOKEN, APP_SECRET, VERIFY]) expect(l).not.toContain(secret);
  for (const c of calls) {
    expect(c.url).not.toContain(WA_TOKEN);
    expect(c.headers.authorization).toBe(`Bearer ${WA_TOKEN}`);
  }
}

describe("Meta's webhook check (GET)", () => {
  const url = (q: Record<string, string>) => new URL(`https://edge.example/wa/webhook?${new URLSearchParams(q)}`);
  it("echoes the challenge when the verify word matches", async () => {
    const r = waVerify(url({ "hub.mode": "subscribe", "hub.verify_token": VERIFY, "hub.challenge": "1158201444" }), VERIFY);
    expect(r.status).toBe(200);
    expect(await r.text()).toBe("1158201444");
  });
  it("refuses a wrong word, a wrong mode, and everything when no verify word is set", async () => {
    expect(waVerify(url({ "hub.mode": "subscribe", "hub.verify_token": "guess", "hub.challenge": "1" }), VERIFY).status).toBe(403);
    expect(waVerify(url({ "hub.mode": "unsubscribe", "hub.verify_token": VERIFY, "hub.challenge": "1" }), VERIFY).status).toBe(403);
    expect(waVerify(url({ "hub.mode": "subscribe", "hub.verify_token": "", "hub.challenge": "1" }), undefined).status).toBe(403);
    expect(waVerify(url({ "hub.mode": "subscribe", "hub.verify_token": "", "hub.challenge": "1" }), "").status).toBe(403);
  });
});

describe("signatures (POST)", () => {
  it("a bad, missing or malformed signature is refused and nothing is stored", async () => {
    await waOn();
    const body = inbound("wamid.A", "PRICE please", T0 + 1000);
    const forged = await waSignature("not-the-secret", new TextEncoder().encode(JSON.stringify(body)));
    expect((await post(body, forged)).status).toBe(403);
    expect((await post(body, null)).status).toBe(403);
    expect((await post(body, "sha256=xyz")).status).toBe(403);
    expect(await events()).toEqual([]);
  });
  it("a signature over different bytes is refused (the raw body is what is signed)", async () => {
    await waOn();
    const body = inbound("wamid.A", "PRICE please", T0 + 1000);
    const sigOfOther = await waSignature(APP_SECRET, new TextEncoder().encode(JSON.stringify(inbound("wamid.A", "hello", T0 + 1000))));
    expect((await post(body, sigOfOther)).status).toBe(403);
    expect(await events()).toEqual([]);
  });
  it("with no app secret set, every POST is refused, even one signed with an empty key", async () => {
    const body = inbound("wamid.A", "PRICE please", T0);
    const raw = JSON.stringify(body);
    const sig = await waSignature("", new TextEncoder().encode(raw)).catch(() => "sha256=" + "0".repeat(64));
    const r = await waReceive(new Request("https://edge.example/wa/webhook", { method: "POST", headers: { "x-hub-signature-256": sig }, body: raw }), deps({ WA_APP_SECRET: "" }));
    expect(r.status).toBe(403);
  });
});

describe("off by default", () => {
  it("with all secrets set, a signed message is answered 200 but nothing is stored, read or sent", async () => {
    const calls = sendRoute();
    expect((await post(inbound("wamid.A", "PRICE please", T0))).status).toBe(200);
    expect(await events()).toEqual([]);
    await igTick(deps());
    expect(calls).toHaveLength(0);
    expect(sent).toEqual([]);
    const st = await igCommand(deps(), "");
    expect(st.text).toContain("WhatsApp: ⏸ off.");
    expect(st.text).not.toContain("/ig wa on"); // a button turns it on, nothing to type
    expect(JSON.stringify(st.markup)).toContain("c:/ig wa on");
  });
  it("without the secrets, /ig wa on says what to set, in one line", async () => {
    expect((await igCommand(deps({ WA_TOKEN: "" }), "wa on")).text).toBe(WA_SETUP);
    expect((await igCommand(deps({ WA_APP_SECRET: "" }), "wa on")).text).toBe(WA_SETUP);
  });
  it("a key that cannot reach the number keeps it off", async () => {
    mockFetch([[`GET ${FB}/${PHONE_ID}?`, () => graphErr(400, 100, "Unsupported get request")]]);
    const out = await igCommand(deps(), "wa on");
    expect(out.text).toContain("WhatsApp replies stay off");
    expect((await igCommand(deps(), "")).text).toContain("WhatsApp: ⏸ off");
  });
});

describe("dedupe and parsing", () => {
  it("Meta's retries of the same message id are stored once; receipts and other numbers are ignored", async () => {
    await waOn();
    T = T0 + 60_000;
    const body = inbound("wamid.A", "PRICE please", T0 + 30_000);
    expect((await post(body)).status).toBe(200);
    expect((await post(body)).status).toBe(200);
    await post({ object: "whatsapp_business_account", entry: [{ changes: [{ field: "messages", value: { metadata: { phone_number_id: PHONE_ID }, statuses: [{ id: "wamid.out1", status: "delivered" }] } }] }] });
    await post(inbound("wamid.B", "PRICE please", T0 + 30_000, { phoneId: "999" }));
    expect(await events()).toEqual([{ ext_id: "wa:wamid.A", state: "new", user_id: `wa:${CUSTOMER}`, username: "Karim" }]);
    // the cron makes one card, not two
    sendRoute();
    await igTick(deps());
    await igTick(deps());
    expect(sent.filter((s) => s.text.startsWith("✍️ Draft"))).toHaveLength(1);
  });
  it("timestamps are unix seconds; a photo opens the window but makes no event", () => {
    const m = parseWaWebhook(inbound("wamid.A", "hi", T0), PHONE_ID);
    expect(m).toEqual([{ id: "wamid.A", from: CUSTOMER, name: "Karim", text: "hi", at: T0 }]);
    expect(parseWaWebhook(inbound("wamid.P", "", T0, { type: "image" }), PHONE_ID)[0].text).toBeNull();
  });
  it("a message from before WhatsApp was switched on is never answered", async () => {
    await waOn();
    T = T0 + 60_000;
    await post(inbound("wamid.OLD", "PRICE please", T0 - 60_000));
    sendRoute();
    await igTick(deps());
    expect((await events())[0].state).toBe("old");
    expect(sent).toEqual([]);
  });
});

describe("ask mode: every reply waits for his Send", () => {
  it("a keyword message becomes a card with his reply and the window's end; Send sends one WhatsApp text", async () => {
    const on = await waOn();
    expect(on.text).toContain("WhatsApp replies are on, in ask mode");
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    const calls = sendRoute();
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    const card = sent.at(-1)!;
    expect(card.text).toContain("Karim sent a message on WhatsApp");
    expect(card.text).toContain("Here is the price list");
    expect(card.text).toContain("⏳ WhatsApp allows your reply until");
    expect(card.text).toContain("Nothing is sent until you tap Send.");
    expect(JSON.stringify(card.markup)).toContain("/ig send 1");

    const out = await igCommand(deps(), "send 1");
    expect(out.text).toBe("✅ Sent to Karim on WhatsApp.");
    expect(posts(calls)).toHaveLength(1);
    expect(posts(calls)[0].url).toBe(`${FB}/${PHONE_ID}/messages`);
    const b = bodyOf(posts(calls)[0]);
    expect(b).toMatchObject({ messaging_product: "whatsapp", recipient_type: "individual", to: CUSTOMER, type: "text", text: { preview_url: false } });
    expect(b.text.body).toContain("Here is the price list");
    // a double tap sends nothing more
    expect((await igCommand(deps(), "send 1")).text).toContain("not waiting any more");
    expect(posts(calls)).toHaveLength(1);
    // the lead keeps the number they wrote from
    const lead = await DB.prepare("SELECT channel, phone, keyword FROM ig_leads").first();
    expect(lead).toEqual({ channel: "whatsapp", phone: `+${CUSTOMER}`, keyword: "PRICE" });
    noLeaks(calls);
  });
  it("a question gets an AI draft that also waits; auto mode never sends AI drafts by itself", async () => {
    await waOn("auto");
    T = T0 + 60_000;
    await post(inbound("wamid.Q", "When is the office open?", T0 + 30_000));
    const calls = sendRoute();
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    expect(sent.at(-1)!.text).toContain("My draft:");
  });
  it("auto mode: a keyword reply goes by itself, once, with his exact words", async () => {
    await waOn("auto");
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    const calls = sendRoute();
    await igTick(deps());
    expect(posts(calls)).toHaveLength(1);
    expect(bodyOf(posts(calls)[0]).text.body.startsWith("Here is the price list\nhttps://example.com/p")).toBe(true);
    expect((await events())[0].state).toBe("replied");
    noLeaks(calls);
  });
});

describe("the 24 hour window", () => {
  it("after 24 hours since their last message, Send is refused on the card and nothing goes out", async () => {
    await waOn();
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    sendRoute();
    await igTick(deps());
    T = T0 + 30_000 + 24 * 3_600_000 + 60_000;
    const calls = sendRoute();
    const out = await igCommand(deps(), "send 1");
    expect(out.text).toContain("only within 24 hours");
    expect(out.text).toContain("pre-approved template");
    expect(posts(calls)).toHaveLength(0);
    expect((await DB.prepare("SELECT state FROM ig_drafts WHERE id = 1").first()).state).toBe("expired");
  });
  it("a new message from them opens the window again", async () => {
    await waOn();
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    sendRoute();
    await igTick(deps());
    T = T0 + 25 * 3_600_000;
    await post(inbound("wamid.B", "hello again", T - 60_000)); // no keyword, no question: no card, but last_in moves
    const calls = sendRoute();
    expect((await igCommand(deps(), "send 1")).text).toBe("✅ Sent to Karim on WhatsApp.");
    expect(posts(calls)).toHaveLength(1);
  });
  it("WhatsApp's own refusal (131047) is explained in plain words", async () => {
    await waOn();
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    sendRoute();
    await igTick(deps());
    sendRoute(() => graphErr(400, 131047, "Re-engagement message"));
    const out = await igCommand(deps(), "send 1");
    expect(out.text).toContain("only within 24 hours");
  });
});

describe("free messages only", () => {
  const month = "wa_sent_2026-12"; // his local month at T0
  it("every reply sent is counted; at the monthly free limit Send is refused on the card and nothing goes out", async () => {
    await waOn();
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    await post(inbound("wamid.B", "PRICE?", T0 + 40_000, { from: "15550002222" }));
    sendRoute();
    await igTick(deps());
    const calls = sendRoute();
    expect((await igCommand(deps(), "send 1")).text).toBe("✅ Sent to Karim on WhatsApp.");
    expect((await DB.prepare("SELECT v FROM kv WHERE k = ?").bind(month).first()).v).toBe("1");
    expect((await igCommand(deps(), "")).text).toContain(`WhatsApp free replies this month: 1 of ${WA_FREE_PER_MONTH}`);
    await DB.prepare("UPDATE kv SET v = ? WHERE k = ?").bind(String(WA_FREE_PER_MONTH), month).run();
    const out = await igCommand(deps(), "send 2");
    expect(out.text).toContain("free WhatsApp replies are used up");
    expect(out.text).toContain("nothing is ever charged");
    expect(posts(calls)).toHaveLength(1);
    expect((await DB.prepare("SELECT state FROM ig_drafts WHERE id = 2").first()).state).toBe("wait");
    // a new month starts again from zero
    T = Date.UTC(2027, 0, 1, 6, 0);
    await post(inbound("wamid.C", "PRICE", T - 60_000, { from: "15550002222" }));
    expect((await igCommand(deps(), "send 2")).text).toBe("✅ Sent to Karim on WhatsApp.");
    expect(posts(calls)).toHaveLength(2);
  });
  it("auto mode at the limit sends nothing and tells him once", async () => {
    await waOn("auto");
    await DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?)").bind(month, String(WA_FREE_PER_MONTH)).run();
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    await post(inbound("wamid.B", "PRICE please", T0 + 40_000, { from: "15550002222" }));
    const calls = sendRoute();
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    expect(sent.filter((s) => s.text.includes("free WhatsApp replies are used up"))).toHaveLength(1);
    expect((await events()).map((e: any) => e.state)).toEqual(["skipped", "skipped"]);
  });
  it("only a plain text inside the window is ever sent: never a template", async () => {
    await waOn("auto");
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    const calls = sendRoute();
    await igTick(deps());
    expect(posts(calls).map((c) => bodyOf(c).type)).toEqual(["text"]);
  });
});

describe("a reply WhatsApp accepted but could not deliver", () => {
  const failed = (id: string, code: number, title: string, phoneId = PHONE_ID) => ({
    object: "whatsapp_business_account",
    entry: [{ changes: [{ field: "messages", value: { metadata: { phone_number_id: phoneId }, statuses: [{ id, status: "failed", timestamp: String(Math.floor(T0 / 1000)), recipient_id: CUSTOMER, errors: [{ code, title, message: title }] }] } }] }],
  });
  it("is told to him once, in plain words; delivered receipts and other numbers say nothing", async () => {
    await waOn();
    await post(failed("wamid.out1", 131042, "Business eligibility payment issue"));
    await post(failed("wamid.out1", 131042, "Business eligibility payment issue")); // Meta's retry
    await post(failed("wamid.out2", 131047, "Re-engagement message", "999"));
    await post({ object: "whatsapp_business_account", entry: [{ changes: [{ field: "messages", value: { metadata: { phone_number_id: PHONE_ID }, statuses: [{ id: "wamid.out3", status: "delivered", recipient_id: CUSTOMER }] } }] }] });
    expect(sent).toHaveLength(1);
    expect(sent[0].text).toContain(`WhatsApp did not deliver your reply to +${CUSTOMER}: Business eligibility payment issue (code 131042).`);
    expect(sent[0].text).toContain("free 1,000 replies a month");
    noLeaks([]);
  });
  it("a closed window (131047) is explained", async () => {
    await waOn();
    await post(failed("wamid.out9", 131047, "Re-engagement message"));
    expect(sent.at(-1)!.text).toContain("24 hour window had closed");
  });
});

describe("the stop switch holds WhatsApp too", () => {
  it("/ig pause: Send keeps the draft and sends nothing; auto replies wait; resume lets them go", async () => {
    await waOn("auto");
    await igCommand(deps(), "pause");
    T = T0 + 60_000;
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    let calls = sendRoute();
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    expect((await events())[0].state).toBe("new");

    await igCommand(deps(), "wa ask");
    vi.unstubAllGlobals();
    calls = sendRoute();
    await igTick(deps());
    expect(posts(calls)).toHaveLength(0);
    const out = await igCommand(deps(), "send 1");
    expect(out.text).toContain("Everything is paused");
    expect(posts(calls)).toHaveLength(0);
    expect((await DB.prepare("SELECT state FROM ig_drafts WHERE id = 1").first()).state).toBe("wait");

    await igCommand(deps(), "resume");
    expect((await igCommand(deps(), "send 1")).text).toBe("✅ Sent to Karim on WhatsApp.");
    expect(posts(calls)).toHaveLength(1);
  });
  it("/ig wa off: new messages are not even stored", async () => {
    await waOn();
    expect((await igCommand(deps(), "wa off")).text).toBe("⏸ WhatsApp replies are off. Nothing is read or sent there.");
    await post(inbound("wamid.A", "PRICE please", T0 + 30_000));
    expect(await events()).toEqual([]);
  });
});
