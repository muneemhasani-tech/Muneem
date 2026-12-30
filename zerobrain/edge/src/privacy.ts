// The privacy filter (research-safe-dayplan §1j): every free-AI call passes through askEngines (engines.ts), and
// askEngines passes every message through guardMessages here first. Two layers:
// 1. Fail closed by data class. A caller tags what kind of data its prompt carries. Lead, seller, customer, buyer
//    and applicant data is REFUSED for every free engine (Gemini free, Gemma, Groq, OpenRouter, Workers AI, GLM):
//    only an engine the owner names in PRIVATE_ENGINES may see it. The default list is empty.
// 2. Everything else is scrubbed: phone numbers (BD formats, Bangla digits too), WhatsApp/Viber/tel links, emails,
//    and names after an honorific ("Md.", "Mr.", "জনাব" ...). Prices, sizes, dag/khatian/plot numbers and dates stay
//    exactly as they were. Only counts of what was scrubbed are ever logged, never the text itself.
// There is no off switch.

export type DataClass = "general" | "owner" | "public" | "lead" | "seller" | "customer" | "buyer" | "applicant";
/** Data about other people that never goes to a free engine. */
export const RESTRICTED: ReadonlySet<DataClass> = new Set<DataClass>(["lead", "seller", "customer", "buyer", "applicant"]);
export const isRestricted = (c: DataClass | undefined) => !!c && RESTRICTED.has(c);

/** Thrown instead of calling an engine. `code` is what logs and callers check. */
export class PrivacyBlock extends Error {
  readonly code = "privacy_block";
  constructor(readonly why: string) {
    super(`privacy_block: ${why}`);
    this.name = "PrivacyBlock";
  }
}
export const isPrivacyBlock = (e: unknown): e is PrivacyBlock => e instanceof PrivacyBlock || (e as any)?.code === "privacy_block";

/** Engine ids the owner allows to see restricted data (env PRIVATE_ENGINES, comma separated). Empty by default. */
export function privateEngineIds(env: object): Set<string> {
  const raw = (env as Record<string, unknown>).PRIVATE_ENGINES;
  return new Set(typeof raw === "string" ? raw.split(/[\s,]+/).map((s) => s.trim()).filter(Boolean) : []);
}
/** May this engine see data of this class? Free engines never see restricted data unless the owner listed them. */
export function engineAllowed(e: { id: string; free?: boolean }, cls: DataClass | undefined, allowed: Set<string>): boolean {
  if (!isRestricted(cls)) return true;
  if (e.free === false) return true;
  return allowed.has(e.id);
}

// ---------- normalising: Bangla and full-width digits become ASCII, zero-width marks go ----------

const ZERO_WIDTH = /[\u200B-\u200D\u2060\uFEFF\u00AD]/;
/** The normalised text and, for each of its characters, where it came from in the original. */
function normalise(s: string): { n: string; map: number[] } {
  let n = "";
  const map: number[] = [];
  for (let i = 0; i < s.length; i++) {
    const ch = s[i];
    if (ZERO_WIDTH.test(ch)) continue;
    const c = ch.charCodeAt(0);
    const out = c >= 0x09e6 && c <= 0x09ef ? String(c - 0x09e6) : c >= 0xff10 && c <= 0xff19 ? String(c - 0xff10) : ch;
    n += out;
    map.push(i);
  }
  return { n, map };
}

// ---------- the patterns (on the normalised text) ----------

const SEP = "[\\s.\\-]?"; // one space, dot or dash between digits ("017 00 00 00 01", "1700-000-001")
const NOT_AFTER_DIGIT = "(?<!\\d[\\s.\\-]?)";
const NOT_BEFORE_DIGIT = "(?![\\s.\\-]?\\d)";
/** Words that say the number after them is a phone, so a bare 10-digit 1XXXXXXXXX counts too. */
const CUE = "(?:\\+?880|tel|phone|mobile|mob|cell|call|contact|whatsapp|whats\\s?app|imo|viber|bkash|nagad|ফোন|মোবাইল|নম্বর|নাম্বার|যোগাযোগ)";

export type Hit = "phone" | "contact" | "email" | "name";
/** Places named after people ("Begum Rokeya Sarani", "Sheikh Mujib Road", "Dr. Fakename Hospital") are addresses,
 *  not names: an honorific match that ends in, or is followed by, one of these words stays. */
const PLACE_WORD = /^(?:Road|Rd|Sarani|Avenue|Ave|Street|St|Lane|Highway|Bridge|Hall|College|School|University|Hospital|Medical|Stadium|Market|Tower|Complex|Square|Chattar|Chottor|Nagar|Para|Bazar|Park|Mosque|Masjid)\b/;
const placeName = (match: string, after: string) => PLACE_WORD.test(match.trim().split(/\s+/).pop() ?? "") || PLACE_WORD.test(after.replace(/^\s+/, ""));
const RULES: Array<{ hit: Hit; re: RegExp; tag: string; keep?: (match: string, after: string) => boolean }> = [
  // links first, so wa.me/8801... becomes one [CONTACT], not a link with a [PHONE] in it
  { hit: "contact", tag: "[CONTACT]", re: /(?:https?:\/\/)?(?:www\.)?(?:wa\.me\/\+?[\d]*|api\.whatsapp\.com\/send\/?\?phone=\+?\d*|chat\.whatsapp\.com\/[\w-]+)[^\s)\]]*/gi },
  { hit: "contact", tag: "[CONTACT]", re: /\b(?:tel|viber|whatsapp|sms):(?:\/\/)?[^\s)\]]+/gi },
  { hit: "email", tag: "[EMAIL]", re: /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/g },
  // +880 / 880 / 00880, then the mobile number (the 0 is optional): +880 1700-000-001, 8801700000001
  { hit: "phone", tag: "[PHONE]", re: new RegExp(`${NOT_AFTER_DIGIT}(?:\\+|00)?88[\\s.\\-()]*0?[\\s.\\-()]*1[3-9](?:${SEP}\\d){8}${NOT_BEFORE_DIGIT}`, "g") },
  // a local mobile number: 01700000001, 017 00 00 00 01, 01700-000001
  { hit: "phone", tag: "[PHONE]", re: new RegExp(`${NOT_AFTER_DIGIT}0${SEP}1[3-9](?:${SEP}\\d){8}${NOT_BEFORE_DIGIT}`, "g") },
  // a bare 1700000001 only after a phone word (prices like 1500000000 stay)
  { hit: "phone", tag: "[PHONE]", re: new RegExp(`(?<=${CUE}[\\s:.\\-]{0,3})1[3-9](?:${SEP}\\d){8}${NOT_BEFORE_DIGIT}`, "gi") },
  // a Dhaka landline (02-1234567) only after a phone word
  { hit: "phone", tag: "[PHONE]", re: new RegExp(`(?<=${CUE}[\\s:.\\-]{0,3})0?2[\\s-]?\\d{7,8}${NOT_BEFORE_DIGIT}`, "gi") },
  // names after an English honorific: capitalised words only, at most three
  { hit: "name", tag: "[NAME]", re: /\b(?:Mr|Mrs|Ms|Miss|Md|MD|Mst|Mohammad|Mohammed|Muhammad|Mohd|Sheikh|Janab|Begum|Dr)\b\.?\s+[A-Z][A-Za-z'-]+(?:\s+[A-Z][A-Za-z'-]+){0,2}/g, keep: placeName },
  // names after a Bangla honorific (জনাব, বেগম, মোঃ), at most two words
  { hit: "name", tag: "[NAME]", re: /(?:জনাব|বেগম|মোসাম্মৎ|মোঃ|মো\.)\s*[\u0980-\u09E5\u09F0-\u09FF]+(?:\s+[\u0980-\u09E5\u09F0-\u09FF]+)?/g },
  // a name before a Bangla title (… সাহেব, … ভাই, … আপা)
  { hit: "name", tag: "[NAME]", re: /[\u0980-\u09E5\u09F0-\u09FF]+\s+(?:সাহেব|ভাই|আপা)(?![\u0980-\u09FF])/g },
];

export type Hits = Record<Hit, number>;
const noHits = (): Hits => ({ phone: 0, contact: 0, email: 0, name: 0 });

const escapeRe = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** Scrubs one text. `names` are exact strings to remove as well (a request's own name/owner/seller fields). */
export function scrub(text: string, names: string[] = []): { text: string; hits: Hits } {
  const hits = noHits();
  if (!text) return { text, hits };
  let s = text;
  // exact names first, on the original text
  for (const nm of names.map((x) => x.trim()).filter((x) => x.length >= 3)) {
    const re = new RegExp(escapeRe(nm), "gi");
    s = s.replace(re, () => {
      hits.name++;
      return "[NAME]";
    });
  }
  for (const r of RULES) {
    const { n, map } = normalise(s);
    const spans: Array<[number, number]> = [];
    r.re.lastIndex = 0;
    for (const m of n.matchAll(r.re)) {
      if (!m[0]) continue;
      if (r.keep?.(m[0], n.slice(m.index! + m[0].length, m.index! + m[0].length + 20))) continue;
      const a = map[m.index!];
      const b = map[m.index! + m[0].length - 1] + 1;
      spans.push([a, b]);
    }
    if (!spans.length) continue;
    hits[r.hit] += spans.length;
    // splice right to left, into the original text: whatever was not matched stays exactly as it was
    for (const [a, b] of spans.reverse()) s = s.slice(0, a) + r.tag + s.slice(b);
  }
  return { text: s, hits };
}

/** After scrubbing, three or more runs of 10+ digits still look like a contact list: the call is refused. */
export function looksLikeContactList(text: string): boolean {
  const n = normalise(text).n;
  return (n.match(/\d{10,}/g) ?? []).length >= 3;
}

type Part = Record<string, unknown>;
export type GuardMsg = { role: string; content: string | Part[] };

/** What askEngines sends instead of the caller's messages. Text parts are scrubbed; pictures pass as they are.
 *  Throws PrivacyBlock when the text still looks like a list of contacts. */
export function guardMessages<M extends GuardMsg>(messages: M[], names: string[] = []): { messages: M[]; hits: Hits } {
  const total = noHits();
  const add = (h: Hits) => (Object.keys(h) as Hit[]).forEach((k) => (total[k] += h[k]));
  const out = messages.map((m) => {
    if (typeof m.content === "string") {
      const r = scrub(m.content, names);
      add(r.hits);
      if (looksLikeContactList(r.text)) throw new PrivacyBlock("the text still looks like a list of phone numbers");
      return { ...m, content: r.text };
    }
    const parts = m.content.map((p) => {
      if (typeof p.text !== "string") return p;
      const r = scrub(p.text, names);
      add(r.hits);
      if (looksLikeContactList(r.text)) throw new PrivacyBlock("the text still looks like a list of phone numbers");
      return { ...p, text: r.text };
    });
    return { ...m, content: parts };
  });
  return { messages: out as M[], hits: total };
}

/** Which data class a cloud job's ask is about. Asks about buyers, sellers, leads, customers, clients or
 *  applicants are about other people: they never go to a free engine. */
export function dataClassOfAsk(ask: string): DataClass {
  const t = ask ?? "";
  if (/\b(buyers?|purchasers?)\b/i.test(t)) return "buyer";
  if (/\b(sellers?|landowners?|land\s?lords?|vendors?)\b/i.test(t)) return "seller";
  if (/\b(leads?|prospects?)\b/i.test(t) && !/\bleads?\s+to\b/i.test(t)) return "lead";
  if (/\b(customers?|clients?|tenants?)\b/i.test(t)) return "customer";
  if (/\b(applicants?|candidates?)\b/i.test(t)) return "applicant";
  if (/ক্রেতা|বিক্রেতা|কাস্টমার|গ্রাহক|ক্লায়েন্ট/.test(t)) return "customer";
  return "general";
}

/** Plain words for the owner: what kind of details a refused ask holds. */
export const CLASS_WORDS: Record<DataClass, string> = {
  general: "your",
  owner: "your",
  public: "public",
  lead: "lead",
  seller: "seller",
  customer: "customer",
  buyer: "buyer",
  applicant: "applicant",
};
