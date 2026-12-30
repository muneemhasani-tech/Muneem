// One line per free-skill run in the next 09:00 morning brief (never a message of its own).
// The laptop sends POST /edge/brief/line {"key":"free:<skill>","line":"..."} (laptop key); the brief takes the
// waiting lines once and clears them. A newer line for the same key replaces the older one.

import { kvGet, kvSet } from "./instagram";

export const BRIEF_LINES_KEY = "brief_lines";
const MAX_LINES = 5;
const PHONE = /(?:\+?\s*8\s*8[\s-]*)?0?1[3-9](?:[\s-]*\d){8}\b/;

/** One plain line, or null when it can't go in the brief (empty, a phone number, a link). */
export function cleanLine(raw: unknown): string | null {
  const s = String(raw ?? "").replace(/\s+/g, " ").trim().slice(0, 200);
  if (!s || PHONE.test(s) || /https?:\/\//i.test(s)) return null;
  return s;
}

export function cleanKey(raw: unknown): string | null {
  const k = String(raw ?? "");
  return /^[a-z0-9:_-]{1,60}$/.test(k) ? k : null;
}

export async function addBriefLine(DB: D1Database, key: string, line: string, now: number): Promise<void> {
  const cur: Record<string, { line: string; at: number }> = JSON.parse((await kvGet(DB, BRIEF_LINES_KEY)) ?? "{}");
  cur[key] = { line, at: now };
  const keep = Object.entries(cur).sort((a, b) => b[1].at - a[1].at).slice(0, MAX_LINES);
  await kvSet(DB, BRIEF_LINES_KEY, JSON.stringify(Object.fromEntries(keep)));
}

/** The waiting lines, oldest first; they are cleared (each shows once). */
export async function takeBriefLines(DB: D1Database): Promise<string[]> {
  const cur: Record<string, { line: string; at: number }> = JSON.parse((await kvGet(DB, BRIEF_LINES_KEY)) ?? "{}");
  const lines = Object.values(cur).sort((a, b) => a.at - b.at).map((x) => x.line);
  if (lines.length) await kvSet(DB, BRIEF_LINES_KEY, "{}");
  return lines;
}
