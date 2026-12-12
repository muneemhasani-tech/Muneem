// Pure logic, no Cloudflare bindings: unit-tested in Node.

export interface Incoming {
  /** Message text, a media caption, or a button's callback data ("" for media without a caption). */
  text: string;
  forwarded: boolean;
  /** An edit of an earlier message. */
  edited: boolean;
  /** Kind of attachment (voice, photo, document, ...) the cloud cannot read; null for plain text. */
  media: string | null;
  /** callback_query id when the owner pressed an inline button. */
  callback: string | null;
}

const FORWARD_KEYS = ["forward_origin", "forward_from", "forward_date", "forward_from_chat", "forward_sender_name", "is_automatic_forward"];
export const MEDIA_KEYS = ["voice", "audio", "photo", "document", "video", "video_note", "animation", "sticker", "location", "venue", "contact", "poll"];

/** Telegram update types the webhook must deliver (setWebhook allowed_updates). */
export const ALLOWED_UPDATES = ["message", "edited_message", "callback_query"];

const isOwnerChat = (chat: any, ownerId: number) => chat?.type === "private" && chat?.id === ownerId;

/** Same rule as zerobrain's telegram.rs: only the owner, only in his private chat with the bot. Accepts text,
 *  media (voice, photo, document... with or without caption), edited messages and inline-button presses. */
export function extractOwner(update: any, ownerId: number): Incoming | null {
  const cq = update?.callback_query;
  if (cq) {
    if (cq.from?.id !== ownerId) return null;
    if (cq.message && !isOwnerChat(cq.message.chat, ownerId)) return null;
    return { text: typeof cq.data === "string" ? cq.data : "", forwarded: false, edited: false, media: null, callback: String(cq.id ?? "") };
  }
  const edited = !update?.message && !!update?.edited_message;
  const m = update?.message ?? update?.edited_message;
  if (!m || m.from?.id !== ownerId || !isOwnerChat(m.chat, ownerId)) return null;
  const media = MEDIA_KEYS.find((k) => k in m) ?? null;
  const text = typeof m.text === "string" ? m.text : typeof m.caption === "string" ? m.caption : "";
  if (!text && !media) return null; // service messages (pins, joins...) carry nothing to act on
  return { text, forwarded: FORWARD_KEYS.some((k) => k in m), edited, media, callback: null };
}

export type Route = { kind: "status" } | { kind: "help" } | { kind: "hold" } | { kind: "chat" } | { kind: "ignore_forward" };

/** Commands other than status/help need the laptop (skills, Claude Code, approvals). Plain text goes to the LLM. */
export function route(inc: Incoming): Route {
  if (inc.forwarded) return { kind: "ignore_forward" };
  // the cloud cannot hear voice notes, see photos or run button actions: the laptop handles those
  if (inc.media || inc.callback != null) return { kind: "hold" };
  const t = inc.text.trim();
  if (!t) return { kind: "hold" };
  const cmd = t.startsWith("/") ? t.split(/\s+/)[0].toLowerCase().replace(/@.*$/, "") : "";
  if (cmd === "/status") return { kind: "status" };
  if (cmd === "/start" || cmd === "/help") return { kind: "help" };
  if (cmd) return { kind: "hold" };
  return { kind: "chat" };
}

export const HOLD_TOKEN = "HOLD_FOR_LAPTOP";

export const EDGE_SYSTEM = [
  "You are zerobrain, the assistant of Abdul Muneem, founder of four ventures: MRA Real Estate (Dhaka property brokerage), Student Consultancy (education consulting), InsecTech (Black Soldier Fly biotech: farm metrics and B2B sales) and Aqualight (saltwater battery cleantech: prototype and pilots). Questions may concern any of them; if it is unclear which venture is meant, answer briefly for the likely one and say which you assumed.",
  "The owner's laptop is OFF, so you are running in the cloud with no files, no code tools, no website access and no memory beyond this message.",
  "Answer short, direct, action first, plain English, no filler. Phone screen.",
  `If the request needs files, code, the website, posting, research tools, or Claude Code, reply with exactly ${HOLD_TOKEN} and nothing else.`,
  "Never invent prices, tax rates, lab results, technical specs or legal facts. If unsure, say so in one line.",
].join("\n");

export function isHoldReply(reply: string): boolean {
  return reply.trim().toUpperCase().startsWith(HOLD_TOKEN);
}

export function agoText(ms: number | null, now: number): string {
  if (ms === null) return "never";
  const s = Math.max(0, Math.round((now - ms) / 1000));
  if (s < 90) return `${s}s ago`;
  if (s < 5400) return `${Math.round(s / 60)} min ago`;
  if (s < 172800) return `${Math.round(s / 3600)} h ago`;
  return `${Math.round(s / 86400)} days ago`;
}

/** Laptop online = its poller asked for messages recently AND, once the brain has ever sent a heartbeat
 *  (`brainSeen` not undefined), the brain itself is alive too. A poller without a live brain is offline. */
export function laptopOnline(lastSeen: number | null, now: number, timeoutMs: number, brainSeen?: number | null): boolean {
  const polling = lastSeen !== null && now - lastSeen < timeoutMs;
  if (brainSeen === undefined) return polling;
  return polling && brainAlive(brainSeen, now, timeoutMs);
}

export function statusText(lastSeen: number | null, now: number, timeoutMs: number, held: number, brainSeen?: number | null): string {
  const on = laptopOnline(lastSeen, now, timeoutMs, brainSeen);
  const polling = laptopOnline(lastSeen, now, timeoutMs);
  return [
    on ? "🟢 Laptop online: zerobrain is handling messages." : polling ? "⚠️ Laptop reachable but zerobrain is not responding: cloud mode." : "☁️ Laptop offline: cloud mode.",
    `Laptop last seen: ${agoText(lastSeen, now)}.`,
    brainSeen === undefined ? "" : `zerobrain heartbeat: ${agoText(brainSeen, now)}.`,
    `Waiting for the laptop: ${held} message(s).`,
    on ? "" : "I can answer questions here. Commands and heavy jobs wait until the laptop is back.",
  ].filter(Boolean).join("\n");
}

export const HELP_TEXT = "☁️ Cloud mode (laptop off).\n/status: laptop state and queue.\nPlain questions: answered here.\nCommands, skills and Claude Code jobs: queued, they run when the laptop is back.";

export function heldText(n: number, inc?: Incoming): string {
  const what = inc?.media ? `Your ${mediaName(inc.media)} is` : inc?.callback !== null && inc?.callback !== undefined ? "Your button press is" : "";
  const head = what ? `📥 ${what} queued for the laptop (${n} waiting).` : `📥 Queued for the laptop (${n} waiting).`;
  return `${head} It runs automatically when the laptop is back on.`;
}

/** How an attachment kind reads in a sentence ("voice" -> "voice note"). Same as telegram.rs media_name. */
export function mediaName(kind: string): string {
  return ({ voice: "voice note", video_note: "video message", animation: "GIF" } as Record<string, string>)[kind] ?? kind.replace("_", " ");
}

export const FORWARD_REFUSAL = "Forwarded messages are not acted on. Copy the text into your own message if you want me to work on it.";

/** Split a reply for Telegram (4096 limit), preferring line breaks, then spaces; nothing is lost. */
export function splitMessage(text: string, max = 4000): string[] {
  const out: string[] = [];
  let rest = text;
  while ([...rest].length > max) {
    const chars = [...rest];
    const window = chars.slice(0, max).join("");
    let cut = window.lastIndexOf("\n");
    if (cut < max * 0.5) cut = window.lastIndexOf(" ");
    if (cut < max * 0.5) cut = window.length;
    out.push(window.slice(0, cut).trimEnd());
    rest = rest.slice(cut).replace(/^[\n ]/, "");
  }
  if (rest.trim() || out.length === 0) out.push(rest);
  return out;
}

/** Milliseconds left of a budget that started at `start`. */
export function remaining(start: number, budgetMs: number, now: number): number {
  return Math.max(0, start + budgetMs - now);
}

/** Should a failed primary-model call be tried again, with this much budget left? */
export function shouldRetry(status: number | null, attempt: number, leftMs: number, needMs: number): boolean {
  const transient = status === null || status === 429 || status >= 500;
  return transient && attempt < 1 && leftMs >= needMs;
}

/** Laptop counts as online only when it polled recently AND (once it sends heartbeats) its brain is alive too. */
export function brainAlive(brainSeen: number | null, now: number, timeoutMs: number): boolean {
  return brainSeen !== null && now - brainSeen < timeoutMs;
}

/** Constant-time string compare. */
export function safeEqual(a: string, b: string): boolean {
  if (typeof a !== "string" || typeof b !== "string") return false;
  let diff = a.length ^ b.length;
  const n = Math.max(a.length, b.length);
  for (let i = 0; i < n; i++) diff |= (a.charCodeAt(i) || 0) ^ (b.charCodeAt(i) || 0);
  return diff === 0;
}
