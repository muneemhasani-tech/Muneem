// Posting by tapping (pure: no D1, no network). He sends a video (or a photo and taps "Post it"); ZeroBrain asks
// where, which words, and when, as buttons. The last tap makes the usual post cards, each with ✅ Approve: these
// buttons never publish anything themselves (the Approve gate and test mode in scheduler.ts still decide).
//
// Callback data is "t:w:" + one of:
//   p:0                   where: all of them, Facebook and Instagram, or let me pick
//   p:<mask>:<page>       tick platforms, 3 to a page (the mask is the platforms ticked so far)
//   c:<mask>              which words: his text, MRA captions written for each platform, or type new ones
//   n:<mask>:<m|a>[:1]    when ("m" = his text as it is, "a" = MRA captions written for each platform); :1 = more times
//   g:<mask>:<m|a>:<i>    make the post cards
//   r:<mask>:<n|m|a>      Instagram for a video: n = a normal Reel, m = a trial reel (non-followers first, he
//                         shares it later), a = a trial reel Instagram shares with followers if it does well
//   x                     cancel
// The photo or video itself, and his text, wait in kv ("post_draft", index.ts): callback data holds at most 64 bytes.

import type { Btn, Markup } from "./buttons";
import type { CapPlatform } from "./voice";
import type { IgTrial } from "./scheduler";

export interface Draft {
  kind: "video" | "photo";
  /** the Telegram message with the media (file ids), so /schedule can copy the file */
  message: Record<string, unknown>;
  /** designs the laptop made, already in the media store (slides in order); then `message` is empty */
  keys?: string[];
  /** his caption or typed text ("" when none) */
  text: string;
  mask: number;
  at: number;
  /** Telegram's media_group_id when he sent an album: all its photos go in one post (a carousel) */
  album?: string;
  /** he typed or said "private" or "test": each post card is stamped private (scheduler.ts test stamp 2) */
  private?: boolean;
  /** an Instagram trial reel (videos only): Meta's graduation_strategy */
  igTrial?: IgTrial | null;
}

/** Instagram takes at most 10 items in a carousel, so an album posts its first 10 photos. */
export const ALBUM_MAX = 10;

export const WIZ_PLATFORMS: Array<{ bit: number; p: CapPlatform; label: string; code: string; video: boolean }> = [
  { bit: 1, p: "facebook", label: "Facebook", code: "fb", video: false },
  { bit: 2, p: "instagram", label: "Instagram", code: "ig", video: false },
  { bit: 4, p: "threads", label: "Threads", code: "threads", video: false },
  { bit: 8, p: "youtube", label: "YouTube", code: "yt", video: true },
  { bit: 16, p: "tiktok", label: "TikTok", code: "tiktok", video: true },
];
export const WIZ_WHEN: Array<[label: string, when: string]> = [
  ["Now", "now"],
  ["Today 8 PM", "today 20:00"],
  ["Tomorrow 9 AM", "tomorrow 9:00"],
  ["Tomorrow 7 PM", "tomorrow 19:00"],
];
/** A draft older than this is forgotten: he sends the photo or video again. */
export const DRAFT_TTL_MS = 6 * 3_600_000;

export type WizResult =
  | { kind: "screen"; text: string; markup: Markup }
  | { kind: "prompt"; which: "postcaption" | "postidea" }
  | { kind: "go"; mask: number; mode: "m" | "a"; when: string; whenLabel: string }
  | { kind: "cancel" };

const W = (d: string): string => `t:w:${d}`;
const ik = (rows: Btn[][]): Markup => ({ inline_keyboard: rows.filter((r) => r.length).map((r) => r.map(([text, callback_data]) => ({ text, callback_data }))) });
const CANCEL: Btn = ["✖ Cancel", W("x")];

/** The platforms a draft can go to: YouTube and TikTok take videos only. */
export const allowed = (d: Pick<Draft, "kind">) => WIZ_PLATFORMS.filter((x) => d.kind === "video" || !x.video);
export const allMask = (d: Pick<Draft, "kind">) => allowed(d).reduce((m, x) => m | x.bit, 0);
export const picked = (mask: number) => WIZ_PLATFORMS.filter((x) => mask & x.bit);
export const pickedNames = (mask: number) => picked(mask).map((x) => x.label).join(", ");
const preview = (t: string) => (t.length > 300 ? `${t.slice(0, 300)}…` : t);

/** The private line on the screens: what "private" means on each platform picked (or on all of them). */
export function privateNote(d: Pick<Draft, "kind" | "private">, mask: number): string {
  if (!d.private) return "";
  const m = (mask & allMask(d)) || allMask(d);
  const has = (bit: number) => !!(m & bit);
  const parts: string[] = [];
  if (has(8)) parts.push("YouTube goes up private");
  if (has(16)) parts.push("TikTok goes to your TikTok inbox as a draft");
  if (has(1)) parts.push("Facebook stays unpublished (only Page admins see it)");
  const none = [has(2) ? "Instagram" : "", has(4) ? "Threads" : ""].filter(Boolean);
  const said = parts.length ? [`${parts.join(", ")}.`] : [];
  if (none.length) said.push(`${none.join(" and ")} ${none.length > 1 ? "have" : "has"} no private posts, so ${none.length > 1 ? "they are" : "it is"} not published.`);
  return `\n\n🔒 Private: ${said.join(" ")}`;
}

export const TRIAL_CODES: Record<"n" | "m" | "a", IgTrial | null> = { n: null, m: "MANUAL", a: "SS_PERFORMANCE" };
const trialOn = (d: Pick<Draft, "kind" | "igTrial">, mask: number) => d.kind === "video" && !!(mask & 2) && !!d.igTrial;
/** Which kind of Instagram post, on the screens after Where (videos with Instagram ticked only). */
export function trialNote(d: Pick<Draft, "kind" | "igTrial">, mask: number): string {
  if (!trialOn(d, mask)) return "";
  return d.igTrial === "SS_PERFORMANCE" ? "\n\nInstagram: a trial reel, shown to non-followers first; Instagram shares it with your followers if it does well." : "\n\nInstagram: a trial reel, shown to non-followers first; you share it with your followers later if you like.";
}

const REEL_LABEL: Record<"n" | "MANUAL" | "SS_PERFORMANCE", string> = {
  n: "Instagram: Reel (tap to change)",
  MANUAL: "Instagram: Trial reel, non-followers first",
  SS_PERFORMANCE: "Instagram: Trial reel, shared if it does well",
};
const REEL_NEXT: Record<"n" | "MANUAL" | "SS_PERFORMANCE", "n" | "m" | "a"> = { n: "m", MANUAL: "a", SS_PERFORMANCE: "n" };
/** The tick page that holds Instagram (where the reel button is). */
const instagramPage = (d: Pick<Draft, "kind">) => Math.max(0, Math.floor(allowed(d).findIndex((x) => x.bit === 2) / 3));

const what = (d: Draft) => {
  const n = d.keys?.length ?? 1;
  return d.kind === "video" ? "this video" : n > 1 ? `these ${n} slides (one carousel post)` : d.keys ? "this design" : d.album ? "these photos (one post with all of them)" : "this photo";
};
/** Facebook and Instagram: the pair he posts to most. */
const PAIR = 3;

/** Where it goes. 3 choices (his rule, 28 Dec): all of them, Facebook and Instagram, or pick. With a page, the
 *  ticks to pick from: 3 to a page, then Next. */
export function platformsScreen(d: Draft, mask: number, page?: number): WizResult {
  const m = mask & allMask(d);
  if (page === undefined && !m) {
    return {
      kind: "screen",
      text: `Where should ${what(d)} go?${d.kind === "photo" ? "\n\nYouTube and TikTok take videos only." : ""}${privateNote(d, m)}`,
      markup: ik([[["All of them", W(`c:${allMask(d)}`)]], [["Facebook and Instagram", W(`c:${PAIR}`)]], [["Let me pick", W("p:0:0")]], [CANCEL]]),
    };
  }
  const list = allowed(d);
  const pages = Math.ceil(list.length / 3);
  const pg = Math.min(Math.max(page ?? 0, 0), pages - 1);
  const ticks: Btn[][] = list.slice(pg * 3, pg * 3 + 3).map((x) => [[`${m & x.bit ? "✓" : "○"} ${x.label}`, W(`p:${m ^ x.bit}:${pg}`)]]);
  const back: Btn = ["‹ Back", pg > 0 ? W(`p:${m}:${pg - 1}`) : W("p:0")];
  const next: Btn | null = pg < pages - 1 ? ["Next ›", W(`p:${m}:${pg + 1}`)] : m ? ["Next ›", W(`c:${m}`)] : null;
  // a video going to Instagram: one button that cycles Reel -> trial reel -> trial reel shared if it does well
  const tr = d.igTrial ?? null;
  const reel: Btn[][] = d.kind === "video" && m & 2 ? [[[REEL_LABEL[tr ?? "n"], W(`r:${m}:${REEL_NEXT[tr ?? "n"]}`)]]] : [];
  const more = pg < pages - 1 ? `\n\nNext shows ${list.slice((pg + 1) * 3).map((x) => x.label).join(" and ")}.` : "";
  return { kind: "screen", text: `Tap to tick, then Next.${m ? `\n\nPicked: ${pickedNames(m)}` : ""}${more}${trialNote(d, m)}${privateNote(d, m)}`, markup: ik([...ticks, ...reel, next ? [back, next] : [back], [CANCEL]]) };
}

export function captionScreen(d: Draft, mask: number): WizResult {
  if (!(mask & allMask(d))) return platformsScreen(d, 0);
  const back: Btn = ["‹ Back", W(`p:${mask}:0`)];
  if (!d.text.trim()) {
    return {
      kind: "screen",
      text: `${pickedNames(mask)}\n\nWhat should the post say?${trialNote(d, mask)}${privateNote(d, mask)}`,
      markup: ik([[["Give me an idea, I write the captions", W(`c:${mask}:idea`)]], [["I'll type the caption", W(`c:${mask}:type`)]], [back, CANCEL]]),
    };
  }
  return {
    kind: "screen",
    text: `${pickedNames(mask)}\n\nYour text:\n${preview(d.text)}\n\nUse it as it is, or let me write a caption for each platform in MRA's voice from it?${trialNote(d, mask)}${privateNote(d, mask)}`,
    markup: ik([[["Use my text as it is", W(`n:${mask}:m`)]], [["Write MRA captions for each", W(`n:${mask}:a`)]], [["Type new text", W(`c:${mask}:type`)]], [back, CANCEL]]),
  };
}

/** When: Now and Tomorrow 9 AM, then More… for the other times. */
export function whenScreen(d: Draft, mask: number, mode: "m" | "a", page = 0): WizResult {
  const chip = (i: number): Btn[] => [[WIZ_WHEN[i][0], W(`g:${mask}:${mode}:${i}`)]];
  const rows: Btn[][] = page ? [chip(1), chip(3)] : [chip(0), chip(2), [["More…", W(`n:${mask}:${mode}:1`)]]];
  const how = mode === "a" ? "I write a caption for each platform in MRA's voice" : "your text as it is";
  return {
    kind: "screen",
    text: `${pickedNames(mask)}, ${how}.\n\nWhen? You still approve each post before anything goes out.${trialNote(d, mask)}${privateNote(d, mask)}`,
    markup: ik([...rows, [["‹ Back", page ? W(`n:${mask}:${mode}`) : W(`c:${mask}`)], CANCEL]]),
  };
}

/** One tap in the posting flow -> the next screen, a typing prompt, or the order to make the post cards. */
export function wizScreen(data: string, d: Draft): WizResult {
  if (data === "x") return { kind: "cancel" };
  let m = data.match(/^p:(\d+)(?::(\d))?$/);
  if (m) return platformsScreen(d, Number(m[1]), m[2] === undefined ? (Number(m[1]) ? 0 : undefined) : Number(m[2]));
  m = data.match(/^r:(\d+):[nma]$/);
  if (m) return platformsScreen(d, Number(m[1]), instagramPage(d)); // index.ts keeps the reel choice on the draft first
  m = data.match(/^c:(\d+)(?::(idea|type))?$/);
  if (m) {
    if (m[2] === "idea") return { kind: "prompt", which: "postidea" };
    if (m[2] === "type") return { kind: "prompt", which: "postcaption" };
    return captionScreen(d, Number(m[1]));
  }
  m = data.match(/^n:(\d+):([ma])(?::(1))?$/);
  if (m) return d.text.trim() ? whenScreen(d, Number(m[1]), m[2] as "m" | "a", m[3] ? 1 : 0) : captionScreen(d, Number(m[1]));
  m = data.match(/^g:(\d+):([ma]):(\d)$/);
  if (m && WIZ_WHEN[Number(m[3])] && d.text.trim()) {
    const mask = Number(m[1]) & allMask(d);
    if (!mask) return platformsScreen(d, 0);
    const [whenLabel, when] = WIZ_WHEN[Number(m[3])];
    return { kind: "go", mask, mode: m[2] as "m" | "a", when, whenLabel };
  }
  return platformsScreen(d, d.mask);
}

// ---------- typed words while a video or photo waits (30 Dec 2026) ----------
// He sent a video, never tapped, and typed "Post on private", "/code post the videoin all the connected channels",
// "Here is the video" instead. Those went to the laptop, which never has the video. While a fresh draft waits,
// words that mean posting open these same buttons instead (index.ts rewritePostWords). Nothing is posted by
// words: they only tick platforms and the private choice; every post card still waits for his ✅ Approve tap.

/** Typed words count for a draft at most this old (taps keep DRAFT_TTL_MS). */
export const POST_WORDS_TTL_MS = 30 * 60_000;

export interface PostWords {
  /** platforms he named (bits of WIZ_PLATFORMS) */
  mask: number;
  /** "all", "every channel", "everywhere" */
  all: boolean;
  /** "private", "unlisted", "test" */
  private: boolean;
  /** "trial reel" (MANUAL), "trial reel auto" (SS_PERFORMANCE); null = not said */
  trial: IgTrial | null;
}

const NAMED: Array<[RegExp, number]> = [
  [/\b(facebook|fb)\b/i, 1],
  [/\b(instagram|insta|ig)\b/i, 2],
  [/\bthreads\b/i, 4],
  [/\b(youtube|yt|shorts)\b/i, 8],
  [/\b(tiktok|tik tok)\b/i, 16],
];
// "video" as a substring too (he typed "videoin"), but not a video call
const MEDIA_RE = /video(?!\s*calls?\b)|\b(photos?|pictures?|pics?|clips?|reels?)\b/i;
// "send" and "share" are left out: "send the photo to the lawyer" is not posting
const ACT_RE = /\b(post|posting|publish|publishing|upload|uploading|finish|finished)\b/i;
const POSTING_RE = /\b(post|posting|publish|upload)\b/i;
const VERB_RE = /(^|[\s,.!])(post|publish|upload)\s+(it|this|that|these|them|now|everywhere|privately|please)\b|^(please\s+)?(post|publish|upload)(\s+it)?\s*[.!]*$/i;
const HERE_RE = /\b(here is|here's|heres|this is)\s+(the\s+|my\s+)?(video|photo|pic|picture|clip|reel)/i;
const ALL_RE = /\b(all|every)\b[\w\s]{0,30}?\b(channels?|platforms?|socials?)\b|\beverywhere\b|\b(on|to|in)\s+all\b|\ball\s+of\s+them\b/i;
const PRIVATE_RE = /\b(private|privately|unlisted|only me|self[ _-]?only|test|as a test)\b/i;
const BARE_RE = /^(ok(ay)?\s+|yes\s+|please\s+)?(finish|finished|done|go|go ahead|do it|send it|complete|private|privately|unlisted|as a test)((\s+(it|this|that|the task|this task|task|now|please|then))*)\s*[.!]*$/i;
const TRIAL_RE = /\btrial\s*reels?\b/i;
/** a message of platform names only ("facebook instagram", "fb and ig trial reel") */
const NAMES_ONLY_RE = /^(?:\s*(?:facebook|fb|instagram|insta|ig|threads|youtube|yt|shorts|tiktok|tik tok|and|&|\+|,|on|to|the|a|as|plus|trial|reels?|auto|private|unlisted|post it|post)\s*)+[.!]*$/i;
const QUESTION_RE = /\?\s*$|^(what|how|why|when|which|who|whose|where|is|are|was|were|do|does|did|should|shall)\b/i;
const ASK_RE = /^(can|could|will|would)\s+you\s+(please\s+)?(post|publish|upload|share|finish)\b/i;
const OTHER_JOB_RE = /\b(make|create|design|draw|carousel|static|edit|cut|trim)\b/i;

/** Words that mean "post the video or photo that is waiting", or null for anything else (it goes on as before). */
export function postWords(text: string): PostWords | null {
  // a voice note's transcript comes as "🎤 <words>"
  let t = text.trim().replace(/^🎤\s*/u, "");
  if (!t || t.length > 300) return null;
  const code = t.match(/^\/code(?:@\S+)?(?:\s+([\s\S]*))?$/i);
  if (code) {
    // "/code post the video ...": only when it is about posting; other /code work stays on the laptop
    t = (code[1] ?? "").trim();
    if (!/post|publish|upload|video|photo|channel|platform/i.test(t)) return null;
  } else if (t.startsWith("/")) return null;
  // a question is his own question ("what did we post?"), unless it asks for the posting ("can you post it ...?")
  if ((QUESTION_RE.test(t) && !ASK_RE.test(t)) || OTHER_JOB_RE.test(t)) return null;
  const media = MEDIA_RE.test(t);
  let mask = 0;
  for (const [re, bit] of NAMED) if (re.test(t)) mask |= bit;
  const posting = POSTING_RE.test(t);
  // "all", a platform name or "private" counts only with a posting word ("reply to all the leads" is not posting)
  const mean =
    TRIAL_RE.test(t) ||
    (NAMES_ONLY_RE.test(t) && mask > 0) ||
    BARE_RE.test(t) ||
    VERB_RE.test(t) ||
    HERE_RE.test(t) ||
    (media && ACT_RE.test(t)) ||
    ((posting || media) && (ALL_RE.test(t) || mask > 0 || PRIVATE_RE.test(t)));
  if (!mean) return null;
  const trial: IgTrial | null = TRIAL_RE.test(t) ? (/\bauto|if it does well|automatic/i.test(t) ? "SS_PERFORMANCE" : "MANUAL") : null;
  if (trial) mask |= 2; // a trial reel is on Instagram
  return { mask, all: ALL_RE.test(t), private: PRIVATE_RE.test(t), trial };
}

/** His words applied to the waiting draft: which platforms are ticked now (0 = none named yet). */
export function wordsMask(d: Pick<Draft, "kind" | "mask">, w: PostWords): number {
  if (w.all) return allMask(d);
  return (w.mask & allMask(d)) || (d.mask & allMask(d));
}

/** The screen his words lead to: where (nothing ticked yet) or the step after Next. Never a post card. */
export function wordsScreen(d: Draft, w: PostWords): WizResult {
  const mask = wordsMask(d, w);
  return mask ? captionScreen(d, mask) : platformsScreen(d, 0);
}

/** The /schedule argument for one post: when, the platforms, then the caption on the next line. */
export const scheduleArg = (when: string, codes: string[], caption: string) => `${when} ${codes.join(" ")}\n${caption.trim()}`;

/** The parts of a Telegram message the post queue needs (the file ids), nothing else. */
export function mediaMessage(msg: any): Record<string, unknown> {
  const out: Record<string, unknown> = { message_id: msg?.message_id, date: msg?.date };
  for (const k of ["photo", "video", "document"]) if (msg?.[k]) out[k] = msg[k];
  return out;
}
