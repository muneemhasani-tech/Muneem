// MRA's writing tools (mktg.ts) with mock engines: each tool's draft, its rulebook checks, the repair rounds
// (never more than 3 free-AI calls), what it says when an engine is down, and the privacy guard.
import { afterEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { Msg } from "../src/engines";
import {
  MAX_CALLS, NO_ENGINE, OFF_TEXT, field, mktgCommand, overlap, parseTagged, personalData, reviewByCode, scoreByCode, slugOf, splitPlatform, splitTrigger,
  totalScore, type AskFn, type Tool,
} from "../src/mktg";
import { parseCloudCommand } from "../src/extras";
import { DISCLAIMER } from "../src/rulebook";

/** A mock engine: answers in order; records every prompt and the data class it was sent with. */
function engine(...answers: Array<string | Error>) {
  const seen: Array<{ messages: Msg[]; dataClass: string; kind: string }> = [];
  const ask: AskFn = async (messages, o) => {
    seen.push({ messages, dataClass: o.dataClass, kind: o.kind });
    const a = answers[Math.min(seen.length - 1, answers.length - 1)];
    if (a instanceof Error) throw a;
    return a;
  };
  return { ask, seen };
}
const run = (tool: Tool, arg: string, ...answers: Array<string | Error>) => {
  const e = engine(...answers);
  return mktgCommand({ ask: e.ask, on: true }, tool, arg).then((r) => ({ ...r, seen: e.seen, out: r.messages.join("\n---\n") }));
};
const down = new Error("no engine answered in time");

const hook = (n: number, mech: string, say: string, text: string) => `[HOOK_${n}]\nMechanism: ${mech}\nSay: ${say}\nText: ${text}\nVisual: walk into frame`;
const GOOD_HOOKS = [
  hook(1, "contradiction", "The cheapest flat in Bashundhara can cost you the most.", "CHEAP FLAT, COSTLY PAPERS"),
  hook(2, "warning", "Do not pay a deposit before you read this paper.", "STOP BEFORE THE DEPOSIT"),
  hook(3, "number clash", "One flat, two prices, and only one is on the deed.", "ONE FLAT. TWO PRICES."),
].join("\n\n");

describe("the privacy guard and the switch", () => {
  it("refuses a phone number or an email before any call", async () => {
    for (const t of ["call 01700-000000 about Bashundhara", "mail test@example.com about Gulshan", "০১৭০০০০০০০০ Banani flat", "wa.me/8801700000000 flat"]) {
      const r = await run("hooks", t, GOOD_HOOKS);
      expect(r.calls, t).toBe(0);
      expect(r.seen, t).toHaveLength(0);
      expect(r.out).toMatch(/phone number or an email/);
    }
    expect(personalData("A 1,20,00,000 taka flat, 1650 sqft")).toBe(false); // prices are not phone numbers
  });
  it("MKTG_TOOLS=off answers without a call; an empty ask explains the tool", async () => {
    const e = engine(GOOD_HOOKS);
    expect((await mktgCommand({ ask: e.ask, on: false }, "hooks", "stamp duty")).messages).toEqual([OFF_TEXT]);
    expect((await mktgCommand({ ask: e.ask, on: true }, "script", "")).messages[0]).toMatch(/Send a topic/);
    expect(e.seen).toHaveLength(0);
  });
  it("every call is sent as public content", async () => {
    const r = await run("hooks", "stamp duty in Dhaka", GOOD_HOOKS);
    expect(r.seen.every((s) => s.dataClass === "public")).toBe(true);
    expect(r.seen[0].messages.at(-1)!.content).toContain("<<<\nstamp duty in Dhaka\n>>>");
  });
});

describe("the tagged answer format", () => {
  it("reads tags with markdown around them and ignores other tags", () => {
    const p = parseTagged("intro\n**[HOOK_1]**\nSay: a\n\n## [HOOK_2]\nSay: b\n[OTHER]\nx", ["HOOK_1", "HOOK_2"]);
    expect(p).toEqual({ HOOK_1: "Say: a", HOOK_2: "Say: b" });
    expect(field("- **Say:** hello there", "Say")).toBe("hello there");
  });
});

describe("/hooks", () => {
  it("a clean draft: 1 call, 3 hooks, the warning picked as best", async () => {
    const r = await run("hooks", "Paying a deposit on a flat in Bashundhara", GOOD_HOOKS);
    expect(r.calls).toBe(1);
    expect(r.left).toEqual({});
    expect(r.out).toMatch(/2\. Warning ⭐/);
    expect(r.out).toMatch(/Best: 2\. A negative hook/);
    expect(r.out).not.toMatch(/Still needs a look/);
  });
  it("repairs only the broken hook, in a second call", async () => {
    const bad = GOOD_HOOKS.replace("STOP BEFORE THE DEPOSIT", "Stop before you pay the deposit on any flat in Dhaka");
    const fix = hook(2, "warning", "Do not pay a deposit before you read this paper.", "STOP BEFORE THE DEPOSIT");
    const r = await run("hooks", "Paying a deposit on a flat", bad, fix);
    expect(r.calls).toBe(2);
    const repair = String(r.seen[1].messages.at(-1)!.content);
    expect(repair).toContain("[HOOK_2]");
    expect(repair).not.toContain("[HOOK_1]");
    expect(repair).toMatch(/8 or fewer|ALL CAPS/);
    expect(r.left).toEqual({});
  });
  it("stops at 3 calls and says what is still broken", async () => {
    const bad = GOOD_HOOKS.replace("Do not pay a deposit before you read this paper.", "Is your premium flat really worth it?");
    const r = await run("hooks", "Paying a deposit on a flat", bad, bad, bad);
    expect(r.calls).toBe(MAX_CALLS);
    expect(r.out).toMatch(/Still needs a look/);
    expect(r.out).toMatch(/"premium"/);
    expect(r.out).toMatch(/is a question/);
  });
  it("an invented price in a hook is caught against the topic", async () => {
    const bad = GOOD_HOOKS.replace("One flat, two prices, and only one is on the deed.", "This flat costs BDT 90 lakh, not 60.");
    const r = await run("hooks", "Two prices for one flat", bad, bad, bad);
    expect(r.out).toMatch(/price that is not in your text/);
  });
  it("em dashes are fixed in code, without a repair call", async () => {
    const r = await run("hooks", "Paying a deposit", GOOD_HOOKS.replace("can cost you the most.", "can cost you — the most."));
    expect(r.calls).toBe(1);
    expect(r.out).not.toContain("—");
  });
  it("no engine: a plain sorry", async () => {
    const r = await run("hooks", "Paying a deposit", down);
    expect(r.messages).toEqual([NO_ENGINE]);
  });
  it("an answer in the wrong form is not shown as hooks", async () => {
    const r = await run("hooks", "Paying a deposit", "[FACEBOOK]\nBuying costs.");
    expect(r.messages).toEqual([NO_ENGINE]);
  });
});

const stage = (k: string, say: string, text = "", shot = "Mid still") => `[${k}]\nSay: ${say}${text ? `\nText: ${text}` : ""}\nShot: ${shot}`;
const GOOD_SCRIPT = [
  "[BELIEF]\nViewer believes the seller's papers are enough. Story proves the land record decides.",
  stage("H", "The flat was paid for, but the land was not his.", "PAID FOR. NOT YOURS.", "Push-In"),
  stage("LOCK", "And the bank already said yes to the loan.", "", "Close-Up hold"),
  stage("U", "Imagine you buy a flat in Bashundhara Block D. The seller shows a deed. You trust it. The khatian shows another name."),
  stage("M", "A deed is a receipt, but the khatian is the guest list."),
  stage("P", "Check the khatian name at the land office before any deposit.", "CHECK THE KHATIAN FIRST"),
  stage("S", "Send this to someone buying a flat, before the land surprises them."),
].join("\n\n");

describe("/script (HUMPS)", () => {
  it("a clean script passes every check in 1 call, beat by beat", async () => {
    const r = await run("script", "Why the khatian must match the seller's name", GOOD_SCRIPT);
    expect(r.left).toEqual({});
    expect(r.calls).toBe(1);
    expect(r.out).toMatch(/0 to 3s · Hook/);
    expect(r.out).toMatch(/25 to 30s · Shareable/);
    expect(r.out).toMatch(/Checks: 8 of 8 passed/);
    expect(r.out).toMatch(/lead word and the link go in the caption/);
  });
  it("catches each HUMPS rule: story not framed, takeaway not verb first, no recipient, long sentence, trigger word spoken", async () => {
    const bad = GOOD_SCRIPT
      .replace("Imagine you buy", "Karim bought")
      .replace("Check the khatian name at the land office before any deposit.", "The khatian name is checked at the land office.")
      .replace("Send this to someone buying a flat, before the land surprises them.", "Comment LAND for the list.")
      .replace("And the bank already said yes to the loan.", "And the bank already said yes to the loan and the seller wanted the full payment by Friday.");
    const r = await run("script", "Why the khatian must match", bad, bad, bad);
    const all = Object.values(r.left).flat().map((i) => i.rule);
    for (const rule of ["scenario", "verb_first", "share_line", "spoken_long", "cta_place"]) expect(all, rule).toContain(rule);
    expect(r.calls).toBe(3);
  });
});

describe("/score (code first)", () => {
  const SCRIPT = "Say: Most buyers in Dhaka pay this fee twice.\nText: THE FEE YOU PAY TWICE\nSay: Imagine you buy a flat in Uttara.\nSay: The seller already paid it.\nSay: You pay it again at registration.\nSay: Check the receipt before you sign.\nSay: Send this to someone buying a flat.";
  it("code parts are the same every time and quote the text", () => {
    const d = scoreByCode(SCRIPT);
    const by = Object.fromEntries(d.map((x) => [x.key, x.score]));
    expect(by.verbal).toBe(10);
    expect(by.written).toBe(6);
    expect(by.share).toBe(6);
    expect(by.relevance).toBe(10);
    expect(d.find((x) => x.key === "verbal")!.why).toContain("Most buyers in Dhaka");
  });
  it("with the free AI judging the 4 judgment parts: total, verdict and fixes", async () => {
    const judged = "[TOPIC]\nScore: 7\nWhy: a real cost\n[VISUAL]\nScore: 8\nWhy: points at a receipt\n[NOVELTY]\nScore: 4\nWhy: fresh\n[PRODUCTION]\nScore: 9\nWhy: desk";
    const r = await run("score", SCRIPT, judged);
    expect(r.calls).toBe(1);
    expect(r.out).toMatch(/📊 Score: \d+ of 100/);
    expect(r.out).toMatch(/Outlier chance: 5\/10 \(assumed\)/);
    expect(r.out).toMatch(/Top fixes/);
    expect(r.seen[0].kind).toBe("verify");
  });
  it("still answers with every engine down (half marks, low confidence)", async () => {
    const r = await run("score", SCRIPT, down);
    expect(r.out).toMatch(/📊 Score/);
    expect(r.out).toMatch(/Low confidence/);
    expect(r.out).toMatch(/half marks/);
  });
  it("caps at 69 when a hook part is under half, and a rule problem means rework", () => {
    const strong = scoreByCode(SCRIPT).map((x) => ({ ...x, score: x.max }));
    const judged = [{ key: "topic", label: "Topic", max: 8, score: 8, why: "", assumed: false }, { key: "visual", label: "Opening picture", max: 10, score: 1, why: "", assumed: false }];
    const s = totalScore([...strong, ...judged], SCRIPT);
    expect(s.cap).toBe(69);
    expect(s.total).toBe(69);
    const t = totalScore([...strong, { ...judged[1], score: 10 }, judged[0]], `${SCRIPT}\nSay: Prices will double.`);
    expect(t.verdict).toBe("rework");
    expect(t.serious.map((b) => b.rule)).toContain("promise");
  });
  it("never more than 2 calls (a judgment and one retry)", async () => {
    const r = await run("score", SCRIPT, "[TOPIC]\nScore: lots", "[TOPIC]\nScore: lots", "[TOPIC]\nScore: lots");
    expect(r.calls).toBeLessThanOrEqual(2);
  });
});

const CTAS = (o: Partial<Record<string, string>> = {}) => [
  ["SPOKEN", "Comment FLAT and we'll send the checklist."],
  ["SCREEN", "COMMENT FLAT"],
  ["FACEBOOK", "Comment FLAT and we'll send you the checklist."],
  ["INSTAGRAM", "Comment FLAT and we'll send you the checklist."],
  ["THREADS", "Send this to someone buying a flat."],
  ["YOUTUBE", "Comment FLAT for the checklist, or visit mrarealestatebd.com"],
  ["TIKTOK", "Comment FLAT and we'll send you the checklist."],
  ["LINKEDIN", "Check your flat's price free at mrarealestatebd.com"],
].map(([k, v]) => `[${k}]\n${o[k] ?? v}`).join("\n\n");

describe("/cta", () => {
  it("reads the trigger word and keeps it on every platform that can answer it", async () => {
    expect(splitTrigger("FLAT: buying a flat")).toEqual({ word: "FLAT", topic: "buying a flat" });
    expect(splitTrigger("word list buying a flat").word).toBe("LIST");
    expect(splitTrigger("buying a flat in Dhaka").word).toBeNull();
    const r = await run("cta", "FLAT: buying a flat in Bashundhara", CTAS());
    expect(r.left).toEqual({});
    expect(r.out).toMatch(/LinkedIn: Check your flat's price/);
    expect(r.out).toMatch(/reply for FLAT is set up/);
  });
  it("a keyword on LinkedIn, a link on Instagram and stacked asks are repaired", async () => {
    const bad = CTAS({ LINKEDIN: "Comment FLAT below.", INSTAGRAM: "Comment FLAT, like, follow and share at mrarealestatebd.com" });
    const r = await run("cta", "FLAT: buying a flat", bad, CTAS());
    expect(r.calls).toBe(2);
    const repair = String(r.seen[1].messages.at(-1)!.content);
    expect(repair).toContain("[LINKEDIN]");
    expect(repair).toContain("[INSTAGRAM]");
    expect(repair).not.toContain("[FACEBOOK]");
    expect(r.left).toEqual({});
  });
  it("never asks for documents in public", async () => {
    const r = await run("cta", "buying a flat", CTAS({ FACEBOOK: "Send us your deed and NID in the comments." }), down);
    expect(r.left.FACEBOOK?.map((i) => i.rule)).toContain("personal");
  });
});

const BRIEF = (o: Partial<Record<string, string>> = {}) => Object.entries({
  KEYWORD: "ready flat vs under construction bashundhara",
  LONGTAIL: "is a ready flat better in bashundhara\nunder construction flat risks dhaka\nready flat price bashundhara",
  H1: "Ready Flat vs Under Construction Bashundhara: Which One Is Safer?",
  META: "Ready flat vs under construction bashundhara: what each costs you in time, papers and risk, and the 3 checks before you pay.",
  INTRO: "Choosing a ready flat vs under construction bashundhara buyers often look at price first.",
  STEPS: "Step 1: What a ready flat gives you\nStep 2: What under construction means for your money\nStep 3: The papers to check for each",
  FAQ: "Is a ready flat safer than under construction?\nWhat papers should I check for a flat in Bashundhara?\nCan I get a loan for an under construction flat?",
  CTA: "Use the contact form to ask an MRA associate.",
  LINKS: "LINK TO: the Bashundhara flats page\nLINK TO: an older post on flat papers",
  ...o,
}).map(([k, v]) => `[${k}]\n${v}`).join("\n\n");

describe("/blogbrief", () => {
  it("slug made in code from the keyword; every part checked", async () => {
    expect(slugOf("Ready flat vs under construction in Bashundhara")).toBe("ready-flat-vs-under-construction-bashundhara");
    const r = await run("blogbrief", "Ready flat or under construction in Bashundhara", BRIEF());
    expect(r.left).toEqual({});
    expect(r.out).toContain("Slug: /blog/ready-flat-vs-under-construction-bashundhara");
    expect(r.out).toMatch(/Claude Code job/);
    expect(r.out).not.toMatch(/[<>]/); // nothing that looks like typed syntax
  });
  it("a long meta, a missing keyword and a non-question FAQ are repaired", async () => {
    const bad = BRIEF({ META: "x ".repeat(90), H1: "Which flat is safer?", FAQ: "Ready flats\nPapers\nLoans" });
    const r = await run("blogbrief", "Ready flat or under construction", bad, BRIEF());
    expect(r.calls).toBe(2);
    expect(r.left).toEqual({});
  });
});

describe("/repurpose", () => {
  const SRC = "Imagine you buy a flat in Uttara. The deed shows one name. The khatian shows another. Check the khatian before any deposit.";
  const GOOD = [
    "[NEW_HOOK]\nMechanism: warning\nSay: Never pay a deposit before this one check.\nText: ONE CHECK BEFORE THE DEPOSIT",
    "[CAROUSEL]\nSlide 1: The deed shows one name.\nSlide 2: The khatian shows another.\nSlide 3: The khatian is the land record.\nSlide 4: Check it at the land office.\nSlide 5: Save this before your next site visit.",
    `[LINKEDIN]\nBefore a deposit in Uttara, check one record\n1. The deed shows one name.\n2. The khatian may show another.\nTerms vary by case.\nCheck your price free at mrarealestatebd.com`,
    "[WHATSAPP]\nBuying a flat in Uttara? The deed and the khatian must show the same name. Reply CHECK and we'll send the list.",
    "[STORY]\nFrame 1: Deed or khatian?\nFrame 2: The khatian is the land record.\nFrame 3: Check it before any deposit.",
  ].join("\n\n");
  it("one message per version, then a summary", async () => {
    const r = await run("repurpose", SRC, GOOD);
    expect(r.left).toEqual({});
    expect(r.messages).toHaveLength(6);
    expect(r.messages[0]).toMatch(/^New hook for a repost:/);
    expect(r.messages.at(-1)).toMatch(/5 versions above/);
  });
  it("a new price that the script never said is caught", async () => {
    const bad = GOOD.replace("Slide 3: The khatian is the land record.", "Slide 3: A flat here is BDT 80 lakh.");
    const r = await run("repurpose", SRC, bad, bad, bad);
    expect(r.left.CAROUSEL?.map((i) => i.rule)).toContain("invented_price");
  });
});

describe("/review", () => {
  it("verdicts from code: pass, pass with checks, fail", () => {
    expect(reviewByCode("BUYING A FLAT? READ THIS\nRead the installment sheet first. Save this before your visit.", "facebook").verdict).toBe("PASS");
    const c = reviewByCode(`Stamp duty is 1.5%. ${DISCLAIMER} Save this before your visit.`, "facebook");
    expect(c.verdict).toBe("PASS WITH HUMAN CHECKS");
    expect(c.claims[0]).toMatch(/Stamp duty/);
    expect(reviewByCode("Developers cheat buyers! Prices will double.", "facebook").verdict).toBe("FAIL");
    expect(splitPlatform("instagram: hello")).toEqual({ platform: "instagram", text: "hello" });
    expect(splitPlatform("Note: hello").platform).toBe("any");
  });
  it("still answers with every engine down", async () => {
    const r = await run("review", "facebook: Read the installment sheet first — save this before your visit.", down);
    expect(r.out).toMatch(/Not ready/);
    expect(r.out).toMatch(/em dash/);
    expect(r.out).toMatch(/done in code/);
  });
  it("shows a tighter version only when it keeps every rule and is not longer", async () => {
    const cap = "facebook: BUYING A FLAT? READ THIS\nYou should really, actually read the installment sheet very carefully first. Save this before your visit.";
    const ok = await run("review", cap, "[TIGHT]\nBUYING A FLAT? READ THIS\nRead the installment sheet first. Save this before your visit.");
    expect(ok.out).toMatch(/A tighter version/);
    const worse = await run("review", cap, "[TIGHT]\nBUYING A PREMIUM FLAT? READ THIS\nRead the sheet. Save this.", "[TIGHT]\nBUYING A PREMIUM FLAT? READ THIS\nRead the sheet. Save this.", "[TIGHT]\nBUYING A PREMIUM FLAT? READ THIS\nRead the sheet. Save this.");
    expect(worse.out).not.toMatch(/A tighter version/);
    expect(worse.out).toMatch(/yours stays as it is/);
    expect(worse.calls).toBe(3);
  });
});

describe("shared bits", () => {
  it("overlap counts shared content words", () => {
    expect(overlap("The khatian decides", "Check the khatian")).toBeGreaterThan(0);
    expect(overlap("Hello there", "Good night")).toBe(0);
  });
  it("the commands are cloud commands", () => {
    for (const [c, tool] of [["/hooks stamp duty", "hooks"], ["/hook x", "hooks"], ["/script x", "script"], ["/score x", "score"], ["/cta x", "cta"], ["/blogbrief x", "blogbrief"], ["/repurpose x", "repurpose"], ["/review x", "review"]]) {
      expect(parseCloudCommand(c), c).toMatchObject({ op: "mktg", tool });
    }
  });
});

// ---------- through the whole Worker ----------

describe("the tools through the Worker (Telegram and engines stubbed)", () => {
  afterEach(() => vi.unstubAllGlobals());
  async function harness(engineText: () => string | null) {
    vi.resetModules();
    const worker = (await import("../src/index")).default;
    const { d1 } = await import("./d1");
    const DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    const tg: Array<{ method: string; body: any }> = [];
    const llm: string[] = [];
    vi.stubGlobal("fetch", async (url: string, init: any) => {
      const u = String(url);
      if (u.startsWith("https://tg.example/")) {
        tg.push({ method: u.split("/").pop()!, body: init?.body ? JSON.parse(init.body) : {} });
        return new Response(JSON.stringify({ ok: true, result: { message_id: 7 } }), { status: 200 });
      }
      if (u.endsWith("/chat/completions")) {
        llm.push(String(init?.body ?? ""));
        const t = engineText();
        return t === null ? new Response("down", { status: 503 }) : new Response(JSON.stringify({ choices: [{ message: { content: t } }] }), { status: 200 });
      }
      return new Response("down", { status: 503 });
    });
    const env: any = { DB, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example", LLM_API_KEY: "dummy" };
    let id = 1;
    const post = async (update: object, extra: object = {}) => {
      const waits: Promise<unknown>[] = [];
      await worker.fetch(new Request("https://zb.example.workers.dev/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s", "content-type": "application/json" }, body: JSON.stringify({ update_id: id++, ...update }) }) as any, { ...env, ...extra }, { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any);
      await Promise.all(waits);
    };
    const chat = { id: 42, type: "private" };
    const say = (text: string, extra: object = {}, reply?: string) =>
      post({ message: { message_id: 100 + id, from: { id: 42 }, chat, date: 1, text, ...(reply ? { reply_to_message: { message_id: 9, from: { id: 1, is_bot: true }, text: reply } } : {}) } }, extra);
    const press = (data: string) => post({ callback_query: { id: `cq${id}`, from: { id: 42 }, message: { message_id: 5, chat }, data } });
    await say("/menu");
    tg.length = 0;
    const sent = () => tg.filter((c) => c.method === "sendMessage" || c.method === "editMessageText");
    return { say, press, sent, llm, tg };
  }

  it("/hooks answers with the hooks and the next-tool buttons", async () => {
    const h = await harness(() => GOOD_HOOKS);
    await h.say("/hooks Paying a deposit on a flat in Bashundhara");
    const last = h.sent().at(-1)!.body;
    expect(last.text).toMatch(/Hooks for/);
    expect(JSON.stringify(last.reply_markup)).toContain("p:script");
    expect(h.llm.length).toBe(1);
  });
  it("every chip under Write and check: tap, reply to its prompt, get the tool's answer with the draft kept byte-exact", async () => {
    const { JOBS } = await import("../src/tapmap");
    const { PROMPTS } = await import("../src/buttons");
    // one engine answer carrying every tool's tags; the look and plain-words layers must not change a draft's words
    const KEEP = ["Rates can change. Verify before you pay.", "#Dhaka_RealEstate", "[NEEDS REAL FIGURE]"];
    // the repurpose blocks come first: their [LINKEDIN] is the one read (the first of a tag wins)
    const all = [
      "[NEW_HOOK]\nMechanism: warning\nSay: Never pay before this one check.\nText: ONE CHECK FIRST",
      "[CAROUSEL]\nSlide 1: Read the sheet.\nSlide 2: Check the deed.\nSlide 3: Ask the office.\nSlide 4: Compare names.\nSlide 5: Save this before your visit.",
      "[LINKEDIN]\nOne record decides\n1. Read the sheet.\nTerms vary. Rates can change. Verify before you pay.\nCheck your price free at mrarealestatebd.com",
      "[WHATSAPP]\nBuying a flat? Price per sqft: [NEEDS REAL FIGURE]. Reply CHECK for the list. #Dhaka_RealEstate",
      "[STORY]\nFrame 1: Deed or khatian?\nFrame 2: Check both.\nFrame 3: Save this.",
      GOOD_HOOKS.replace("Visual: walk into frame", "Visual: [NEEDS REAL FIGURE]"), GOOD_SCRIPT, CTAS(), BRIEF(),
      "[TOPIC]\nScore: 6\nWhy: a real cost\n[VISUAL]\nScore: 6\nWhy: a paper\n[NOVELTY]\nScore: 3\nWhy: ok\n[PRODUCTION]\nScore: 8\nWhy: desk",
      "[TIGHT]\nRead the installment sheet first. Save this.",
    ].join("\n\n");
    const h = await harness(() => all);
    const chips = JOBS.find((j) => j.id === "content")!.steps![0].chips;
    expect(chips).toHaveLength(7);
    const want: Record<string, RegExp> = { hooks: /Hooks for/, script: /HUMPS script/, score: /Score: \d+ of 100/, cta: /Calls to action/, blogbrief: /Blog brief/, repurpose: /versions above/, review: /Review/ };
    for (let i = 0; i < chips.length; i++) {
      const kind = chips[i][1].replace("/prompt ", "") as keyof typeof PROMPTS;
      h.tg.length = 0;
      await h.press(`t:s:content:${i}`);
      const ask = h.sent().find((c) => c.body.reply_markup?.force_reply === true);
      expect(ask?.body.text, kind).toBe(PROMPTS[kind].text);
      h.tg.length = 0;
      await h.say(PROMPTS[kind].placeholder, {}, ask!.body.text);
      const texts = h.sent().map((c) => String(c.body.text ?? ""));
      expect(texts.at(-1), kind).toMatch(want[kind]);
      if (kind === "repurpose") for (const k of KEEP) expect(texts.join("\n"), k).toContain(k);
      if (kind === "hooks") expect(texts.at(-1)).toContain("[NEEDS REAL FIGURE]");
    }
  });
  it("/review answers from code with every engine down", async () => {
    const h = await harness(() => null);
    await h.say("/review instagram: Check mrarealestatebd.com today!");
    const t = h.sent().at(-1)!.body.text as string;
    expect(t).toMatch(/Not ready/);
    expect(t).toMatch(/link in bio/);
  });
  it("MKTG_TOOLS=off: no engine call", async () => {
    const h = await harness(() => GOOD_HOOKS);
    await h.say("/hooks stamp duty", { MKTG_TOOLS: "off" });
    expect(h.sent().at(-1)!.body.text).toBe(OFF_TEXT);
    expect(h.llm.length).toBe(0);
  });
  it("a phone number never reaches the engine", async () => {
    const h = await harness(() => GOOD_HOOKS);
    await h.say("/script call 01700-000000 about the Gulshan flat");
    expect(h.llm.length).toBe(0);
    expect(h.sent().at(-1)!.body.text).toMatch(/phone number/);
  });
});
