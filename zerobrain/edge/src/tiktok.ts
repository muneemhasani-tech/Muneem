// TikTok in the post queue (Content Posting API), read from developers.tiktok.com on 24 Dec 2026.
// - Default: "Upload to inbox" (scope video.upload). The video lands in his TikTok inbox as a draft; he opens TikTok,
//   adds the caption (the inbox upload takes none, so it is sent to him to copy) and taps Post himself.
// - Direct Post (scope video.publish) only when he sets TIKTOK_POST_MODE = "direct" and picks TIKTOK_PRIVACY. Until
//   TikTok audits the app, every direct post is private (SELF_ONLY) and the account must be private when posting.
// - Videos only, sent as FILE_UPLOAD in one piece: PULL_FROM_URL and photo posts need a domain verified with TikTok,
//   and our media links are on workers.dev or other people's hosts.
// - Tokens: the access token lasts hours, the refresh token months, and every refresh hands back a NEW refresh token
//   (the old one stops working). So the new pair is sealed into D1 before anything else, and a claim row keeps two
//   ticks from spending the same refresh token. Setting a new TIKTOK_REFRESH_TOKEN secret always wins.
// Nothing here runs unless the scheduler reached a post he approved, and /queue pause stops it like everything else.

import type { Markup } from "./buttons";
import { Budget, Stop, kvGet, kvSet, redact, seal, unseal, type ErrKind, type GraphRes } from "./instagram";

const MIN = 60_000;
const HOUR = 60 * MIN;
const DAY = 24 * HOUR;

export const TT_API = "https://open.tiktokapis.com";
export const TT_AUTHORIZE = "https://www.tiktok.com/v2/auth/authorize/";
/** One single-chunk upload: TikTok takes a whole file up to 64 MB in one PUT. */
export const TT_MAX_BYTES = 64 * 1024 * 1024;
/** Unposted inbox drafts allowed per 24 hours, and TikTok's usual direct-post cap per creator per day. */
export const TT_DRAFTS_PER_DAY = 5;
export const TT_POSTS_PER_DAY = 15;
/** Caption (title) limit for a direct video post, in UTF-16 units. */
export const TT_TITLE_MAX = 2200;
const PRIVACY = ["PUBLIC_TO_EVERYONE", "MUTUAL_FOLLOW_FRIENDS", "FOLLOWER_OF_CREATOR", "SELF_ONLY"] as const;

export interface TtEnv {
  TIKTOK_CLIENT_KEY?: string;
  TIKTOK_CLIENT_SECRET?: string;
  TIKTOK_REFRESH_TOKEN?: string;
  /** "inbox" (default): drafts in his TikTok inbox. "direct": posts straight away (private until TikTok's audit). */
  TIKTOK_POST_MODE?: string;
  /** Direct Post only: who may see it. TikTok's rules say he picks this himself; there is no default. */
  TIKTOK_PRIVACY?: string;
  SOCIAL_KEY?: string;
  WEBHOOK_SECRET?: string;
}
export interface TtDeps {
  DB: D1Database;
  env: TtEnv;
  now(): number;
  off: number;
  send(text: string, markup?: Markup): Promise<boolean>;
}

const sealKey = (env: TtEnv) => env.SOCIAL_KEY?.trim() || env.WEBHOOK_SECRET?.trim() || "";
const TT_KEYS = ["TIKTOK_CLIENT_KEY", "TIKTOK_CLIENT_SECRET", "TIKTOK_REFRESH_TOKEN"] as const;
/** All three TikTok secrets are set (connected, as he sees it). */
export const ttConfigured = (env: TtEnv) => TT_KEYS.every((k) => !!env[k]?.trim());
/** He has started connecting TikTok (any of its secrets set): from then on the queue posts it, or says what is missing. */
export const ttStarted = (env: TtEnv) => TT_KEYS.some((k) => !!env[k]?.trim());
/** Connected and able to keep the rotating refresh token (it must be sealed in D1). */
export const ttReady = (env: TtEnv) => ttConfigured(env) && !!sealKey(env);
export const ttMode = (env: TtEnv): "inbox" | "direct" => (env.TIKTOK_POST_MODE?.trim().toLowerCase() === "direct" ? "direct" : "inbox");

const put = (k: string) => `npx wrangler secret put ${k} -c wrangler.live.toml`;
/** What is missing for TikTok, or null. Only asked once he has started connecting it. */
export function ttMissing(env: TtEnv): string | null {
  const miss = TT_KEYS.filter((k) => !env[k]?.trim());
  if (miss.length) return `TikTok needs ${miss.join(", ")}: in zerobrain/edge run ${put(miss[0])} (zerobrain/docs/connect-tiktok.md shows each step).`;
  if (!sealKey(env)) return `TikTok needs SOCIAL_KEY (or WEBHOOK_SECRET) to keep its key safe between refreshes: in zerobrain/edge run ${put("SOCIAL_KEY")}.`;
  if (ttMode(env) === "direct") {
    const p = env.TIKTOK_PRIVACY?.trim().toUpperCase() ?? "";
    if (!(PRIVACY as readonly string[]).includes(p)) return `TikTok direct posting needs TIKTOK_PRIVACY set to one of ${PRIVACY.join(", ")} (your choice; before TikTok's audit only SELF_ONLY works).`;
  }
  return null;
}
/** Every TikTok secret in play, so no error text can carry one. */
export function ttSecrets(env: TtEnv, ...more: Array<string | null | undefined>): string[] {
  return [env.TIKTOK_CLIENT_SECRET, env.TIKTOK_REFRESH_TOKEN, ...more].filter((s): s is string => !!s && s.trim().length >= 6).map((s) => s.trim());
}

// ---------- HTTP: TikTok answers {data, error:{code:"ok"}} even on success ----------

const TOKEN_CODES = new Set(["access_token_invalid", "scope_not_authorized", "scope_permission_missed", "invalid_grant", "invalid_client", "unauthorized_client", "auth_removed"]);
const LIMIT_CODES = new Set(["rate_limit_exceeded", "spam_risk_too_many_posts", "spam_risk_too_many_pending_share", "reached_active_user_cap"]);
const PLAIN: Record<string, string> = {
  unaudited_client_can_only_post_to_private_accounts: "TikTok only lets an app it has not audited post to a private account. Make your TikTok account private, or apply for TikTok's audit",
  spam_risk_too_many_posts: "TikTok's daily post limit for your account is reached",
  spam_risk_too_many_pending_share: "you already have 5 TikTok drafts waiting from the last 24 hours: post or delete some in the TikTok app",
  spam_risk_user_banned_from_posting: "TikTok has blocked this account from posting through apps",
  reached_active_user_cap: "the TikTok app's daily quota is used up; it tries again later",
  privacy_level_option_mismatch: "TIKTOK_PRIVACY is not one of the choices TikTok offers this account",
  app_version_check_failed: "the TikTok app on your phone is too old: update it",
};

export interface TtCallOpts {
  method?: "GET" | "POST" | "PUT";
  bearer?: string;
  json?: unknown;
  form?: Record<string, string>;
  body?: BodyInit;
  headers?: Record<string, string>;
  timeoutMs?: number;
}
/** One call to TikTok. Errors come back in the scheduler's kinds (rate, token, transient, client), scrubbed. */
export async function ttCall(url: string, o: TtCallOpts, secrets: string[]): Promise<GraphRes & { code: string }> {
  const headers: Record<string, string> = { ...(o.headers ?? {}) };
  if (o.bearer) headers.authorization = `Bearer ${o.bearer}`;
  let body = o.body;
  if (o.json !== undefined) {
    headers["content-type"] = "application/json; charset=UTF-8";
    body = JSON.stringify(o.json);
  } else if (o.form) {
    headers["content-type"] = "application/x-www-form-urlencoded";
    body = new URLSearchParams(o.form).toString();
  }
  let r: Response;
  try {
    r = await fetch(url, { method: o.method ?? (body !== undefined ? "POST" : "GET"), headers, body, signal: AbortSignal.timeout(o.timeoutMs ?? 15_000) });
  } catch {
    return { ok: false, status: 0, data: null, headers: null, busy: false, code: "network", err: { kind: "transient", code: 0, status: 0, message: "no answer (network)" } };
  }
  const text = await r.text().catch(() => "");
  let data: any = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = null;
  }
  // the API's envelope: error.code "ok" means success; the token endpoint puts a plain string in error
  const e = data?.error;
  const code = typeof e === "string" ? e : typeof e?.code === "string" ? e.code : "";
  if (r.ok && (code === "" || code === "ok")) return { ok: true, status: r.status, data, headers: r.headers, err: null, busy: false, code: "ok" };
  const raw = PLAIN[code] ?? String(data?.error_description || e?.message || (code ? code : "") || (data ? "" : text) || `HTTP ${r.status}`);
  const kind: ErrKind =
    r.status === 429 || LIMIT_CODES.has(code) ? "rate" : r.status === 401 || TOKEN_CODES.has(code) ? "token" : r.status >= 500 || code === "internal_error" ? "transient" : "client";
  return { ok: false, status: r.status, data, headers: r.headers, busy: false, code, err: { kind, code: 0, status: r.status, message: redact(raw.replace(/\s+/g, " ").slice(0, 300), secrets) } };
}

// ---------- tokens ----------

interface Stored {
  src: string; // which TIKTOK_REFRESH_TOKEN secret this descends from
  acc: string; // sealed access token
  ref: string; // sealed refresh token (the newest one TikTok gave)
  exp: number; // access token runs out
  rexp: number; // refresh token runs out
  scope: string;
  at: number;
}
interface Meta {
  tried?: number;
  alerted?: string;
  err?: string;
  src?: string;
}
const TOK = "tok_tiktok";
const META = "tokmeta_tiktok";
const CLAIM = "tok_tiktok_claim";
const WARN = "tokwarn_tiktok";

async function fingerprint(s: string): Promise<string> {
  const h = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s)));
  return [...h.slice(0, 8)].map((b) => b.toString(16).padStart(2, "0")).join("");
}
async function stored(DB: D1Database, env: TtEnv): Promise<Stored | null> {
  const secret = env.TIKTOK_REFRESH_TOKEN?.trim();
  const raw = await kvGet(DB, TOK);
  if (!secret || !raw) return null;
  try {
    const s = JSON.parse(raw) as Stored;
    return s.src === (await fingerprint(secret)) ? s : null; // a newly set secret wins over an old copy
  } catch {
    return null;
  }
}
/** The access token, when one is stored and still good for 5 minutes. Never calls TikTok. */
export async function ttStoredAccess(DB: D1Database, env: TtEnv, now: number): Promise<{ token: string; scope: string; exp: number; rexp: number } | null> {
  const s = await stored(DB, env);
  if (!s || s.exp - 5 * MIN <= now || !sealKey(env)) return null;
  const token = await unseal(sealKey(env), s.acc);
  return token ? { token, scope: s.scope, exp: s.exp, rexp: s.rexp } : null;
}
const localDay = (t: number, off: number) => new Date(t + off * MIN).toISOString().slice(0, 10);

/** A fresh access token: the stored one, or a refresh (one call, from the budget). Saves the rotated refresh token
 *  first. Returns null when it could not (the reason is kept for /queue check, and told to him once a day). */
export async function ttAccessToken(d: TtDeps, budget: Budget, force = false): Promise<string | null> {
  const env = d.env;
  if (!ttReady(env)) return null;
  const now = d.now();
  if (!force) {
    const have = await ttStoredAccess(d.DB, env, now);
    if (have) return have.token;
  }
  const secret = env.TIKTOK_REFRESH_TOKEN!.trim();
  const src = await fingerprint(secret);
  const meta = JSON.parse((await kvGet(d.DB, META)) ?? "{}") as Meta;
  if (meta.src === src && meta.tried && now - meta.tried < 10 * MIN) return null; // failed just now: not again yet
  // one refresher at a time: the refresh token is spent by the call, so two at once would lock him out
  const claim = await d.DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v WHERE CAST(kv.v AS INTEGER) < ? RETURNING k")
    .bind(CLAIM, String(now), now - 2 * MIN)
    .first();
  if (!claim) return null;
  try {
    const old = await stored(d.DB, env);
    const refresh = (old && (await unseal(sealKey(env), old.ref))) || secret;
    if (!budget.take()) throw new Stop("out of calls");
    const r = await ttCall(
      `${TT_API}/v2/oauth/token/`,
      { method: "POST", form: { client_key: env.TIKTOK_CLIENT_KEY!.trim(), client_secret: env.TIKTOK_CLIENT_SECRET!.trim(), grant_type: "refresh_token", refresh_token: refresh } },
      ttSecrets(env, refresh),
    );
    const acc = r.ok ? r.data?.access_token : null;
    const ref = r.ok ? r.data?.refresh_token : null;
    if (typeof acc === "string" && acc.length > 10) {
      const k = sealKey(env);
      const next: Stored = {
        src,
        acc: await seal(k, acc),
        // keep the old refresh token only if TikTok did not send a new one
        ref: await seal(k, typeof ref === "string" && ref.length > 10 ? ref : refresh),
        exp: now + (Number(r.data?.expires_in) > 0 ? Number(r.data.expires_in) * 1000 : 2 * HOUR),
        rexp: Number(r.data?.refresh_expires_in) > 0 ? now + Number(r.data.refresh_expires_in) * 1000 : (old?.rexp ?? now + 180 * DAY),
        scope: String(r.data?.scope ?? ""),
        at: now,
      };
      await kvSet(d.DB, TOK, JSON.stringify(next));
      await kvSet(d.DB, META, JSON.stringify({ src }));
      // TikTok may count the refresh token's life from when he first approved: then renewing does not extend it
      if (old && next.rexp - now < 30 * DAY && next.rexp <= old.rexp + HOUR) {
        const warned = Number((await kvGet(d.DB, WARN)) ?? 0);
        if (now - warned > 7 * DAY) {
          await kvSet(d.DB, WARN, String(now));
          await d.send(`⚠️ Your TikTok connection ends ${localDay(next.rexp, d.off)} and renewing does not extend it. Before then, get a new refresh token (zerobrain/docs/connect-tiktok.md, step 5).`);
        }
      }
      return acc;
    }
    const why = r.err?.message ?? "the answer had no new key";
    const today = localDay(now, d.off);
    const told = meta.src === src && meta.alerted === today;
    await kvSet(d.DB, META, JSON.stringify({ src, tried: now, err: why, alerted: today } satisfies Meta));
    if (!told) {
      await d.send(`⚠️ I could not renew your TikTok key: ${why}. TikTok posts wait until it works. To fix it, get a new refresh token (zerobrain/docs/connect-tiktok.md, step 5).`);
    }
    return null;
  } finally {
    await d.DB.prepare("DELETE FROM kv WHERE k = ?").bind(CLAIM).run();
  }
}

/** Each tick: renew right away when a new secret is set (so /queue check can test it a minute later), and at most
 *  once a day in the refresh token's last 30 days. Posting renews the short access token on its own. */
export async function ttKeepAlive(d: TtDeps, budget: Budget): Promise<void> {
  if (!ttReady(d.env)) return;
  const s = await stored(d.DB, d.env);
  const now = d.now();
  if (!s || (s.rexp - now < 30 * DAY && now - s.at > DAY)) await ttAccessToken(d, budget, true);
}

/** A video from its public link, with a time limit and the 64 MB cap (TikTok's one-piece upload). */
export async function ttFetchVideo(url: string): Promise<Uint8Array | null> {
  try {
    const r = await fetch(url, { signal: AbortSignal.timeout(60_000) });
    if (!r.ok) return null;
    if (Number(r.headers.get("content-length") ?? 0) > TT_MAX_BYTES) return new Uint8Array(TT_MAX_BYTES + 1); // refused below, unread
    return new Uint8Array(await r.arrayBuffer());
  } catch {
    return null;
  }
}

// ---------- publishing one post ----------

/** The scheduler's row for this post on TikTok (same shape as its sched_results row). */
export interface TtRes {
  post_id: number;
  platform: "tiktok";
  step: string;
  container_id: string | null; // TikTok's publish_id
  children: string | null; // "inbox" or "direct:<username>"
  ext_id: string | null;
  permalink: string | null;
  attempts: number;
  next_at: number | null;
  err: string | null;
}
export interface TtCtx {
  d: TtDeps;
  budget: Budget;
  post: { id: number; caption: string };
  media: Array<{ kind: string; mime: string; public: string; r2_key: string | null }>;
  secrets: string[];
  /** The video's bytes (from R2, or its link). */
  bytes(m: TtCtx["media"][number]): Promise<Uint8Array | null>;
}

const RETRY_MIN = [1, 5, 15];
const later = (r: TtRes, now: number, why: string): TtRes =>
  r.attempts >= RETRY_MIN.length ? { ...r, step: "failed", err: `${why} (tried ${r.attempts + 1} times)` } : { ...r, attempts: r.attempts + 1, next_at: now + RETRY_MIN[r.attempts] * MIN, err: why };
const TOKEN_HELP = "Get a new refresh token (zerobrain/docs/connect-tiktok.md, step 5).";

/** What an error means. `safe` = nothing can have gone public, so an unclear answer may be tried again. */
function onErr(r: TtRes, res: GraphRes & { code: string }, now: number, safe: boolean): TtRes {
  const e = res.err!;
  if (res.code === "spam_risk_too_many_posts" || res.code === "spam_risk_too_many_pending_share" || res.code === "reached_active_user_cap")
    return { ...r, next_at: now + HOUR, err: `waiting: ${e.message}` };
  if (e.kind === "rate") return later(r, now, "TikTok asked me to slow down");
  if (e.kind === "token") return { ...r, step: "failed", err: `TikTok refused the key (${e.message}). ${TOKEN_HELP}` };
  if (e.kind === "transient") return safe ? later(r, now, `TikTok had a problem (${e.message})`) : { ...r, step: "unsure", err: "TikTok did not answer clearly. Check your TikTok profile and drafts before you tap Retry." };
  return { ...r, step: "failed", err: `TikTok: ${e.message}` };
}

async function sentToday(DB: D1Database, now: number): Promise<number> {
  return (await DB.prepare("SELECT COUNT(*) AS n FROM sched_results WHERE platform = 'tiktok' AND step = 'done' AND done_at > ?").bind(now - DAY).first<{ n: number }>())?.n ?? 0;
}

export async function ttStep(c: TtCtx, r: TtRes): Promise<TtRes> {
  const env = c.d.env;
  const now = c.d.now();
  const mode = ttMode(env);
  const miss = ttMissing(env);
  if (miss) return { ...r, step: "failed", err: miss };
  const api = async (path: string, o: TtCallOpts) => {
    if (!c.budget.take()) throw new Stop("out of calls");
    return ttCall(path.startsWith("https://") ? path : `${TT_API}${path}`, o, c.secrets);
  };

  if (r.step === "start") {
    // token (maybe 1) + creator info (direct) + init + upload, all in one tick
    if (c.budget.left < (mode === "direct" ? 4 : 3)) return r;
    if ((await sentToday(c.d.DB, now)) >= (mode === "direct" ? TT_POSTS_PER_DAY : TT_DRAFTS_PER_DAY))
      return { ...r, next_at: now + 30 * MIN, err: `waiting: TikTok allows ${mode === "direct" ? TT_POSTS_PER_DAY : TT_DRAFTS_PER_DAY} ${mode === "direct" ? "posts" : "drafts"} in 24 hours` };
    const video = c.media.find((m) => m.kind === "video");
    if (!video || c.media.length !== 1) return { ...r, step: "failed", err: "TikTok takes one video (photo posts need a website verified with TikTok)." };
    // a lease before the slow part (download, upload): another tick that starts meanwhile skips this row, so the
    // video is never sent twice; a tick that dies frees it after 5 minutes
    const lease = now + 5 * MIN;
    const held = await c.d.DB.prepare("UPDATE sched_results SET next_at = ? WHERE post_id = ? AND platform = 'tiktok' AND step = 'start' AND (next_at IS NULL OR next_at <= ?) RETURNING post_id")
      .bind(lease, r.post_id, now)
      .first();
    if (!held) return r; // another tick has it: change nothing, so its progress is not overwritten
    r = { ...r, next_at: lease };
    const token = await ttAccessToken(c.d, c.budget);
    if (!token) {
      const why = JSON.parse((await kvGet(c.d.DB, META)) ?? "{}")?.err;
      return later(r, now, `I couldn't get a TikTok key${why ? ` (${why})` : ""}`);
    }
    const bytes = await c.bytes(video);
    if (!bytes) return later(r, now, "I couldn't read the video to upload it");
    if (bytes.byteLength > TT_MAX_BYTES) return { ...r, step: "failed", err: "The video is over 64 MB; TikTok uploads here take one piece up to 64 MB." };
    const size = bytes.byteLength;
    const source_info = { source: "FILE_UPLOAD", video_size: size, chunk_size: size, total_chunk_count: 1 };
    let init: GraphRes & { code: string };
    let who = "inbox";
    if (mode === "direct") {
      const info = await api("/v2/post/publish/creator_info/query/", { method: "POST", bearer: token, json: {} });
      if (!info.ok) return onErr(r, info, now, true);
      const privacy = env.TIKTOK_PRIVACY!.trim().toUpperCase();
      const options: string[] = Array.isArray(info.data?.data?.privacy_level_options) ? info.data.data.privacy_level_options : [];
      if (!options.includes(privacy)) return { ...r, step: "failed", err: `TikTok offers this account ${options.join(", ") || "no privacy choices"}, not ${privacy}. Change TIKTOK_PRIVACY.` };
      const d0 = info.data.data;
      who = `direct:${String(d0.creator_username ?? "")}`;
      init = await api("/v2/post/publish/video/init/", {
        method: "POST",
        bearer: token,
        json: {
          post_info: {
            title: c.post.caption.slice(0, TT_TITLE_MAX),
            privacy_level: privacy,
            disable_comment: !!d0.comment_disabled,
            disable_duet: !!d0.duet_disabled,
            disable_stitch: !!d0.stitch_disabled,
            brand_content_toggle: false,
            brand_organic_toggle: false,
          },
          source_info,
        },
      });
      // a direct init that got lost may already be a post: never start a second one blind
      if (!init.ok) return onErr(r, init, now, false);
    } else {
      init = await api("/v2/post/publish/inbox/video/init/", { method: "POST", bearer: token, json: { source_info } });
      if (!init.ok) return onErr(r, init, now, true); // at worst a second draft, which he can delete
    }
    const publishId = String(init.data?.data?.publish_id ?? "");
    const uploadUrl = String(init.data?.data?.upload_url ?? "");
    if (!publishId || !uploadUrl.startsWith("https://")) return { ...r, step: "failed", err: "TikTok's answer had no upload address." };
    const saved: TtRes = { ...r, step: "wait", container_id: publishId, children: who, attempts: 0, next_at: now + MIN, err: null };
    // kept before the upload: if this tick dies during it, the next one checks the status instead of starting again
    await c.d.DB.prepare("UPDATE sched_results SET step = 'wait', container_id = ?, children = ?, attempts = 0, next_at = ?, err = NULL WHERE post_id = ? AND platform = 'tiktok'")
      .bind(publishId, who, saved.next_at, r.post_id)
      .run();
    const up = await api(uploadUrl, {
      method: "PUT",
      body: bytes,
      headers: { "content-type": video.mime || "video/mp4", "content-range": `bytes 0-${size - 1}/${size}` },
      timeoutMs: 120_000,
    });
    // an unclear upload answer is checked through the status call, never uploaded again blind
    if (!up.ok && up.err!.kind !== "transient") return { ...onErr(saved, up, now, true), container_id: publishId };
    return saved;
  }

  if (r.step === "wait" || r.step === "verify") {
    if (c.budget.left < 2) return r;
    const token = await ttAccessToken(c.d, c.budget);
    if (!token) return later(r, now, "I couldn't get a TikTok key to check the upload");
    const s = await api("/v2/post/publish/status/fetch/", { method: "POST", bearer: token, json: { publish_id: r.container_id } });
    if (!s.ok) return onErr(r, s, now, true);
    const st = String(s.data?.data?.status ?? "");
    if (st === "FAILED") return { ...r, step: "failed", err: `TikTok could not use the video (${String(s.data?.data?.fail_reason ?? "no reason given")}).` };
    if (st === "SEND_TO_USER_INBOX") {
      await c.d.send(`📥 TikTok (post #${c.post.id}): the video is in your TikTok inbox as a draft. Open TikTok, tap the notification, paste the caption from the next message, and post it.`);
      await c.d.send(c.post.caption || "(no caption)");
      return { ...r, step: "done", ext_id: r.container_id, err: null };
    }
    if (st === "PUBLISH_COMPLETE") {
      const ids: unknown[] = Array.isArray(s.data?.data?.publicaly_available_post_id) ? s.data.data.publicaly_available_post_id : [];
      const user = (r.children ?? "").startsWith("direct:") ? r.children!.slice(7) : "";
      const id = ids.length ? String(ids[0]) : "";
      return { ...r, step: "done", ext_id: id || r.container_id, permalink: id && user ? `https://www.tiktok.com/@${user}/video/${id}` : null, err: null };
    }
    // still uploading or processing: TikTok can take a few minutes
    if (r.attempts + 1 >= 20) return { ...r, step: "failed", err: "TikTok was still processing the video after 20 minutes. Check your TikTok drafts before you tap Retry." };
    return { ...r, attempts: r.attempts + 1, next_at: now + MIN };
  }
  return r;
}

/** The finished line for /queue's report, when there is no link. */
export function ttDoneNote(r: { children: string | null }): string {
  return r.children === "inbox"
    ? "in your TikTok inbox as a draft: open TikTok, paste the caption sent above, and post it"
    : "posted (TikTok gave no link; until TikTok audits the app, it is visible only to you)";
}

// ---------- /queue check: GET only, never refreshes, never posts ----------

export async function ttCheckLine(d: TtDeps, fmt: (ms: number) => string): Promise<string> {
  const env = d.env;
  if (!ttStarted(env)) return "📋 TikTok: not connected, so I send you the caption at the time and you post it yourself.";
  const miss = ttMissing(env);
  if (miss) return `❌ ${miss}`;
  const mode = ttMode(env) === "direct" ? `posts directly (${env.TIKTOK_PRIVACY!.trim().toUpperCase()})` : "sends videos to your TikTok inbox as drafts";
  const have = await ttStoredAccess(d.DB, env, d.now());
  if (!have) {
    const meta = JSON.parse((await kvGet(d.DB, META)) ?? "{}") as Meta;
    if (meta.err && meta.src === (await fingerprint(env.TIKTOK_REFRESH_TOKEN!.trim()))) return `❌ TikTok: I could not renew the key: ${meta.err}. ${TOKEN_HELP}`;
    const s = await stored(d.DB, env);
    return s ? `🟡 TikTok: connected; it ${mode}. (The short key is renewed at the next post, so I can't show the account name now. That is normal.)` : "🟡 TikTok: keys are set. I test them within a minute; tap Is it connected? again then.";
  }
  const r = await ttCall(`${TT_API}/v2/user/info/?fields=open_id,display_name`, { method: "GET", bearer: have.token }, ttSecrets(env, have.token));
  const scopes = have.scope.split(/[\s,]+/).filter(Boolean);
  const need = ttMode(env) === "direct" ? "video.publish" : "video.upload";
  const can = scopes.length && !scopes.includes(need) ? ` ❌ The key lacks ${need}: approve it again with that scope.` : "";
  const runs = ` TikTok says the connection lasts until ${fmt(have.rexp)}; I renew it myself and tell you if it ever needs you.`;
  if (r.ok) return `✅ TikTok: connected as ${String(r.data?.data?.user?.display_name ?? "you").slice(0, 60)}. It ${mode}.${can}${runs}`;
  if (r.err?.kind === "token" && /scope/i.test(r.code)) return `✅ TikTok: connected (the key works; add user.info.basic to see the account name here). It ${mode}.${can}${runs}`;
  return `❌ TikTok: ${r.err?.kind === "token" ? `the key was refused. ${TOKEN_HELP}` : (r.err?.message ?? "no answer")}`;
}
