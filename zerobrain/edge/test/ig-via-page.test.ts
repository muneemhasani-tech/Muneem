// Instagram replies through the Facebook Page key (no Instagram key of its own): the same engine, but every call
// goes to graph.facebook.com with the Page key, messages go out from the Page, and there is no token to refresh.
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import { bodyOf, graphErr, mockFetch, res, type Call } from "./fetchmock";
import { recordCall } from "../src/engines";
import { tzOffsetMinutes } from "../src/extras";
import { DEFAULT_DISCLOSURE, currentToken, igHost, igReady, igSchema, igTick, igViaPage, type IgDeps, type IgEnv } from "../src/instagram";

const FB_TOKEN = "FBTOKEN_test_0002xyz";
const ENV: IgEnv = { IG_USER_ID: "1789", FB_PAGE_ID: "PAGE1", FB_PAGE_TOKEN: FB_TOKEN, WEBHOOK_SECRET: "whsec_test_abcdef" };
const FB = "https://graph.facebook.com/v25.0";
const T0 = Date.UTC(2026, 11, 24, 6, 0);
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
  await DB.prepare("INSERT INTO kv (k, v) VALUES ('ig_baseline', ?)").bind(String(T0 - 3_600_000)).run();
  await DB.prepare("INSERT INTO kv (k, v) VALUES ('inbox_instagram', 'auto')").run();
  await DB.prepare("INSERT INTO kv (k, v) VALUES ('inbox_facebook', 'off')").run();
  await DB.prepare("INSERT INTO ig_rules (keyword, reply, link, active, at) VALUES ('PRICE', 'Here is the price list.', NULL, 1, 0)").run();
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
      return { text: "Thanks! He will confirm that today.", row, engine: { id: "gemini-flash-lite" } as any };
    },
    context: async () => "",
  };
}
const com = (id: string, text: string, at: number, user = "u1", name = "buyer_one") => ({ id, text, timestamp: iso(at), username: name, from: { id: user, username: name } });
function world(o: { comments?: any[]; send?: (c: Call) => Response } = {}) {
  return mockFetch([
    [`GET ${FB}/1789?fields=id%2Cusername`, () => res({ id: "1789", username: "mra.realestate" })],
    [`GET ${FB}/1789/media?`, () => res({ data: [{ id: "M1", timestamp: iso(T0 - 7_200_000) }] })],
    [`GET ${FB}/M1/comments?`, () => res({ data: o.comments ?? [] })],
    [`GET ${FB}/me/conversations?`, () => res({ data: [] })],
    [`POST ${FB}/PAGE1/messages`, o.send ?? (() => res({ recipient_id: "x", message_id: "mm" }))],
  ]);
}

it("knows when the Page key stands in: an Instagram account id, the Page, its key, and no Instagram key", () => {
  expect(igViaPage(ENV)).toBe(true);
  expect(igReady(ENV)).toBe(true);
  expect(igHost(ENV)).toBe("https://graph.facebook.com");
  expect(igViaPage({ ...ENV, IG_ACCESS_TOKEN: "IGTOKEN_x_123" })).toBe(false); // its own key wins
  expect(igHost({ ...ENV, IG_ACCESS_TOKEN: "IGTOKEN_x_123" })).toBe("https://graph.instagram.com");
  expect(igReady({ FB_PAGE_ID: "PAGE1", FB_PAGE_TOKEN: FB_TOKEN })).toBe(false); // no Instagram account id
  expect(igReady({ IG_USER_ID: "1789", FB_PAGE_ID: "PAGE1" })).toBe(false); // no key at all
});

it("a keyword comment gets its private reply from the Page, at graph.facebook.com, with the Page key", async () => {
  expect(await currentToken(DB, ENV, "instagram")).toBe(FB_TOKEN);
  const calls = world({ comments: [com("c1", "PRICE please", T0 - 30 * 60_000), com("c2", "PRICE", T0 - 20 * 60_000, "1789", "mra.realestate")] });
  await igTick(deps());
  const p = calls.filter((c) => c.method === "POST");
  expect(p).toHaveLength(1); // his own comment is never answered
  expect(p[0].url).toBe(`${FB}/PAGE1/messages`);
  expect(bodyOf(p[0])).toEqual({ recipient: { comment_id: "c1" }, message: { text: `Here is the price list.\n${DEFAULT_DISCLOSURE}` } });
  expect(calls.filter((c) => c.method === "GET").map((c) => c.url)).toEqual([
    `${FB}/1789?fields=id%2Cusername`,
    `${FB}/1789/media?fields=id%2Ctimestamp&limit=5`,
    `${FB}/M1/comments?fields=id%2Ctext%2Ctimestamp%2Cusername%2Cfrom&limit=50`,
    `${FB}/me/conversations?platform=instagram&fields=updated_time&limit=10`,
  ]);
  for (const c of calls) {
    expect(c.url.startsWith("https://graph.facebook.com/")).toBe(true);
    expect(c.url).not.toContain(FB_TOKEN);
    expect(c.headers.authorization).toBe(`Bearer ${FB_TOKEN}`);
  }
  for (const s of sent) expect(s.text).not.toContain(FB_TOKEN);
  for (const l of logs) expect(l).not.toContain(FB_TOKEN);
});

it("never tries to refresh the Page key, even a week later", async () => {
  T = T0 + 8 * 86_400_000;
  await DB.prepare("UPDATE kv SET v = ? WHERE k = 'ig_baseline'").bind(String(T - 3_600_000)).run();
  const calls = world();
  await igTick(deps());
  T += 86_400_000;
  await igTick(deps());
  expect(calls.some((c) => c.url.includes("refresh_access_token"))).toBe(false);
});

it("a refused Page key tells him to remake the Page key, not an Instagram one", async () => {
  mockFetch([[`GET ${FB}/1789?`, () => graphErr(400, 190, "Error validating access token")]]);
  await igTick(deps());
  const alert = sent.find((s) => s.text.includes("Instagram refused the key"));
  expect(alert?.text).toContain("npx wrangler secret put FB_PAGE_TOKEN");
  expect(alert?.text).not.toContain("IG_ACCESS_TOKEN");
});
