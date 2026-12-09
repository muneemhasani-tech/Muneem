// Pure logic, no Cloudflare bindings: unit-tested in Node.

export interface Incoming {
  text: string;
  forwarded: boolean;
}

const FORWARD_KEYS = ["forward_origin", "forward_from", "forward_date", "forward_from_chat", "forward_sender_name", "is_automatic_forward"];

/** Same rule as zerobrain's telegram.rs: only a private chat with the owner, text only. */
export function extractOwner(update: any, ownerId: number): Incoming | null {
  const m = update?.message;
  if (!m || typeof m.text !== "string") return null;
  if (m.from?.id !== ownerId || m.chat?.type !== "private" || m.chat?.id !== ownerId) return null;
  return { text: m.text, forwarded: FORWARD_KEYS.some((k) => k in m) };
}

export type Route = { kind: "status" } | { kind: "help" } | { kind: "hold" } | { kind: "chat" } | { kind: "ignore_forward" };

/** Commands other than status/help need the laptop (skills, Claude Code, approvals). Plain text goes to the LLM. */
export function route(inc: Incoming): Route {
  if (inc.forwarded) return { kind: "ignore_forward" };
  const t = inc.text.trim();
  const cmd = t.startsWith("/") ? t.split(/\s+/)[0].toLowerCase().replace(/@.*$/, "") : "";
  if (cmd === "/status") return { kind: "status" };
  if (cmd === "/start" || cmd === "/help") return { kind: "help" };
  if (cmd) return { kind: "hold" };
  return { kind: "chat" };
}

export const HOLD_TOKEN = "HOLD_FOR_LAPTOP";

export const EDGE_SYSTEM = [
  "You are zerobrain, the assistant of MRA Real Estate (Dhaka property brokerage). The owner's laptop is OFF, so you are running in the cloud with no files, no code tools, no website access and no memory beyond this message.",
  "Answer short, direct, action first, plain English, no filler. Phone screen.",
  `If the request needs files, code, the website, posting, research tools, or Claude Code, reply with exactly ${HOLD_TOKEN} and nothing else.`,
  "Never invent prices, tax rates or legal facts. If unsure, say so in one line.",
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

export function laptopOnline(lastSeen: number | null, now: number, timeoutMs: number): boolean {
  return lastSeen !== null && now - lastSeen < timeoutMs;
}

export function statusText(lastSeen: number | null, now: number, timeoutMs: number, held: number): string {
  const on = laptopOnline(lastSeen, now, timeoutMs);
  return [
    on ? "🟢 Laptop online: zerobrain is handling messages." : "☁️ Laptop offline: cloud mode.",
    `Laptop last seen: ${agoText(lastSeen, now)}.`,
    `Waiting for the laptop: ${held} message(s).`,
    on ? "" : "I can answer questions here. Commands and heavy jobs wait until the laptop is back.",
  ].filter(Boolean).join("\n");
}

export const HELP_TEXT = "☁️ Cloud mode (laptop off).\n/status: laptop state and queue.\nPlain questions: answered here.\nCommands, skills and Claude Code jobs: queued, they run when the laptop is back.";

export function heldText(n: number): string {
  return `📥 Queued for the laptop (${n} waiting). It runs automatically when the laptop is back on.`;
}

/** Constant-time string compare. */
export function safeEqual(a: string, b: string): boolean {
  if (typeof a !== "string" || typeof b !== "string") return false;
  let diff = a.length ^ b.length;
  const n = Math.max(a.length, b.length);
  for (let i = 0; i < n; i++) diff |= (a.charCodeAt(i) || 0) ^ (b.charCodeAt(i) || 0);
  return diff === 0;
}
