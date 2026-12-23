// SANDBOX ONLY: ten realtor tools for ZeroBrain, tried on sample data. Not imported by the Worker or the laptop.
// Every tool here is plain code: no model calls, no network, no sign-ins, so trying them costs no usage.
// Where going live needs a model, a website or a sign-in, the tool takes what that would give it as input,
// and docs/inhouse/realtor-sandbox.md says what it needs.
import { emi, parseTaka, taka } from "../src/property";
import { haversineKm } from "../src/spatial";

// ---------- shared ----------
export interface Listing { id: string; area: string; type: "flat" | "land"; beds?: number; sqft?: number; katha?: number; price: number; url?: string; seenOn: string }
export interface Buyer { name: string; areas: string[]; type: "flat" | "land"; minBeds?: number; budget: number; minSqft?: number }

export const AREAS = ["Bashundhara", "Gulshan", "Banani", "Baridhara", "Dhanmondi", "Uttara", "Mirpur", "Mohammadpur", "Purbachal", "Aftabnagar", "Badda", "Tejgaon", "Motijheel", "Wari", "Khilgaon", "Rampura", "Lalmatia", "Niketan"];
const median = (xs: number[]) => {
  const s = [...xs].sort((a, b) => a - b), m = s.length >> 1;
  return s.length ? (s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2) : NaN;
};
const quantile = (xs: number[], q: number) => {
  const s = [...xs].sort((a, b) => a - b);
  if (!s.length) return NaN;
  const i = (s.length - 1) * q, lo = Math.floor(i), hi = Math.ceil(i);
  return s[lo] + (s[hi] - s[lo]) * (i - lo);
};
const perUnit = (l: Listing) => (l.type === "flat" ? (l.sqft ? l.price / l.sqft : NaN) : l.katha ? l.price / l.katha : NaN);
const unitName = (t: Listing["type"]) => (t === "flat" ? "sqft" : "katha");
const DAY = 86_400_000;
const days = (a: string, b: string) => Math.round((Date.parse(b) - Date.parse(a)) / DAY);

// ---------- 1. area price check ----------
export interface AreaPrice { area: string; type: Listing["type"]; n: number; low: number; mid: number; high: number; unit: string; outliers: string[] }
/** Fair range per area: the middle half of listed prices per sqft (or katha), with far-off listings set aside. */
export function areaPrices(listings: Listing[], area: string, type: Listing["type"] = "flat"): AreaPrice | null {
  const xs = listings.filter((l) => l.area.toLowerCase() === area.toLowerCase() && l.type === type).map((l) => ({ l, v: perUnit(l) })).filter((x) => Number.isFinite(x.v));
  if (xs.length < 3) return null;
  const q1 = quantile(xs.map((x) => x.v), 0.25), q3 = quantile(xs.map((x) => x.v), 0.75), iqr = q3 - q1;
  const keep = xs.filter((x) => x.v >= q1 - 1.5 * iqr && x.v <= q3 + 1.5 * iqr);
  const vs = keep.map((x) => x.v);
  return { area, type, n: keep.length, low: quantile(vs, 0.25), mid: median(vs), high: quantile(vs, 0.75), unit: unitName(type), outliers: xs.filter((x) => !keep.includes(x)).map((x) => x.l.id) };
}
export function priceVerdict(p: AreaPrice, price: number, size: number): string {
  const v = price / size;
  const where = v < p.low ? "below the usual range" : v > p.high ? "above the usual range" : "inside the usual range";
  return `${taka(v)} per ${p.unit}, ${where}`;
}

// ---------- 2. buyer matching ----------
export interface Match { buyer: string; listing: string; score: number; why: string[]; misses: string[] }
/** Each listing against each buyer: area, type, budget (up to 10% over counts as a stretch), beds, size. */
export function matchBuyers(buyers: Buyer[], listings: Listing[], minScore = 70): Match[] {
  const out: Match[] = [];
  for (const b of buyers) for (const l of listings) {
    if (l.type !== b.type) continue;
    const why: string[] = [], misses: string[] = [];
    let s = 0;
    if (b.areas.some((a) => a.toLowerCase() === l.area.toLowerCase())) { s += 35; why.push(`in ${l.area}`); } else misses.push(`${l.area} is not one of their areas`);
    if (l.price <= b.budget) { s += 35; why.push(`within ${taka(b.budget)}`); }
    else if (l.price <= b.budget * 1.1) { s += 20; why.push(`${Math.round(((l.price - b.budget) / b.budget) * 100)}% over budget`); }
    else misses.push(`${taka(l.price - b.budget)} over budget`);
    if (b.minBeds == null || (l.beds ?? 0) >= b.minBeds) { s += 15; if (b.minBeds) why.push(`${l.beds} beds`); } else misses.push(`${l.beds ?? "?"} beds, wants ${b.minBeds}`);
    if (b.minSqft == null || (l.sqft ?? 0) >= b.minSqft) s += 15; else misses.push(`${l.sqft ?? "?"} sqft, wants ${b.minSqft}`);
    if (s >= minScore) out.push({ buyer: b.name, listing: l.id, score: s, why, misses });
  }
  return out.sort((a, b) => b.score - a.score);
}

// ---------- 3. follow-up nudges ----------
export interface Lead { name: string; phone?: string; lastContact: string; lastNote: string; stage: "new" | "viewing" | "offer" | "closed" | "lost" }
export interface Nudge { name: string; quietDays: number; draft: string }
/** Leads quiet for `after` days or more (closed and lost ones left out), longest first, each with a short message ready. */
export function nudges(leads: Lead[], today: string, after = 3): Nudge[] {
  return leads
    .filter((l) => l.stage !== "closed" && l.stage !== "lost")
    .map((l) => ({ l, q: days(l.lastContact, today) }))
    .filter((x) => x.q >= after)
    .sort((a, b) => b.q - a.q)
    .map(({ l, q }) => {
      const first = l.name.split(" ")[0];
      const line =
        l.stage === "offer" ? `have you had a chance to think about the offer on ${l.lastNote}?`
        : l.stage === "viewing" ? `how did you find ${l.lastNote} when you saw it? I can set up another viewing this week if it helps.`
        : `following up about ${l.lastNote}. Would a quick call tomorrow work?`;
      return { name: l.name, quietDays: q, draft: `Hi ${first}, ${line}` };
    });
}

// ---------- 4. land paper check ----------
export interface LandRecord { khatian: string; dag: string; mouza: string; owners: string[]; areaDecimal: number }
export interface Flag { field: string; deed: string; record: string; level: "mismatch" | "check" }
const nameKey = (s: string) => s.toLowerCase().replace(/\b(md|mohammad|muhammad|mst|mosammat|sheikh|sk)\b\.?/g, "").replace(/[^a-z]/g, "");
/** The deed's details against the land record (as DLRMS shows them): owners by name, khatian, dag, mouza, area. */
export function checkLand(deed: LandRecord, record: LandRecord): Flag[] {
  const f: Flag[] = [];
  const eq = (a: string, b: string) => a.replace(/\s+/g, "").toLowerCase() === b.replace(/\s+/g, "").toLowerCase();
  if (!eq(deed.khatian, record.khatian)) f.push({ field: "khatian", deed: deed.khatian, record: record.khatian, level: "mismatch" });
  if (!eq(deed.dag, record.dag)) f.push({ field: "dag", deed: deed.dag, record: record.dag, level: "mismatch" });
  if (!eq(deed.mouza, record.mouza)) f.push({ field: "mouza", deed: deed.mouza, record: record.mouza, level: "mismatch" });
  const rec = record.owners.map(nameKey);
  for (const o of deed.owners) if (!rec.includes(nameKey(o))) f.push({ field: "owner", deed: o, record: record.owners.join(", "), level: "mismatch" });
  const diff = Math.abs(deed.areaDecimal - record.areaDecimal);
  if (diff > 0.01 * record.areaDecimal) f.push({ field: "area", deed: `${deed.areaDecimal} decimal`, record: `${record.areaDecimal} decimal`, level: diff > 0.05 * record.areaDecimal ? "mismatch" : "check" });
  return f;
}

// ---------- 5. voice note to CRM ----------
export interface CrmLead { name?: string; phone?: string; budget?: number; area?: string; beds?: number; type?: "flat" | "land"; nextStep?: string }
/** A call summary (as Whisper types it out) into a lead card. Rules only; the live version would let a model fill gaps. */
export function voiceToLead(t: string): CrmLead {
  const lead: CrmLead = {};
  const phone = t.replace(/[\s-]/g, "").match(/(?:\+?88)?(01[3-9]\d{8})/);
  if (phone) lead.phone = phone[1];
  const name = t.match(/\b(?:[Nn]ame is|named|called|[Ss]poke (?:to|with)|[Cc]all with)\s+((?:Mr\.?|Mrs\.?|Ms\.?|Dr\.?)?\s*[A-Z][a-z]+(?:\s+[A-Z][a-z]+)?)/);
  if (name) lead.name = name[1].trim();
  const money = t.match(/(\d+(?:\.\d+)?)\s*(crore|cr|lakh|lac)\b/i);
  if (money) lead.budget = parseTaka(money[1] + money[2]);
  lead.area = AREAS.find((a) => new RegExp(`\\b${a}\\b`, "i").test(t));
  const beds = t.match(/\b(\d|one|two|three|four|five)[\s-]*(?:bed|bedroom)/i);
  if (beds) lead.beds = Number(beds[1]) || ["one", "two", "three", "four", "five"].indexOf(beds[1].toLowerCase()) + 1;
  if (/\b(plot|land|katha)\b/i.test(t)) lead.type = "land";
  else if (/\b(flat|apartment|bed)/i.test(t)) lead.type = "flat";
  const next = t.match(/\b((?:visit|viewing|call back|meet|send)[^.]*)/i);
  if (next) lead.nextStep = next[1].trim();
  return lead;
}

// ---------- 6. site visit planner ----------
export interface Stop { name: string; lat: number; lon: number; minutes?: number }
export interface Route { order: string[]; legs: Array<{ from: string; to: string; km: number; minutes: number }>; totalKm: number; driveMinutes: number; totalMinutes: number }
/** Dhaka driving: road distance is about 1.4x the straight line, and traffic runs about 14 km/h in the day. */
export const ROAD_FACTOR = 1.4, CITY_KMH = 14;
const driveMin = (km: number) => Math.max(5, Math.round(((km * ROAD_FACTOR) / CITY_KMH) * 60));
/** Visits ordered from a start point: nearest next, then improved by swapping pairs (2-opt). */
export function planVisits(start: Stop, stops: Stop[], visitMinutes = 30): Route {
  const d = (a: Stop, b: Stop) => haversineKm({ lat: a.lat, lon: a.lon }, { lat: b.lat, lon: b.lon });
  const left = [...stops], order: Stop[] = [];
  let at = start;
  while (left.length) {
    left.sort((a, b) => d(at, a) - d(at, b));
    at = left.shift()!;
    order.push(at);
  }
  const len = (o: Stop[]) => o.reduce((s, x, i) => s + d(i ? o[i - 1] : start, x), 0);
  let better = true;
  while (better) {
    better = false;
    for (let i = 0; i < order.length - 1; i++) for (let j = i + 1; j < order.length; j++) {
      const t = [...order.slice(0, i), ...order.slice(i, j + 1).reverse(), ...order.slice(j + 1)];
      if (len(t) + 1e-9 < len(order)) { order.splice(0, order.length, ...t); better = true; }
    }
  }
  const legs = order.map((x, i) => {
    const from = i ? order[i - 1] : start, km = d(from, x);
    return { from: from.name, to: x.name, km: Math.round(km * ROAD_FACTOR * 10) / 10, minutes: driveMin(km) };
  });
  const driveMinutes = legs.reduce((s, l) => s + l.minutes, 0);
  return { order: order.map((x) => x.name), legs, totalKm: Math.round(legs.reduce((s, l) => s + l.km, 0) * 10) / 10, driveMinutes, totalMinutes: driveMinutes + order.reduce((s, x) => s + (x.minutes ?? visitMinutes), 0) };
}

// ---------- 7. photo to listing ----------
export interface PhotoFacts { area: string; beds: number; baths: number; sqft: number; price: number; floor?: number; facing?: string; seen: string[] }
const BN_DIGITS = "০১২৩৪৫৬৭৮৯";
export const bn = (s: string | number) => String(s).replace(/\d/g, (d) => BN_DIGITS[Number(d)]);
const BN_SEEN: Record<string, string> = { balcony: "বারান্দা", "south facing": "দক্ষিণমুখী", lift: "লিফট", parking: "পার্কিং", "modern kitchen": "আধুনিক রান্নাঘর", "tiled floors": "টাইলস মেঝে", "lake view": "লেক ভিউ", generator: "জেনারেটর", "rooftop garden": "ছাদ বাগান" };
/** Area names in Bangla, already in the "in ..." form (বসুন্ধরায় = in Bashundhara). */
const BN_IN: Record<string, string> = { Bashundhara: "বসুন্ধরায়", Gulshan: "গুলশানে", Banani: "বনানীতে", Dhanmondi: "ধানমন্ডিতে", Uttara: "উত্তরায়", Mirpur: "মিরপুরে", Purbachal: "পূর্বাচলে", Aftabnagar: "আফতাবনগরে" };
const BN_FACING: Record<string, string> = { south: "দক্ষিণমুখী", north: "উত্তরমুখী", east: "পূর্বমুখী", west: "পশ্চিমমুখী" };
const bnTaka = (n: number) => (n >= 1e7 ? `৳${bn(Number((n / 1e7).toFixed(2)))} কোটি` : `৳${bn(Number((n / 1e5).toFixed(2)))} লাখ`);
/** A two-language listing from what a picture model saw in the photos plus the facts given. Only what was seen is said. */
export function photoListing(p: PhotoFacts): { en: string; bn: string; leftOut: string[] } {
  const known = p.seen.filter((s) => BN_SEEN[s]);
  const en = [
    `${p.beds} bed flat for sale in ${p.area}: ${p.sqft.toLocaleString("en-US")} sqft, ${taka(p.price)}.`,
    `${p.beds} beds, ${p.baths} baths${p.floor ? `, floor ${p.floor}` : ""}${p.facing ? `, ${p.facing} facing` : ""}.`,
    known.length ? `In the photos: ${known.join(", ")}.` : "",
    "Message MRA Real Estate to book a viewing.",
  ].filter(Boolean).join("\n");
  const bnText = [
    `${BN_IN[p.area] ?? `${p.area}-এ`} ${bn(p.beds)} বেডের ফ্ল্যাট বিক্রি: ${bn(p.sqft.toLocaleString("en-US"))} বর্গফুট, ${bnTaka(p.price)}।`,
    `${bn(p.beds)} বেড, ${bn(p.baths)} বাথ${p.floor ? `, ${bn(p.floor)} তলা` : ""}${p.facing && BN_FACING[p.facing] ? `, ${BN_FACING[p.facing]}` : ""}।`,
    known.length ? `ছবিতে: ${known.map((s) => BN_SEEN[s]).join(", ")}।` : "",
    "দেখতে চাইলে MRA Real Estate-কে মেসেজ করুন।",
  ].filter(Boolean).join("\n");
  return { en, bn: bnText, leftOut: p.seen.filter((s) => !BN_SEEN[s]) };
}

// ---------- 8. investment view ----------
export interface InvestIn { price: number; downPct: number; ratePct: number; loanYears: number; rentNow: number; rentGrowthPct: number; growthPct: number; serviceMonthly: number; buyCostPct: number; returnPct: number; years: number }
export interface InvestYear { year: number; buyWorth: number; rentWorth: number }
/** Buy with a loan against renting and investing the difference, year by year. Worth = what you would hold if you sold. */
export function rentVsBuy(i: InvestIn): { rows: InvestYear[]; breakEven: number | null; monthly: number } {
  const down = (i.price * i.downPct) / 100, loan = i.price - down, m = emi(loan, i.ratePct, i.loanYears).monthly;
  let balance = loan, invest = down + (i.price * i.buyCostPct) / 100, rent = i.rentNow;
  const r = i.ratePct / 1200, rows: InvestYear[] = [];
  let breakEven: number | null = null;
  for (let y = 1; y <= i.years; y++) {
    for (let k = 0; k < 12; k++) {
      const ownCost = (y <= i.loanYears ? m : 0) + i.serviceMonthly;
      if (y <= i.loanYears) balance = balance * (1 + r) - m;
      invest = invest * (1 + i.returnPct / 1200) + (ownCost - rent);
    }
    rent *= 1 + i.rentGrowthPct / 100;
    const value = i.price * (1 + i.growthPct / 100) ** y;
    const row = { year: y, buyWorth: Math.round(value - Math.max(0, balance)), rentWorth: Math.round(invest) };
    if (breakEven == null && row.buyWorth >= row.rentWorth) breakEven = y;
    rows.push(row);
  }
  return { rows, breakEven, monthly: Math.round(m) };
}

// ---------- 9. client market report ----------
/** A short weekly note for one area: middle price per sqft now and last week, how many listings, the best value one. */
export function marketReport(area: string, thisWeek: Listing[], lastWeek: Listing[], weekOf: string): string {
  const now = areaPrices(thisWeek, area), before = areaPrices(lastWeek, area);
  if (!now) return `${area} market note, week of ${weekOf}\n\nToo few listings this week to give a fair price.`;
  const change = before ? ((now.mid - before.mid) / before.mid) * 100 : null;
  const pick = thisWeek.filter((l) => l.area === area && l.type === "flat" && l.sqft).sort((a, b) => perUnit(a) - perUnit(b))[0];
  return [
    `${area} market note, week of ${weekOf}`,
    "",
    `Flats are listed at ${taka(now.low)} to ${taka(now.high)} per sqft, middle ${taka(now.mid)}${change == null ? "" : `, ${change >= 0 ? "up" : "down"} ${Math.abs(change).toFixed(1)}% on last week`}.`,
    `${now.n} listings this week${before ? `, ${before.n} last week` : ""}.`,
    pick ? `Best value seen: ${pick.beds} bed, ${pick.sqft!.toLocaleString("en-US")} sqft at ${taka(pick.price)} (${taka(perUnit(pick))} per sqft).` : "",
    "",
    "Prices are asking prices from public listings, not sale prices. MRA Real Estate.",
  ].filter((x, i, a) => x !== "" || a[i - 1] !== "").join("\n");
}

// ---------- 10. deal tracker ----------
export const STAGES = [
  { stage: "viewing", papers: [] as string[], days: 7 },
  { stage: "offer", papers: ["offer letter"], days: 7 },
  { stage: "papers check", papers: ["khatian", "mutation (namjari)", "land tax receipt", "no-encumbrance check"], days: 14 },
  { stage: "bayna (agreement)", papers: ["bayna deed", "advance receipt"], days: 14 },
  { stage: "loan", papers: ["bank sanction letter"], days: 30 },
  { stage: "registration", papers: ["registered deed", "stamp duty receipt"], days: 14 },
  { stage: "handover", papers: ["possession letter", "keys"], days: 7 },
] as const;
export interface Deal { id: string; client: string; stage: (typeof STAGES)[number]["stage"]; since: string; papers: string[]; loan?: boolean }
export interface DealStatus { id: string; client: string; stage: string; due: string; late: boolean; missing: string[]; next: string }
export function dealStatus(deals: Deal[], today: string): DealStatus[] {
  return deals.map((d) => {
    const i = STAGES.findIndex((s) => s.stage === d.stage), s = STAGES[i];
    const due = new Date(Date.parse(d.since) + s.days * DAY).toISOString().slice(0, 10);
    const missing = s.papers.filter((p) => !d.papers.includes(p));
    let nx = STAGES[i + 1];
    if (nx?.stage === "loan" && !d.loan) nx = STAGES[i + 2];
    const next = missing.length ? `Get ${missing.join(", ")}` : nx ? `Move to ${nx.stage}` : "Close the deal";
    return { id: d.id, client: d.client, stage: d.stage, due, late: today > due, missing, next };
  }).sort((a, b) => Number(b.late) - Number(a.late) || a.due.localeCompare(b.due));
}
