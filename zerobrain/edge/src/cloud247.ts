// More of ZeroBrain's daily work done by the free cloud Worker, so it runs 24/7 with the laptop off and no paid
// server (31 Dec 2026; the owner has no credit card, so no free cloud server can be opened).
//
// - Repeating cloud jobs: "/every mon 9:00 <ask>" (or the plain words "every Monday 9 AM <ask>") saves the ask as a
//   repeating reminder whose text starts with JOB_PREFIX. When it comes due, the cron starts a cloud job (work.ts)
//   instead of sending a reminder, so the answer arrives with the laptop off.
// - /tidy for the shared memory in D1: repeated facts are merged (the copies are forgotten, a journal keeps them),
//   and /tidy restore <name> brings one back. The laptop's own /tidy does the same to its files when it is on.
// - Leads for cloud jobs: a job can read the last 7 days of Instagram, Facebook and WhatsApp leads (no phone numbers).

import { parseWhen, type Repeat } from "./extras";

export const JOB_PREFIX = "JOB|";
export const EVERY_USAGE =
  "Usage: /every <day> <time> <what to do>\nExamples:\n/every mon 9:00 summarise last week's new leads\n/every day 8:00 list today's land checks to do\n/every fri 17:00 draft next week's three posts";

export type Every = { due: number; repeat: Exclude<Repeat, null>; ask: string } | { error: string };

/** "/every mon 9:00 summarise the leads": only repeating times (every day / every <weekday>) are allowed. */
export function parseEvery(arg: string, now: number, off: number): Every {
  const a = arg.trim();
  if (!a) return { error: EVERY_USAGE };
  const w = parseWhen(/^every\s/i.test(a) ? a : `every ${a}`, now, off);
  if ("error" in w) return { error: w.error.includes("/remind") ? EVERY_USAGE : w.error };
  if (!w.repeat) return { error: EVERY_USAGE };
  if (w.rest.length < 4) return { error: "Say what the job should do, like: /every mon 9:00 summarise last week's leads" };
  return { due: w.due, repeat: w.repeat, ask: w.rest };
}

export const isJob = (text: string) => text.startsWith(JOB_PREFIX);
export const jobAsk = (text: string) => text.slice(JOB_PREFIX.length);
/** How a repeating job shows in /reminders. */
export const jobLabel = (text: string) => `🛠 job: ${jobAsk(text)}`;

/** Plain words: "every Monday 9 AM send me a summary of new leads" (a whole message that starts with a repeating
 *  time and is not a reminder) becomes "/every Monday 9 AM send me a summary of new leads". */
export function plainEvery(raw: string): string | null {
  const m = raw.match(/^(?:please\s+)?every\s+(day|sun|mon|tue|wed|thu|fri|sat)[a-z]*\s+(?:at\s+)?\d{1,2}(?:[:.]\d{2})?\s*(?:am|pm)?\s+\S/i);
  if (!m) return null;
  const body = raw.replace(/^please\s+/i, "");
  if (/\bremind\b/i.test(body)) return null; // "every day 8:00 remind me ..." stays a reminder
  return `/every ${body.replace(/^every\s+/i, "")}`;
}

// ---------- /tidy for D1 memory ----------

export interface FactRow {
  slug: string;
  text: string;
  rev: number;
}

const norm = (s: string) =>
  s
    .toLowerCase()
    .normalize("NFC")
    .replace(/[^\p{L}\p{N}\s]/gu, " ")
    .replace(/\s+/g, " ")
    .trim();

/** Which facts are copies of another. A copy is a fact whose words, once case and punctuation are set aside, are
 *  the same as another's, or are wholly inside a longer fact (at least 12 characters, so "yes" never swallows a
 *  fact). The kept fact is the longest; among equals, the oldest (lowest revision). */
export function tidyPlan(facts: FactRow[]): Array<{ drop: string; keep: string }> {
  const rows = facts.map((f) => ({ ...f, n: norm(f.text) })).filter((f) => f.n);
  rows.sort((a, b) => b.n.length - a.n.length || a.rev - b.rev);
  const kept: typeof rows = [];
  const out: Array<{ drop: string; keep: string }> = [];
  for (const f of rows) {
    const into = kept.find((k) => k.n === f.n || (f.n.length >= 12 && ` ${k.n} `.includes(` ${f.n} `)));
    if (into) out.push({ drop: f.slug, keep: into.slug });
    else kept.push(f);
  }
  return out;
}

// ---------- leads for cloud jobs ----------

export interface LeadRow {
  username: string | null;
  keyword: string;
  comment: string;
  channel: string | null;
  status: string;
  at: number;
}

/** The leads a cloud job may read: counts by channel and keyword, then the newest 15 (name, keyword, words). Phone
 *  numbers are never included, and lead text is labelled as data. */
export function leadsText(rows: LeadRow[], days = 7): string {
  if (!rows.length) return `No new leads in the last ${days} days.`;
  const by = new Map<string, number>();
  for (const r of rows) {
    const k = `${r.channel || "instagram"} · ${r.keyword}`;
    by.set(k, (by.get(k) ?? 0) + 1);
  }
  const counts = [...by.entries()].sort((a, b) => b[1] - a[1]).map(([k, n]) => `${k}: ${n}`);
  const newest = rows.slice(0, 15).map((r) => `- ${r.username ? "@" + r.username : "someone"} (${r.channel || "instagram"}, ${r.keyword}, ${r.status}): ${r.comment.replace(/\+?\d[\d\s-]{7,}\d/g, "[number]").slice(0, 160)}`);
  return [`${rows.length} leads in the last ${days} days.`, ...counts, "", "Newest:", ...newest].join("\n");
}
