// Every cloud button, tapped through the whole Worker with its first chips (or its one-line prompt answered with
// the prompt's own example): the reply must be a real answer, never an empty one or a "Tap to send" fallback, and
// it must never ask him to type command syntax ("/pin <name> | <place>") or to make, store or set keys. No network:
// Telegram is stubbed. It runs twice: once with every other service down (the replies he sees when a free service
// fails), once with the map and the AI engines answering (the replies he sees on a good day).
import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";
import { JOBS } from "../src/tapmap";
import { PROMPTS } from "../src/buttons";

/** The secret NAMES set on the live Worker on 29 Dec 2026 (wrangler secret list), with dummy values, so each
 *  button behaves as it does on his phone: the same channels connected. */
const LIVE = Object.fromEntries(
  ["FB_PAGE_ID", "FB_PAGE_TOKEN", "IG_USER_ID", "LLM_API_KEY", "THREADS_TOKEN", "THREADS_USER_ID", "TIKTOK_CLIENT_KEY", "TIKTOK_CLIENT_SECRET", "TIKTOK_REFRESH_TOKEN", "WA_APP_SECRET", "WA_PHONE_NUMBER_ID", "WA_TOKEN", "WA_VERIFY_TOKEN", "YT_CLIENT_ID", "YT_CLIENT_SECRET", "YT_REFRESH_TOKEN"].map((k) => [k, `dummy-${k.toLowerCase()}`]),
);

/** Typed syntax, or settings he must not be asked to change. */
const SYNTAX = /\/[a-z]+ <|\| <|<\w+( \w+)*>|wrangler|secret put|\b[A-Z]+_(KEY|TOKEN|ID)\b|\.env\b/;
const KEYS = /\b(make|store|create) (a |the )?(new )?(\w+ )?key\b|\b(pages|instagram|threads)_[a-z_]+\b/i;
/** /queue check ("Is it connected?") is a diagnostic left as it was: when a platform refuses, it names the
 *  permission the key is missing. On live every platform there answers, so he does not see those lines. */
const leaks = (t: string) => SYNTAX.test(t) || (!t.startsWith("Posting check.") && KEYS.test(t));

/** A good day: the map finds the place, Overpass lists what is near, every engine answers. */
function goodDay(url: string, body = ""): Response | null {
  if (url.includes("nominatim.openstreetmap.org")) return new Response(JSON.stringify([{ lat: "23.8193", lon: "90.4315", display_name: "Block D, Bashundhara, Dhaka, Bangladesh" }]), { status: 200 });
  if (url.includes("overpass") || url.includes("maps.mail.ru")) return new Response(JSON.stringify({ elements: [{ type: "node", id: 1, lat: 23.82, lon: 90.432, tags: { amenity: "school", name: "Lakeside School" } }] }), { status: 200 });
  if (url.endsWith("/chat/completions")) {
    const content = body.includes("property listings")
      ? "3 bed flat in Bashundhara\n\n• 1,200 sqft\n• 50 lakh\n\nMessage MRA Real Estate to book a visit."
      : "[FACEBOOK]\nBuying costs, in plain words.\n\n[INSTAGRAM]\nBuying costs. Save this.\n\n[THREADS]\nBuying costs?\n\n[YOUTUBE]\nBuying costs in Dhaka\n\n[TIKTOK]\nBuying costs.";
    return new Response(JSON.stringify({ choices: [{ message: { content } }] }), { status: 200 });
  }
  return null;
}

async function harness(other: (url: string, body?: string) => Response | null) {
  vi.resetModules(); // each run gets a fresh Worker (its "schema made" flags live in the module)
  const worker = (await import("../src/index")).default;
  const DB = d1();
  DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
  const tg: Array<{ method: string; body: any }> = [];
  vi.stubGlobal("fetch", async (url: string, init: any) => {
    const u = String(url);
    if (!u.startsWith("https://tg.example/")) return other(u, typeof init?.body === "string" ? init.body : "") ?? new Response("down", { status: 503 });
    tg.push({ method: u.split("/").pop()!, body: init?.body ? JSON.parse(init.body) : {} });
    return new Response(JSON.stringify({ ok: true, result: { message_id: 77 } }), { status: 200 });
  });
  const env: any = { DB, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example", ...LIVE };
  const run = async (body: object) => {
    const waits: Promise<unknown>[] = [];
    await worker.fetch(new Request("https://zb.example.workers.dev/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify(body) }) as any, env, { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any);
    await Promise.all(waits);
  };
  const chat = { id: 42, type: "private" };
  let id = 1;
  const press = (data: string) => run({ update_id: id++, callback_query: { id: `cq${id}`, from: { id: 42 }, message: { message_id: 5, chat }, data } });
  const say = (text: string, reply?: string) => run({ update_id: id++, message: { message_id: 100 + id, from: { id: 42 }, chat, date: 1, text, ...(reply ? { reply_to_message: { message_id: 9, from: { id: 1, is_bot: true }, text: reply } } : {}) } });
  const sent = () => tg.filter((c) => c.method === "sendMessage" || c.method === "editMessageText");
  const replies = () => sent().map((c) => String(c.body.text ?? "").replace(/<[^>]+>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&"));
  const lastMarkup = () => JSON.stringify(sent().at(-1)?.body.reply_markup ?? {});
  await say("/menu"); // the new-menu note comes once, before the jobs

  /** Taps every cloud job; returns each job's last reply and every problem found. */
  async function tapAll() {
    const seen: Record<string, string> = {};
    const bad: string[] = [];
    for (const j of JOBS.filter((x) => x.where === "cloud")) {
      tg.length = 0;
      if (j.prompt) {
        await press(`t:j:${j.id}`);
        if (tg.find((c) => c.method === "sendMessage")?.body.reply_markup?.force_reply !== true) bad.push(`${j.id}: no reply box`);
        tg.length = 0;
        await say(PROMPTS[j.prompt].placeholder, PROMPTS[j.prompt].text);
      } else if (j.steps?.length) await press(`t:s:${j.id}:${j.steps.map(() => 0).join(".")}`);
      else await press(`t:j:${j.id}`);
      const out = replies().filter((t) => t.trim());
      const last = out.at(-1) ?? "";
      seen[j.id] = last;
      if (last.length <= 10) bad.push(`${j.id}: no reply`);
      if (/^Tap to send/.test(last)) bad.push(`${j.id}: ${last}`);
      for (const t of out) if (leaks(t)) bad.push(`${j.id}: ${t.slice(0, 300)}`);
    }
    if (process.env.DUMP_JOBS) (await import("node:fs")).writeFileSync(process.env.DUMP_JOBS, JSON.stringify(seen, null, 1));
    return { seen, bad };
  }
  return { tg, press, say, replies, lastMarkup, tapAll };
}

describe("every cloud button gives a real answer with no typed syntax", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("with every outside service down", async () => {
    const h = await harness(() => null);
    await h.say("/job on hiring"); // hiring is off by default (30 Dec); its screens are checked as if it were on
    const { seen, bad } = await h.tapAll();
    expect(bad).toEqual([]);
    // the ones the owner reported, now plain
    expect(seen.pins).toMatch(/No saved places yet/);
    expect(seen.hire).toMatch(/No open roles yet/);
    expect(seen.engines).toMatch(/AI engines today/);
    expect(Object.keys(seen)).not.toContain("tour");

    // buttons that replaced typed hints are really there, and no approval step got shorter
    h.tg.length = 0;
    await h.press("c:/queue test on");
    expect(h.lastMarkup()).toContain("t:j:test_off"); // Post for real opens the "sure?" question...
    expect(h.lastMarkup()).not.toContain("c:/queue test off"); // ...never turns test mode off in one tap
    h.tg.length = 0;
    await h.press("c:/ig ig auto");
    expect(h.lastMarkup()).toContain("c:/ig ig ask");
    h.tg.length = 0;
    await h.press("c:/ig");
    expect(h.lastMarkup()).toContain("p:igkey");
    expect(h.lastMarkup()).toContain("c:/ig fb on"); // a channel that is off has its own Turn on button
    h.tg.length = 0;
    await h.say("PRICE: Here is our price list for Bashundhara", PROMPTS.igkey.text);
    expect(h.replies().at(-1)).toContain('Keyword "PRICE" is on');
    h.tg.length = 0;
    await h.press("c:/work");
    expect(h.lastMarkup()).toContain("t:j:work_new");
    h.tg.length = 0;
    await h.press("t:j:hire_new");
    await h.press("t:s:hire_new:0");
    expect(h.lastMarkup()).toContain("c:/hire usual");
    // a typed value through Other… that can't be read: the example has no command in it
    h.tg.length = 0;
    await h.say("/cost lots flat developer");
    expect(h.replies().at(-1)).toMatch(/for example: 1\.2cr/);
    expect(h.replies().at(-1)).not.toMatch(/\/cost/);
  }, 60_000);

  it("with the map and the AI engines answering", async () => {
    const h = await harness(goodDay);
    const { seen, bad } = await h.tapAll();
    expect(bad).toEqual([]);
    expect(seen.place).toMatch(/Lakeside School/);
    expect(seen.listing).toMatch(/3 bed flat in Bashundhara/);
    expect(seen.captions).toMatch(/5 captions above/); // each caption is its own message, then this line
    // Saved places: tap, reply with a name and the area, and it is saved with a map link to check
    h.tg.length = 0;
    await h.say("Office, Bashundhara Block D", PROMPTS.pin.text);
    expect(h.replies().at(-1)).toMatch(/Saved #1 "Office": Block D, Bashundhara, Dhaka/);
    expect(h.replies().at(-1)).toContain("https://www.google.com/maps?q=23.81930,90.43150");
  }, 60_000);

  it("Link my calendar, once linked, unlinks only after a sure? tap", async () => {
    const h = await harness(() => null);
    h.tg.length = 0;
    await h.press("c:/calendar sure");
    expect(h.replies().at(-1)).toMatch(/^Unlink your calendar\?/);
    expect(h.lastMarkup()).toContain("c:/calendar off");
    expect(h.lastMarkup()).toContain("c:/calendar");
  });
});
