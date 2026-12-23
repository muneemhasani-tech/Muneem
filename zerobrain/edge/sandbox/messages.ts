// SANDBOX ONLY: what each of the ten tools would say in Telegram. Written for an 8th grader: the answer first,
// short lines, "• Label: value" facts, everyday words, no scores or jargon. look() then gives it ZeroBrain's calm look.
import { taka } from "../src/property";
import type { AreaPrice, CrmLead, DealStatus, Flag, InvestYear, Match, Nudge, Route } from "./realtor";

export function sayPrice(p: AreaPrice | null, area: string, verdict?: string): string {
  if (!p) return `I don't have enough listings for ${area} yet to give a fair price.`;
  return [
    `A fair price in ${p.area} is about ${taka(p.mid)} per ${p.unit}.`,
    "",
    `• Usual range: ${taka(p.low)} to ${taka(p.high)} per ${p.unit}`,
    `• Based on: ${p.n} listings`,
    verdict ? `• This one: ${verdict}` : null,
    p.outliers.length ? `\nI left out ${p.outliers.length} listing${p.outliers.length > 1 ? "s" : ""} that looked far off.` : null,
  ].filter((x) => x !== null).join("\n");
}

export function sayMatches(ms: Match[], listingName: (id: string) => string): string {
  if (!ms.length) return "No buyer fits a new listing right now.";
  const byBuyer = new Map<string, Match[]>();
  for (const m of ms) byBuyer.set(m.buyer, [...(byBuyer.get(m.buyer) ?? []), m]);
  const n = byBuyer.size;
  return [
    `${n} buyer${n > 1 ? "s" : ""} ha${n > 1 ? "ve" : "s"} new listings that fit.`,
    "",
    ...[...byBuyer].map(([b, list]) => {
      const best = list[0], over = best.why.find((w) => w.includes("over budget"));
      const more = list.length > 1 ? ` (${list.length - 1} more ${list.length - 1 > 1 ? "fit" : "fits"} too)` : "";
      return `• ${b}: ${listingName(best.listing)}${over ? `, a bit over budget` : ""}${more}`;
    }),
  ].join("\n");
}

export function sayNudges(ns: Nudge[]): string {
  if (!ns.length) return "Every lead has heard from you in the last 3 days.";
  return [
    `${ns.length} lead${ns.length > 1 ? "s have" : " has"} gone quiet.`,
    "",
    ...ns.map((n) => `• ${n.name}: ${n.quietDays} days. Message ready: "${n.draft}"`),
  ].join("\n");
}

export function sayLand(flags: Flag[]): string {
  if (!flags.length) return "The deed matches the land record.\n\nKhatian, dag, mouza, owners and area all agree.";
  const bad = flags.filter((f) => f.level === "mismatch");
  return [
    bad.length ? `The deed and the land record don't match in ${bad.length} place${bad.length > 1 ? "s" : ""}.` : "The deed mostly matches, with one thing to check.",
    "",
    ...flags.map((f) => `• ${f.field[0].toUpperCase()}${f.field.slice(1)}: deed says ${f.deed}, record says ${f.record}`),
    "",
    "Ask the seller to explain these before any money changes hands.",
  ].join("\n");
}

export function sayLead(l: CrmLead): string {
  const rows: Array<[string, string | undefined]> = [
    ["Name", l.name], ["Phone", l.phone], ["Wants", [l.beds ? `${l.beds} bed` : "", l.type ?? ""].filter(Boolean).join(" ") || undefined],
    ["Area", l.area], ["Budget", l.budget ? taka(l.budget) : undefined], ["Next step", l.nextStep],
  ];
  const missing = rows.filter(([, v]) => !v).map(([k]) => k.toLowerCase());
  return [
    `I saved ${l.name ?? "the new lead"}.`,
    "",
    ...rows.filter(([, v]) => v).map(([k, v]) => `• ${k}: ${v}`),
    missing.length ? `\nI didn't catch the ${missing.join(" or ")}. Reply with it and I'll add it.` : null,
  ].filter((x) => x !== null).join("\n");
}

export function sayRoute(r: Route, startAt: string): string {
  const h = Math.floor(r.totalMinutes / 60), m = r.totalMinutes % 60;
  return [
    `Your ${r.order.length} visits take about ${h ? `${h} hr ` : ""}${m} min, starting at ${startAt}.`,
    "",
    ...r.legs.map((l, i) => `${i + 1}. ${l.to}: ${l.minutes} min drive`),
    "",
    `That's ${r.totalKm} km of driving, with 30 minutes at each place. Times allow for Dhaka traffic.`,
  ].join("\n");
}

export function sayInvest(rows: InvestYear[], breakEven: number | null, monthly: number, years: number, assumes = ""): string {
  const last = rows[rows.length - 1], pick = rows.filter((r) => [1, 3, 5, 10].includes(r.year));
  const lead = breakEven ? `Buying comes out ahead after ${breakEven} year${breakEven > 1 ? "s" : ""}.` : `Renting comes out ahead for all ${years} years.`;
  return [
    lead,
    "",
    `• Loan payment: ${taka(monthly)} a month`,
    ...pick.map((r) => `• After ${r.year} year${r.year > 1 ? "s" : ""}: buy ${taka(r.buyWorth)}, rent ${taka(r.rentWorth)}`),
    "",
    `"Buy" is the flat's value minus the loan left. "Rent" is your savings if you rented and invested the rest. After ${last.year} years the gap is ${taka(Math.abs(last.buyWorth - last.rentWorth))}.`,
    assumes ? `\n${assumes}` : null,
  ].filter((x) => x !== null).join("\n");
}

export function sayDeals(ds: DealStatus[], niceDate: (iso: string) => string): string {
  const late = ds.filter((d) => d.late);
  return [
    late.length ? `${late.length} deal${late.length > 1 ? "s are" : " is"} behind.` : `All ${ds.length} deals are on time.`,
    "",
    ...ds.map((d) => `• ${d.client}: ${d.stage}, ${d.late ? "was due" : "due"} ${niceDate(d.due)}. ${d.next}.`),
  ].join("\n");
}

// ---------- the 8th grade check ----------
const syllables = (w: string) => {
  const s = w.toLowerCase().replace(/[^a-z]/g, "");
  if (!s) return 0;
  if (s.length <= 3) return 1;
  const g = s.replace(/(?:[^laeiouy]es|ed|[^laeiouy]e)$/, "").replace(/^y/, "").match(/[aeiouy]{1,2}/g);
  return Math.max(1, g?.length ?? 1);
};
/** Flesch-Kincaid grade of the English words in a message (numbers, money and names count as short words). */
export function readingGrade(text: string): number {
  const clean = text.replace(/৳[\d.,]+\s*(crore|lakh)?/g, "money").replace(/[•"]/g, " ");
  const sentences = Math.max(1, clean.split(/[.!?\n]+/).filter((s) => /[a-z]/i.test(s)).length);
  const words = clean.split(/\s+/).filter((w) => /[a-z]/i.test(w));
  if (!words.length) return 0;
  const syl = words.reduce((s, w) => s + syllables(w), 0);
  return 0.39 * (words.length / sentences) + 11.8 * (syl / words.length) - 15.59;
}
export const JARGON = /\b(score|iqr|quantile|median|percentile|outlier|2-opt|algorithm|haversine|parse|json|regex|api|null|undefined|NaN)\b/i;
