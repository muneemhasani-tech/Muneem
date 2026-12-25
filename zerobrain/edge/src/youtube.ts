// YouTube for the post queue (scheduler.ts): one video per post, uploaded through YouTube Data API v3's resumable
// upload, behind the same guardrails as every platform (his ✅ Approve tap, the one stop switch /queue pause).
//
// Sources, read 24 Dec 2026 (the pages carry no "last updated" date):
// - Resumable upload: developers.google.com/youtube/v3/guides/using_resumable_upload_protocol. POST .../upload/youtube/v3/videos
//   ?uploadType=resumable opens a session (its address comes back in Location); a PUT sends the bytes; an empty PUT with
//   "Content-Range: bytes */N" asks how far it got: 308 = not finished (Range says what arrived), 200/201 = finished
//   (the body is the video), 404 = the session is gone.
// - Quota: developers.google.com/youtube/v3/determine_quota_cost and docs/videos/insert. videos.insert has its own
//   bucket (default 100 uploads a day per project); everything else shares 10,000 units a day; channels.list is 1
//   unit. Quotas reset at midnight Pacific time. Older pages said 1,600 then about 100 units per upload: the cap
//   below (6 a day) is safe under every figure.
// - Private-only lock: Google's revision history (2 Nov 2026) and the audit guide say uploads from unverified
//   projects are no longer locked to private. The 2020 rule said they were. The privacy is always sent explicitly
//   (left out, YouTube makes it public), and what YouTube answers is reported back, so either way he sees the truth.
// - Sign-in: a refresh token (secrets YT_CLIENT_ID, YT_CLIENT_SECRET, YT_REFRESH_TOKEN), exchanged at
//   oauth2.googleapis.com/token for an access token on each step; nothing is cached. While the consent screen is in
//   Testing, Google ends the sign-in after 7 days (invalid_grant). docs/connect-youtube.md is his guide.
//
// Never twice: one resumable session is one video at most. Every retry goes to the same session, and an unclear
// answer is checked with the status request before anything is sent again. A session that is gone after a send was
// tried is "unsure": he checks YouTube Studio before tapping Retry.

import { Budget, Stop, kvGet, kvSet, redact } from "./instagram";

const MIN = 60_000;
const DAY = 86_400_000;

export interface YtEnv {
  YT_CLIENT_ID?: string;
  YT_CLIENT_SECRET?: string;
  YT_REFRESH_TOKEN?: string;
  /** YouTube category for uploads (default 22, People & Blogs). */
  YT_CATEGORY_ID?: string;
  MEDIA?: R2Bucket;
}

export const YT_TOKEN_URL = "https://oauth2.googleapis.com/token";
export const YT_API = "https://www.googleapis.com/youtube/v3";
export const YT_UPLOAD = "https://www.googleapis.com/upload/youtube/v3/videos?uploadType=resumable&part=snippet,status";
/** Posts a day from this queue: far under Google's 100 uploads a day, and safe under every older quota figure. */
export const YT_DAILY_CAP = 6;
/** Videos held in memory to upload; Telegram files are at most 19 MB, links are checked before they are read. */
export const YT_MAX_BYTES = 50_000_000;
export const YT_TITLE_MAX = 100;
export const YT_DESC_MAX_BYTES = 5000;
export type Privacy = "private" | "unlisted" | "public";
export const PRIVACIES: Privacy[] = ["private", "unlisted", "public"];
const PRIVACY_KEY = "yt_privacy";
const VERIFY_MAX = 10;

const SECRET_HELP: Array<[keyof YtEnv, string]> = [
  ["YT_CLIENT_ID", "the OAuth client id from your Google Cloud project"],
  ["YT_CLIENT_SECRET", "that client's secret"],
  ["YT_REFRESH_TOKEN", "the refresh token from the OAuth Playground"],
];
export const ytReady = (env: YtEnv) => SECRET_HELP.every(([k]) => !!String(env[k] ?? "").trim());
/** Which secrets are missing and how to set them on the live Worker, or null when YouTube is ready. */
export function ytMissingLine(env: YtEnv): string | null {
  const miss = SECRET_HELP.filter(([k]) => !String(env[k] ?? "").trim());
  if (!miss.length) return null;
  return `YouTube needs ${miss.map(([k]) => k).join(", ")}: in zerobrain/edge run npx wrangler secret put ${miss[0][0]} -c wrangler.live.toml (${miss[0][1]})${miss.length > 1 ? ", and the same for the others" : ""}. The steps are in docs/connect-youtube.md.`;
}
export const YT_TOKEN_HELP =
  "Make a new refresh token (docs/connect-youtube.md, step 6) and run: npx wrangler secret put YT_REFRESH_TOKEN -c wrangler.live.toml. While your consent screen is in Testing, Google ends the sign-in after 7 days.";

/** Every YouTube secret in play, so no message or log can carry one. */
export const ytSecrets = (env: YtEnv, ...more: Array<string | null | undefined>) => [env.YT_CLIENT_SECRET, env.YT_REFRESH_TOKEN, env.YT_CLIENT_ID, ...more].filter((s): s is string => !!s && s.trim().length >= 6).map((s) => s.trim());

// ---------- title, description and what YouTube refuses (pure) ----------

/** The first line of the caption is the title, the rest the description. */
export function ytTitleDesc(caption: string): { title: string; description: string } {
  const lines = caption.trim().split("\n");
  return { title: (lines[0] ?? "").trim(), description: lines.slice(1).join("\n").trim() };
}
const bytesOf = (s: string) => new TextEncoder().encode(s).length;

/** What YouTube would refuse, checked before the post is queued. */
export function ytCheckPost(caption: string, media: Array<{ kind: string }>): string[] {
  const errs: string[] = [];
  if (media.length !== 1 || media[0].kind !== "video") errs.push("YouTube takes exactly one video (no photos).");
  const { title, description } = ytTitleDesc(caption);
  if (!title) errs.push("YouTube needs a title: the first line of the caption.");
  else if ([...title].length > YT_TITLE_MAX) errs.push(`YouTube titles take at most ${YT_TITLE_MAX} characters; the first line has ${[...title].length}.`);
  if (/[<>]/.test(caption)) errs.push("YouTube doesn't allow < or > in the title or description.");
  if (bytesOf(description) > YT_DESC_MAX_BYTES) errs.push(`YouTube descriptions take at most ${YT_DESC_MAX_BYTES} bytes; this one has ${bytesOf(description)}.`);
  return errs;
}

// ---------- the privacy setting (default private until he chooses) ----------

export async function ytPrivacy(DB: D1Database): Promise<Privacy> {
  const v = await kvGet(DB, PRIVACY_KEY);
  return (PRIVACIES as string[]).includes(v ?? "") ? (v as Privacy) : "private";
}
export const PRIVACY_WORDS: Record<Privacy, string> = { private: "private (only you can see it)", unlisted: "unlisted (anyone with the link)", public: "public (everyone)" };

/** /queue youtube [private|unlisted|public] */
export async function ytPrivacyCommand(DB: D1Database, arg: string): Promise<string> {
  const want = arg.trim().toLowerCase();
  const now = await ytPrivacy(DB);
  if (!want) return `🎬 YouTube videos go up as ${PRIVACY_WORDS[now]}.\nChange it: /queue youtube private, /queue youtube unlisted or /queue youtube public.`;
  if (!(PRIVACIES as string[]).includes(want)) return "Choose one: /queue youtube private, /queue youtube unlisted or /queue youtube public.";
  await kvSet(DB, PRIVACY_KEY, want);
  return `🎬 From now on YouTube videos go up as ${PRIVACY_WORDS[want as Privacy]}. This also counts for approved posts that haven't gone out yet.`;
}
/** The line on a post's card, so his Approve tap covers the privacy too. */
export async function ytCardLine(DB: D1Database, caption: string): Promise<string> {
  const { title } = ytTitleDesc(caption);
  return `YouTube: title "${title}", uploaded as ${PRIVACY_WORDS[await ytPrivacy(DB)]}. Change with /queue youtube.`;
}

// ---------- HTTP: Google's answers, classified and scrubbed ----------

type Kind = "ok" | "token" | "quota" | "rate" | "transient" | "client";
export interface YtRes {
  status: number;
  kind: Kind;
  data: any;
  headers: Headers | null;
  message: string;
}
const QUOTA = new Set(["quotaExceeded", "dailyLimitExceeded", "uploadLimitExceeded"]);
const RATE = new Set(["rateLimitExceeded", "userRateLimitExceeded"]);

async function ytFetch(url: string, init: { method: string; headers: Record<string, string>; body?: BodyInit; timeoutMs?: number }, secrets: string[]): Promise<YtRes> {
  let r: Response;
  try {
    r = await fetch(url, { method: init.method, headers: init.headers, body: init.body, redirect: "manual", signal: AbortSignal.timeout(init.timeoutMs ?? 15_000) });
  } catch {
    return { status: 0, kind: "transient", data: null, headers: null, message: "no answer (network)" };
  }
  const text = await r.text().catch(() => "");
  let data: any = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = null;
  }
  if (r.status === 200 || r.status === 201 || r.status === 308) return { status: r.status, kind: "ok", data, headers: r.headers, message: "" };
  // the token endpoint answers {error: "invalid_grant", error_description}; the API {error: {code, message, errors: [{reason}]}}
  const err = data?.error;
  const reason = typeof err === "string" ? err : String(err?.errors?.[0]?.reason ?? err?.status ?? "");
  const raw = String((typeof err === "string" ? data?.error_description || err : err?.message) || text || `HTTP ${r.status}`).replace(/\s+/g, " ").slice(0, 200);
  const kind: Kind =
    reason === "invalid_grant" || reason === "invalid_client" || reason === "unauthorized_client" || r.status === 401
      ? "token"
      : QUOTA.has(reason)
        ? "quota"
        : RATE.has(reason) || r.status === 429
          ? "rate"
          : r.status >= 500
            ? "transient"
            : "client";
  return { status: r.status, kind, data, headers: r.headers, message: redact(raw, secrets) };
}

/** A fresh access token from the stored refresh token (one call). */
export async function ytAccessToken(env: YtEnv, secrets: string[]): Promise<{ token: string; scope: string } | { res: YtRes }> {
  const body = new URLSearchParams({ client_id: env.YT_CLIENT_ID!.trim(), client_secret: env.YT_CLIENT_SECRET!.trim(), refresh_token: env.YT_REFRESH_TOKEN!.trim(), grant_type: "refresh_token" }).toString();
  const r = await ytFetch(YT_TOKEN_URL, { method: "POST", headers: { "content-type": "application/x-www-form-urlencoded" }, body }, secrets);
  if (r.kind === "ok" && typeof r.data?.access_token === "string") return { token: r.data.access_token, scope: String(r.data.scope ?? "") };
  return { res: r.kind === "ok" ? { ...r, kind: "transient", message: "Google gave no access token" } : r };
}

/** Next Pacific midnight, with a few minutes' margin: 08:05 UTC is after it in summer and winter. */
export function nextQuotaReset(now: number): number {
  const d = new Date(now);
  let t = Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), 8, 5);
  if (t <= now) t += DAY;
  return t;
}

// ---------- one publishing step ----------

/** The scheduler's result row, as far as YouTube uses it. */
export interface YtRow {
  platform: string;
  step: "start" | "kids" | "wait" | "verify" | "done" | "failed" | "unsure" | "manual";
  container_id: string | null;
  ext_id: string | null;
  permalink: string | null;
  attempts: number;
  next_at: number | null;
  err: string | null;
}
export interface YtMedia {
  url: string | null;
  r2_key: string | null;
  mime: string;
  public: string;
}
export interface YtCtx {
  DB: D1Database;
  env: YtEnv;
  now: number;
  budget: Budget;
  caption: string;
  media: YtMedia[];
  send(text: string): Promise<boolean>;
  /** forces the privacy (a test post is always private) */
  privacy?: Privacy;
}

const RETRY_MIN = [1, 5, 15];
const retryLater = <R extends YtRow>(r: R, now: number, why: string): R =>
  r.attempts >= RETRY_MIN.length ? { ...r, step: "failed", err: `${why} (tried ${r.attempts + 1} times)` } : { ...r, attempts: r.attempts + 1, next_at: now + RETRY_MIN[r.attempts] * MIN, err: why };
const take = (c: YtCtx) => {
  if (!c.budget.take()) throw new Stop("out of calls");
};

/** The video's bytes: from R2, or from his link (its size checked before it is read). */
async function videoBytes(c: YtCtx): Promise<{ bytes: Uint8Array; mime: string } | string> {
  const m = c.media[0];
  const mime = /^video\//.test(m.mime) ? m.mime : /\.mov(\?|#|$)/i.test(m.public) ? "video/quicktime" : "video/mp4";
  try {
    if (m.r2_key && c.env.MEDIA) {
      const o = await c.env.MEDIA.get(`sched/${m.r2_key}`);
      return o ? { bytes: new Uint8Array(await o.arrayBuffer()), mime } : "the video is no longer stored";
    }
    take(c);
    const r = await fetch(m.public, { signal: AbortSignal.timeout(30_000) });
    if (!r.ok) return `the video link answered ${r.status}`;
    if (Number(r.headers.get("content-length") ?? 0) > YT_MAX_BYTES) return `the video is over ${YT_MAX_BYTES / 1_000_000} MB`;
    const bytes = new Uint8Array(await r.arrayBuffer());
    return bytes.byteLength > YT_MAX_BYTES ? `the video is over ${YT_MAX_BYTES / 1_000_000} MB` : { bytes, mime };
  } catch (e) {
    if (e instanceof Stop) throw e;
    return "I couldn't read the video";
  }
}

async function postedToday(c: YtCtx): Promise<number> {
  return (await c.DB.prepare("SELECT COUNT(*) AS n FROM sched_results WHERE platform = 'youtube' AND step = 'done' AND done_at > ?").bind(c.now - DAY).first<{ n: number }>())?.n ?? 0;
}

/** What a refused or unclear answer means, for a step where nothing can be public yet (opening a session). */
function onSafeError<R extends YtRow>(r: R, res: YtRes, now: number): R {
  if (res.kind === "token") return { ...r, step: "failed", err: `Google refused the YouTube sign-in (${res.message}). ${YT_TOKEN_HELP}` };
  if (res.kind === "quota") return { ...r, next_at: nextQuotaReset(now), err: "waiting: YouTube's daily quota is used up; it resets at midnight Pacific time (about 2 PM in Dhaka)" };
  if (res.kind === "rate") return retryLater(r, now, "YouTube asked me to slow down");
  if (res.kind === "transient") return retryLater(r, now, `YouTube had a problem (${res.message})`);
  return { ...r, step: "failed", err: `YouTube refused it: ${res.message}` };
}

/** One step for one YouTube post. Steps: start (open a session and send), wait (send to the open session),
 *  verify (ask the session how far it got, then finish sending). */
export async function ytStep<R extends YtRow>(c: YtCtx, r: R): Promise<R> {
  const now = c.now;
  if (r.step !== "start" && r.step !== "wait" && r.step !== "verify") return r;
  // token, then open + send, or status + send; the link download counts too
  if (c.budget.left < 3 + (c.media[0]?.r2_key ? 0 : 1)) return r;
  if (r.step === "start" && (await postedToday(c)) >= YT_DAILY_CAP) return { ...r, next_at: now + 30 * MIN, err: `waiting: ${YT_DAILY_CAP} YouTube videos in the last 24 hours is my limit` };
  const video = await videoBytes(c);
  if (typeof video === "string") return r.step === "start" ? retryLater(r, now, video) : { ...r, step: "unsure", err: `${video}, so I couldn't finish the upload. Check YouTube Studio before you tap Retry.` };
  let secrets = ytSecrets(c.env, r.container_id);
  take(c);
  const tok = await ytAccessToken(c.env, secrets);
  if ("res" in tok) return onSafeError(r, tok.res, now);
  secrets = ytSecrets(c.env, r.container_id, tok.token);
  const auth = `Bearer ${tok.token}`;
  const privacy = c.privacy ?? (await ytPrivacy(c.DB));
  const size = video.bytes.byteLength;

  let row: R = r;
  if (r.step === "start") {
    const { title, description } = ytTitleDesc(c.caption);
    const meta = {
      snippet: { title, description, categoryId: c.env.YT_CATEGORY_ID?.trim() || "22" },
      status: { privacyStatus: privacy, selfDeclaredMadeForKids: false },
    };
    take(c);
    const open = await ytFetch(
      YT_UPLOAD,
      { method: "POST", headers: { authorization: auth, "content-type": "application/json; charset=UTF-8", "x-upload-content-length": String(size), "x-upload-content-type": video.mime }, body: JSON.stringify(meta) },
      secrets,
    );
    const session = open.headers?.get("location");
    if (open.kind !== "ok" || !session) return onSafeError(r, open.kind === "ok" ? { ...open, kind: "transient", message: "no upload address came back" } : open, now);
    row = { ...r, step: "wait", container_id: session, attempts: 0, next_at: now, err: null };
    secrets = ytSecrets(c.env, session, tok.token);
  }
  const session = row.container_id!;
  let from = 0;
  if (row.step === "verify") {
    take(c);
    const st = await ytFetch(session, { method: "PUT", headers: { authorization: auth, "content-range": `bytes */${size}` }, body: new Uint8Array(0) }, secrets);
    const fin = await finished(row, st, privacy, c);
    if (fin) return fin;
    if (st.status !== 308) return stillUnclear(row, st, now);
    const got = st.headers?.get("range")?.match(/bytes=0-(\d+)/);
    from = got ? Number(got[1]) + 1 : 0;
  }
  take(c);
  const part = from ? video.bytes.subarray(from) : video.bytes;
  const headers: Record<string, string> = { authorization: auth, "content-type": video.mime };
  if (from) headers["content-range"] = `bytes ${from}-${size - 1}/${size}`;
  const put = await ytFetch(session, { method: "PUT", headers, body: part, timeoutMs: 120_000 }, secrets);
  const fin = await finished(row, put, privacy, c);
  if (fin) return fin;
  if (put.status === 308) return { ...row, step: "verify", next_at: now + MIN, err: "checking the upload" };
  if (put.kind === "quota") return { ...row, next_at: nextQuotaReset(now), err: "waiting: YouTube's daily upload limit is used up; it resets at midnight Pacific time" };
  if (put.kind === "rate") return { ...row, step: "verify", next_at: now + 5 * MIN, err: "YouTube asked me to slow down" };
  if (put.status === 404 || put.status === 410) return { ...row, step: "unsure", err: "YouTube closed the upload before I heard it finish. Check YouTube Studio before you tap Retry." };
  if (put.kind === "transient") return { ...row, step: "verify", next_at: now + MIN, err: "checking whether the upload finished" };
  if (put.kind === "token") return { ...row, step: "failed", err: `Google refused the YouTube sign-in (${put.message}). ${YT_TOKEN_HELP}` };
  return { ...row, step: "failed", err: `YouTube refused the video: ${put.message}` };
}

/** 200/201: the video is there. Its privacy is what YouTube says, not what was asked; a difference is told. */
async function finished<R extends YtRow>(r: R, res: YtRes, asked: Privacy, c: YtCtx): Promise<R | null> {
  if (res.kind !== "ok" || (res.status !== 200 && res.status !== 201) || !res.data?.id) return null;
  const id = String(res.data.id);
  const got = String(res.data?.status?.privacyStatus ?? asked);
  if (got !== asked)
    await c.send(`⚠️ YouTube made video ${id} ${got}, not ${asked}. Google may still be holding uploads from your project to private until it passes Google's audit (docs/connect-youtube.md, "Your decisions").`);
  return { ...r, step: "done", ext_id: id, permalink: `https://youtu.be/${id} (${got})`, next_at: null, err: null };
}
function stillUnclear<R extends YtRow>(r: R, res: YtRes, now: number): R {
  if (res.status === 404 || res.status === 410) return { ...r, step: "unsure", err: "YouTube closed the upload before I heard it finish. Check YouTube Studio before you tap Retry." };
  if (res.kind === "token") return { ...r, step: "failed", err: `Google refused the YouTube sign-in (${res.message}). ${YT_TOKEN_HELP}` };
  if (r.attempts + 1 >= VERIFY_MAX) return { ...r, step: "unsure", err: "YouTube never said whether the upload finished. Check YouTube Studio before you tap Retry." };
  return { ...r, attempts: r.attempts + 1, next_at: now + (res.kind === "rate" || res.kind === "quota" ? 5 : 1) * MIN, err: "checking whether the upload finished" };
}

// ---------- /queue check: is the key good? Creates nothing ----------

/** The sign-in is tried (a token exchange at Google's sign-in server, which creates nothing and says which
 *  permissions the key has), then the channel is read with a GET (1 quota unit). */
export async function ytCheckLine(DB: D1Database, env: YtEnv): Promise<string> {
  if (!ytReady(env)) return "⚪ YouTube: not connected yet (docs/connect-youtube.md).";
  let secrets = ytSecrets(env);
  const tok = await ytAccessToken(env, secrets);
  if ("res" in tok) return tok.res.kind === "token" ? `❌ YouTube: Google refused the sign-in (${tok.res.message}). ${YT_TOKEN_HELP}` : `❌ YouTube: ${tok.res.message}.`;
  secrets = ytSecrets(env, tok.token);
  const auth = { authorization: `Bearer ${tok.token}` };
  const ch = await ytFetch(`${YT_API}/channels?part=snippet&mine=true`, { method: "GET", headers: auth }, secrets);
  const scopes = tok.scope.split(" ");
  const canUpload = scopes.some((s) => /\/auth\/youtube(\.upload|\.force-ssl)?$/.test(s));
  const privacy = PRIVACY_WORDS[await ytPrivacy(DB)];
  if (ch.kind !== "ok") return `❌ YouTube: signed in, but I couldn't read your channel (${ch.message}). The key needs the youtube.readonly permission.`;
  const name = ch.data?.items?.[0]?.snippet?.title;
  if (!name) return "❌ YouTube: signed in, but this Google account has no YouTube channel. Sign in with the account (or Brand Account) that owns the channel.";
  if (tok.scope && !canUpload) return `❌ YouTube: connected to "${String(name).slice(0, 60)}", but the key can't upload (it needs youtube.upload). Make a new refresh token with both permissions.`;
  return `✅ YouTube: connected to "${String(name).slice(0, 60)}". Videos go up as ${privacy}; at most ${YT_DAILY_CAP} a day.`;
}
