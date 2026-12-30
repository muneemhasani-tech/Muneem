// Voice notes (speech.ts, audit finding 6): Bangla came out as Turkish or Spanish. Only Bangla or English is taken;
// another language or nonsense gets "I didn't catch that" and is never acted on. First the pure checks, then a
// voice note through the whole Worker with a stand-in Whisper (no network).
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";
import { DIDNT_CATCH, hearVoice, judgeTranscript, langCode, nonsenseWhy, speechMode, whisperInput } from "../src/speech";

const BN = "কাল সকাল নয়টায় করিমকে ফোন করতে মনে করিয়ে দিও";
const EN = "remind me in two hours to call Karim";
const TR = "Yarın sabah dokuzda Kerim'i aramamı hatırlat";
const ES = "Recuérdame llamar a Karim mañana por la mañana";

describe("the Whisper input", () => {
  it("always transcribes (never translates), skips silence, and sends the language when one is set", () => {
    expect(whisperInput("QUJD")).toEqual({ audio: "QUJD", task: "transcribe", vad_filter: true });
    expect(whisperInput("QUJD", "bn")).toEqual({ audio: "QUJD", task: "transcribe", vad_filter: true, language: "bn" });
  });
  it("reads the language setting: bn or en fix it, anything else is auto", () => {
    expect(speechMode(undefined)).toBe("auto");
    expect(speechMode(" BN ")).toBe("bn");
    expect(speechMode("en")).toBe("en");
    expect(speechMode("tr")).toBe("auto");
    expect(langCode("bn-BD")).toBe("bn");
    expect(langCode("Bengali")).toBe("bn");
    expect(langCode("english")).toBe("en");
    expect(langCode("")).toBeNull();
  });
});

describe("judging a transcript", () => {
  const out = (text: string, language?: string) => ({ text, ...(language ? { transcription_info: { language, language_probability: 0.9 } } : {}) });
  it("takes Bangla and English", () => {
    expect(judgeTranscript(out(BN, "bn"))).toEqual({ ok: true, text: BN, lang: "bn" });
    expect(judgeTranscript(out(`  ${EN}  `, "en"))).toEqual({ ok: true, text: EN, lang: "en" });
  });
  it("refuses Turkish and Spanish, as Whisper named them or under the wrong name", () => {
    expect(judgeTranscript(out(TR, "tr"))).toMatchObject({ ok: false, why: "language" });
    expect(judgeTranscript(out(ES, "es"))).toMatchObject({ ok: false, why: "language" });
    expect(judgeTranscript(out("Şimdi ğüzel bir şey söyleyeceğim ışık", "en"))).toMatchObject({ ok: false, why: "language" });
    // told to write Bangla but wrote Latin letters: not taken
    expect(judgeTranscript(out(TR), "bn")).toMatchObject({ ok: false, why: "language" });
  });
  it("refuses nonsense: nothing, silence phrases, the same word over and over, another script", () => {
    expect(judgeTranscript(out("   ", "bn"))).toMatchObject({ ok: false, why: "empty" });
    expect(judgeTranscript(out("Thank you for watching!", "en"))).toMatchObject({ ok: false, why: "nonsense" });
    expect(judgeTranscript(out("you", "en"))).toMatchObject({ ok: false, why: "nonsense" });
    expect(judgeTranscript(out("na na na na na na na na", "en"))).toMatchObject({ ok: false, why: "nonsense" });
    expect(judgeTranscript(out("আমি আমি আমি আমি আমি আমি আমি", "bn"))).toMatchObject({ ok: false, why: "nonsense" });
    expect(judgeTranscript(out("...", "bn"))).toMatchObject({ ok: false, why: "nonsense" });
    expect(judgeTranscript(out("Привет как дела сегодня", "bn"), "bn")).toMatchObject({ ok: false, why: "nonsense" });
    expect(nonsenseWhy(EN)).toBeNull();
    expect(nonsenseWhy(BN)).toBeNull();
  });
  it("long real speech is not nonsense: a few minutes of Bangla, a long English meeting, short answers", () => {
    const bnPara = [
      "আজ সকালে আমরা উত্তরার নতুন ফ্ল্যাটটা দেখতে গিয়েছিলাম।",
      "মালিক বললেন দাম একটু কমানো যাবে, তবে রেজিস্ট্রেশনের খরচ ক্রেতাকে দিতে হবে।",
      "আগামী সপ্তাহে ব্যাংকের সাথে লোনের ব্যাপারে কথা বলতে হবে, আর কাগজপত্র সব গুছিয়ে রাখতে হবে।",
      "বিকেলে বসুন্ধরার প্লটের খতিয়ান আর ডিএপি রিপোর্ট মিলিয়ে দেখব।",
      "মিটিংয়ের পরে করিম ভাইকে ফোন করে জানাতে হবে যে আমরা রাজি আছি, কিন্তু কিস্তির সময় আরও তিন মাস চাই।",
    ];
    const bnLong = Array.from({ length: 24 }, (_, i) => bnPara[i % bnPara.length]).join(" ");
    expect(bnLong.split(" ").length).toBeGreaterThan(250);
    expect(nonsenseWhy(bnLong)).toBeNull();
    expect(judgeTranscript({ text: bnLong, transcription_info: { language: "bn" } })).toMatchObject({ ok: true, lang: "bn" });
    const enPara =
      "We looked at the flat in Uttara this morning and the owner said the price can come down a little, but the buyer pays the registration. " +
      "Next week we talk to the bank about the loan, and the papers have to be ready before the site visit on Thursday afternoon. " +
      "After that we check the plot records in Bashundhara against the planning report, then call the developer about the handover date.";
    const enLong = Array.from({ length: 50 }, () => enPara).join(" ");
    expect(enLong.split(" ").length).toBeGreaterThan(3000);
    expect(nonsenseWhy(enLong)).toBeNull();
    expect(judgeTranscript({ text: "না", transcription_info: { language: "bn" } })).toEqual({ ok: true, text: "না", lang: "bn" });
    expect(judgeTranscript({ text: "500", transcription_info: { language: "en" } })).toEqual({ ok: true, text: "500", lang: "en" });
    expect(judgeTranscript({ text: "৫০০", transcription_info: { language: "bn" } })).toEqual({ ok: true, text: "৫০০", lang: "bn" });
    // a loop inside a long note is still caught
    expect(nonsenseWhy(`${enPara} call me call me call me call me call me`)).toBe("the same words over and over");
  });
  it("a model that does not say the language: the letters decide", () => {
    expect(judgeTranscript(out(BN))).toMatchObject({ ok: true, lang: "bn" });
    expect(judgeTranscript(out(EN))).toMatchObject({ ok: true, lang: null });
    expect(judgeTranscript(out("Şimdi ğüzel bir şey söyleyeceğim ışık"))).toMatchObject({ ok: false, why: "language" });
  });
});

describe("hearing a voice note", () => {
  const whisper = (...answers: unknown[]) => {
    const inputs: any[] = [];
    const run = async (input: any) => {
      inputs.push(input);
      return answers[Math.min(inputs.length - 1, answers.length - 1)];
    };
    return { run, inputs };
  };
  it("auto: Bangla heard as Bangla is taken in one call", async () => {
    const w = whisper({ text: BN, transcription_info: { language: "bn" } });
    expect(await hearVoice(w.run, "QUJD")).toEqual({ ok: true, text: BN, lang: "bn" });
    expect(w.inputs).toHaveLength(1);
    expect(w.inputs[0].language).toBeUndefined();
  });
  it("auto: Bangla misheard as Turkish is heard again as Bangla", async () => {
    const w = whisper({ text: TR, transcription_info: { language: "tr" } }, { text: BN, transcription_info: { language: "bn" } });
    expect(await hearVoice(w.run, "QUJD")).toEqual({ ok: true, text: BN, lang: "bn" });
    expect(w.inputs.map((i) => i.language)).toEqual([undefined, "bn"]);
  });
  it("auto: still not Bangla the second time: not taken", async () => {
    const w = whisper({ text: ES, transcription_info: { language: "es" } }, { text: ES, transcription_info: { language: "bn" } });
    expect(await hearVoice(w.run, "QUJD")).toMatchObject({ ok: false, why: "language" });
    expect(w.inputs).toHaveLength(2);
  });
  it("auto: nonsense is not heard again (another try would not help)", async () => {
    const w = whisper({ text: "Thank you.", transcription_info: { language: "en" } });
    expect(await hearVoice(w.run, "QUJD")).toMatchObject({ ok: false, why: "nonsense" });
    expect(w.inputs).toHaveLength(1);
  });
  it("no time left for a second hearing: the first answer stands, and it is not taken", async () => {
    const w = whisper({ text: TR, transcription_info: { language: "tr" } }, { text: BN, transcription_info: { language: "bn" } });
    expect(await hearVoice(w.run, "QUJD", "auto", () => false)).toMatchObject({ ok: false, why: "language" });
    expect(w.inputs).toHaveLength(1);
  });
  it("a fixed language is sent with the one call", async () => {
    const w = whisper({ text: BN, transcription_info: { language: "bn" } });
    expect(await hearVoice(w.run, "QUJD", "bn")).toMatchObject({ ok: true });
    expect(w.inputs).toEqual([{ audio: "QUJD", task: "transcribe", vad_filter: true, language: "bn" }]);
  });
  it("a failed call throws, so the caller keeps the voice note as it came", async () => {
    await expect(hearVoice(async () => Promise.reject(new Error("AI down")), "QUJD")).rejects.toThrow("AI down");
  });
});

describe("a voice note through the Worker", () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(Date.UTC(2026, 11, 31, 6, 0));
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  async function voiceNote(answers: unknown[]) {
    vi.resetModules();
    const w = (await import("../src/index")).default;
    const DB = d1();
    DB.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
    const calls: Array<{ url: string; body: string }> = [];
    vi.stubGlobal("fetch", async (url: string, init: any) => {
      const u = String(url);
      calls.push({ url: u, body: typeof init?.body === "string" ? init.body : "" });
      if (u.includes("/getFile")) return new Response(JSON.stringify({ ok: true, result: { file_path: "voice/note.oga" } }), { status: 200 });
      if (u.includes("/file/bot")) return new Response(new Uint8Array([1, 2, 3, 4]), { status: 200 });
      if (u.startsWith("https://tg.example/")) return new Response(JSON.stringify({ ok: true, result: { message_id: 7 } }), { status: 200 });
      return new Response(JSON.stringify({ choices: [{ message: { content: "an answer" } }] }), { status: 200 });
    });
    const inputs: any[] = [];
    const AI = { run: async (_model: string, input: any) => (inputs.push(input), answers[Math.min(inputs.length - 1, answers.length - 1)]) };
    const env: any = { DB, AI, TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example", LLM_API_KEY: "g", TZ_OFFSET: "+06:00" };
    const waits: Promise<unknown>[] = [];
    const c = { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any;
    const update = { update_id: 501, message: { message_id: 9, from: { id: 42 }, chat: { id: 42, type: "private" }, date: Math.floor(Date.now() / 1000), voice: { file_id: "v1", file_size: 4, duration: 3 } } };
    await w.fetch(new Request("https://zb.example/tg/webhook", { method: "POST", headers: { "x-telegram-bot-api-secret-token": "s" }, body: JSON.stringify(update) }) as any, env, c);
    await Promise.all(waits);
    // the one-time "your buttons are new" note is the menu's, not a reply this test is about
    const sent = calls.filter((x) => /sendMessage/.test(x.url)).map((x) => JSON.parse(x.body).text as string).filter((t) => !t.includes("Your buttons are new"));
    const row = await DB.prepare("SELECT state, body FROM updates WHERE update_id = 501").first<{ state: string; body: string }>();
    return { sent, row, inputs };
  }

  it("Spanish twice: he gets the plain ask, and the note is never queued or answered", async () => {
    const h = await voiceNote([{ text: ES, transcription_info: { language: "es" } }]);
    expect(h.sent).toEqual([DIDNT_CATCH]);
    expect(h.row?.state).toBe("edge_done");
    expect(h.row?.body).not.toContain("Recuérdame");
    expect(h.inputs.map((i) => i.language)).toEqual([undefined, "bn"]);
  });
  it("Bangla misheard as Turkish: heard again as Bangla, shown to him, then handled like a typed message", async () => {
    const h = await voiceNote([{ text: TR, transcription_info: { language: "tr" } }, { text: BN, transcription_info: { language: "bn" } }]);
    expect(h.sent[0]).toContain(`I heard: "${BN}"`); // the message look drops the emoji
    expect(h.sent).not.toContain(DIDNT_CATCH);
    expect(h.row?.body).toContain(BN);
    expect(h.row?.body).not.toContain("Kerim");
  });
});
