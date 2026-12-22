// Code-enforced honesty for cloud chat answers, the same rules as the laptop's src/brain/figures.rs (found in live
// Telegram testing on 2026-12-23):
// - Prices: every money figure in an answer (BDT, ৳, Tk, lakh, crore, per sqft / katha / month) must come from the
//   owner's own messages, the notes and memory the model was shown, or simple arithmetic on his figures. A sentence
//   with any other figure is dropped and the answer says so. The prompt alone ("Never invent prices") is no guarantee.
// - Hidden thinking: Gemma 4 sometimes opens <thought>, writes a bullet plan, never closes the tag and answers after.

export const PRICE_NOTE =
  "(I left out a price that is not in the notes or your message. I don't give unchecked prices: check a current listing or ask an MRA associate.)";

const MULT: Array<[string, number]> = [
  ["crores", 1e7], ["crore", 1e7], ["cr", 1e7], ["কোটি", 1e7],
  ["lakhs", 1e5], ["lakh", 1e5], ["lacs", 1e5], ["lac", 1e5], ["লাখ", 1e5], ["লক্ষ", 1e5], ["k", 1e3],
];
const CURRENCY = ["bdt", "tk", "taka", "টাকা", "৳"];
const RATE_UNITS = ["sqft", "sft", "sq.ft", "katha", "কাঠা", "decimal", "month", "mo", "মাস"];
const mult = (u: string) => MULT.find(([w]) => w === u)?.[1];

type Measure = "none" | "area" | "percent";
interface Num { value: number; money: boolean; measure: Measure }
const AREA_UNITS = ["sqft", "sft", "sq.ft", "sq", "katha", "kathas", "কাঠা", "decimal", "decimals", "bigha", "শতক"];

function asciiDigits(s: string): string {
  return s.replace(/[০-৯]/g, (c) => String(c.charCodeAt(0) - 0x09e6));
}

function words(s: string): string[] {
  return asciiDigits(s)
    .toLowerCase()
    .replace(/৳/g, " ৳ ")
    .replace(/\//g, " / ")
    .replace(/[–—\-~()[\]:;|•*_"']/g, " ")
    .split(/\s+/)
    .filter(Boolean);
}

const clean = (w: string) => w.replace(/^[+,.!?।]+|[+,.!?।]+$/g, "");

function numbers(text: string): Num[] {
  const w = words(text);
  const out: Num[] = [];
  for (let i = 0; i < w.length; i++) {
    const m = w[i].match(/^([\d.,]*\d[\d.,]*)(.*)$/);
    if (!m) continue;
    let value = Number(m[1].replace(/[.,]+$/, "").replace(/,/g, ""));
    if (!Number.isFinite(value)) continue;
    const suffix = clean(m[2]);
    const next = clean(w[i + 1] ?? "");
    const unit = suffix || next;
    let money = false;
    const k = mult(unit);
    if (k !== undefined) {
      value *= k;
      money = true;
    }
    if ((i > 0 && CURRENCY.includes(clean(w[i - 1]))) || CURRENCY.includes(unit)) money = true;
    const j = !suffix && (mult(next) !== undefined || CURRENCY.includes(next)) ? i + 2 : i + 1;
    const link = clean(w[j] ?? "");
    const rate = clean(w[j + 1] ?? "");
    if (RATE_UNITS.includes(rate) && (link === "/" || link === "per" || (money && (link === "a" || link === "an")))) money = true;
    const measure: Measure = money ? "none" : unit === "%" || next === "percent" || next === "শতাংশ" ? "percent" : AREA_UNITS.includes(unit) ? "area" : "none";
    out.push({ value, money, measure });
  }
  return out;
}

export const hasMoney = (text: string) => numbers(text).some((n) => n.money);

const close = (a: number, b: number) => Math.abs(a - b) <= Math.max(1, Math.abs(b) * 0.005);

function allowed(sources: string[], owner: string[]): number[] {
  const all = sources.flatMap((s) => numbers(s));
  const ok = all.map((n) => n.value);
  const own = owner.flatMap((s) => numbers(s));
  const ownMoney = own.filter((n) => n.money).map((n) => n.value);
  const ownMeasured = own.filter((n) => n.measure !== "none" && n.value > 0);
  const anyMoney = all.filter((n) => n.money).map((n) => n.value);
  const anyMeasured = all.filter((n) => n.measure !== "none" && n.value > 0);
  const pair = (m: number, n: Num) => {
    if (n.measure === "area") ok.push(m / n.value, m * n.value); // 1.45 crore / 1,450 sqft; 9,000 a sqft x 1,450 sqft
    else if (n.measure === "percent") ok.push((m * n.value) / 100); // his 1 crore at the notes' 1.5%
  };
  // only numbers that measure something (an area, a rate) take part, and one side of every product is his:
  // "Sector 15" or "4th floor" licenses nothing, and the notes alone license no new figure
  for (const m of ownMoney) for (const n of anyMeasured) pair(m, n);
  for (const m of anyMoney) for (const n of ownMeasured) pair(m, n);
  // sums and differences of two different figures of his (not a figure with itself)
  ownMoney.forEach((m, i) => ownMoney.slice(i + 1).forEach((o) => ok.push(m + o, Math.abs(m - o))));
  return ok;
}

function sentences(line: string): string[] {
  // an end mark followed by a space ends a sentence; "1.45" does not
  return line.split(/(?<=[.?!।])\s+/).filter((x) => x.trim());
}

/** Drops each sentence carrying a money figure the sources do not support; adds the note when anything went. */
export function guardPrices(answer: string, sources: string[], owner: string[]): { text: string; dropped: boolean } {
  const ok = allowed(sources, owner);
  // a total of figures the answer itself supports is supported too ("about 5.5 lakh in all")
  const backed: number[] = [];
  for (const n of numbers(answer)) {
    if (n.money && ok.some((a) => close(n.value, a)) && !backed.some((b) => close(b, n.value)) && backed.length < 10) backed.push(n.value);
  }
  for (let mask = 1; mask < 1 << backed.length; mask++) {
    const picked = backed.filter((_, i) => mask & (1 << i));
    if (picked.length >= 2) ok.push(picked.reduce((x, y) => x + y, 0));
  }
  const bad = (s: string) => numbers(s).some((n) => n.money && !ok.some((a) => close(n.value, a)));
  let dropped = false;
  const lines: string[] = [];
  for (const line of answer.split("\n")) {
    if (!bad(line)) {
      lines.push(line);
      continue;
    }
    dropped = true;
    const kept = sentences(line).filter((s) => !bad(s)).map((s) => s.trim());
    if (kept.some((s) => s.replace(/[^\p{L}\p{N}]/gu, "").length > 12)) lines.push(kept.join(" "));
  }
  let text = lines.join("\n").trim();
  if (dropped) text = text ? `${text}\n\n${PRICE_NOTE}` : PRICE_NOTE;
  return { text, dropped };
}

/** Hidden thinking out: closed <think>/<thinking>/<thought> blocks, and Gemma's unclosed <thought> bullet plan. */
export function stripThought(text: string): string {
  let s = text;
  const a = s.toLowerCase().indexOf("<thought>");
  if (a >= 0 && !s.toLowerCase().includes("</thought>", a)) {
    const plan = (l: string) => !l.trim() || /^[ \t]/.test(l) || /^\s*[*\-•]/.test(l);
    const lines = s.slice(a + "<thought>".length).split("\n");
    let k = 0;
    while (k < lines.length && plan(lines[k])) k++;
    s = s.slice(0, a) + lines.slice(k).join("\n");
  }
  s = s.replace(/<(think|thinking|thought)>[\s\S]*?<\/\1>/gi, "");
  return s.trim();
}

/** Every code check on a cloud chat answer. `system` is everything the model was shown (memory, notes, knowledge). */
export function checkAnswer(answer: string, ownerNow: string, earlier: string[], system: string): string {
  const owner = [...earlier, ownerNow];
  return guardPrices(stripThought(answer), [...owner, system], owner).text;
}
