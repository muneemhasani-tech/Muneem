// What ZeroBrain still shows and does while the laptop is off (docs/inhouse/laptop-off.md).
// The laptop sends the cloud a mirror every few minutes (src/brain/mirror.rs): the replies to its read-only commands
// and its posts kit. Here the cloud answers from that mirror, writes and checks posts with the free engines, and
// takes /wrong. Everything in the mirror is data the laptop wrote for display or for checking; none of it is run.

import { parseLearned, type KbSection } from "./kb";

export interface Platform {
  key: string;
  label: string;
  count: number;
  max_chars: number;
  shape: "x" | "threads" | "linkedin";
  no_hashtags: boolean;
}
export interface PostsKit {
  skill: string;
  brand: string;
  platforms: Platform[];
  banned: string[];
  hedges: string[];
  allowed_phrases: string[];
  disclaimer: string | null;
  cta_required: string[];
  repeat_threshold: number;
  messages: Array<{ role: string; content: string }>;
  sources: string;
  recent: Array<{ platform: string; text: string }>;
  last_batch: { date: string; at: number; messages: string[] } | null;
}
export interface Mirror {
  at: number;
  texts: Record<string, string>;
  posts: PostsKit | null;
  /** fact notes the laptop learned from NotebookLM answers (src/kb.rs), read with the built-in ones */
  kb?: KbSection[];
}

/** Commands the cloud answers from the mirror while the laptop is off. */
export const MIRROR_COMMANDS = ["/usage", "/syllabus", "/tasks", "/jobs", "/skills", "/meetings", "/recording", "/notes"];

/** A mirror the laptop sent, checked for shape (anything else is ignored). */
export function parseMirror(raw: unknown): Mirror | null {
  const m = raw as Mirror;
  if (!m || typeof m !== "object" || typeof m.at !== "number" || !m.texts || typeof m.texts !== "object") return null;
  const texts: Record<string, string> = {};
  for (const k of MIRROR_COMMANDS) if (typeof m.texts[k] === "string") texts[k] = m.texts[k].slice(0, 3500);
  const p = m.posts as PostsKit | null;
  const posts = p && Array.isArray(p.platforms) && Array.isArray(p.messages) && p.platforms.length ? p : null;
  return { at: m.at, texts, posts, kb: parseLearned((m as { kb?: unknown }).kb) };
}

/** "3:42 PM" in Dhaka time (the owner's clock). */
export function dhakaTime(ms: number): string {
  return new Date(ms).toLocaleTimeString("en-US", { timeZone: "Asia/Dhaka", hour: "numeric", minute: "2-digit" });
}
function dhakaDay(ms: number): string {
  return new Date(ms + 6 * 3600_000).toISOString().slice(0, 10);
}
function asOf(at: number, now: number): string {
  const day = dhakaDay(at) === dhakaDay(now) ? "today" : dhakaDay(at) === dhakaDay(now - 86400_000) ? "yesterday" : dhakaDay(at);
  return `From your laptop ${day} at ${dhakaTime(at)}; it's off now.`;
}

/** The reply to a mirrored command, or null when the laptop never sent one. */
export function mirrorReply(m: Mirror | null, text: string, now: number): string | null {
  const cmd = text.trim().split(/\s+/)[0].toLowerCase().replace(/@.*$/, "");
  const arg = text.trim().slice(cmd.length).trim();
  if (!m || !MIRROR_COMMANDS.includes(cmd) || arg || !m.texts[cmd]) return null; // "/meetings full x" needs the laptop
  return `${m.texts[cmd]}\n\n_${asOf(m.at, now)}_`;
}

/** /wrong is the laptop's name for /fix. */
export function wrongAsFix(text: string): string | null {
  const m = text.trim().match(/^\/wrong(?:@\S+)?(?:\s+([\s\S]+))?$/i);
  return m ? `/fix ${m[1] ?? ""}`.trim() : null;
}

/** An ask for today's written posts (a command or plain words). */
export function isPostsAsk(text: string, skill = "mra-written-posts"): boolean {
  const t = text.trim().toLowerCase();
  if (t === `/skill ${skill}` || t === `/skill ${skill} run`) return true;
  if (t.startsWith("/")) return false;
  return /\b(give|write|make|draft|create|send|need|get)\b[^.?!]{0,30}\bposts?\b/.test(t) && !/\b(instagram|carousel|visual|image|photo|reel)\b/.test(t);
}

// ---------- the post checks (the same hard rules as the laptop's src/skills/posts.rs) ----------

const isDash = (c: string) => /[\u2012-\u2015\u2212]/.test(c);
function norm(s: string): string {
  const t = s.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean);
  return ` ${t.join(" ")} `;
}
function bannedHit(nt: string, word: string): boolean {
  const w = norm(word).trim();
  if (!w) return false;
  if (w.includes(" ")) return nt.includes(` ${w}`);
  const strip = w.endsWith("e") || w.endsWith("y") ? w.slice(0, -1) : w;
  const stem = [...strip].length >= 4 ? strip : w;
  return nt.split(/\s+/).some((t) => t.startsWith(stem));
}
function unverifiedNumbers(text: string): string[] {
  const out: string[] = [];
  const cs = [...text];
  for (let i = 0; i < cs.length; i++) {
    const c = cs[i], n = cs[i + 1];
    if (/\d/.test(c) && n === "%") out.push(`${c}%`);
    else if (/[$£€]/.test(c) && n && /\d/.test(n)) out.push(`${c}${n}`);
    else if (/\d/.test(c) && (n === "x" || n === "X") && !(cs[i + 2] && /[\p{L}\p{N}]/u.test(cs[i + 2]))) out.push(`${c}x`);
  }
  return out;
}
const paragraphs = (t: string) => t.split("\n\n").map((p) => p.trim()).filter(Boolean);

/** Every hard rule; an empty list means the draft may be shown. */
export function validatePost(text: string, p: Platform, k: PostsKit): string[] {
  const t = text.trim();
  if (!t) return ["empty post"];
  const v: string[] = [];
  if ([...t].some(isDash)) v.push("contains an em/en dash: use a full stop, comma or colon");
  const n = [...t].length;
  if (n > p.max_chars) v.push(`${n} chars, limit ${p.max_chars} for ${p.label}`);
  let nt = norm(t);
  for (const a of k.allowed_phrases ?? []) {
    const na = norm(a);
    if (na.trim()) while (nt.includes(na)) nt = nt.replace(na, " ");
  }
  for (const b of k.banned ?? []) if (bannedHit(nt, b)) v.push(`uses banned word '${b}'`);
  for (const h of k.hedges ?? []) if (nt.includes(` ${norm(h).trim()} `)) v.push(`hedges with '${h}'`);
  const disclaimed = !!k.disclaimer && t.toLowerCase().includes(k.disclaimer.toLowerCase());
  const nums = unverifiedNumbers(t).filter((x) => !(disclaimed && x.endsWith("%")));
  if (nums.length) v.push(`statistic-like claim (${nums.join(", ")}) cannot be verified${k.disclaimer && nums.some((x) => x.endsWith("%")) ? `: a rate or fee needs the sentence '${k.disclaimer}'` : ": no invented numbers"}`);
  if (k.cta_required?.length && !k.cta_required.some((c) => t.toLowerCase().includes(c.toLowerCase()))) v.push(`must end with a call to action containing ${k.cta_required.join(" or ")}`);
  if (p.no_hashtags && t.includes("#")) v.push(`no hashtags on ${p.label}`);
  const paras = paragraphs(t);
  if (p.shape === "x") {
    if (t.split("\n").filter((l) => l.trim()).length > 2) v.push("X posts are one or two punchy lines");
  } else if (p.shape === "threads") {
    if (paras.length < 3 || paras.length > 5) v.push(`Threads needs a hook line plus 2-4 short paragraphs (found ${paras.length} blocks separated by blank lines)`);
  } else {
    const first = t.split("\n")[0] ?? "";
    if ([...first].length > 150) v.push("first line is too long to hook (max 150 chars)");
    if (paras.length >= 3) {
      const last = paras[paras.length - 1], body = paras.slice(0, -1);
      const tags = last.split(/\s+/).filter(Boolean);
      if (tags.length < 3 || tags.length > 5 || !tags.every((w) => w.startsWith("#") && w.length > 1)) v.push("end with 3-5 hashtags alone on the last line");
      if (body.some((x) => x.includes("#"))) v.push("hashtags belong only on their own final line");
      if (body.some((x) => [...x].length > 400)) v.push("paragraphs must be short (max 400 chars)");
    } else v.push("LinkedIn needs a first line, short paragraphs and a final hashtag line");
  }
  return v;
}

function wordsSet(s: string): Set<string> {
  const urlLike = (w: string) => /^(https?:|www\.)/.test(w) || w.includes("/") || /\.[a-z]{2,}[.,!?]*$/.test(w);
  const out = new Set<string>();
  for (const w of s.split(/\s+/)) {
    if (!w || w.startsWith("#") || urlLike(w)) continue;
    for (const x of w.toLowerCase().split(/[^\p{L}\p{N}]+/u)) if ([...x].length >= 3) out.add(x);
  }
  return out;
}
export function similarity(a: string, b: string): number {
  const x = wordsSet(a), y = wordsSet(b);
  if (!x.size || !y.size) return 0;
  let both = 0;
  for (const w of x) if (y.has(w)) both++;
  return both / (x.size + y.size - both);
}

/** Money and percentages in a text: "৳76 lakh" = 7,600,000; "BDT 40,000" = 40,000; "1.5%" = percent 1.5. */
export function figures(text: string): { money: number[]; percents: number[] } {
  const money: number[] = [], percents: number[] = [];
  const unit = (u: string | undefined) => (!u ? 1 : /^(cr|crore)/i.test(u) ? 1e7 : /^(lakh|lac|l)\b/i.test(u) ? 1e5 : /^k$/i.test(u) ? 1e3 : 1);
  for (const m of text.matchAll(/(?:৳|BDT|Tk\.?|taka)\s*([\d][\d,]*(?:\.\d+)?)\s*(crore|cr|lakh|lac|k)?/gi)) money.push(Number(m[1].replace(/,/g, "")) * unit(m[2]));
  for (const m of text.matchAll(/([\d][\d,]*(?:\.\d+)?)\s*(crore|cr|lakh|lac)\b/gi)) money.push(Number(m[1].replace(/,/g, "")) * unit(m[2]));
  for (const m of text.matchAll(/(\d+(?:\.\d+)?)\s*%/g)) percents.push(Number(m[1]));
  return { money, percents };
}
const near = (a: number, b: number) => Math.abs(a - b) <= Math.max(1, Math.abs(b) * 0.005);

/** Money or percentages in a post that the brand notes don't have. */
export function unbackedFigures(text: string, sources: string): string[] {
  const src = figures(sources), f = figures(text);
  const out: string[] = [];
  for (const v of f.money) if (!src.money.some((a) => near(v, a))) out.push(`BDT ${v.toLocaleString("en-US")}`);
  for (const v of f.percents) if (!src.percents.some((a) => Math.abs(a - v) < 1e-9)) out.push(`${v}%`);
  return [...new Set(out)];
}

/** The model's JSON: { "<platform key>": [{ "topic", "text" }] }. */
export function parsePosts(reply: string): Record<string, Array<{ topic: string; text: string }>> | null {
  const s = reply.replace(/^```(?:json)?\s*/i, "").replace(/```\s*$/, "");
  const i = s.indexOf("{"), j = s.lastIndexOf("}");
  if (i < 0 || j <= i) return null;
  try {
    const o = JSON.parse(s.slice(i, j + 1));
    const out: Record<string, Array<{ topic: string; text: string }>> = {};
    for (const [k, v] of Object.entries(o)) if (Array.isArray(v)) out[k] = v.filter((x: any) => x && typeof x.text === "string").map((x: any) => ({ topic: String(x.topic ?? ""), text: String(x.text) }));
    return out;
  } catch {
    return null;
  }
}

export interface PostsDeps {
  /** One engine call (JSON wanted); null when no engine answered. */
  write: (messages: Array<{ role: string; content: string }>) => Promise<string | null>;
  now: number;
  /** The batch already handed out (its `at`), so the laptop's batch is given once. */
  servedAt: number;
}

export interface PostsResult {
  messages: string[];
  /** The laptop batch handed out, to remember. */
  served?: number;
}

/** Today's posts while the laptop is off: the laptop's newest batch if it hasn't been handed out and is from today or
 *  yesterday; otherwise new drafts from the laptop's own prompt, checked here with the same rules, one repair round. */
export async function cloudPosts(k: PostsKit, d: PostsDeps): Promise<PostsResult> {
  const b = k.last_batch;
  const fresh = b && Array.isArray(b.messages) && b.messages.length && b.at > d.servedAt && d.now - b.at < 36 * 3600_000;
  if (fresh) return { messages: [`Your laptop made these on ${dhakaDay(b!.at)} at ${dhakaTime(b!.at)} and they haven't been sent before.`, ...b!.messages.slice(0, 12)], served: b!.at };

  const have: Record<string, Array<{ topic: string; text: string }>> = {};
  const problems: Record<string, string[]> = {};
  let messages = k.messages;
  for (let round = 0; round < 2; round++) {
    const reply = await d.write(messages);
    const parsed = reply ? parsePosts(reply) : null;
    if (!parsed) break;
    for (const p of k.platforms) {
      for (const post of parsed[p.key] ?? []) {
        if ((have[p.key]?.length ?? 0) >= p.count) break;
        const text = post.text.trim();
        const issues = validatePost(text, p, k);
        const others = [...(have[p.key] ?? []).map((x) => x.text), ...k.recent.filter((r) => r.platform === p.key).map((r) => r.text)];
        if (others.some((o) => similarity(o, text) >= (k.repeat_threshold || 0.6))) issues.push("too similar to a recent post");
        const unbacked = unbackedFigures(text, k.sources);
        if (unbacked.length) issues.push(`states ${unbacked.join(", ")} which is not in the brand notes`);
        if (issues.length) (problems[p.key] ??= []).push(issues.join("; "));
        else (have[p.key] ??= []).push({ topic: post.topic, text });
      }
    }
    const need = k.platforms.filter((p) => (have[p.key]?.length ?? 0) < p.count);
    if (!need.length) break;
    const shape = `{${need.map((p) => `"${p.key}":[{"topic":"3-6 word angle","text":"the post"}]`).join(",")}}`;
    const ask = need.map((p) => `Need ${p.count - (have[p.key]?.length ?? 0)} more for ${p.label} (${p.key}). Problems seen: ${(problems[p.key] ?? []).slice(0, 4).join(" | ")}`).join("\n");
    messages = [k.messages[0], { role: "user", content: `${k.messages[1]?.content ?? ""}\n\nSome drafts failed the rules. Reply with ONLY a JSON object of this shape: ${shape}\n${ask}` }];
  }
  const out: string[] = [];
  for (const p of k.platforms) {
    const list = have[p.key] ?? [];
    if (!list.length) continue;
    if (p.shape === "linkedin") list.forEach((x, i) => out.push(`${p.label} ${i + 1} of ${list.length}\n\n${x.text}`));
    else out.push(`${p.label}\n\n${list.map((x, i) => `${i + 1}. ${x.text}`).join("\n\n")}`);
  }
  const total = k.platforms.reduce((s, p) => s + p.count, 0), got = Object.values(have).reduce((s, l) => s + l.length, 0);
  if (!got) return { messages: ["I couldn't write posts that pass your rules just now. Try again in a few minutes, or when the laptop is on."] };
  out.unshift(`Written in the cloud with your laptop's rules: ${got} of ${total} drafts passed every check, including the figures in your notes.`);
  return { messages: out };
}

// ---------- meeting notes from a recording, in the cloud ----------

/** The laptop's own notes prompt (src/meetings.rs SUMMARY_PROMPT). */
export const NOTES_SYSTEM =
  'You write meeting notes for the owner. In the transcript, "Me" is the owner and "Them" is everyone else on the call; a transcript without labels is one recording of everyone. Reply with JSON only, nothing before or after it, in this shape:\n{"title": "a short title", "summary": ["at most 5 short lines"], "decisions": ["each decision made"], "action_items": [{"what": "the task", "owner": "who will do it, Me for the owner, empty if not said", "due": "the date or time as said, empty if not said"}]}\nUse only what the transcript says; never invent a decision, an owner or a date. Write in English even when the meeting was in Bangla, and keep names as they were said. The transcript was made by a machine and may have wrong words; where a part makes no sense, leave it out.';

/** A recording sent with the caption "notes" (or replied to with "notes"). */
export function wantsNotes(update: any): boolean {
  const m = update?.message ?? update?.edited_message;
  const cap = typeof m?.caption === "string" ? m.caption : typeof m?.text === "string" && m?.reply_to_message ? m.text : "";
  return /^\s*notes\b/i.test(cap);
}

/** The notes as the owner reads them, from the model's JSON (null when unusable). */
export function renderNotes(reply: string): string | null {
  const s = reply.replace(/^[\s\S]*?(\{)/, "$1");
  const j = s.lastIndexOf("}");
  let o: any;
  try {
    o = JSON.parse(s.slice(0, j + 1));
  } catch {
    return null;
  }
  const list = (v: unknown) => (Array.isArray(v) ? v : typeof v === "string" ? v.split("\n") : []).map((x: any) => String(typeof x === "string" ? x : x?.text ?? "").replace(/^[\s\-*•]+/, "").trim()).filter(Boolean);
  const summary = list(o.summary).slice(0, 5), decisions = list(o.decisions).slice(0, 10);
  const items = (Array.isArray(o.action_items) ? o.action_items : []).slice(0, 15).map((a: any) => {
    const who = String(a?.owner ?? "").trim(), due = String(a?.due ?? "").trim();
    return `${String(a?.what ?? "").trim()}${who ? ` (${who === "Me" ? "you" : who})` : ""}${due ? `, by ${due}` : ""}`;
  }).filter((x: string) => x.length > 2);
  if (!summary.length && !decisions.length && !items.length) return null;
  const out = [String(o.title || "Meeting notes").trim(), ""];
  if (summary.length) out.push(...summary.map((x) => `• ${x}`), "");
  out.push("Decisions:", ...(decisions.length ? decisions.map((x) => `• ${x}`) : ["• None recorded"]), "");
  out.push("Action items:", ...(items.length ? items.map((x: string) => `• ${x}`) : ["• None recorded"]));
  out.push("", "_Made in the cloud from the recording. Your laptop keeps the full notes when it is on._");
  return out.join("\n");
}
