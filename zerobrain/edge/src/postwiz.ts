// Posting by tapping (pure: no D1, no network). He sends a video (or a photo and taps "Post it"); ZeroBrain asks
// where, which words, and when, as buttons. The last tap makes the usual post cards, each with ✅ Approve: these
// buttons never publish anything themselves (the Approve gate and test mode in scheduler.ts still decide).
//
// Callback data is "t:w:" + one of:
//   p:<mask>              pick platforms (the mask is the platforms ticked so far)
//   c:<mask>              which words: his text, MRA captions written for each platform, or type new ones
//   n:<mask>:<m|a>        when ("m" = his text as it is, "a" = MRA captions written for each platform)
//   g:<mask>:<m|a>:<i>    make the post cards
//   x                     cancel
// The photo or video itself, and his text, wait in kv ("post_draft", index.ts): callback data holds at most 64 bytes.

import type { Btn, Markup } from "./buttons";
import type { CapPlatform } from "./voice";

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

export function platformsScreen(d: Draft, mask: number): WizResult {
  const m = mask & allMask(d);
  const ticks: Btn[] = allowed(d).map((x) => [`${m & x.bit ? "✅" : "▫️"} ${x.label}`, W(`p:${m ^ x.bit}`)]);
  const rows: Btn[][] = [];
  for (let i = 0; i < ticks.length; i += 2) rows.push(ticks.slice(i, i + 2));
  rows.push([[m === allMask(d) ? "Clear all" : "All of them", W(`p:${m === allMask(d) ? 0 : allMask(d)}`)]]);
  rows.push(m ? [["Next ›", W(`c:${m}`)], CANCEL] : [CANCEL]);
  const n = d.keys?.length ?? 1;
  const what = d.kind === "video" ? "this video" : n > 1 ? `these ${n} slides (one carousel post)` : d.keys ? "this design" : d.album ? "these photos (one post with all of them)" : "this photo";
  const note = d.kind === "photo" ? "\n\nYouTube and TikTok take videos only." : "";
  return { kind: "screen", text: `📣 Where should ${what} go? Tap to tick, then Next.${m ? `\n\nPicked: ${pickedNames(m)}` : ""}${note}`, markup: ik(rows) };
}

export function captionScreen(d: Draft, mask: number): WizResult {
  if (!(mask & allMask(d))) return platformsScreen(d, 0);
  const back: Btn = ["‹ Back", W(`p:${mask}`)];
  if (!d.text.trim()) {
    return {
      kind: "screen",
      text: `📣 ${pickedNames(mask)}\n\nWhat should the post say?`,
      markup: ik([[["✍️ Give me an idea, I write MRA captions", W(`c:${mask}:idea`)]], [["✏️ I'll type the caption", W(`c:${mask}:type`)]], [back, CANCEL]]),
    };
  }
  return {
    kind: "screen",
    text: `📣 ${pickedNames(mask)}\n\nYour text:\n${preview(d.text)}\n\nUse it as it is, or let me write a caption for each platform in MRA's voice from it?`,
    markup: ik([[["Use my text as it is", W(`n:${mask}:m`)]], [["✍️ Write MRA captions for each", W(`n:${mask}:a`)]], [["✏️ Type new text", W(`c:${mask}:type`)]], [back, CANCEL]]),
  };
}

export function whenScreen(d: Draft, mask: number, mode: "m" | "a"): WizResult {
  const chips: Btn[] = WIZ_WHEN.map(([label], i) => [label, W(`g:${mask}:${mode}:${i}`)]);
  const how = mode === "a" ? "I write a caption for each platform in MRA's voice" : "your text as it is";
  return {
    kind: "screen",
    text: `📣 ${pickedNames(mask)}, ${how}.\n\nWhen? You still approve each post before anything goes out.`,
    markup: ik([chips.slice(0, 2), chips.slice(2, 4), [["‹ Back", W(`c:${mask}`)], CANCEL]]),
  };
}

/** One tap in the posting flow -> the next screen, a typing prompt, or the order to make the post cards. */
export function wizScreen(data: string, d: Draft): WizResult {
  if (data === "x") return { kind: "cancel" };
  let m = data.match(/^p:(\d+)$/);
  if (m) return platformsScreen(d, Number(m[1]));
  m = data.match(/^c:(\d+)(?::(idea|type))?$/);
  if (m) {
    if (m[2] === "idea") return { kind: "prompt", which: "postidea" };
    if (m[2] === "type") return { kind: "prompt", which: "postcaption" };
    return captionScreen(d, Number(m[1]));
  }
  m = data.match(/^n:(\d+):([ma])$/);
  if (m) return d.text.trim() ? whenScreen(d, Number(m[1]), m[2] as "m" | "a") : captionScreen(d, Number(m[1]));
  m = data.match(/^g:(\d+):([ma]):(\d)$/);
  if (m && WIZ_WHEN[Number(m[3])] && d.text.trim()) {
    const mask = Number(m[1]) & allMask(d);
    if (!mask) return platformsScreen(d, 0);
    const [whenLabel, when] = WIZ_WHEN[Number(m[3])];
    return { kind: "go", mask, mode: m[2] as "m" | "a", when, whenLabel };
  }
  return platformsScreen(d, d.mask);
}

/** The /schedule argument for one post: when, the platforms, then the caption on the next line. */
export const scheduleArg = (when: string, codes: string[], caption: string) => `${when} ${codes.join(" ")}\n${caption.trim()}`;

/** The parts of a Telegram message the post queue needs (the file ids), nothing else. */
export function mediaMessage(msg: any): Record<string, unknown> {
  const out: Record<string, unknown> = { message_id: msg?.message_id, date: msg?.date };
  for (const k of ["photo", "video", "document"]) if (msg?.[k]) out[k] = msg[k];
  return out;
}
