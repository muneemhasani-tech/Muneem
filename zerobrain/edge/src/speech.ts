// Voice notes -> text (pure: the Whisper call is passed in). Audit finding 6: Whisper guessed the language by
// itself and Bangla voice notes came out as Turkish or Spanish, which the bot then acted on. Now only Bangla or
// English is taken: a voice note heard as another language is heard again as Bangla, and a transcript that is
// still another language, or looks like nonsense, is never acted on; he is asked to say it again or type it.

export const DIDNT_CATCH = "I didn't catch that, please say it again or type it";

export type SpeechLang = "bn" | "en";
const ACCEPTED: ReadonlySet<string> = new Set<SpeechLang>(["bn", "en"]);

/** What a Whisper model may return (Workers AI whisper-large-v3-turbo; other models may leave the language out). */
export interface WhisperOut {
  text?: unknown;
  transcription_info?: { language?: unknown; language_probability?: unknown };
}

export type Heard = { ok: true; text: string; lang: SpeechLang | null } | { ok: false; why: "empty" | "language" | "nonsense"; detail: string };

/** The Whisper input: always "transcribe" (never translate), silence skipped, and the language when it is set. */
export function whisperInput(audio: string, language?: SpeechLang) {
  return { audio, task: "transcribe", vad_filter: true, ...(language ? { language } : {}) };
}

/** "bn", "BN", "bn-BD", "bengali", "Bangla" -> "bn"; "english" -> "en"; anything else as its lower-case code. */
export function langCode(v: unknown): string | null {
  if (typeof v !== "string" || !v.trim()) return null;
  const t = v.trim().toLowerCase();
  if (t === "bengali" || t === "bangla") return "bn";
  if (t === "english") return "en";
  return t.split(/[-_]/)[0];
}

/** Letters by script: Bangla, Latin (and how many of those carry accents, like ş ğ ñ é), and any other. */
export function scriptMix(text: string) {
  let bengali = 0;
  let latin = 0;
  let accented = 0;
  let other = 0;
  for (const ch of text) {
    if (!/\p{L}/u.test(ch)) continue;
    if (/\p{Script=Bengali}/u.test(ch)) bengali++;
    else if (/\p{Script=Latin}/u.test(ch)) {
      latin++;
      if (!/[a-z]/i.test(ch)) accented++;
    } else other++;
  }
  return { bengali, latin, accented, other, letters: bengali + latin + other };
}

// what Whisper writes on silence or noise (from its training subtitles)
const HALLUCINATIONS = new Set(["you", "thank you", "thanks", "thanks for watching", "thank you for watching", "thank you very much", "bye", "subscribe", "please subscribe"]);

const WINDOW = 20;

/** Whisper's loop: one word filling over half of some 20-word stretch, or a 1 to 4 word phrase said 4 times in a
 *  row (5 for one word). Looked at locally, so a long recording that comes back to the same words is fine. */
function loops(words: string[]): boolean {
  if (words.length < 6) return false;
  for (let i = 0; i === 0 || i + 6 <= words.length; i += 5) {
    const win = words.slice(i, i + WINDOW);
    const counts = new Map<string, number>();
    for (const w of win) counts.set(w, (counts.get(w) ?? 0) + 1);
    if (Math.max(...counts.values()) / win.length > 0.5) return true;
  }
  for (let n = 1; n <= 4; n++) {
    const need = n === 1 ? 5 : 4;
    for (let i = 0; i + n * need <= words.length; i++) {
      const g = words.slice(i, i + n).join(" ");
      let k = 1;
      while (k < need && words.slice(i + k * n, i + (k + 1) * n).join(" ") === g) k++;
      if (k >= need) return true;
    }
  }
  return false;
}

/** Why a transcript is nonsense, or null when it reads like something said. */
export function nonsenseWhy(text: string): string | null {
  const mix = scriptMix(text);
  // letters with their vowel signs, and digits: "না" and "500" are answers
  const content = [...text].filter((ch) => /[\p{L}\p{M}\p{N}]/u.test(ch)).length;
  if (content < 2) return "no words";
  if (mix.letters && mix.other / mix.letters > 0.2) return "letters of another script";
  const plain = text.toLowerCase().replace(/[^\p{L}\p{M}\p{N}\s]/gu, " ").replace(/\s+/g, " ").trim();
  if (HALLUCINATIONS.has(plain) || /amara\.org|subtitles by|subscribe to (my|the|our) channel/i.test(text)) return "what Whisper writes on silence";
  if (loops(plain.split(" ").filter(Boolean))) return "the same words over and over";
  return null;
}

/** Checks one Whisper answer. `forced` is the language Whisper was told to use (it then reports that language). */
export function judgeTranscript(out: unknown, forced?: SpeechLang): Heard {
  const o = (out ?? {}) as WhisperOut;
  const text = (typeof o.text === "string" ? o.text : "").replace(/\s+/g, " ").trim();
  if (!text) return { ok: false, why: "empty", detail: "nothing heard" };
  const detected = forced ?? langCode(o.transcription_info?.language);
  if (detected && !ACCEPTED.has(detected)) return { ok: false, why: "language", detail: `heard as ${detected}` };
  const odd = nonsenseWhy(text);
  if (odd) return { ok: false, why: "nonsense", detail: odd };
  const mix = scriptMix(text);
  if (!mix.letters) return { ok: true, text, lang: detected === "bn" || detected === "en" ? detected : null }; // only numbers
  const bangla = mix.bengali / mix.letters >= 0.5;
  // English with many accented letters is Spanish or Turkish under the wrong name
  const english = mix.latin / mix.letters >= 0.8 && mix.accented <= 0.15 * mix.latin;
  if (detected === "bn") return bangla ? { ok: true, text, lang: "bn" } : { ok: false, why: "language", detail: "Bangla asked for, but not in Bangla letters" };
  if (detected === "en") return english ? { ok: true, text, lang: "en" } : { ok: false, why: "language", detail: "English asked for, but not English letters" };
  // a model that does not say the language: the letters decide
  if (bangla) return { ok: true, text, lang: "bn" };
  if (english) return { ok: true, text, lang: null };
  return { ok: false, why: "language", detail: "neither Bangla nor English letters" };
}

/** WHISPER_LANGUAGE: "bn" or "en" fixes the language; anything else (the default) is "auto". */
export function speechMode(v: string | undefined): SpeechLang | "auto" {
  const t = (v ?? "").trim().toLowerCase();
  return t === "bn" || t === "en" ? t : "auto";
}

/** Types out a voice note. Auto: Whisper picks Bangla or English; when it hears another language, the note is
 *  heard once more as Bangla (his usual language). A failed call throws (the caller keeps the note as it came). */
export async function hearVoice(
  run: (input: ReturnType<typeof whisperInput>) => Promise<unknown>,
  audio: string,
  mode: SpeechLang | "auto" = "auto",
  /** false when there is no time left for a second hearing (the first answer stands) */
  timeLeft: () => boolean = () => true,
): Promise<Heard> {
  if (mode !== "auto") return judgeTranscript(await run(whisperInput(audio, mode)), mode);
  const first = judgeTranscript(await run(whisperInput(audio)));
  if (first.ok || first.why !== "language" || !timeLeft()) return first;
  const again = judgeTranscript(await run(whisperInput(audio, "bn")), "bn");
  return again.ok ? again : first;
}
