// MRA's one rulebook for written content (30 Dec 2026), checked in code. Pure: no D1, no network.
//
// The single source for caption, post, hook, script, CTA and blog-brief rules. Built from:
// - MRA-Realestate/content/caption-rulebook.md, section 5 (hard rules) and section 3 (platform table)
// - the master content rulebook (mktg-00) and its pre-post checklist (mktg-16), for the parts text can show
// - zerobrain/skills/mra-written-posts/skill.json: banned words, the disclaimer, "plain URL, no keyword" on posts
// - the HUMPS script formula, which wins over mktg-00's other script structures (MRA's Data Center says so)
//
// check() returns the rules a text breaks, each in plain words; an empty list means it passes. The same check is
// meant for captions (voice.ts), the ads advisor, SEO hints, the daily posts and the content tools (mktg.ts).
//
// Where the sources disagree, this module settles it (and says so here, so a change is one edit):
// - The disclaimer: skill.json says "Rates can change. Verify before you pay."; voice.ts says "Rules can change...".
//   Both are accepted; the written one is DISCLAIMER (skill.json's).
// - Instagram hashtags: mktg-00 (Sturm rule 8) says none, the caption rulebook says 5 to 7. The caption rulebook is
//   the owner's newer, MRA-specific rule, so 5 to 7.
// - Trigger words ("Comment FLAT"): fine in video captions (the caption rulebook), never in written posts
//   (skill.json: X, Threads and LinkedIn get the plain URL), and never on X or LinkedIn captions.
// - Raw links: never on Instagram or TikTok ("link in bio"); required on written posts (mrarealestatebd.com).
// - Hooks: a written hook is 8 words or fewer in ALL CAPS; a spoken hook is 12 words or fewer, not in caps.
// - Scripts keep the lead CTA out of the spoken words (HUMPS stage S), so "CTA at the end" is not checked on them.
// - Leasing: the caption rulebook and voice.ts allow "luxury residential rentals and full building leases". The owner
//   settled it on 30 Dec 2026: commercial leasing only, no residential rentals of any kind. This module follows him;
//   voice.ts still carries the old line until the captions branch switches to rulesFor().

import { guardPrices } from "./figures";

export type Platform = "facebook" | "instagram" | "threads" | "youtube" | "tiktok" | "linkedin" | "x" | "whatsapp" | "carousel" | "story" | "any";
/** caption = text under a video; post = a written post (no video); hook = a written (on-screen) hook;
 *  spoken = a spoken line; script = a whole spoken script; cta = a call-to-action line; blog = blog brief text */
export type TextKind = "caption" | "post" | "hook" | "spoken" | "script" | "cta" | "blog";

export type RuleId =
  | "em_dash" | "banned" | "same_road" | "developer" | "promise" | "rates_line" | "invented_price" | "invented_rate"
  | "rentals" | "raw_url" | "keyword_here" | "cta_end" | "no_site" | "hook_long" | "hook_caps" | "spoken_long"
  | "too_long" | "hashtags" | "emoji" | "exclaim" | "empty";

export interface Broken {
  rule: RuleId;
  /** plain words for the owner and the repair prompt */
  say: string;
}

/** serious = a trust or legal risk: /score marks it "rework", /review fails it. */
export const RULES: Record<RuleId, { name: string; serious: boolean }> = {
  em_dash: { name: "No em dashes", serious: false },
  banned: { name: "No banned words", serious: false },
  same_road: { name: "Never say \"same road\"", serious: false },
  developer: { name: "Developers described neutrally", serious: true },
  promise: { name: "No promised returns or price predictions", serious: true },
  rates_line: { name: "A tax, fee or rate carries the line \"Rates can change. Verify before you pay.\"", serious: true },
  invented_price: { name: "No price that is not in your text", serious: true },
  invented_rate: { name: "No rate or percent that is not in your text", serious: true },
  rentals: { name: "No residential rentals: MRA leases commercial space only", serious: true },
  raw_url: { name: "No raw link on Instagram or TikTok (say \"link in bio\")", serious: false },
  keyword_here: { name: "No comment-a-word call to action here", serious: false },
  cta_end: { name: "Ends with a call to action", serious: false },
  no_site: { name: "Names mrarealestatebd.com", serious: false },
  hook_long: { name: "Written hook 8 words or fewer", serious: false },
  hook_caps: { name: "Written hook in ALL CAPS", serious: false },
  spoken_long: { name: "Spoken line 12 words or fewer", serious: false },
  too_long: { name: "Fits the platform's length", serious: false },
  hashtags: { name: "Right number of hashtags", serious: false },
  emoji: { name: "No emoji", serious: false },
  exclaim: { name: "No exclamation marks", serious: false },
  empty: { name: "Not empty", serious: false },
};

export const DISCLAIMER = "Rates can change. Verify before you pay.";
const DISCLAIMER_RE = /\b(rates?|rules)\s+can\s+change[.,;:]?\s*verify(\s+before\s+you\s+pay)?\.?/gi;
export const SITE = "mrarealestatebd.com";

/** skill.json's list, plus the caption rulebook's and voice.ts's hype and AI-filler words. */
export const BANNED = [
  "do your due diligence", "proper due diligence", "premium", "verify", "factors", "developer markup", "markup",
  "ripped off", "cheated", "guarantee", "will double", "rajuk approved", "rajuk-approved", "clean title",
  "passionate", "synergy", "leverage", "world-class", "cutting-edge",
  "amazing", "dream home", "don't miss out", "let's dive in", "in today's market", "game-changer", "unlock", "navigate",
];

interface PlatRule { label: string; max: number; tags: [number, number]; keyword: boolean; rawUrl: boolean }
/** Caption limits (voice.ts and the caption rulebook's table). Posts use skill.json's lengths. */
export const PLATFORMS: Record<Platform, PlatRule> = {
  facebook: { label: "Facebook", max: 900, tags: [0, 3], keyword: true, rawUrl: true },
  instagram: { label: "Instagram", max: 1200, tags: [5, 7], keyword: true, rawUrl: false },
  threads: { label: "Threads", max: 500, tags: [0, 0], keyword: true, rawUrl: true },
  youtube: { label: "YouTube", max: 900, tags: [3, 5], keyword: true, rawUrl: true },
  tiktok: { label: "TikTok", max: 300, tags: [3, 6], keyword: true, rawUrl: false },
  linkedin: { label: "LinkedIn", max: 3000, tags: [0, 0], keyword: false, rawUrl: true },
  x: { label: "X", max: 220, tags: [0, 2], keyword: false, rawUrl: true },
  whatsapp: { label: "WhatsApp", max: 700, tags: [0, 0], keyword: true, rawUrl: true },
  carousel: { label: "Carousel", max: 1500, tags: [0, 0], keyword: true, rawUrl: false },
  story: { label: "Story", max: 600, tags: [0, 0], keyword: true, rawUrl: false },
  any: { label: "Any platform", max: 3000, tags: [0, 30], keyword: true, rawUrl: true },
};

export interface CheckOpts {
  platform?: Platform;
  kind?: TextKind;
  /** the owner's own text (script, idea, facts): the only place prices and rates may come from */
  source?: string;
}

const DASH = /[\u2012-\u2015\u2212]/;
const URL_RE = /\bhttps?:\/\/\S+|\bwww\.\S+|\b[a-z0-9-]+\.(?:com|net|org|bd|io|co|xyz|info)(?:\/\S*)?\b/i;
const KEYWORD_CTA = /\b(?:comment|dm|type|reply|message us|send us|write)\s+(?:the\s+word\s+)?["'“‘]?([A-Za-z]{3,8})\b/gi;
/** "Comment FLAT": a verb, then one word in capitals (the trigger word). */
export function triggerWordOf(t: string): string | null {
  for (const m of t.matchAll(KEYWORD_CTA)) if (/^[A-Z]{3,8}$/.test(m[1])) return m[1];
  return null;
}
const CTA_WORDS = /\b(comment|save|send|share|dm|message|visit|check|book|follow|tap|reply|call|try|read|download|get|ask|use|watch|see|learn|find|keep|bookmark|forward|start|open|link in bio)\b/i;
const TAX_WORDS = /\b(tax|taxes|stamp duty|duty|registration fee|registration|mutation fee|fees?|vat|gain tax|levy|charges?|rates?)\b/i;
const NEG_DEV = /\b(scam\w*|cheat\w*|fraud\w*|liars?|lie|lies|lying|greedy|rip\w*|hidden|hide|hides|tricks?|tricked|overcharg\w*|inflat\w*|mark ?ups?|crooks?|dishonest|shady|traps?|loot\w*|con)\b/i;
const DEV = /\b(developers?|builders?|real estate compan(y|ies)|housing compan(y|ies))\b/i;
const PROMISE = /\b(guarantee\w*|assured (returns?|profits?)|risk[- ]free|safe investment|sure profit|(will|always|going to|set to) (double|triple|rise|go up|increase|grow|appreciate|skyrocket)|prices? (will|are going to|are set to) \w+|can'?t lose)\b/i;
// Leasing (owner, 30 Dec 2026): commercial leasing only, no residential rentals of any kind (luxury included).
// An offer to rent or lease breaks the rule unless the sentence is about commercial space and names no home.
// A word about rent is not an offer: "rental income" or "rental yield" on a flat he sells is fine.
const RENTAL = /\b(for rent|to[- ]let|for lease|on lease|we rent|we lease|renting out|rent out|lease out|leasing|tenants? wanted|sublet|(building|full|whole|long[- ]term|short[- ]term) lease|rentals?(?!\s+(income|yield|value|rate|return|returns|market|prices?)\b))\b/i;
const COMMERCIAL = /\b(commercial|office|offices|shop|shops|showroom|retail|warehouse|factory|godown|restaurant|clinic|business space|corporate)\b/i;
const RESIDENTIAL = /\b(flats?|apartments?|homes?|house|houses|duplex|residen\w*|family|families|bachelors?|luxury|furnished|bedrooms?|\d\s*bed|penthouse|condo\w*)\b/i;
const EMOJI = /\p{Extended_Pictographic}/u;

/** Lower-case words joined by single spaces and padded, so " w" is a word-start test (posts.rs norm). */
function norm(s: string): string {
  const t = s.toLowerCase().split(/[^\p{L}\p{N}']+/u).map((w) => w.replace(/^'+|'+$/g, "")).filter(Boolean);
  return ` ${t.join(" ")} `;
}
/** posts.rs banned_hit: stems, so "guaranteed" and "leveraging" are caught; phrases match as a phrase. */
function bannedHit(nt: string, word: string): boolean {
  const w = norm(word).trim();
  if (!w) return false;
  if (w.includes(" ")) return nt.includes(` ${w}`);
  let stem = w;
  const cut = w.endsWith("e") || w.endsWith("y") ? w.slice(0, -1) : w;
  if ([...cut].length >= 4) stem = cut;
  return nt.trim().split(" ").some((t) => t.startsWith(stem));
}

export const sentencesOf = (t: string): string[] => t.split(/(?<=[.?!])\s+|\n+/).map((s) => s.trim()).filter(Boolean);
export const wordsOf = (t: string): string[] => t.replace(/[#@]\S+/g, " ").split(/\s+/).map((w) => w.replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}%]+$/gu, "")).filter(Boolean);
export const hashtagsOf = (t: string): string[] => t.match(/(^|\s)#[\p{L}\p{N}_]+/gu)?.map((h) => h.trim()) ?? [];
export const hasDisclaimer = (t: string): boolean => new RegExp(DISCLAIMER_RE.source, "i").test(t);

/** A line written mostly in capitals: a written hook. */
export function isCapsLine(line: string): boolean {
  const letters = line.replace(/[^A-Za-z]/g, "");
  return letters.length >= 4 && letters.replace(/[^A-Z]/g, "").length / letters.length >= 0.8;
}

/** Percent figures ("1.5%", "2 percent") in a text, as numbers. */
function percents(t: string): number[] {
  return [...t.matchAll(/(\d+(?:\.\d+)?)\s*(%|percent\b)/gi)].map((m) => Number(m[1]));
}

/** Sentences with a money figure the source does not have (figures.ts: the same rule the chat answers follow). */
export function inventedPrices(text: string, source: string): string[] {
  return sentencesOf(text).filter((s) => guardPrices(s, [source], [source]).dropped);
}
export function inventedRates(text: string, source: string): number[] {
  const have = percents(source);
  return [...new Set(percents(text))].filter((p) => !have.some((h) => Math.abs(h - p) < 1e-9));
}

/** The last line that should carry the call to action: hashtag lines, a bare link and the disclaimer don't count. */
export function ctaLine(text: string): string {
  const lines = text.split("\n").map((l) => l.trim()).filter(Boolean);
  for (let i = lines.length - 1; i >= 0; i--) {
    const l = lines[i].replace(new RegExp(DISCLAIMER_RE.source, "gi"), "").trim();
    if (!l) continue;
    if (/^(#[\p{L}\p{N}_]+\s*)+$/u.test(l)) continue;
    return l;
  }
  return "";
}
export const isCta = (line: string): boolean => CTA_WORDS.test(line) || line.toLowerCase().includes(SITE);

/** Every rule the text breaks. Empty = it passes. */
export function check(text: string, o: CheckOpts = {}): Broken[] {
  const t = (text ?? "").trim();
  const kind = o.kind ?? "caption";
  const plat = o.platform ?? "any";
  const p = PLATFORMS[plat];
  const out: Broken[] = [];
  const add = (rule: RuleId, say: string) => out.push({ rule, say });
  if (!t) return [{ rule: "empty", say: "It is empty." }];

  if (DASH.test(t)) add("em_dash", "It has an em dash. Use a comma or a full stop.");
  // the disclaimer never trips the word checks ("verify" is banned, the disclaimer says "Verify")
  const nt = norm(t.replace(new RegExp(DISCLAIMER_RE.source, "gi"), " "));
  const hits = BANNED.filter((b) => bannedHit(nt, b));
  if (hits.length) add("banned", `It uses ${hits.map((h) => `"${h}"`).join(", ")}. Use plain words instead.`);
  if (/\bsame road\b/i.test(t)) add("same_road", "It says \"same road\". Say it another way.");
  const devBad = sentencesOf(t).find((s) => DEV.test(s) && NEG_DEV.test(s));
  if (devBad) add("developer", `It speaks badly of developers: "${devBad.slice(0, 90)}". Say it neutrally, like "read the installment sheet".`);
  const prom = t.match(PROMISE);
  if (prom) add("promise", `It promises or predicts ("${prom[0]}"). Say "can" or "depends on" instead.`);
  const taxed = percents(t).length > 0 || sentencesOf(t).some((s) => TAX_WORDS.test(s) && /\d/.test(s));
  if (taxed && !hasDisclaimer(t)) add("rates_line", `It names a tax, fee or rate. Add the line "${DISCLAIMER}", or take the figure out.`);
  const src = o.source ?? "";
  const badPrice = inventedPrices(t, src);
  if (badPrice.length) add("invented_price", `It has a price that is not in your text: "${badPrice[0].slice(0, 90)}". Use only your figures, or none.`);
  const badRate = inventedRates(t, src);
  if (badRate.length) add("invented_rate", `It has a rate that is not in your text: ${badRate.map((r) => `${r}%`).join(", ")}. Take it out.`);
  const rent = sentencesOf(t).find((s) => RENTAL.test(s) && (RESIDENTIAL.test(s) || !COMMERCIAL.test(s)));
  if (rent) add("rentals", "It offers a home for rent. MRA leases commercial space only (offices, shops, commercial buildings), never homes.");

  if (kind === "hook") {
    const n = wordsOf(t).length;
    if (n > 8) add("hook_long", `The written hook has ${n} words. Keep it to 8 or fewer.`);
    if (!isCapsLine(t)) add("hook_caps", "The written hook should be in ALL CAPS.");
  }
  if (kind === "spoken") {
    const n = wordsOf(t).length;
    if (n > 12) add("spoken_long", `The spoken line has ${n} words. Keep it to 12 or fewer.`);
  }

  if (kind === "caption" || kind === "post" || kind === "cta") {
    if (!p.rawUrl && URL_RE.test(t)) add("raw_url", `No link on ${p.label}. Say "link in bio".`);
    const keywordOk = kind !== "post" && p.keyword;
    if (!keywordOk && triggerWordOf(t)) add("keyword_here", `"Comment a word" does not work on ${kind === "post" ? "written posts" : p.label}: nothing answers it there. Point to ${SITE}.`);
  }
  if (kind === "caption" || kind === "post") {
    const first = t.split("\n").find((l) => l.trim()) ?? "";
    if (plat !== "youtube" && isCapsLine(first) && wordsOf(first).length > 8) add("hook_long", `The hook line has ${wordsOf(first).length} words. Keep it to 8 or fewer.`);
    if (!isCta(ctaLine(t))) add("cta_end", "It does not end with a call to action. End with one clear ask, like \"Save this before your next site visit.\"");
    if (kind === "post" && !t.toLowerCase().includes(SITE)) add("no_site", `A written post ends by pointing to ${SITE}.`);
    const n = [...t].length;
    if (n > p.max) add("too_long", `It is ${n} characters. ${p.label} takes up to ${p.max}.`);
    const tags = hashtagsOf(t).length;
    const [lo, hi] = p.tags;
    if (tags < lo || tags > hi) add("hashtags", `It has ${tags} hashtags. ${p.label} takes ${lo === hi ? lo : `${lo} to ${hi}`}.`);
    if (kind === "caption" && EMOJI.test(t)) add("emoji", "It has an emoji. MRA captions use none.");
    if (kind === "caption" && t.includes("!")) add("exclaim", "It has an exclamation mark. Keep the tone calm.");
  }
  return out;
}

/** Fixes that need no AI: dashes become commas, doubled spaces go. */
export function fixEasy(text: string): string {
  return text
    .replace(/\s*[\u2012-\u2015\u2212]\s*/g, ", ")
    .replace(/[ \t]{2,}/g, " ")
    .replace(/\n{3,}/g, "\n\n")
    .trim();
}

/** The hard rules, as lines for a writing prompt. */
export function rulesFor(o: { platform?: Platform; kind?: TextKind } = {}): string {
  const p = PLATFORMS[o.platform ?? "any"];
  const lines = [
    "- Full English, simple words, short sentences. Explain a property word in the same sentence.",
    "- No em dashes. Never the phrase \"same road\".",
    `- Never use these words: ${BANNED.join(", ")}.`,
    "- Developers are described neutrally (\"read the installment sheet\"). No accusations.",
    "- No guaranteed returns, no price predictions, nothing about prices rising.",
    `- Use only the prices and rates in the owner's text. Never invent one. A tax, fee or rate needs the exact line "${DISCLAIMER}"; if unsure, leave the figure out.`,
    "- MRA does not rent out homes of any kind (no residential or luxury rentals). Only commercial leasing (offices, shops, commercial buildings) may be offered.",
    "- No client names. A story is framed as \"Imagine...\".",
    "- A written (on-screen) hook is 8 words or fewer, in ALL CAPS. A spoken line is 12 words or fewer.",
  ];
  if (o.kind === "caption" || o.kind === "post" || o.kind === "cta") {
    if (!p.rawUrl) lines.push(`- ${p.label}: no links; say "link in bio".`);
    if (o.kind === "post" || !p.keyword) lines.push(`- ${o.kind === "post" ? "Written posts" : p.label}: no "comment a word" call to action; point to ${SITE}.`);
    lines.push("- End with one call to action. No emoji, no exclamation marks.");
  }
  return lines.join("\n");
}

/** The broken rules as a short list for the owner or a repair prompt. */
export const brokenText = (b: Broken[]): string => b.map((x) => `• ${x.say}`).join("\n");
export const isSerious = (b: Broken[]): boolean => b.some((x) => RULES[x.rule].serious);
