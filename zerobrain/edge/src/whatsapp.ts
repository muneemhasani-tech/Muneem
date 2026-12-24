// WhatsApp Cloud API replies (docs/connect-whatsapp.md). Off until he sets the four WA_* secrets AND sends /ig wa on.
//
// - Meta calls /wa/webhook. GET is the one-time check (hub.verify_token must equal WA_VERIFY_TOKEN). POST carries
//   messages, signed with the app secret in X-Hub-Signature-256: a missing or wrong signature is refused, and with no
//   secret set every call is refused (fail closed: an empty key would let anyone forge one).
// - A signed POST only stores the text messages (ext_id wa:<message id>, UNIQUE, so Meta's retries are stored once)
//   and answers 200 at once. The every-minute cron then runs them through the same engine as Instagram and Facebook
//   (instagram.ts): keyword reply or AI draft, a Telegram card with Send / Edit / Skip, the one stop switch.
// - WhatsApp allows a business's own words only within 24 hours of the person's last message; instagram.ts checks
//   that in deliver() and refuses on the card. Templates (the paid way to write after that) are never sent.
// - A reply WhatsApp accepted but later could not deliver (statuses[] "failed") is told to him once on Telegram.
// - Message bodies and phone numbers are never logged.

import { addEvent, igSchema, modeOf, redact, seenUser, tokensOf, waReady, type IgDeps } from "./instagram";
import { safeEqual } from "./logic";

/** Meta's webhook bodies are small; anything bigger is not from Meta. */
export const WA_MAX_BODY = 256 * 1024;
const enc = new TextEncoder();

const hex = (u: Uint8Array) => [...u].map((b) => b.toString(16).padStart(2, "0")).join("");

/** The X-Hub-Signature-256 value Meta would send for this exact body: "sha256=" + HMAC-SHA256(app secret, body). */
export async function waSignature(secret: string, body: Uint8Array): Promise<string> {
  const key = await crypto.subtle.importKey("raw", enc.encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  return `sha256=${hex(new Uint8Array(await crypto.subtle.sign("HMAC", key, body)))}`;
}

/** True only for a well-formed signature that matches, computed over the raw bytes as they arrived. */
export async function waSignatureOk(secret: string | undefined, header: string | null, body: Uint8Array): Promise<boolean> {
  if (!secret?.trim() || !header || !/^sha256=[0-9a-f]{64}$/i.test(header.trim())) return false;
  return safeEqual(header.trim().toLowerCase(), await waSignature(secret.trim(), body));
}

export interface WaMsg {
  id: string;
  from: string;
  name: string | null;
  text: string | null;
  at: number;
}

/** The inbound messages for this business number. Delivery receipts (statuses), other numbers' events and
 *  messages with no phone number are left out; non-text messages come back with text null (they still open the
 *  24 hour window). Timestamps are unix seconds as strings. */
export function parseWaWebhook(body: any, phoneNumberId: string): WaMsg[] {
  const out: WaMsg[] = [];
  if (body?.object !== "whatsapp_business_account" || !Array.isArray(body.entry)) return out;
  for (const entry of body.entry) {
    for (const ch of Array.isArray(entry?.changes) ? entry.changes : []) {
      const v = ch?.value;
      if (ch?.field !== "messages" || !v || String(v.metadata?.phone_number_id ?? "") !== phoneNumberId) continue;
      const names = new Map<string, string>();
      for (const c of Array.isArray(v.contacts) ? v.contacts : []) if (c?.wa_id && c?.profile?.name) names.set(String(c.wa_id), String(c.profile.name).slice(0, 80));
      for (const m of Array.isArray(v.messages) ? v.messages : []) {
        const from = String(m?.from ?? "");
        const sec = Number(m?.timestamp);
        if (!m?.id || !/^\d{6,20}$/.test(from) || !Number.isFinite(sec) || sec <= 0) continue;
        const text = m.type === "text" && typeof m.text?.body === "string" && m.text.body.trim() ? m.text.body : null;
        out.push({ id: String(m.id), from, name: names.get(from) ?? null, text, at: sec * 1000 });
      }
    }
  }
  return out;
}

export interface WaFail {
  id: string;
  to: string;
  code: number;
  title: string;
}

/** Replies that WhatsApp accepted but later could not deliver: Meta reports them as statuses[] with status
 *  "failed" and errors[] (the send call itself answered 200). Sent, delivered and read receipts are left out. */
export function parseWaFailures(body: any, phoneNumberId: string): WaFail[] {
  const out: WaFail[] = [];
  if (body?.object !== "whatsapp_business_account" || !Array.isArray(body.entry)) return out;
  for (const entry of body.entry)
    for (const ch of Array.isArray(entry?.changes) ? entry.changes : []) {
      const v = ch?.value;
      if (ch?.field !== "messages" || String(v?.metadata?.phone_number_id ?? "") !== phoneNumberId) continue;
      for (const s of Array.isArray(v.statuses) ? v.statuses : []) {
        if (s?.status !== "failed" || !s.id) continue;
        const e = Array.isArray(s.errors) ? s.errors[0] : null;
        out.push({ id: String(s.id), to: String(s.recipient_id ?? "").replace(/\D/g, "").slice(0, 20), code: Number(e?.code ?? 0), title: String(e?.title ?? e?.message ?? "no reason given").replace(/\s+/g, " ").slice(0, 160) });
      }
    }
  return out;
}

/** One line for him: who did not get it, WhatsApp's reason, and what it means in plain words. */
export function waFailText(f: WaFail, secrets: string[]): string {
  const why =
    f.code === 131047
      ? " Their 24 hour window had closed, so only a paid template could reach them, and I never send those."
      : f.code === 131042
        ? " This is a payment problem on the WhatsApp account: the free 1,000 replies a month may be used up and no card is on file. Check WhatsApp Manager."
        : "";
  return redact(`⚠️ WhatsApp did not deliver your reply to ${f.to ? `+${f.to}` : "a customer"}: ${f.title}${f.code ? ` (code ${f.code})` : ""}.${why} Nothing was sent again.`, secrets);
}

const plain = (text: string, status: number) => new Response(text, { status, headers: { "content-type": "text/plain" } });

/** GET /wa/webhook: Meta's one-time check. Echo hub.challenge only when the verify word matches a set secret. */
export function waVerify(url: URL, verifyToken: string | undefined): Response {
  const mode = url.searchParams.get("hub.mode");
  const token = url.searchParams.get("hub.verify_token") ?? "";
  const challenge = url.searchParams.get("hub.challenge") ?? "";
  if (!verifyToken?.trim() || mode !== "subscribe" || !safeEqual(token, verifyToken.trim())) return plain("forbidden", 403);
  return plain(challenge.slice(0, 200), 200);
}

/** POST /wa/webhook: check the signature on the raw bytes, then store new text messages if WhatsApp is on. */
export async function waReceive(req: Request, d: IgDeps): Promise<Response> {
  const secret = d.env.WA_APP_SECRET;
  if (!secret?.trim()) return plain("forbidden", 403);
  const len = Number(req.headers.get("content-length") ?? 0);
  if (len > WA_MAX_BODY) return plain("too large", 413);
  const raw = new Uint8Array(await req.arrayBuffer());
  if (raw.byteLength > WA_MAX_BODY) return plain("too large", 413);
  if (!(await waSignatureOk(secret, req.headers.get("x-hub-signature-256"), raw))) return plain("forbidden", 403);
  let body: any;
  try {
    body = JSON.parse(new TextDecoder().decode(raw));
  } catch {
    return plain("ok", 200); // signed but unreadable: nothing to do, and a retry would not help
  }
  // switched off (the default) or not fully set up: answer 200 so Meta does not retry, and keep nothing
  if (!waReady(d.env)) return plain("ok", 200);
  await igSchema(d.DB);
  // a reply WhatsApp accepted but could not deliver is told to him (even if he switched WhatsApp off since)
  for (const f of parseWaFailures(body, d.env.WA_PHONE_NUMBER_ID!.trim())) {
    const claimed = await d.DB.prepare("INSERT OR IGNORE INTO kv (k, v) VALUES (?, ?)").bind(`wa_fail_${f.id}`, String(d.now())).run();
    if (claimed.meta?.changes) await d.send(waFailText(f, tokensOf(d.env)));
  }
  if ((await modeOf(d.DB, "whatsapp")) === "off") return plain("ok", 200);
  for (const m of parseWaWebhook(body, d.env.WA_PHONE_NUMBER_ID!.trim())) {
    const uid = `wa:${m.from}`;
    if (m.text) await addEvent(d, "whatsapp", { ext_id: `wa:${m.id}`, kind: "dm", media_id: null, user_id: uid, username: m.name, text: m.text, at: m.at });
    await seenUser(d, uid, m.name, m.at);
  }
  return plain("ok", 200);
}
