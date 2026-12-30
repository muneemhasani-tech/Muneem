// The post queue (the in-house Buffer, docs/inhouse/instagram-and-scheduler.md section 3).
// He schedules from Telegram: /schedule <when> <platforms> then the caption, with a photo or video attached (kept
// in R2 when the MEDIA bucket is bound) or a public media link on its own line. The every-minute cron publishes at
// the time, one saved step per platform per tick, so a tick that dies halfway never repeats a step:
// - Instagram: item containers, then (carousel) the carousel container, status checks, media_publish.
// - Facebook Page: /feed, /photos, or /videos; several photos are uploaded unpublished, then attached to one post.
// - Threads: a container, a status check, threads_publish.
// - LinkedIn (his personal profile): the Posts API, images through initializeUpload.
// - YouTube: one video through a resumable upload session (youtube.ts); the privacy is his /queue youtube setting.
// - TikTok (tiktok.ts), once connected: the video goes to his TikTok inbox as a draft (Direct Post only when he turns
//   it on); not connected, it is like X.
// - X (no free tier) is not auto-posted: he gets the caption ready to copy.
// Nothing is published that he did not schedule himself, and every queued post shows its exact text and time.
//
// Never twice: a publish step whose answer was unclear (5xx, no answer) is checked before anything is retried
// (Instagram and Threads containers say PUBLISHED); where there is nothing to check (Facebook, LinkedIn) the post
// is marked unsure and he is told to look before tapping Retry.

import { isStopped } from "./safety";
import type { Markup } from "./buttons";
import { cmdBtn, kb } from "./buttons";
import { fmtDay, fmtTime, parseWhen } from "./extras";
import { ytCardLine, ytCheckLine, ytCheckPost, ytMissingLine, ytPrivacyCommand, ytSecrets, ytStep, type YtEnv } from "./youtube";
import { ttConfigured, ttStarted, ttDoneNote, ttKeepAlive, ttMissing, ttMode, ttSecrets, ttStep, ttStoredAccess, ttCheckLine, ttFetchVideo, TT_TITLE_MAX, type TtEnv, type TtRes } from "./tiktok";
import { Budget, FB_HOST, GRAPH_VERSION, Stop, igHost, igReady, igViaPage, call, currentToken, kvGet, kvSet, outboundPaused, refreshToken, setPaused, STILL_STOPPED, tokensOf, type CallOpts, type GraphRes, type IgEnv, type Out } from "./instagram";

const MIN = 60_000;
const DAY = 86_400_000;

export type Platform = "instagram" | "facebook" | "threads" | "linkedin" | "x" | "tiktok" | "youtube";
export const PLATFORMS: Platform[] = ["instagram", "facebook", "threads", "linkedin", "x", "tiktok", "youtube"];
/** What "all" means: the platforms ZeroBrain can publish to itself. */
/** What "all" means: the platforms posted for him. LinkedIn is left out at his request (24 Dec 2026); it still
 *  works when he names it. */
export const AUTO: Platform[] = ["instagram", "facebook", "threads"];
export const NAMES: Record<Platform, string> = { instagram: "Instagram", facebook: "Facebook", threads: "Threads", linkedin: "LinkedIn", x: "X", tiktok: "TikTok", youtube: "YouTube" };
const ALIASES: Record<string, Platform> = {
  ig: "instagram",
  insta: "instagram",
  instagram: "instagram",
  fb: "facebook",
  facebook: "facebook",
  th: "threads",
  threads: "threads",
  li: "linkedin",
  linkedin: "linkedin",
  x: "x",
  twitter: "x",
  tw: "x",
  tiktok: "tiktok",
  tt: "tiktok",
  // YouTube (youtube.ts): video only, and not part of "all" (a text or photo post would be refused there)
  yt: "youtube",
  youtube: "youtube",
};

/** Posts per 24 hours, from the platforms' docs as read for the plan (19 Dec 2026). Instagram's guide gives both
 *  50 and 100, so the lower one is used when its limit endpoint does not answer; Facebook states no limit for
 *  posts, 30 for reels; LinkedIn allows 150 requests a member a day, and a post with images takes up to 3 per
 *  image, so 50 posts keeps well inside it. */
export const DAILY_LIMIT: Record<"instagram" | "threads" | "linkedin" | "facebook_video", number> = { instagram: 50, threads: 250, linkedin: 50, facebook_video: 30 };
/** Text limits: Instagram caption 2200 characters, Threads 500. Carousels: Instagram up to 10, Threads 2 to 20. */
const CAPTION_MAX: Partial<Record<Platform, number>> = { instagram: 2200, threads: 500, linkedin: 3000, facebook: 60000 };
/** Graph calls a publishing tick may make (shared with the rest of the cron's 50 on the free plan). */
export const SCHED_TICK_CALLS = 14;
const RETRY_MIN = [1, 5, 15];

export interface SchedEnv extends IgEnv, YtEnv, TtEnv {
  FB_PAGE_ID?: string;
  FB_PAGE_TOKEN?: string;
  THREADS_USER_ID?: string;
  THREADS_TOKEN?: string;
  LINKEDIN_TOKEN?: string;
  LINKEDIN_PERSON_URN?: string;
  /** LinkedIn's API version header (YYYYMM); LinkedIn retires old versions after about a year. */
  LINKEDIN_VERSION?: string;
  /** This Worker's public address (https://...workers.dev), for media links Meta fetches. Found by itself if unset. */
  PUBLIC_URL?: string;
  MEDIA?: R2Bucket;
}

export interface SchedDeps {
  DB: D1Database;
  env: SchedEnv;
  now(): number;
  off: number;
  send(text: string, markup?: Markup): Promise<boolean>;
  /** Download a file he sent in Telegram (never handing the bot-token URL to anyone). */
  tgFile(f: { id: string; name: string; mime: string; size: number }, max: number): Promise<Uint8Array>;
  /** This Worker's public origin, for /m/<key> media links; null when unknown. */
  origin(): Promise<string | null>;
  /** Files already stored in this request, by Telegram file id: an album posted to several platforms is
   *  downloaded once (the free plan allows 50 outgoing requests per request). */
  stored?: Map<string, { r2_key: string; kind: MediaKind; mime: string }>;
}

// ---------- setup lines: one per missing secret ----------

const NEEDS: Partial<Record<Platform, Array<[keyof SchedEnv, string]>>> = {
  instagram: [
    ["IG_ACCESS_TOKEN", "the long-lived token from your Meta app, Instagram API with Instagram Login"],
    ["IG_USER_ID", "your Instagram account's id, shown next to the token"],
  ],
  facebook: [
    ["FB_PAGE_ID", "your Page's id, from the Page's About section"],
    ["FB_PAGE_TOKEN", "a Page token with pages_manage_posts, from Graph API Explorer: a long-lived user token, then /me/accounts"],
  ],
  threads: [
    ["THREADS_USER_ID", "your Threads user id, from GET graph.threads.com/v1.0/me"],
    ["THREADS_TOKEN", "the long-lived Threads token from your Meta app"],
  ],
  linkedin: [
    ["LINKEDIN_TOKEN", "an OAuth token with w_member_social from your LinkedIn app (Share on LinkedIn); it lasts 60 days"],
    ["LINKEDIN_PERSON_URN", "urn:li:person:<your id>, the sub from LinkedIn's /v2/userinfo"],
  ],
};
/** One line saying which secret is missing and how to set it, or null when the platform is ready. */
export function missingLine(p: Platform, env: SchedEnv): string | null {
  if (p === "instagram" && igReady(env)) return null; // its own key, or the Facebook Page key
  if (p === "youtube") return ytMissingLine(env);
  if (p === "tiktok") return ttStarted(env) ? ttMissing(env) : null; // unconnected TikTok is posted by hand
  const miss = (NEEDS[p] ?? []).filter(([k]) => !String(env[k] ?? "").trim());
  if (!miss.length) return null;
  return `${NAMES[p]} needs ${miss.map(([k]) => k).join(" and ")}: in zerobrain/edge run npx wrangler secret put ${miss[0][0]} -c wrangler.live.toml (${miss[0][1]})${miss.length > 1 ? `, and the same for ${miss[1][0]} (${miss[1][1]})` : ""}.`;
}
export const R2_SETUP =
  "Photos and videos sent here need a place to keep them: the MEDIA_KV store (free) or an R2 bucket, bound in zerobrain/edge/wrangler.live.toml and deployed. Or put a public image or video link on its own line instead.";

// ---------- reading /schedule (pure) ----------

export type MediaKind = "image" | "video";
export interface Parsed {
  due: number;
  platforms: Platform[];
  caption: string;
  urls: string[];
  /** he wrote "all": unconnected platforms are dropped instead of refused */
  all?: true;
}
export const SCHEDULE_USAGE =
  "Usage: /schedule <when> <platforms> then the caption.\nExamples:\n/schedule tomorrow 9am ig fb New listing in Bashundhara\n/schedule fri 18:30 all\nYour caption here\n/schedule in 2h threads li Short text post\nSend a photo or video with this as its caption, or put a public media link on its own line. Platforms: ig, fb, threads, li, tiktok, yt (one video), all.";

export const urlKind = (u: string): MediaKind => (/\.(mp4|mov|m4v)(\?|#|$)/i.test(u) ? "video" : "image");
const isMediaUrl = (s: string) => /^https:\/\/\S+$/i.test(s);

/** "<when> <platforms> <caption>", where caption may start on the next line. Media links are lines that are
 *  only a https link (or "media: link, link"); they come out of the caption. */
export function parseSchedule(arg: string, now: number, off: number): Parsed | { error: string } {
  const a = arg.trim();
  if (!a) return { error: SCHEDULE_USAGE };
  let due: number;
  let rest: string;
  const nowWord = a.match(/^now\b\s*/i);
  if (nowWord) {
    due = now;
    rest = a.slice(nowWord[0].length);
  } else {
    if (/^every\b/i.test(a)) return { error: "Posts go out once. Schedule each one with its own time." };
    // parseWhen needs words after the time; a lone time with media is fine, so a placeholder keeps it happy
    const w = parseWhen(`${a} \u0001`, now, off);
    if ("error" in w) return { error: w.error.startsWith("Usage") ? SCHEDULE_USAGE : w.error.replace(/remind/g, "schedule") };
    due = w.due;
    rest = w.rest.replace(/\s*\u0001$/, "");
  }
  const platforms: Platform[] = [];
  let all = false;
  for (;;) {
    const m = rest.match(/^[\s,+&]*(?:and\s+)?([a-z]+)(?=[\s,+&:]|$)/i);
    const word = m?.[1].toLowerCase();
    if (!m || !word || (word !== "all" && !ALIASES[word])) break;
    if (word === "all") all = true;
    for (const p of word === "all" ? AUTO : [ALIASES[word]]) if (!platforms.includes(p)) platforms.push(p);
    rest = rest.slice(m[0].length);
  }
  if (!platforms.length) return { error: `Which platforms? Put them after the time, like: /schedule tomorrow 9am ig fb <caption>.\n${SCHEDULE_USAGE.split("\n").pop()}` };
  rest = rest.replace(/^\s*[:\-]\s*/, "");
  const urls: string[] = [];
  const lines: string[] = [];
  for (const line of rest.split("\n")) {
    const t = line.trim();
    const media = t.match(/^media\s*:\s*(.+)$/i);
    if (media) urls.push(...media[1].split(/[\s,]+/).filter(isMediaUrl));
    // a lone link to a photo or video file is media; a lone link to a page stays in the caption
    else if (isMediaUrl(t) && /\.(jpe?g|png|webp|mp4|mov|m4v)(\?|#|$)/i.test(t)) urls.push(t);
    else lines.push(line);
  }
  return { due, platforms, caption: lines.join("\n").trim(), urls, ...(all ? { all: true as const } : {}) };
}

export type PostKind = "text" | "image" | "carousel" | "video";
export function postKind(media: Array<{ kind: MediaKind }>): PostKind {
  if (!media.length) return "text";
  if (media.length === 1) return media[0].kind === "video" ? "video" : "image";
  return "carousel";
}
/** X, TikTok before it is connected, and LinkedIn videos (not built yet) are sent to him ready to copy at the time. */
export function isManual(p: Platform, kind: PostKind, env: SchedEnv = {}): boolean {
  return p === "x" || (p === "tiktok" && !ttStarted(env)) || (p === "linkedin" && (kind === "video" || kind === "carousel"));
}

/** Threads counts an emoji as its UTF-8 bytes toward the 500 (its docs: "the number of UTF-8 bytes"), every other
 *  character as one. Emoji parts (joiners, skin tones, flag letters, the emoji style mark) are counted the same way,
 *  so a caption is never let through that Threads would refuse. */
const EMOJI_PART = /[\p{Extended_Pictographic}\p{Emoji_Modifier}\p{Regional_Indicator}\u200d\ufe0f\u20e3]/u;
export function threadsLength(s: string): number {
  let n = 0;
  for (const ch of s) n += EMOJI_PART.test(ch) ? new TextEncoder().encode(ch).length : 1;
  return n;
}
/** Threads refuses a post with more than 5 different links (since 22 Dec 2025, at container creation). */
export const THREADS_MAX_LINKS = 5;
function threadsTextErrors(caption: string): string[] {
  const errs: string[] = [];
  const max = CAPTION_MAX.threads!;
  const n = threadsLength(caption);
  if (n > max) errs.push(`Threads takes at most ${max} characters; this caption has ${n}${n !== [...caption].length ? " (Threads counts each emoji as 4 or more)" : ""}.`);
  const links = new Set((caption.match(/\b(?:https?:\/\/|www\.)[^\s]+/gi) ?? []).map((u) => u.toLowerCase().replace(/[.,!?)]+$/, "")));
  if (links.size > THREADS_MAX_LINKS) errs.push(`Threads takes at most ${THREADS_MAX_LINKS} links in a post; this caption has ${links.size}.`);
  return errs;
}

/** What each platform refuses, checked before anything is queued, so a post never fails at 9 AM for a reason
 *  that was knowable at 1 AM. */
export function checkPost(platforms: Platform[], caption: string, media: Array<{ kind: MediaKind }>, env: SchedEnv): string[] {
  const kind = postKind(media);
  const errs: string[] = [];
  if (!caption && !media.length) errs.push("There is nothing to post: add a caption, a photo or a video.");
  for (const p of platforms) {
    const max = CAPTION_MAX[p];
    if (p === "threads") errs.push(...threadsTextErrors(caption));
    else if (max && [...caption].length > max) errs.push(`${NAMES[p]} takes at most ${max} characters; this caption has ${[...caption].length}.`);
    if (p === "instagram" && kind === "text") errs.push("Instagram needs a photo or a video.");
    if (p === "instagram" && media.length > 10) errs.push("Instagram carousels take at most 10 items.");
    if (p === "threads" && media.length > 20) errs.push("Threads carousels take at most 20 items.");
    if (p === "facebook" && kind === "carousel" && media.some((m) => m.kind === "video")) errs.push("Facebook gets either photos or one video in a post, not both.");
    if (p === "tiktok" && kind !== "video") errs.push("TikTok needs a video.");
    if (p === "youtube") errs.push(...ytCheckPost(caption, media));
    if (p === "tiktok" && !isManual(p, kind, env) && ttMode(env) === "direct" && caption.length > TT_TITLE_MAX) errs.push(`TikTok takes at most ${TT_TITLE_MAX} characters; this caption has ${caption.length}.`);
    if (!isManual(p, kind, env)) {
      const miss = missingLine(p, env);
      if (miss) errs.push(miss);
    }
  }
  return [...new Set(errs)];
}

// ---------- tables ----------

const ready = new WeakSet<object>();
export async function schedSchema(DB: D1Database) {
  if (ready.has(DB)) return;
  await DB.batch([
    DB.prepare("CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL)"),
    DB.prepare(
      "CREATE TABLE IF NOT EXISTS sched_posts (id INTEGER PRIMARY KEY AUTOINCREMENT, due_at INTEGER NOT NULL, platforms TEXT NOT NULL, caption TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'queued', media_group TEXT, created_at INTEGER NOT NULL, reported INTEGER NOT NULL DEFAULT 0, done_at INTEGER)",
    ),
    DB.prepare("CREATE INDEX IF NOT EXISTS sched_due ON sched_posts(state, due_at)"),
    DB.prepare("CREATE TABLE IF NOT EXISTS sched_media (id INTEGER PRIMARY KEY AUTOINCREMENT, post_id INTEGER NOT NULL, url TEXT, r2_key TEXT, kind TEXT NOT NULL, mime TEXT NOT NULL DEFAULT '')"),
    DB.prepare(
      "CREATE TABLE IF NOT EXISTS sched_results (post_id INTEGER NOT NULL, platform TEXT NOT NULL, step TEXT NOT NULL DEFAULT 'start', container_id TEXT, children TEXT, ext_id TEXT, permalink TEXT, attempts INTEGER NOT NULL DEFAULT 0, next_at INTEGER, err TEXT, done_at INTEGER, PRIMARY KEY (post_id, platform))",
    ),
  ]);
  // Guardrail columns (added 24 Dec 2026): a post goes out only after his ✅ Approve tap sets approved_at.
  // test INTEGER (25 Dec 2026): set at his Approve tap while /queue test is on; such a post never goes public.
  for (const col of ["approved_at INTEGER", "nudged INTEGER NOT NULL DEFAULT 0", "test INTEGER NOT NULL DEFAULT 0", "ig_trial TEXT"]) {
    try {
      await DB.prepare(`ALTER TABLE sched_posts ADD COLUMN ${col}`).run();
    } catch {
      /* already there */
    }
  }
  // anything queued before the guardrail existed waits for his OK like a new post
  await DB.prepare("UPDATE sched_posts SET state = 'review' WHERE state = 'queued' AND approved_at IS NULL").run();
  ready.add(DB);
}

interface Post {
  id: number;
  due_at: number;
  platforms: string;
  caption: string;
  state: string;
  media_group: string | null;
  created_at: number;
  reported: number;
  approved_at: number | null;
  nudged: number;
  /** 1 when he approved it in test mode: nothing of it may become public, even on a retry. */
  test?: number;
  /** Instagram trial reel (30 Dec 2026): Meta's graduation_strategy, MANUAL or SS_PERFORMANCE; null = a normal reel */
  ig_trial?: string | null;
}
interface MediaRow {
  id: number;
  post_id: number;
  url: string | null;
  r2_key: string | null;
  kind: MediaKind;
  mime: string;
}
type Step = "start" | "kids" | "wait" | "verify" | "done" | "failed" | "unsure" | "manual";
const TERMINAL: Step[] = ["done", "failed", "unsure", "manual"];
interface Res {
  post_id: number;
  platform: Platform;
  step: Step;
  container_id: string | null;
  children: string | null;
  ext_id: string | null;
  permalink: string | null;
  attempts: number;
  next_at: number | null;
  err: string | null;
}

const platformsOf = (p: Post) => p.platforms.split(",").filter((x): x is Platform => (PLATFORMS as string[]).includes(x));
const mediaOfPost = async (DB: D1Database, id: number) => (await DB.prepare("SELECT * FROM sched_media WHERE post_id = ? ORDER BY id").bind(id).all<MediaRow>()).results;
const exactWhen = (ms: number, off: number) => `${fmtDay(ms, off)} ${fmtTime(ms, off)}`;

// ---------- media he sends in Telegram ----------

/** The photo (largest size that fits), video, or image or video file in his message. */
export function telegramMedia(update: any): { id: string; name: string; mime: string; size: number; kind: MediaKind } | null {
  const m = update?.message ?? update?.edited_message;
  if (!m) return null;
  if (Array.isArray(m.photo) && m.photo.length) {
    const fits = m.photo.filter((p: any) => !p.file_size || p.file_size <= 8_000_000);
    const p = (fits.length ? fits : m.photo).at(-1);
    return { id: String(p.file_id), name: "photo.jpg", mime: "image/jpeg", size: Number(p.file_size || 0), kind: "image" };
  }
  const v = m.video ?? (typeof m.document?.mime_type === "string" && /^(image|video)\//.test(m.document.mime_type) ? m.document : null);
  if (!v?.file_id) return null;
  const mime = String(v.mime_type || "video/mp4");
  return { id: String(v.file_id), name: String(v.file_name || "video.mp4").slice(0, 80), mime, size: Number(v.file_size || 0), kind: mime.startsWith("image/") ? "image" : "video" };
}
/** The Bot API serves files up to 20 MB. */
const MAX_MEDIA_BYTES = 19_000_000;
export function randomKey(): string {
  const b = crypto.getRandomValues(new Uint8Array(24));
  let s = "";
  for (const x of b) s += String.fromCharCode(x);
  return btoa(s).replace(/\+/g, "-").replace(/\//g, "_");
}
/** Copied from Telegram to R2 server-side: the Telegram file link holds the bot token and never leaves the Worker. */
async function storeTelegramMedia(d: SchedDeps, tm: NonNullable<ReturnType<typeof telegramMedia>>): Promise<{ r2_key: string; kind: MediaKind; mime: string }> {
  const had = d.stored?.get(tm.id);
  if (had) return had;
  const out = await storeTelegramMediaOnce(d, tm);
  d.stored?.set(tm.id, out);
  return out;
}
async function storeTelegramMediaOnce(d: SchedDeps, tm: NonNullable<ReturnType<typeof telegramMedia>>): Promise<{ r2_key: string; kind: MediaKind; mime: string }> {
  const bytes = await d.tgFile(tm, MAX_MEDIA_BYTES);
  const key = randomKey();
  await d.env.MEDIA!.put(`sched/${key}`, bytes, { httpMetadata: { contentType: tm.mime } });
  return { r2_key: key, kind: tm.kind, mime: tm.mime };
}

/** /m/<key>: the public media link Meta fetches at publish time. Random 32-character keys; gone 2 days after. */
export async function serveMedia(env: SchedEnv, key: string): Promise<Response> {
  if (!env.MEDIA || !/^[A-Za-z0-9_-]{32}$/.test(key)) return new Response("not found", { status: 404 });
  const obj = await env.MEDIA.get(`sched/${key}`);
  if (!obj) return new Response("not found", { status: 404 });
  return new Response(obj.body, { headers: { "content-type": obj.httpMetadata?.contentType || "application/octet-stream", "cache-control": "public, max-age=3600" } });
}

// ---------- /schedule and /queue ----------

const queueButtons = (id: number) => kb([[cmdBtn("▶️ Post now", `/queue now ${id}`), cmdBtn("🕓 Move", `/queue move ${id}`), cmdBtn("🗑 Delete", `/queue del ${id}`)]]);
const reviewButtons = (id: number) => kb([[cmdBtn("✅ Approve", `/queue ok ${id}`), cmdBtn("🕓 Move", `/queue move ${id}`), cmdBtn("🗑 Delete", `/queue del ${id}`)]]);
export const NEEDS_OK = "Nothing goes out until you tap ✅ Approve.";

// ----- test mode (25 Dec 2026): try every platform without anything going public -----
// While it is on, each post he approves is stamped as a test, and a test post is private everywhere:
// Facebook unpublished (only Page admins see it), Instagram and Threads processed but never published (neither has
// private posts), YouTube private, TikTok a draft in his inbox, LinkedIn skipped. The stamp stays on the post, so
// turning test mode off later never makes an approved test post public.
const TEST_KEY = "post_test_mode";
export async function testModeOn(DB: D1Database): Promise<boolean> {
  return (await kvGet(DB, TEST_KEY)) === "1";
}
/** A post he asked for as private (30 Dec 2026: "Post on private"): stamped test = 2 when its card is made, so it
 *  is as private as a test post everywhere and his Approve tap keeps it that way, test mode on or off. */
export const PRIVATE_STAMP = 2;
export const PRIVATE_LINE = "🔒 Private post: nothing of it goes public. YouTube private, TikTok a draft in your inbox, Facebook unpublished. Instagram and Threads have no private posts, so they are not published.";
export type IgTrial = "MANUAL" | "SS_PERFORMANCE";
export interface PostOpts {
  private?: boolean;
  /** an Instagram trial reel: shown to non-followers first (video posts only) */
  igTrial?: IgTrial | null;
}
/** The card line for a trial reel, so his Approve tap covers it. */
export const trialLine = (t: string | null | undefined) =>
  t === "SS_PERFORMANCE"
    ? "Instagram: a trial reel, shown to non-followers first. Instagram shares it with your followers by itself if it does well."
    : t === "MANUAL"
      ? "Instagram: a trial reel, shown to non-followers first. You share it with your followers yourself in Instagram if you like how it does."
      : "";
export const TEST_LINE = "🧪 Test mode is on: when you approve, nothing goes public. Facebook stays unpublished, Instagram and Threads stop just before publishing, YouTube is private and TikTok is a draft.";
async function testLine(DB: D1Database, p?: Post): Promise<string> {
  if (p?.test === PRIVATE_STAMP) return `\n${PRIVATE_LINE}`;
  if (p?.test) return "\n🧪 This is a test post: nothing of it goes public.";
  return p?.approved_at == null && (await testModeOn(DB)) ? `\n${TEST_LINE}` : "";
}
const buttonsFor = (p: Post) => (p.state === "review" ? reviewButtons(p.id) : p.state === "queued" ? queueButtons(p.id) : undefined);
async function paused(DB: D1Database): Promise<boolean> {
  return outboundPaused(DB);
}

function postText(p: Post, media: MediaRow[], off: number, env: SchedEnv = {}): string {
  const plats = platformsOf(p);
  const kind = postKind(media);
  const manual = plats.filter((x) => isManual(x, kind, env));
  const tt = plats.includes("tiktok") && !manual.includes("tiktok")
    ? ttMode(env) === "direct"
      ? "TikTok: posted straight to your account (until TikTok audits the app, only you can see it)."
      : "TikTok: the video goes to your TikTok inbox as a draft; I send you the caption, and you tap Post in TikTok."
    : "";
  const what = media.length ? `${media.length} ${media.length === 1 ? (media[0].kind === "video" ? "video" : "photo") : "items"}` : "text only";
  return [
    `🗓 #${p.id} ${exactWhen(p.due_at, off)} (your time) on ${plats.map((x) => NAMES[x]).join(", ")}. ${what}.`,
    manual.length ? `${manual.map((x) => NAMES[x]).join(" and ")}: I send you the caption to post yourself at that time.` : "",
    tt,
    plats.includes("instagram") && kind === "video" ? trialLine(p.ig_trial) : "",
    "Text, exactly as it will go:",
    p.caption || "(no caption)",
  ]
    .filter(Boolean)
    .join("\n");
}

/** YouTube's title and privacy under a post's text, so the Approve tap covers them. */
async function ytLine(DB: D1Database, p: Post): Promise<string> {
  return platformsOf(p).includes("youtube") ? `\n${await ytCardLine(DB, p.caption)}` : "";
}

/** `more`: the other photos of an album he sent before tapping (the posting buttons); they join this post. */
export async function scheduleCommand(d: SchedDeps, arg: string, update: any, edited = false, more: any[] = [], opts: PostOpts = {}): Promise<Out> {
  await schedSchema(d.DB);
  if (edited) return { text: "Edits don't change the queue. Use /queue to move or delete a post, then schedule it again." };
  const p = parseSchedule(arg, d.now(), d.off);
  if ("error" in p) return { text: p.error };
  let skipped = "";
  if (p.all) {
    const off = p.platforms.filter((x) => AUTO.includes(x) && missingLine(x, d.env));
    p.platforms = p.platforms.filter((x) => !off.includes(x));
    if (!p.platforms.length) return { text: "Not queued: none of your platforms is connected yet. /queue check shows what is." };
    if (off.length) skipped = `\n(Not connected, so left out: ${off.map((x) => NAMES[x]).join(", ")}.)`;
  }
  const tm = telegramMedia(update);
  const extra = more.map((u) => telegramMedia(u)).filter((x): x is NonNullable<typeof x> => !!x);
  const media: Array<{ url?: string; r2_key?: string; kind: MediaKind; mime: string }> = p.urls.map((u) => ({ url: u, kind: urlKind(u), mime: "" }));
  if (tm) media.unshift({ kind: tm.kind, mime: tm.mime }, ...extra.map((x) => ({ kind: x.kind, mime: x.mime })));
  const errs = checkPost(p.platforms, p.caption, media, d.env);
  if (tm && !d.env.MEDIA) errs.push(R2_SETUP);
  if (tm && !(await d.origin())) errs.push("I don't know this Worker's public address yet: set the PUBLIC_URL var in zerobrain/edge/wrangler.live.toml to your workers.dev address.");
  if (p.due < d.now() - MIN) errs.push("That time has already passed.");
  if (errs.length) return { text: `Not queued:\n${errs.join("\n")}` };
  if (tm) {
    try {
      Object.assign(media[0], await storeTelegramMedia(d, tm));
      for (let i = 0; i < extra.length; i++) Object.assign(media[i + 1], await storeTelegramMedia(d, extra[i]));
    } catch (e) {
      return { text: `Not queued: I couldn't keep your file (${String((e as Error)?.message ?? e).slice(0, 120)}).` };
    }
  }
  const group = update?.message?.media_group_id ? String(update.message.media_group_id) : null;
  // a trial reel is for one video on Instagram only; anything else is a normal post
  const trial = opts.igTrial && media.length === 1 && media[0].kind === "video" && p.platforms.includes("instagram") ? opts.igTrial : null;
  const row = await d.DB.prepare("INSERT INTO sched_posts (due_at, platforms, caption, media_group, created_at, state, test, ig_trial) VALUES (?, ?, ?, ?, ?, 'review', ?, ?) RETURNING *").bind(Math.max(p.due, d.now()), p.platforms.join(","), p.caption, group, d.now(), opts.private ? PRIVATE_STAMP : 0, trial).first<Post>();
  for (const m of media) await d.DB.prepare("INSERT INTO sched_media (post_id, url, r2_key, kind, mime) VALUES (?, ?, ?, ?, ?)").bind(row!.id, m.url ?? null, m.r2_key ?? null, m.kind, m.mime).run();
  const text = `${postText(row!, await mediaOfPost(d.DB, row!.id), d.off, d.env)}${await ytLine(d.DB, row!)}${await testLine(d.DB, row!)}${group ? "\nMore photos from this album are added to it." : ""}${skipped}\n\n${NEEDS_OK}`;
  return { text, markup: reviewButtons(row!.id) };
}

/** A post whose photos are already in the media store (designs the laptop made, 28 Dec 2026): the same checks and
 *  the same review card as /schedule, so nothing goes out before his ✅ Approve tap. `keys` are store keys, in order. */
export async function scheduleStored(d: SchedDeps, arg: string, keys: string[], opts: PostOpts = {}): Promise<Out> {
  await schedSchema(d.DB);
  const p = parseSchedule(arg, d.now(), d.off);
  if ("error" in p) return { text: p.error };
  if (!keys.length || keys.length > 10 || !keys.every((k) => /^[A-Za-z0-9_-]{32}$/.test(k))) return { text: "Not queued: the designs are missing. Make them again." };
  const media = keys.map((k) => ({ r2_key: k, kind: "photo" as MediaKind, mime: "image/jpeg" }));
  const errs = checkPost(p.platforms, p.caption, media, d.env);
  if (!d.env.MEDIA) errs.push(R2_SETUP);
  if (!(await d.origin())) errs.push("I don't know this Worker's public address yet: set the PUBLIC_URL var in zerobrain/edge/wrangler.live.toml to your workers.dev address.");
  if (p.due < d.now() - MIN) errs.push("That time has already passed.");
  for (const k of keys) if (d.env.MEDIA && !(await d.env.MEDIA.get(`sched/${k}`))) errs.push("A design is no longer stored (they are kept 14 days). Make it again.");
  if (errs.length) return { text: `Not queued:\n${[...new Set(errs)].join("\n")}` };
  const row = await d.DB.prepare("INSERT INTO sched_posts (due_at, platforms, caption, media_group, created_at, state, test) VALUES (?, ?, ?, NULL, ?, 'review', ?) RETURNING *").bind(Math.max(p.due, d.now()), p.platforms.join(","), p.caption, d.now(), opts.private ? PRIVATE_STAMP : 0).first<Post>();
  for (const m of media) await d.DB.prepare("INSERT INTO sched_media (post_id, url, r2_key, kind, mime) VALUES (?, NULL, ?, ?, ?)").bind(row!.id, m.r2_key, m.kind, m.mime).run();
  const text = `${postText(row!, await mediaOfPost(d.DB, row!.id), d.off, d.env)}${await testLine(d.DB, row!)}\n\n${NEEDS_OK}`;
  return { text, markup: reviewButtons(row!.id) };
}

/** Keeps a design the laptop made, for scheduleStored. Returns its store key. JPEG only (Instagram takes nothing else). */
export async function storeDesign(env: SchedEnv, bytes: Uint8Array): Promise<string> {
  if (!env.MEDIA) throw new Error("no media store");
  if (bytes.byteLength < 4 || bytes[0] !== 0xff || bytes[1] !== 0xd8) throw new Error("not a JPEG");
  if (bytes.byteLength > 8_000_000) throw new Error("over 8 MB (the Instagram and Threads limit)");
  const key = randomKey();
  await env.MEDIA.put(`sched/${key}`, bytes, { httpMetadata: { contentType: "image/jpeg" } });
  return key;
}

/** The other photos of an album he sent with /schedule on the first one. "wait" = a post was just scheduled but
 *  this part arrived first: leave it for the retry a minute later. null = not part of a scheduled album. */
export async function albumPart(d: SchedDeps, update: any): Promise<Out | "wait" | null> {
  const m = update?.message;
  const group = m?.media_group_id ? String(m.media_group_id) : null;
  if (!group || (m.caption ?? "").trim()) return null;
  await schedSchema(d.DB);
  const post = await d.DB.prepare("SELECT * FROM sched_posts WHERE media_group = ? AND state IN ('review','queued')").bind(group).first<Post>();
  if (post && post.state !== "review") return { text: `Post #${post.id} is already approved, so I didn't add this photo. To change it, delete it and schedule it again.` };
  if (!post) {
    // only worth waiting for while he is in the middle of scheduling an album; other photos are answered at once
    const sentAt = Number(m.date ?? 0) * 1000;
    const recent = await d.DB.prepare("SELECT 1 AS x FROM sched_posts WHERE media_group IS NOT NULL AND created_at > ?").bind(d.now() - 2 * MIN).first();
    return recent && d.now() - sentAt < 2 * MIN ? "wait" : null;
  }
  const tm = telegramMedia(update);
  if (!tm || !d.env.MEDIA) return null;
  const media = await mediaOfPost(d.DB, post.id);
  const errs = checkPost(platformsOf(post), post.caption, [...media, { kind: tm.kind }], d.env);
  if (errs.length) return { text: `Not added to post #${post.id}: ${errs[0]}` };
  const s = await storeTelegramMedia(d, tm);
  await d.DB.prepare("INSERT INTO sched_media (post_id, url, r2_key, kind, mime) VALUES (?, NULL, ?, ?, ?)").bind(post.id, s.r2_key, s.kind, s.mime).run();
  return { text: `📎 Added to post #${post.id} (${media.length + 1} items now).`, markup: kb([[cmdBtn("👀 Show post", `/queue ${post.id}`)]]) };
}

export async function queueCommand(d: SchedDeps, arg: string): Promise<Out> {
  await schedSchema(d.DB);
  const word = arg.trim().toLowerCase();
  if (word === "check") return { text: await postingCheck(d) };
  const yt = arg.trim().match(/^(?:yt|youtube)\b\s*(.*)$/i);
  if (yt) return { text: await ytPrivacyCommand(d.DB, yt[1]) };
  const tm = word.match(/^test\s*(on|off)?$/);
  if (tm) {
    if (tm[1]) await kvSet(d.DB, TEST_KEY, tm[1] === "on" ? "1" : "0");
    const on = await testModeOn(d.DB);
    return {
      text: on
        ? `${TEST_LINE}\nPosts you already approved keep their setting. Tap Post for real to post publicly again.`
        : "Test mode is off: approved posts go out for real.",
      markup: on ? kb([[["Post for real", "t:j:test_off"]]]) : kb([[cmdBtn("🧪 Turn test mode on", "/queue test on")]]), // Post for real asks "sure?" first
    };
  }
  if (word === "pause" || word === "stop") {
    await setPaused(d.DB, true);
    return { text: "⏸ Everything is paused: no posts (even approved ones) and no replies go out until you tap Resume.", markup: kb([[cmdBtn("▶️ Resume", "/queue resume")]]) };
  }
  if (word === "resume" || word === "start") {
    await setPaused(d.DB, false);
    return { text: `▶️ Sending is on again: approved posts go out at their times, and replies follow each channel's setting.${(await isStopped(d.DB)) ? STILL_STOPPED : ""}` };
  }
  const m = arg.trim().match(/^(now|move|del|delete|cancel|retry|reel|ok|approve|yes)?\s*#?(\d+)?\s*([\s\S]*)$/i);
  const op = (m?.[1] ?? "").toLowerCase();
  const id = m?.[2] ? Number(m[2]) : null;
  const rest = (m?.[3] ?? "").trim();
  if (!op && id === null) return queueList(d);
  if (id === null) return { text: "Which post? /queue lists them with their numbers." };
  const post = await d.DB.prepare("SELECT * FROM sched_posts WHERE id = ?").bind(id).first<Post>();
  if (!post) return { text: `No post #${id}.` };
  switch (op) {
    case "": {
      const media = await mediaOfPost(d.DB, id);
      return { text: `${postText(post, media, d.off, d.env)}${await ytLine(d.DB, post)}${await testLine(d.DB, post)}${post.state === "review" ? `\n\n${NEEDS_OK}` : ""}`, markup: buttonsFor(post) };
    }
    case "ok":
    case "approve":
    case "yes": {
      if (post.state !== "review") return { text: post.state === "queued" ? `Post #${id} is already approved.` : `Post #${id} can't be approved now (it is ${post.state}).` };
      const late = post.due_at < d.now();
      const test = (await testModeOn(d.DB)) ? 1 : 0;
      // a post made private keeps its stamp (MAX): turning test mode off never makes it public
      const r = await d.DB.prepare("UPDATE sched_posts SET state = 'queued', approved_at = ?, due_at = MAX(due_at, ?), test = MAX(COALESCE(test, 0), ?) WHERE id = ? AND state = 'review' RETURNING *").bind(d.now(), d.now(), test, id).first<Post>();
      if (!r) return { text: `Post #${id} can't be approved now.` };
      const when = late ? "within a minute (its time had passed)" : `${exactWhen(r.due_at, d.off)} (your time)`;
      const stop = (await paused(d.DB)) ? "\n⏸ Everything is paused, so it waits until you tap Start again (Social > All platforms)." : "";
      const t = r.test === PRIVATE_STAMP ? `\n${PRIVATE_LINE}` : r.test ? "\n🧪 As a test: nothing goes public (Facebook unpublished, Instagram and Threads stop before publishing, YouTube private, TikTok a draft)." : "";
      return { text: `✅ Approved. Post #${id} goes out ${when} on ${platformsOf(r).map((x) => NAMES[x]).join(", ")}.${t}${stop}`, markup: queueButtons(id) };
    }
    case "now": {
      if (post.state === "review") return { text: `Post #${id} needs your OK first. Tap ✅ Approve to send it.`, markup: reviewButtons(id) };
      const r = await d.DB.prepare("UPDATE sched_posts SET due_at = ? WHERE id = ? AND state = 'queued' RETURNING id").bind(d.now(), id).first();
      return { text: r ? `▶️ Post #${id} goes out within a minute. I'll send you the links.` : `Post #${id} is not waiting (it is ${post.state}).` };
    }
    case "move": {
      if (post.state !== "queued" && post.state !== "review") return { text: `Post #${id} is not waiting (it is ${post.state}).` };
      if (!rest)
        return {
          text: `🕓 When should #${id} go out instead? It is set for ${exactWhen(post.due_at, d.off)}. Tap one.`,
          markup: kb([[cmdBtn("+1 hour", `/queue move ${id} in 1h`), cmdBtn("Tonight 20:00", `/queue move ${id} tonight 20:00`), cmdBtn("Tomorrow 09:00", `/queue move ${id} tomorrow 9:00`)]]),
        };
      const w = parseWhen(`${rest} \u0001`, d.now(), d.off);
      if ("error" in w || w.rest.replace(/\s*\u0001$/, "").trim() || w.repeat) return { text: `I couldn't read that time. Try: /queue move ${id} tomorrow 9am` };
      await d.DB.prepare("UPDATE sched_posts SET due_at = ?, nudged = 0 WHERE id = ? AND state IN ('queued','review')").bind(w.due, id).run();
      if (post.state === "review") return { text: `🕓 Post #${id} is now set for ${exactWhen(w.due, d.off)} (your time). ${NEEDS_OK}`, markup: reviewButtons(id) };
      return { text: `🕓 Post #${id} now goes out ${exactWhen(w.due, d.off)} (your time).`, markup: queueButtons(id) };
    }
    case "del":
    case "delete":
    case "cancel": {
      const r = await d.DB.prepare("UPDATE sched_posts SET state = 'cancelled', done_at = ? WHERE id = ? AND state IN ('queued','review') RETURNING id").bind(d.now(), id).first();
      return { text: r ? `🗑 Post #${id} deleted. Nothing was published.` : `Post #${id} can't be deleted now (it is ${post.state}).` };
    }
    case "reel": {
      // Instagram refused the trial reel and asked him: his tap posts it on Instagram as a normal reel instead
      if (post.approved_at == null) return { text: `Post #${id} needs your OK first. Tap ✅ Approve.`, markup: reviewButtons(id) };
      if (!post.ig_trial) return { text: `Post #${id} is not a trial reel.` };
      const r = await d.DB.prepare("UPDATE sched_results SET step = 'start', attempts = 0, next_at = NULL, err = NULL, container_id = NULL, children = NULL WHERE post_id = ? AND platform = 'instagram' AND step IN ('failed','unsure') RETURNING platform").bind(id).first();
      if (!r) return { text: `Instagram has nothing to try again on post #${id}.` };
      await d.DB.prepare("UPDATE sched_posts SET ig_trial = NULL, state = 'publishing', reported = 0 WHERE id = ?").bind(id).run();
      return { text: `🔁 Posting #${id} on Instagram as a normal reel within a minute.` };
    }
    case "retry": {
      if (post.approved_at == null) return { text: `Post #${id} was never approved, so there is nothing to retry.` };
      const p = (ALIASES[rest.toLowerCase()] ?? rest.toLowerCase()) as Platform;
      const r = await d.DB.prepare("UPDATE sched_results SET step = 'start', attempts = 0, next_at = NULL, err = NULL, container_id = NULL, children = NULL WHERE post_id = ? AND platform = ? AND step IN ('failed','unsure') RETURNING platform").bind(id, p).first();
      if (!r) return { text: `Nothing to retry for ${NAMES[p] ?? rest} on post #${id}.` };
      await d.DB.prepare("UPDATE sched_posts SET state = 'publishing', reported = 0 WHERE id = ?").bind(id).run();
      return { text: `🔁 Trying ${NAMES[p]} again for post #${id} within a minute.` };
    }
  }
  return { text: "Try /queue, or the buttons under a post." };
}

async function queueList(d: SchedDeps): Promise<Out> {
  const rows = (await d.DB.prepare("SELECT * FROM sched_posts WHERE state IN ('review','queued','publishing') ORDER BY due_at LIMIT 10").all<Post>()).results;
  const isPaused = await paused(d.DB);
  const stop = isPaused ? "⏸ Everything is paused.\n" : "";
  const resume = isPaused ? [[cmdBtn("▶️ Resume", "/queue resume")]] : [];
  if (!rows.length) return { text: `${stop}Nothing is waiting. To post, send me the video or photo here, then tap where and when.`, markup: kb(resume) };
  const lines = [`${stop}🗓 Queued (your time):`];
  const btns = [];
  for (const p of rows) {
    const media = await mediaOfPost(d.DB, p.id);
    lines.push(`#${p.id} ${exactWhen(p.due_at, d.off)} · ${platformsOf(p).map((x) => NAMES[x]).join(", ")} · ${postKind(media)}${p.state === "publishing" ? " · publishing now" : p.state === "review" ? " · waiting for your OK" : ""}\n   "${p.caption.slice(0, 90)}${p.caption.length > 90 ? "..." : ""}"`);
    if (p.state === "review") btns.push([cmdBtn(`✅ OK #${p.id}`, `/queue ok ${p.id}`), cmdBtn("🕓 Move", `/queue move ${p.id}`), cmdBtn("🗑", `/queue del ${p.id}`), cmdBtn("📄 Text", `/queue ${p.id}`)]);
    if (p.state === "queued") btns.push([cmdBtn(`▶️ #${p.id} now`, `/queue now ${p.id}`), cmdBtn("🕓 Move", `/queue move ${p.id}`), cmdBtn("🗑", `/queue del ${p.id}`), cmdBtn("📄 Text", `/queue ${p.id}`)]);
  }
  lines.push("", "📄 Text shows a post's full text.");
  return { text: lines.join("\n"), markup: kb([...resume, ...btns.slice(0, 8)]) };
}

// ---------- publishing ----------

interface Ctx {
  d: SchedDeps;
  budget: Budget;
  post: Post;
  media: Array<MediaRow & { public: string }>;
  kind: PostKind;
  /** Every token in play, so no error text can carry one. */
  secrets: string[];
  /** approved in test mode: nothing may become public */
  test: boolean;
}

/** A platform's HTTP call, counted against the tick's budget and scrubbed of every token. */
async function api(c: Ctx, url: string, o: CallOpts): Promise<GraphRes> {
  if (!c.budget.take()) throw new Stop("out of calls");
  return call(url, o, c.secrets);
}

const retryLater = (r: Res, now: number, why: string): Res =>
  r.attempts >= RETRY_MIN.length ? { ...r, step: "failed", err: `${why} (tried ${r.attempts + 1} times)` } : { ...r, attempts: r.attempts + 1, next_at: now + RETRY_MIN[r.attempts] * MIN, err: why };

/** What an error means for this step. `safe` = nothing public can have happened (a container, an upload), so an
 *  unclear answer may be retried; otherwise an unclear answer is "unsure" and he checks before retrying. */
function onError(r: Res, res: GraphRes, now: number, safe: boolean, tokenHelp: string): Res {
  const e = res.err!;
  if (e.kind === "rate") return retryLater(r, now, `${NAMES[r.platform]} asked me to slow down`);
  if (e.kind === "token") return { ...r, step: "failed", err: `${NAMES[r.platform]} refused the token (${e.message}). ${tokenHelp}` };
  if (e.kind === "transient") return safe ? retryLater(r, now, `${NAMES[r.platform]} had a problem (${e.message})`) : { ...r, step: "unsure", err: `${NAMES[r.platform]} did not answer clearly. Check whether it went up before you tap Retry.` };
  return { ...r, step: "failed", err: e.message };
}

/** Posts in the last 24 hours, counted from what this queue published (Instagram's own count is asked first). */
async function publishedToday(c: Ctx, p: Platform, videosOnly = false): Promise<number> {
  const sql = `SELECT COUNT(*) AS n FROM sched_results r${videosOnly ? " JOIN sched_media m ON m.post_id = r.post_id AND m.kind = 'video'" : ""} WHERE r.platform = ? AND r.step = 'done' AND r.done_at > ?`;
  return (await c.d.DB.prepare(sql).bind(p, c.d.now() - DAY).first<{ n: number }>())?.n ?? 0;
}
const atLimit = (r: Res, now: number): Res => ({ ...r, next_at: now + 30 * MIN, err: `waiting: ${NAMES[r.platform]}'s limit for the last 24 hours is reached` });

// ----- Instagram: containers, then status, then media_publish -----

function igBase(c: Ctx) {
  return `${igHost(c.d.env)}/${c.d.env.META_GRAPH_VERSION || GRAPH_VERSION}`;
}
const IG_TOKEN_HELP = "Make a new long-lived token in your Meta app and run, in zerobrain/edge: npx wrangler secret put IG_ACCESS_TOKEN -c wrangler.live.toml";

async function igStep(c: Ctx, r: Res): Promise<Res> {
  const token = (await currentToken(c.d.DB, c.d.env, "instagram"))!;
  const ig = c.d.env.IG_USER_ID!.trim();
  const base = igBase(c);
  const get = (path: string, q: Record<string, string>) => api(c, `${base}${path}?${new URLSearchParams(q)}`, { method: "GET", bearer: token });
  const post = (path: string, body: unknown) => api(c, `${base}${path}`, { method: "POST", bearer: token, json: body });
  const now = c.d.now();
  const caption = c.post.caption;
  if (r.step === "start") {
    if (c.budget.left < 2 + (c.kind === "carousel" ? c.media.length + 1 : 1)) return r; // next tick, whole
    const lim = await get(`/${ig}/content_publishing_limit`, { fields: "quota_usage,config" });
    const row = lim.data?.data?.[0];
    const full = lim.ok && row ? Number(row.quota_usage) >= Number(row.config?.quota_total ?? DAILY_LIMIT.instagram) : (await publishedToday(c, "instagram")) >= DAILY_LIMIT.instagram;
    if (full) return atLimit(r, now);
    if (c.kind === "carousel") {
      const kids: string[] = [];
      for (const m of c.media) {
        const res = await post(`/${ig}/media`, m.kind === "video" ? { media_type: "VIDEO", video_url: m.public, is_carousel_item: true } : { image_url: m.public, is_carousel_item: true });
        if (!res.ok) return onError(r, res, now, true, IG_TOKEN_HELP);
        kids.push(String(res.data.id));
      }
      const withVideo = c.media.some((m) => m.kind === "video");
      // video items must finish processing before the carousel can be made; photos are ready at once
      if (withVideo) return { ...r, step: "kids", children: kids.join(","), attempts: 0, next_at: now + MIN, err: null };
      return igCarousel(c, r, kids, post, now);
    }
    // a trial reel (Meta's trial_params, Content Publishing docs, checked 30 Dec 2026): non-followers see it first
    const trial = c.kind === "video" && (c.post.ig_trial === "MANUAL" || c.post.ig_trial === "SS_PERFORMANCE") ? c.post.ig_trial : null;
    const res = await post(`/${ig}/media`, c.kind === "video" ? { media_type: "REELS", video_url: c.media[0].public, caption, ...(trial ? { trial_params: { graduation_strategy: trial } } : {}) } : { image_url: c.media[0].public, caption });
    if (!res.ok && trial && res.err!.kind === "client") return trialRefused(c, r, res.err!.message);
    if (!res.ok) return onError(r, res, now, true, IG_TOKEN_HELP);
    return { ...r, step: "wait", container_id: String(res.data.id), attempts: 0, next_at: now + MIN, err: null };
  }
  if (r.step === "kids") {
    const kids = (r.children ?? "").split(",").filter(Boolean);
    if (c.budget.left < kids.length + 1) return r;
    for (const k of kids) {
      const s = await get(`/${k}`, { fields: "status_code" });
      if (!s.ok) return onError(r, s, now, true, IG_TOKEN_HELP);
      if (s.data?.status_code === "ERROR" || s.data?.status_code === "EXPIRED") return { ...r, step: "failed", err: `Instagram could not process one of the carousel items (${s.data.status_code}).` };
      if (s.data?.status_code !== "FINISHED") return waitMore(r, now, 10);
    }
    return igCarousel(c, r, kids, post, now);
  }
  if (r.step === "wait" || r.step === "verify") {
    if (c.budget.left < 3) return r;
    const s = await get(`/${r.container_id}`, { fields: "status_code,status" });
    if (!s.ok) return onError(r, s, now, true, IG_TOKEN_HELP);
    const code = String(s.data?.status_code ?? "");
    if (code === "PUBLISHED") return { ...r, step: "done", err: null, permalink: r.permalink }; // it went out on the try whose answer was lost
    if ((code === "ERROR" || code === "EXPIRED") && c.post.ig_trial && c.kind === "video") return trialRefused(c, r, `${code}${s.data?.status ? `: ${s.data.status}` : ""}`);
    if (code === "ERROR" || code === "EXPIRED") return { ...r, step: "failed", err: `Instagram could not use the media (${code}${s.data?.status ? `: ${s.data.status}` : ""}). Check the link works and that photos are JPEG.` };
    if (code !== "FINISHED") return waitMore(r, now, c.kind === "video" || c.media.some((m) => m.kind === "video") ? 10 : 5);
    if (c.test) return { ...r, step: "done", ext_id: null, permalink: TEST_DONE.instagram, err: null };
    const pub = await post(`/${ig}/media_publish`, { creation_id: r.container_id });
    if (!pub.ok) {
      // an unclear answer is checked on the container next tick, never published blind
      if (pub.err!.kind === "transient") return { ...r, step: "verify", next_at: now + MIN, err: "checking whether it went out" };
      if (pub.err!.kind === "client" && c.post.ig_trial && c.kind === "video") return trialRefused(c, r, pub.err!.message);
      return onError(r, pub, now, true, IG_TOKEN_HELP);
    }
    const id = String(pub.data.id);
    const link = c.budget.left > 0 ? await get(`/${id}`, { fields: "permalink" }) : null;
    return { ...r, step: "done", ext_id: id, permalink: link?.ok ? (link.data?.permalink ?? null) : null, err: null };
  }
  return r;
}
/** Meta refused the trial reel (the account may not have trial reels): nothing went out on Instagram, and a normal
 *  reel is never posted without asking him. His tap on the button (/queue reel <id>) posts it the usual way. */
async function trialRefused(c: Ctx, r: Res, why: string): Promise<Res> {
  const w = why.slice(0, 160);
  await c.d.send(`Instagram refused the trial reel for post #${c.post.id} (${w}). Nothing went out on Instagram. Post it there as a normal reel instead?`, kb([[cmdBtn("📣 Post as a normal reel", `/queue reel ${c.post.id}`)]]));
  return { ...r, step: "failed", err: `Instagram refused the trial reel (${w}). Nothing went out on Instagram. Tap "Post as a normal reel" to post it the usual way.` };
}
async function igCarousel(c: Ctx, r: Res, kids: string[], post: (path: string, body: unknown) => Promise<GraphRes>, now: number): Promise<Res> {
  if (!c.budget.left) return { ...r, step: "kids", children: kids.join(","), next_at: now };
  const res = await post(`/${c.d.env.IG_USER_ID!.trim()}/media`, { media_type: "CAROUSEL", children: kids.join(","), caption: c.post.caption });
  if (!res.ok) return onError(r, res, now, true, IG_TOKEN_HELP);
  return { ...r, step: "wait", container_id: String(res.data.id), children: kids.join(","), attempts: 0, next_at: now + MIN, err: null };
}
/** Meta asks for status checks once a minute for at most 5 minutes; videos get 10. */
function waitMore(r: Res, now: number, max: number): Res {
  if (r.attempts + 1 >= max) return { ...r, step: "failed", err: `still processing after ${max} minutes; Instagram may need a smaller file` };
  return { ...r, attempts: r.attempts + 1, next_at: now + MIN };
}

// ----- Facebook Page -----

const FB_TOKEN_HELP = "Make a new Page token and run, in zerobrain/edge: npx wrangler secret put FB_PAGE_TOKEN -c wrangler.live.toml";
async function fbStep(c: Ctx, r: Res): Promise<Res> {
  const v = c.d.env.META_GRAPH_VERSION || GRAPH_VERSION;
  const page = c.d.env.FB_PAGE_ID!.trim();
  const token = c.d.env.FB_PAGE_TOKEN!.trim();
  const now = c.d.now();
  const post = (host: string, path: string, body: unknown) => api(c, `${host}/${v}${path}`, { method: "POST", bearer: token, json: body });
  const G = "https://graph.facebook.com";
  if (c.budget.left < (c.kind === "carousel" ? c.media.length + 1 : 1)) return r;
  if (c.kind === "video" && (await publishedToday(c, "facebook", true)) >= DAILY_LIMIT.facebook_video) return atLimit(r, now);
  let res: GraphRes;
  // a test post goes up unpublished: only the Page's admins can see it
  const hide = c.test ? { published: false } : {};
  if (c.kind === "text") res = await post(G, `/${page}/feed`, { message: c.post.caption, ...hide });
  else if (c.kind === "image") res = await post(G, `/${page}/photos`, { url: c.media[0].public, caption: c.post.caption, ...hide });
  else if (c.kind === "video") res = await post("https://graph-video.facebook.com", `/${page}/videos`, { file_url: c.media[0].public, description: c.post.caption, ...hide });
  else {
    // unpublished photos first (nothing public yet, so a retry is harmless), then one post with all of them
    const ids: string[] = [];
    for (const m of c.media) {
      const up = await post(G, `/${page}/photos`, { url: m.public, published: false });
      if (!up.ok) return onError(r, up, now, true, FB_TOKEN_HELP);
      ids.push(String(up.data.id));
    }
    res = await post(G, `/${page}/feed`, { message: c.post.caption, attached_media: ids.map((id) => ({ media_fbid: id })), ...hide });
  }
  if (!res.ok) return onError(r, res, now, false, FB_TOKEN_HELP);
  const id = String(res.data.post_id ?? res.data.id);
  if (c.test) return { ...r, step: "done", ext_id: id, permalink: `${TEST_DONE.facebook} (id ${id})`, err: null };
  return { ...r, step: "done", ext_id: id, permalink: `https://www.facebook.com/${id}`, err: null };
}

// ----- Threads: container, status, threads_publish (the token goes in the form body, as its docs show) -----
// Host and steps as in developers.facebook.com/docs/threads/posts (read 24 Dec 2026): POST /{id}/threads makes a
// container, Meta asks for about 30 seconds before POST /{id}/threads_publish, and GET /{container}?fields=status
// says IN_PROGRESS, FINISHED, PUBLISHED, ERROR or EXPIRED. Publishing a container that is already PUBLISHED gives
// back the same post, but an unclear answer is still checked on the container first, never published blind.

export const TH_HOST = "https://graph.threads.com";
const TH = `${TH_HOST}/v1.0`;
const TH_TOKEN_HELP = "Make a new long-lived Threads token and run, in zerobrain/edge: npx wrangler secret put THREADS_TOKEN -c wrangler.live.toml";
async function threadsStep(c: Ctx, r: Res): Promise<Res> {
  const token = (await currentToken(c.d.DB, c.d.env, "threads"))!;
  const uid = c.d.env.THREADS_USER_ID!.trim();
  const now = c.d.now();
  const post = (path: string, form: Record<string, string>) => api(c, `${TH}${path}`, { method: "POST", form: { ...form, access_token: token } });
  const get = (path: string, fields: string) => api(c, `${TH}${path}?${new URLSearchParams({ fields, access_token: token })}`, { method: "GET" });
  const item = (m: Ctx["media"][number]): Record<string, string> => (m.kind === "video" ? { media_type: "VIDEO", video_url: m.public } : { media_type: "IMAGE", image_url: m.public });
  if (r.step === "start") {
    const made = (r.children ?? "").split(",").filter(Boolean);
    if (!made.length) {
      // Threads' own count of the last 24 hours (250 posts, a carousel is one); this queue's count if it doesn't answer
      if (c.budget.left < 2) return r;
      const lim = await get(`/${uid}/threads_publishing_limit`, "quota_usage,config");
      const row = lim.data?.data?.[0];
      const full = lim.ok && row ? Number(row.quota_usage) >= Number(row.config?.quota_total ?? DAILY_LIMIT.threads) : (await publishedToday(c, "threads")) >= DAILY_LIMIT.threads;
      if (full) return atLimit(r, now);
    }
    if (c.kind !== "carousel") {
      if (!c.budget.left) return r;
      const form: Record<string, string> = c.kind === "text" ? { media_type: "TEXT", text: c.post.caption } : { ...item(c.media[0]), text: c.post.caption };
      const res = await post(`/${uid}/threads`, form);
      if (!res.ok) return onError(r, res, now, true, TH_TOKEN_HELP);
      return { ...r, step: "wait", container_id: String(res.data.id), attempts: 0, next_at: now + MIN, err: null };
    }
    // Carousel items (2 to 20) are made over as many ticks as the call budget needs; each is saved as it is made.
    // An item container is not public, so one made twice (a tick that died halfway) does no harm.
    const kids = [...made];
    while (kids.length < c.media.length && c.budget.left > 0) {
      const k = await post(`/${uid}/threads`, { ...item(c.media[kids.length]), is_carousel_item: "true" });
      if (!k.ok) return onError({ ...r, children: kids.join(",") || null }, k, now, true, TH_TOKEN_HELP);
      kids.push(String(k.data.id));
    }
    if (kids.length < c.media.length) return { ...r, children: kids.join(",") || null, next_at: now, err: null };
    return { ...r, step: "kids", children: kids.join(","), ext_id: null, attempts: 0, next_at: c.media.some((m) => m.kind === "video") ? now + MIN : now, err: null };
  }
  if (r.step === "kids") {
    // video items must finish processing before the carousel is made; photos are ready at once. ext_id holds how
    // many items are already confirmed, so a 20-video carousel moves forward even when one tick can't check them all.
    const kids = (r.children ?? "").split(",").filter(Boolean);
    let ok = Number(r.ext_id ?? 0) || 0;
    while (ok < kids.length) {
      if (c.media[ok]?.kind !== "video") {
        ok++;
        continue;
      }
      if (c.budget.left < 2) return { ...r, ext_id: String(ok), next_at: now };
      const s = await get(`/${kids[ok]}`, "status,error_message");
      if (!s.ok) return onError({ ...r, ext_id: String(ok) }, s, now, true, TH_TOKEN_HELP);
      const st = String(s.data?.status ?? "");
      if (st === "ERROR" || st === "EXPIRED") return { ...r, step: "failed", ext_id: null, err: `Threads could not process carousel item ${ok + 1} (${s.data?.error_message ?? st}).` };
      if (st !== "FINISHED") return { ...thWaitMore(r, now, 10), ext_id: String(ok) };
      ok++;
    }
    if (!c.budget.left) return { ...r, ext_id: String(ok), next_at: now };
    const res = await post(`/${uid}/threads`, { media_type: "CAROUSEL", children: kids.join(","), text: c.post.caption });
    if (!res.ok) return onError({ ...r, ext_id: String(ok) }, res, now, true, TH_TOKEN_HELP);
    return { ...r, step: "wait", container_id: String(res.data.id), ext_id: null, attempts: 0, next_at: now + MIN, err: null };
  }
  if (r.step === "wait" || r.step === "verify") {
    if (c.budget.left < 3) return r;
    const s = await get(`/${r.container_id}`, "status,error_message");
    if (!s.ok) return onError(r, s, now, true, TH_TOKEN_HELP);
    const st = String(s.data?.status ?? "");
    if (st === "PUBLISHED") return { ...r, step: "done", err: null };
    if (st === "ERROR" || st === "EXPIRED") return { ...r, step: "failed", err: `Threads could not use the post (${s.data?.error_message ?? st}).` };
    if (st !== "FINISHED") return thWaitMore(r, now, c.kind === "text" ? 5 : 10);
    if (c.test) return { ...r, step: "done", ext_id: null, permalink: TEST_DONE.threads, err: null };
    const pub = await post(`/${uid}/threads_publish`, { creation_id: String(r.container_id) });
    if (!pub.ok) {
      if (pub.err!.kind === "transient") return { ...r, step: "verify", next_at: now + MIN, err: "checking whether it went out" };
      return onError(r, pub, now, true, TH_TOKEN_HELP);
    }
    const id = String(pub.data.id);
    const link = c.budget.left > 0 ? await get(`/${id}`, "permalink") : null;
    return { ...r, step: "done", ext_id: id, permalink: link?.ok ? (link.data?.permalink ?? null) : null, err: null };
  }
  return r;
}
/** Status checks once a minute: 5 tries for text, 10 when there is a photo or video to process. */
function thWaitMore(r: Res, now: number, max: number): Res {
  if (r.attempts + 1 >= max) return { ...r, step: "failed", err: `still processing after ${max} minutes; Threads may need a smaller file (photos: JPEG or PNG up to 8 MB; videos: MP4 or MOV up to 5 minutes and 1 GB)` };
  return { ...r, attempts: r.attempts + 1, next_at: now + MIN };
}

// ----- LinkedIn personal profile: Posts API -----

const LI_TOKEN_HELP = "LinkedIn tokens last 60 days: make a new one in your LinkedIn app and run, in zerobrain/edge: npx wrangler secret put LINKEDIN_TOKEN -c wrangler.live.toml";
export const LINKEDIN_VERSION = "202610";
/** LinkedIn's commentary is "little text": these characters must be escaped or the post is cut or refused. */
export const liEscape = (s: string) => s.replace(/[\\|{}@\[\]()<>#*_~]/g, (ch) => `\\${ch}`);

async function liStep(c: Ctx, r: Res): Promise<Res> {
  const token = c.d.env.LINKEDIN_TOKEN!.trim();
  const author = c.d.env.LINKEDIN_PERSON_URN!.trim();
  const now = c.d.now();
  const headers = { "LinkedIn-Version": c.d.env.LINKEDIN_VERSION?.trim() || LINKEDIN_VERSION, "X-Restli-Protocol-Version": "2.0.0" };
  if (c.budget.left < 1 + (c.kind === "image" ? 2 : 0)) return r;
  if ((await publishedToday(c, "linkedin")) >= DAILY_LIMIT.linkedin) return atLimit(r, now);
  const body: Record<string, unknown> = {
    author,
    commentary: liEscape(c.post.caption),
    visibility: "PUBLIC",
    distribution: { feedDistribution: "MAIN_FEED", targetEntities: [], thirdPartyDistributionChannels: [] },
    lifecycleState: "PUBLISHED",
    isReshareDisabledByAuthor: false,
  };
  if (c.kind === "image") {
    // register, upload the bytes, then the post points at the image (nothing public until the post)
    const init = await api(c, "https://api.linkedin.com/rest/images?action=initializeUpload", { method: "POST", bearer: token, headers, json: { initializeUploadRequest: { owner: author } } });
    if (!init.ok) return onError(r, init, now, true, LI_TOKEN_HELP);
    const { uploadUrl, image } = init.data?.value ?? {};
    const bytes = await mediaBytes(c.d, c.media[0]);
    if (!bytes) return retryLater(r, now, "I couldn't read the image to upload it");
    const up = await api(c, String(uploadUrl), { method: "PUT", bearer: token, body: bytes, headers: { "content-type": c.media[0].mime || "image/jpeg" } });
    if (!up.ok) return onError(r, up, now, true, LI_TOKEN_HELP);
    body.content = { media: { id: image } };
  }
  const res = await api(c, "https://api.linkedin.com/rest/posts", { method: "POST", bearer: token, headers, json: body });
  if (!res.ok) return onError(r, res, now, false, LI_TOKEN_HELP);
  const urn = res.headers?.get("x-restli-id") || res.data?.id || "";
  return { ...r, step: "done", ext_id: urn || null, permalink: urn ? `https://www.linkedin.com/feed/update/${urn}/` : null, err: null };
}
async function mediaBytes(d: SchedDeps, m: MediaRow & { public: string }): Promise<Uint8Array | null> {
  try {
    if (m.r2_key && d.env.MEDIA) {
      const o = await d.env.MEDIA.get(`sched/${m.r2_key}`);
      return o ? new Uint8Array(await o.arrayBuffer()) : null;
    }
    const r = await fetch(m.public);
    return r.ok ? new Uint8Array(await r.arrayBuffer()) : null;
  } catch {
    return null;
  }
}

// ----- X, TikTok (and LinkedIn video): ready to copy -----

async function manualStep(c: Ctx, r: Res): Promise<Res> {
  const links = c.media.map((m) => m.public);
  const head =
    r.platform === "x"
      ? "📋 Time to post on X (post #%). The caption is in the next message, ready to copy."
      : r.platform === "tiktok"
        ? "📋 Time to post on TikTok (post #%). Open the TikTok app, add the video, and paste the caption from the next message."
        : "📋 Time to post on LinkedIn (post #%). I can't post videos or several photos there yet, so post it yourself with the caption from the next message.";
  const url = r.platform === "x" ? `https://x.com/intent/tweet?text=${encodeURIComponent(c.post.caption)}` : null;
  const markup = url && url.length < 1800 ? { inline_keyboard: [[{ text: "Open X", url }]] } : undefined;
  await c.d.send(`${head.replace("%", String(c.post.id))}${links.length ? `\nMedia: ${links.join(" ")}` : ""}`, markup);
  await c.d.send(c.post.caption || "(no caption)");
  return { ...r, step: "manual", err: null };
}

/** What the report says for a test post on each platform (nothing went public). */
const TEST_DONE = {
  instagram: "🧪 test passed: Instagram accepted and processed it, and it was not published",
  threads: "🧪 test passed: Threads accepted and processed it, and it was not published",
  facebook: "🧪 test passed: uploaded unpublished, only Page admins can see it (Meta Business Suite > Content)",
};

// ----- the tick -----

async function saveRes(DB: D1Database, r: Res, now: number) {
  await DB.prepare("UPDATE sched_results SET step = ?, container_id = ?, children = ?, ext_id = ?, permalink = ?, attempts = ?, next_at = ?, err = ?, done_at = ? WHERE post_id = ? AND platform = ?")
    .bind(r.step, r.container_id, r.children, r.ext_id, r.permalink, r.attempts, r.next_at, r.err, TERMINAL.includes(r.step) ? now : null, r.post_id, r.platform)
    .run();
}

async function ctxFor(d: SchedDeps, budget: Budget, post: Post): Promise<Ctx | string> {
  const rows = await mediaOfPost(d.DB, post.id);
  const origin = rows.some((m) => m.r2_key) ? await d.origin() : "";
  if (origin === null) return "I don't know this Worker's public address for the media link: set the PUBLIC_URL var.";
  const media = rows.map((m) => ({ ...m, public: m.url ?? `${origin!.replace(/\/$/, "")}/m/${m.r2_key}` }));
  const tt = await ttStoredAccess(d.DB, d.env, d.now());
  const secrets = [...tokensOf(d.env, await currentToken(d.DB, d.env, "instagram"), await currentToken(d.DB, d.env, "threads"), ...ttSecrets(d.env, tt?.token)), ...ytSecrets(d.env)];
  return { d, budget, post, media, kind: postKind(rows), secrets, test: !!post.test };
}

async function stepOne(c: Ctx, r: Res): Promise<Res> {
  if (r.step === "start" && isManual(r.platform, c.kind, c.d.env)) return manualStep(c, r);
  const miss = missingLine(r.platform, c.d.env);
  if (miss) return { ...r, step: "failed", err: miss };
  if (c.test && r.platform === "linkedin") return { ...r, step: "failed", err: "skipped: this was a test post, and LinkedIn has no private posts." };
  switch (r.platform) {
    case "instagram":
      return igStep(c, r);
    case "facebook":
      return fbStep(c, r);
    case "threads":
      return threadsStep(c, r);
    case "linkedin":
      return liStep(c, r);
    case "youtube":
      return ytStep({ DB: c.d.DB, env: c.d.env, now: c.d.now(), budget: c.budget, caption: c.post.caption, media: c.media, send: (t) => c.d.send(t), ...(c.test ? { privacy: "private" as const } : {}) }, r);
    case "tiktok":
      // a test post always goes to his TikTok inbox as a draft, never Direct Post
      return (await ttStep({ d: c.test ? { ...c.d, env: { ...c.d.env, TIKTOK_POST_MODE: "inbox" } } : c.d, budget: c.budget, post: c.post, media: c.media, secrets: c.secrets, bytes: (m) => (m.r2_key ? mediaBytes(c.d, m as Ctx["media"][number]) : ttFetchVideo(m.public)) }, r as TtRes)) as Res;
    default:
      return manualStep(c, r);
  }
}

/** Every minute: start what is due, move each platform one step, report finished posts, tidy up. */
export async function schedTick(d: SchedDeps): Promise<void> {
  await schedSchema(d.DB);
  const now = d.now();
  const budget = new Budget(SCHED_TICK_CALLS);
  if (d.env.THREADS_TOKEN?.trim()) await refreshToken(d, "threads", budget);
  if (ttConfigured(d.env)) await ttKeepAlive(d, budget).catch((e) => console.log("tiktok renew failed", String(e?.message ?? e).slice(0, 100)));
  // a post scheduled for later that reached its time without his OK: say so once, publish nothing.
  // Not for "now" posts (due when created): their card already says nothing goes out until Approve, and the
  // reminder used to land seconds before his tap (25 Dec 2026).
  const waiting = (await d.DB.prepare("SELECT * FROM sched_posts WHERE state = 'review' AND nudged = 0 AND due_at <= ? AND due_at > created_at + ? ORDER BY due_at LIMIT 3").bind(now, 5 * MIN).all<Post>()).results;
  for (const p of waiting) {
    const mark = await d.DB.prepare("UPDATE sched_posts SET nudged = 1 WHERE id = ? AND nudged = 0 RETURNING id").bind(p.id).first();
    if (mark) await d.send(`⏸ Post #${p.id} was due now, but you haven't approved it, so nothing went out. Approve it to send it now, or delete it.`, reviewButtons(p.id));
  }
  if (await paused(d.DB)) return;
  const due = (await d.DB.prepare("SELECT * FROM sched_posts WHERE state = 'queued' AND approved_at IS NOT NULL AND due_at <= ? ORDER BY due_at LIMIT 3").bind(now).all<Post>()).results;
  for (const p of due) {
    const claimed = await d.DB.prepare("UPDATE sched_posts SET state = 'publishing' WHERE id = ? AND state = 'queued' AND approved_at IS NOT NULL RETURNING id").bind(p.id).first();
    if (!claimed) continue;
    for (const pl of platformsOf(p)) await d.DB.prepare("INSERT OR IGNORE INTO sched_results (post_id, platform) VALUES (?, ?)").bind(p.id, pl).run();
  }
  const open = (
    await d.DB.prepare(`SELECT r.* FROM sched_results r JOIN sched_posts p ON p.id = r.post_id WHERE p.state = 'publishing' AND p.approved_at IS NOT NULL AND r.step NOT IN ('done','failed','unsure','manual') AND (r.next_at IS NULL OR r.next_at <= ?) ORDER BY r.post_id LIMIT 8`)
      .bind(now)
      .all<Res>()
  ).results;
  const ctxs = new Map<number, Ctx | string>();
  for (const r of open) {
    if (budget.left <= 0) break;
    const post = await d.DB.prepare("SELECT * FROM sched_posts WHERE id = ?").bind(r.post_id).first<Post>();
    if (!post || post.approved_at == null) continue; // never publish what he did not approve
    if (!ctxs.has(post.id)) ctxs.set(post.id, await ctxFor(d, budget, post));
    const c = ctxs.get(post.id)!;
    let next: Res;
    try {
      next = typeof c === "string" ? { ...r, step: "failed", err: c } : await stepOne(c, r);
    } catch (e) {
      if (e instanceof Stop) break; // out of calls: this step runs whole next tick
      next = { ...r, step: "failed", err: String((e as Error)?.message ?? e).slice(0, 200) };
    }
    if (JSON.stringify(next) !== JSON.stringify(r)) await saveRes(d.DB, next, now);
  }
  await reportFinished(d);
  await housekeeping(d);
}

/** One message per post once every platform is finished: links, errors, and Retry buttons for what failed. */
async function reportFinished(d: SchedDeps) {
  const posts = (await d.DB.prepare("SELECT * FROM sched_posts WHERE state = 'publishing' AND reported = 0 AND NOT EXISTS (SELECT 1 FROM sched_results r WHERE r.post_id = sched_posts.id AND r.step NOT IN ('done','failed','unsure','manual'))").all<Post>()).results;
  for (const p of posts) {
    // in the order he named the platforms
    const order = platformsOf(p);
    const res = (await d.DB.prepare("SELECT * FROM sched_results WHERE post_id = ?").bind(p.id).all<Res>()).results.sort((a, b) => order.indexOf(a.platform) - order.indexOf(b.platform));
    if (!res.length) continue;
    const ok = res.filter((r) => r.step === "done" || r.step === "manual").length;
    const state = ok === res.length ? "done" : ok ? "partial" : "failed";
    const claimed = await d.DB.prepare("UPDATE sched_posts SET reported = 1, state = ?, done_at = ? WHERE id = ? AND reported = 0 RETURNING id").bind(state, d.now(), p.id).first();
    if (!claimed) continue;
    const lines = [`📣 Post #${p.id} (${exactWhen(p.due_at, d.off)}):`];
    for (const r of res) {
      if (r.step === "done") lines.push(`✅ ${NAMES[r.platform]}: ${r.permalink ?? (r.platform === "tiktok" ? ttDoneNote(r) : "published (no link given)")}`);
      else if (r.step === "manual") lines.push(`📋 ${NAMES[r.platform]}: caption sent above for you to post`);
      else lines.push(`${r.step === "unsure" ? "❓" : "❌"} ${NAMES[r.platform]}: ${r.err ?? "failed"}`);
    }
    const retry = res.filter((r) => r.step === "failed" || r.step === "unsure").map((r) => cmdBtn(`🔁 Retry ${NAMES[r.platform]}`, `/queue retry ${p.id} ${r.platform}`));
    await d.send(lines.join("\n"), retry.length ? kb([retry.slice(0, 3)]) : undefined);
  }
}

/** Media goes 2 days after its post is finished (Meta has fetched it by then); old rows after 60 days. */
async function housekeeping(d: SchedDeps) {
  const old = (
    await d.DB.prepare("SELECT m.id, m.r2_key FROM sched_media m JOIN sched_posts p ON p.id = m.post_id WHERE m.r2_key IS NOT NULL AND p.state IN ('done','partial','failed','cancelled') AND p.done_at < ? AND NOT EXISTS (SELECT 1 FROM sched_media m2 JOIN sched_posts p2 ON p2.id = m2.post_id WHERE m2.r2_key = m.r2_key AND p2.state NOT IN ('done','partial','failed','cancelled')) LIMIT 20").bind(d.now() - 2 * DAY).all<{ id: number; r2_key: string }>()
  ).results;
  for (const m of old) {
    try {
      await d.env.MEDIA?.delete(`sched/${m.r2_key}`);
      await d.DB.prepare("UPDATE sched_media SET r2_key = NULL, url = '(removed)' WHERE id = ?").bind(m.id).run();
    } catch (e) {
      console.log("media cleanup failed", String(e).slice(0, 100));
    }
  }
  await d.DB.prepare("DELETE FROM sched_results WHERE post_id IN (SELECT id FROM sched_posts WHERE created_at < ? AND state NOT IN ('queued','publishing'))").bind(d.now() - 60 * DAY).run();
  await d.DB.prepare("DELETE FROM sched_media WHERE post_id IN (SELECT id FROM sched_posts WHERE created_at < ? AND state NOT IN ('queued','publishing'))").bind(d.now() - 60 * DAY).run();
  await d.DB.prepare("DELETE FROM sched_posts WHERE created_at < ? AND state NOT IN ('queued','publishing')").bind(d.now() - 60 * DAY).run();
}

// ---------- /queue check: are the keys good? Reads only, never posts ----------

/** One line per platform: connected to what, whether the key can post, when it runs out. Only GET requests. */
export async function postingCheck(d: SchedDeps): Promise<string> {
  const env = d.env;
  const ig = await currentToken(d.DB, env, "instagram");
  const th = await currentToken(d.DB, env, "threads");
  const secrets = tokensOf(env, ig, th);
  const get = (url: string, bearer?: string) => call(url, { method: "GET", bearer }, secrets);
  const v = env.META_GRAPH_VERSION || GRAPH_VERSION;
  const lines = ["🔎 Posting check. Nothing was posted."];
  const why = (r: GraphRes) => (r.err?.kind === "token" ? "the key was refused (expired or wrong). Make a new one" : (r.err?.message ?? "no answer"));

  // Facebook: the key must be the Page's own key, able to post, ideally never expiring
  if (missingLine("facebook", env)) lines.push("⚪ Facebook: not connected yet.");
  else {
    const page = env.FB_PAGE_ID!.trim();
    const token = env.FB_PAGE_TOKEN!.trim();
    const me = await get(`https://graph.facebook.com/${v}/me?fields=id,name`, token);
    if (!me.ok) lines.push(`❌ Facebook: ${why(me)}.`);
    else if (String(me.data?.id) !== page)
      lines.push(`❌ Facebook: this key belongs to "${String(me.data?.name ?? "someone else").slice(0, 60)}", not your Page. Pick the Page under "User or Page" in Graph API Explorer and copy that key.`);
    else {
      const dbg = await get(`https://graph.facebook.com/${v}/debug_token?${new URLSearchParams({ input_token: token })}`, token);
      const info = dbg.ok ? dbg.data?.data ?? {} : null;
      const scopes: string[] = Array.isArray(info?.scopes) ? info.scopes : [];
      const exp = Number(info?.expires_at ?? NaN);
      const expiry = !info ? "" : exp === 0 ? " The key never expires." : Number.isFinite(exp) ? ` The key expires ${exactWhen(exp * 1000, d.off)}.` : "";
      if (!info) lines.push(`🟡 Facebook: connected to the Page "${me.data?.name}", but I couldn't confirm it may post or when the key runs out (${why(dbg)}).`);
      else if (!scopes.includes("pages_manage_posts")) lines.push(`❌ Facebook: connected to "${me.data?.name}", but the key can't post (it needs pages_manage_posts).${expiry}`);
      else {
        const replies = ["pages_messaging", "pages_read_user_content"].filter((s) => !scopes.includes(s));
        const more = replies.length ? ` To answer messages and comments it also needs ${replies.join(" and ")}.` : " It can also read and answer messages and comments.";
        lines.push(`✅ Facebook: connected to the Page "${me.data?.name}". It can post.${expiry}${more}`);
      }
    }
  }

  if (missingLine("instagram", env)) lines.push("⚪ Instagram: not connected yet.");
  else {
    const via = igViaPage(env);
    const r = via ? await get(`${FB_HOST}/${v}/${env.IG_USER_ID!.trim()}?fields=id,username`, ig!) : await get(`${igHost(env)}/${v}/me?fields=user_id,username`, ig!);
    lines.push(r.ok ? `✅ Instagram: connected to @${r.data?.username ?? "your account"}${via ? ", through your Facebook Page key" : ""}.` : `❌ Instagram: ${why(r)}${via ? " (it uses your Facebook Page key: the key needs instagram_basic and instagram_content_publish, and the account must be linked to the Page)" : ""}.`);
  }

  // Threads: the key must be for the account in THREADS_USER_ID, and able to post. Threads' own publishing-limit
  // read needs threads_content_publish, so a good answer there shows the key may post, without posting anything.
  if (missingLine("threads", env)) lines.push("⚪ Threads: not connected yet.");
  else {
    const uid = env.THREADS_USER_ID!.trim();
    const q = (path: string, fields: string) => get(`${TH}${path}?${new URLSearchParams({ fields, access_token: th! })}`);
    const me = await q("/me", "id,username");
    const who = `@${String(me.data?.username ?? "your account").slice(0, 40)}`;
    if (!me.ok) lines.push(`❌ Threads: ${why(me)}.`);
    else if (String(me.data?.id ?? "") !== uid)
      lines.push(`❌ Threads: the key is for ${who}, whose id is ${String(me.data?.id ?? "?").slice(0, 30)}, but THREADS_USER_ID is set to ${uid.slice(0, 30)}. In zerobrain/edge run: npx wrangler secret put THREADS_USER_ID -c wrangler.live.toml and paste ${String(me.data?.id ?? "the id").slice(0, 30)}.`);
    else {
      const lim = await q(`/${uid}/threads_publishing_limit`, "quota_usage,config");
      const row = lim.ok ? lim.data?.data?.[0] : null;
      const renew = sealKeySet(env) ? " I renew the key by myself every week." : "";
      if (row) lines.push(`✅ Threads: connected to ${who}. It can post (${Number(row.quota_usage) || 0} of ${Number(row.config?.quota_total) || DAILY_LIMIT.threads} posts used in the last 24 hours).${renew}`);
      else if (lim.err?.kind === "client" || lim.err?.kind === "token") lines.push(`❌ Threads: connected to ${who}, but the key can't post (it needs threads_content_publish). Make a new key with that permission ticked.`);
      else lines.push(`🟡 Threads: connected to ${who}, but I couldn't confirm it may post (${why(lim)}).`);
    }
  }

  if (!missingLine("linkedin", env)) {
    const r = await get("https://api.linkedin.com/v2/userinfo", env.LINKEDIN_TOKEN!.trim());
    lines.push(r.ok ? `✅ LinkedIn: connected as ${r.data?.name ?? "you"}.` : `❌ LinkedIn: ${why(r)}.`);
  }

  lines.push(await ytCheckLine(d.DB, env));
  // X was dropped on 24 Dec 2026 (free only), so it is no longer offered here; a post already queued for X still
  // comes to him ready to copy (isManual)
  if (ttStarted(env)) lines.push(await ttCheckLine(d, (ms) => exactWhen(ms, d.off)));
  else lines.push("📋 TikTok: I send you the text at the time, and you post it yourself.");
  lines.push("", `🔒 Every post waits for your ✅ Approve tap.${(await paused(d.DB)) ? " ⏸ Everything is paused now." : ""}`);
  return lines.join("\n");
}

/** Refreshed Threads and Instagram keys are kept sealed with SOCIAL_KEY (or WEBHOOK_SECRET); without one they aren't renewed. */
const sealKeySet = (env: SchedEnv) => !!(env.SOCIAL_KEY?.trim() || env.WEBHOOK_SECRET?.trim());

export const SOCIAL_HELP =
  "\n\n📸 Instagram replies (laptop on or off):\n/ig: status; /ig rules; /ig add <keyword> | <reply> | <link>; /ig off <keyword>; /ig leads; /ig drafts\n🗓 Post queue:\n/schedule <when> <platforms> <caption>: send a photo or video with this as its caption, or put a public media link on its own line (ig, fb, threads, li, tiktok, yt, all; yt takes one video, the first caption line is its title)\n/queue: what's waiting, with Approve, Post now, Move and Delete\n/queue check: tests the keys, posts nothing\n/queue youtube: private, unlisted or public for new YouTube videos (private until you choose)\n/queue pause, /queue resume: stop or restart all posting";
