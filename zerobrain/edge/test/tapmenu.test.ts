import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";
import { tapScreen, tapShortcut, didYouMean, commandFor, jobButton, homeScreen, relatedRows, type TapResult } from "../src/tapmenu";
import { JOBS, AREAS_HOME, MAX_CHOICES, PARKED } from "../src/tapmap";
import { MENU_KEYBOARD, rewriteTaps, tapData, isPromptKind } from "../src/buttons";
import { plainLook } from "../src/style";
import { cloudRoute, parseCloudCommand } from "../src/extras";
import { parseLearnCommand } from "../src/learn";
import { LAPTOP_COMMANDS } from "../sandbox/buttons/sim";

const NAV = new Set(["‹ Back", "⌂ Home", "Settings ›"]);
const btns = (r: TapResult) => (r.kind === "screen" || r.kind === "other" ? ((r.markup as any).inline_keyboard ?? []).flat() : r.kind === "run" ? r.after.flat().map(([text, callback_data]) => ({ text, callback_data })) : []) as Array<{ text: string; callback_data: string }>;
const inc = (text: string) => ({ text, forwarded: false, edited: false, media: null, callback: null });

describe("the tap menu", () => {
  it("reaches every job from home within 4 taps (plus one per question), shows 3 choices or fewer on every screen, fits Telegram, and ends in a known command", () => {
    const seen = new Map<string, number>();
    const q: Array<[string, number]> = [["h", 0]];
    const done = new Set<string>();
    while (q.length) {
      const [data, taps] = q.shift()!;
      if (done.has(data) || taps > 8) continue;
      done.add(data);
      const r = tapScreen(data);
      if (r.kind === "screen") expect(btns(r).filter((b) => !NAV.has(b.text)).length, `${data}: ${btns(r).map((b) => b.text).join(", ")}`).toBeLessThanOrEqual(MAX_CHOICES);
      if (r.kind === "run") {
        seen.set(r.job.id, Math.min(seen.get(r.job.id) ?? 99, taps));
        const c = r.command;
        expect(parseCloudCommand(c) || parseLearnCommand(c) || /^\/status\b/.test(c), `${r.job.id}: ${c}`).toBeTruthy();
      }
      for (const b of btns(r)) {
        expect(new TextEncoder().encode(b.callback_data).length, b.callback_data).toBeLessThanOrEqual(64);
        if (b.callback_data.startsWith("t:")) {
          if (!/^t:o:/.test(b.callback_data)) q.push([b.callback_data.slice(2), taps + 1]);
        } else if (b.callback_data.startsWith("p:")) {
          expect(isPromptKind(b.callback_data.slice(2)), b.callback_data).toBe(true);
          const pid = JOBS.find((j) => j.prompt === b.callback_data.slice(2))?.id;
          if (pid) seen.set(pid, Math.min(seen.get(pid) ?? 99, taps + 1));
        } else {
          // the laptop reads the data as typed text
          const id = JOBS.find((j) => jobButton(j)[1] === b.callback_data)?.id;
          expect(id, b.callback_data).toBeTruthy();
          expect(LAPTOP_COMMANDS.includes(b.callback_data.split(" ")[0]) || b.callback_data === "write 3 posts", b.callback_data).toBe(true);
          seen.set(id!, Math.min(seen.get(id!) ?? 99, taps + 1));
        }
      }
    }
    for (const j of JOBS) {
      if (PARKED.has(j.id)) { expect(seen.has(j.id), `${j.id} is switched off and must not be in the menus`).toBe(false); continue; }
      expect(seen.has(j.id), j.id).toBe(true);
      expect(seen.get(j.id)!, j.id).toBeLessThanOrEqual(4 + (j.steps?.length ?? 0) + 1); // a question with no typing may page once
    }
  });

  it("asks questions as buttons, with Back and Home, and shows what was picked so far", () => {
    const a = tapScreen("j:cost");
    expect(a.kind === "screen" && a.text).toBe("Registration cost\n\nWhat is being sold?");
    const b = tapScreen("s:cost:0");
    expect(b.kind === "screen" && b.text).toBe("Registration cost: Flat from a developer\n\nDeed value?");
    expect(btns(b).map((x) => x.text)).toEqual(["80 lakh", "1 crore", "Type or say it", "‹ Back", "⌂ Home"]);
    const c = tapScreen("s:cost:0.2");
    expect(c.kind).toBe("run");
    expect(c.kind === "run" && c.command).toBe("/cost 1cr flat developer");
    expect(btns(c).map((x) => x.text)).toEqual(expect.arrayContaining(["Loan payment", "MRA fee", "‹ Back", "⌂ Home"]));
    // a question that can't be typed shows 2 answers and More…, and More… shows the rest
    expect(btns(a).map((x) => x.text)).toEqual(["Flat from a developer", "Flat, resale", "More…", "‹ Back", "⌂ Home"]);
    const more = tapScreen("m:cost::1");
    expect(btns(more).map((x) => x.text)).toEqual(["Land, city", "Land, union", "‹ Back", "⌂ Home"]);
    expect(btns(more).find((x) => x.text === "‹ Back")!.callback_data).toBe("t:s:cost:");
  });

  it("Other lets him type one value, and the job carries on with buttons", () => {
    const o = tapScreen("o:emi:");
    expect(o.kind).toBe("other");
    expect(o.kind === "other" && o.text).toMatch(/^✏️ Loan payment: Price\? Type it below\.$/);
    const next = tapScreen("s:emi:t", { 0: "95 lakh" });
    expect(next.kind === "screen" && next.text).toBe("Loan payment: 95 lakh\n\nBank rate?");
    expect(commandFor(JOBS.find((j) => j.id === "emi")!, ["t", 2, 2], { 0: "95 lakh" })).toBe("/emi 95 lakh 11% 20y down 20%");
    // the question as Telegram holds it after ZeroBrain's look (which takes the leading ✏️ off)
    for (const shown of [o.kind === "other" ? o.text : "", plainLook(o.kind === "other" ? o.text : ""), "Loan payment: Price? Type it below."]) {
      const u: any = { message: { text: "95 lakh", reply_to_message: { from: { is_bot: true }, text: shown } } };
      expect(rewriteTaps(u), shown).toBe(true);
      expect(u.message.text).toBe("/tap typed 95 lakh");
    }
  });

  it("the bottom keyboard has the 3 parts, old buttons still work, and button data becomes the tap command", () => {
    expect((MENU_KEYBOARD as any).keyboard.flat().map((b: any) => b.text)).toEqual(["My day", "Property", "MRA"]);
    const m: any = { message: { text: "🎙 Meetings" } }; // a button of the old 9-area keyboard, still on his phone
    rewriteTaps(m);
    expect(m.message.text).toBe("/tap a:meetings");
    expect(parseCloudCommand("/tap a:meetings")).toEqual({ op: "tap", arg: "a:meetings" });
    expect(btns(tapScreen("a:meetings")).map((b) => b.text)).toContain("Recent meetings");
    expect(btns(tapScreen("e")).map((b) => b.text)).toContain("My day ›"); // the old A to Z list now opens Home
    expect(tapData("t:s:cost:0")).toEqual({ command: "/tap s:cost:0" });
    expect(btns(homeScreen()).map((b) => b.text)).toEqual(["My day ›", "Property ›", "MRA ›", "Settings ›"]);
    for (const a of AREAS_HOME) expect(tapScreen(`a:${a.id}`).kind).toBe("screen");
  });

  it("a photo with no caption gets 2 choices and More…, and Back from More… returns", async () => {
    const { fileButtons } = await import("../src/tapmenu");
    const f = fileButtons("photo");
    expect(btns(f).map((b) => b.text)).toEqual(["What is this?", "Read a floor plan", "More…"]);
    const more = tapScreen("fm:photo");
    expect(btns(more).map((b) => b.text)).toEqual(["Khatian", "RAJUK report", "‹ Back"]);
    expect(btns(tapScreen("fb:photo")).map((b) => b.text)).toContain("More…");
  });

  it("short loose messages open the right job; real messages go on as before", () => {
    expect(tapShortcut("loan")).toBe("j:emi");
    expect(tapShortcut("Khatian check")).toBe("j:landcheck");
    expect(tapShortcut("property")).toBe("a:property");
    expect(tapShortcut("settings")).toBe("a:settings");
    expect(tapShortcut("menu")).toBe("h");
    expect(tapShortcut("insta")).toBe("j:ig");
    expect(tapShortcut("Plot report")).toBe("j:plot");
    for (const t of ["loan 80 lakh 11%", "remind me in 2 hours to call Karim", "what's on today", "thanks", "stop", "/emi 80 lakh"]) expect(tapShortcut(t), t).toBeNull();
    expect(cloudRoute(inc("loan"))).toEqual({ kind: "cloud", cmd: { op: "tap", arg: "j:emi" } });
    expect(cloudRoute(inc("thanks"))).toBeNull();
    expect(didYouMean("loan kisti 80 lakh")[0]).toBe("emi");
  });
});

describe("switched-off jobs stay out of reach (hiring, 30 Dec)", () => {
  it("the old Hiring menu, typed words and hints never open a parked job (an old job button gets /hire's plain answer)", () => {
    expect(tapScreen("a:hiring")).toEqual(homeScreen()); // the old 9-area keyboard's Hiring button
    expect(tapShortcut("hiring")).toBeNull();
    expect(tapShortcut("applicants")).toBeNull();
    expect(tapShortcut("new applicants")).toBeNull();
    expect(tapShortcut("loan")).toBe("j:emi"); // the others still work
    const parkedData = [...PARKED].map((id) => `t:j:${id}`);
    for (const t of ["hire a sales agent", "any new applicants?", "read this cv"]) expect(relatedRows(t).flat().map(([, d]) => d).filter((d) => parkedData.includes(d)), t).toEqual([]);
  });
});

describe("taps through the whole Worker", () => {
  afterEach(() => vi.unstubAllGlobals());
  it("edits the tapped message in place, asks with buttons, runs the job, and keeps a typed value", async () => {
    const worker = (await import("../src/index")).default;
    const DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    const tg: Array<{ method: string; body: any }> = [];
    vi.stubGlobal("fetch", async (url: string, init: any) => {
      const u = String(url);
      if (!u.startsWith("https://tg.example/")) throw new Error(`unexpected fetch ${u}`);
      tg.push({ method: u.split("/").pop()!, body: JSON.parse(init.body) });
      return new Response(JSON.stringify({ ok: true, result: { message_id: 77 } }), { status: 200 });
    });
    const env: any = { DB, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example" };
    const run = async (body: object) => {
      const waits: Promise<unknown>[] = [];
      await worker.fetch(new Request("https://zb.example.workers.dev/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify(body) }) as any, env, { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any);
      await Promise.all(waits);
    };
    const chat = { id: 42, type: "private" };
    let id = 1;
    const press = (data: string) => run({ update_id: id++, callback_query: { id: `cq${id}`, from: { id: 42 }, message: { message_id: 5, chat }, data } });
    const say = (text: string, reply?: string) => run({ update_id: id++, message: { message_id: 100 + id, from: { id: 42 }, chat, date: 1, text, ...(reply ? { reply_to_message: { message_id: 9, from: { id: 1, is_bot: true }, text: reply } } : {}) } });

    await say("🏠 Property");
    expect(tg.find((c) => c.method === "sendMessage")!.body.text).toMatch(/Property\. Tap one\./);
    tg.length = 0;
    await press("t:j:emi");
    const edit = tg.find((c) => c.method === "editMessageText")!;
    expect(edit.body.message_id).toBe(5);
    expect(edit.body.text).toMatch(/Loan payment/);
    expect(JSON.stringify(edit.body.reply_markup)).toContain("t:s:emi:1");
    tg.length = 0;
    await press("t:o:emi:");
    expect(tg.find((c) => c.method === "sendMessage")!.body.reply_markup.force_reply).toBe(true);
    const asked = tg.find((c) => c.method === "sendMessage")!.body.text as string;
    expect(asked).not.toMatch(/^✏/); // the look takes the emoji off, as it does in Telegram
    tg.length = 0;
    await say("95 lakh", asked.replace(/<[^>]+>/g, ""));
    expect(tg.find((c) => c.method === "sendMessage")!.body.text).toMatch(/95 lakh[\s\S]*Bank rate\?/);
    tg.length = 0;
    await press("t:s:emi:t.2");
    await press("t:s:emi:t.2.2");
    const answer = tg.filter((c) => c.method === "sendMessage").at(-1)!;
    expect(answer.body.text).toMatch(/৳/);
    expect(JSON.stringify(answer.body.reply_markup)).toContain("⌂ Home");
    tg.length = 0;
    await say("loan");
    expect(tg.find((c) => c.method === "sendMessage")!.body.text).toMatch(/Loan payment/);
  });
});
