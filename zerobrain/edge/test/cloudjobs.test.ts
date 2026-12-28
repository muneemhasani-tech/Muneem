// Every cloud button, tapped through the whole Worker with its first chips (or its one-line prompt answered with
// the prompt's own example): the reply must be a real answer, never an empty one or a "Tap to send" fallback, and
// it must never ask him to type command syntax ("/pin <name> | <place>") or to set keys. No network: Telegram is
// stubbed, every other address fails, so the replies below are what he sees when a free service is down too.
import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";
import { JOBS } from "../src/tapmap";
import { PROMPTS } from "../src/buttons";

/** The secret NAMES set on the live Worker on 29 Dec 2026 (wrangler secret list), with dummy values, so each
 *  button behaves as it does on his phone: the same channels connected, every outside call failing here. */
const LIVE = Object.fromEntries(
  ["FB_PAGE_ID", "FB_PAGE_TOKEN", "IG_USER_ID", "LLM_API_KEY", "THREADS_TOKEN", "THREADS_USER_ID", "TIKTOK_CLIENT_KEY", "TIKTOK_CLIENT_SECRET", "TIKTOK_REFRESH_TOKEN", "WA_APP_SECRET", "WA_PHONE_NUMBER_ID", "WA_TOKEN", "WA_VERIFY_TOKEN", "YT_CLIENT_ID", "YT_CLIENT_SECRET", "YT_REFRESH_TOKEN"].map((k) => [k, `dummy-${k.toLowerCase()}`]),
);

/** Typed syntax, or settings he must not be asked to change. */
const LEAK = /\/[a-z]+ <|\| <|<\w+( \w+)*>|wrangler|secret put|\b[A-Z]+_(KEY|TOKEN|ID)\b|\.env\b/;

describe("every cloud button gives a real answer with no typed syntax", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("taps each cloud job through the Worker", async () => {
    const worker = (await import("../src/index")).default;
    const DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    const tg: Array<{ method: string; body: any }> = [];
    vi.stubGlobal("fetch", async (url: string, init: any) => {
      const u = String(url);
      if (!u.startsWith("https://tg.example/")) return new Response("down", { status: 503 });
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
    const replies = () => tg.filter((c) => c.method === "sendMessage" || c.method === "editMessageText").map((c) => String(c.body.text ?? "").replace(/<[^>]+>/g, "").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&"));

    await say("/menu"); // the new-menu note comes once, before the jobs
    const seen: Record<string, string> = {};
    const bad: string[] = [];
    for (const j of JOBS.filter((x) => x.where === "cloud")) {
      tg.length = 0;
      if (j.prompt) {
        await press(`t:j:${j.id}`);
        const ask = tg.find((c) => c.method === "sendMessage");
        expect(ask?.body.reply_markup?.force_reply, j.id).toBe(true);
        tg.length = 0;
        await say(PROMPTS[j.prompt].placeholder, PROMPTS[j.prompt].text);
      } else if (j.steps?.length) await press(`t:s:${j.id}:${j.steps.map(() => 0).join(".")}`);
      else await press(`t:j:${j.id}`);
      const out = replies().filter((t) => t.trim());
      const last = out.at(-1) ?? "";
      seen[j.id] = last;
      if (last.length <= 10) bad.push(`${j.id}: no reply`);
      if (/^Tap to send/.test(last)) bad.push(`${j.id}: ${last}`);
      for (const t of out) if (LEAK.test(t)) bad.push(`${j.id}: ${t.match(LEAK)![0]} in: ${t.slice(Math.max(0, t.search(LEAK) - 80), t.search(LEAK) + 60)}`);
    }
    if (process.env.DUMP_JOBS) (await import("node:fs")).writeFileSync(process.env.DUMP_JOBS, JSON.stringify(seen, null, 1));
    expect(bad).toEqual([]);
    // the ones the owner reported, now plain
    expect(seen.pins).toMatch(/No saved places yet/);
    expect(seen.hire).toMatch(/No open roles yet/);
    expect(seen.engines).toMatch(/AI engines today/);
    expect(Object.keys(seen)).not.toContain("tour");

    // buttons that replaced typed hints are really there, and no approval step got shorter
    const lastMarkup = () => JSON.stringify(tg.filter((c) => c.method === "sendMessage" || c.method === "editMessageText").at(-1)?.body.reply_markup ?? {});
    tg.length = 0;
    await press("c:/queue test on");
    expect(lastMarkup()).toContain("t:j:test_off"); // Post for real opens the "sure?" question...
    expect(lastMarkup()).not.toContain("c:/queue test off"); // ...never turns test mode off in one tap
    tg.length = 0;
    await press("c:/ig ig auto");
    expect(lastMarkup()).toContain("c:/ig ig ask");
    tg.length = 0;
    await press("c:/ig");
    expect(lastMarkup()).toContain("p:igkey");
    expect(lastMarkup()).toContain("c:/ig fb on"); // a channel that is off has its own Turn on button
    tg.length = 0;
    await say("PRICE: Here is our price list for Bashundhara", PROMPTS.igkey.text);
    expect(replies().at(-1)).toContain('Keyword "PRICE" is on');
    tg.length = 0;
    await press("c:/work");
    expect(lastMarkup()).toContain("t:j:work_new");
    tg.length = 0;
    await press("t:j:hire_new");
    await press("t:s:hire_new:0");
    expect(lastMarkup()).toContain("c:/hire usual");
  }, 60_000);
});
