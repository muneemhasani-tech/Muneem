// Site visit planner (/visits) and rent or buy (/invest): cloud tools, laptop on or off. Plain maths and the
// OpenStreetMap lookup ZeroBrain already uses for /place; no AI model is called. Tried first in edge/sandbox.
import { emi, parseTaka, taka } from "./property";
import { geocode, haversineKm, type SpatialDeps } from "./spatial";

type Reply = { text: string };

// ---------- site visit planner ----------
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

// ---------- rent or buy ----------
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

// ---------- what ZeroBrain says ----------
export function sayRoute(r: Route, startAt: string): string {
  const h = Math.floor(r.totalMinutes / 60), m = r.totalMinutes % 60;
  return [
    `Your ${r.order.length} visits take about ${h ? `${h} hr ` : ""}${m} min${startAt ? `, starting at ${startAt}` : ""}.`,
    "",
    `Start at ${r.legs[0]?.from ?? "your first place"}.`,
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


// ---------- the commands ----------

export const VISITS_HELP = "List the places with commas (or the word to). The first one is where you start.\n\nFor example: /visits MRA office Bashundhara, Gulshan 2, Banani Road 11, Uttara Sector 7";
export const MAX_VISITS = 6;

/** /visits A, B, C...: finds each place on the map, then the shortest order from the first one. */
export async function visitsCommand(d: SpatialDeps, arg: string, startAt = ""): Promise<Reply> {
  const names = arg.split(/[,\n;|]+|\s+to\s+/i).map((s) => s.trim()).filter(Boolean);
  if (names.length < 2) return { text: VISITS_HELP };
  if (names.length > MAX_VISITS + 1) return { text: `I can plan up to ${MAX_VISITS} visits at a time. Please send fewer places.` };
  const found: Stop[] = [], missing: string[] = [];
  for (const n of names) {
    try {
      const p = await geocode(d, n.includes("Dhaka") ? n : `${n}, Dhaka`);
      if (p) found.push({ name: n, lat: p.lat, lon: p.lon });
      else missing.push(n);
    } catch {
      missing.push(n);
    }
  }
  if (missing.length) return { text: `I couldn't find ${missing.length > 1 ? "these places" : "this place"} on the map: ${missing.join(", ")}.\n\nTry adding a road or block number, like "Banani Road 11".` };
  const [start, ...stops] = found;
  return { text: sayRoute(planVisits(start, stops), startAt) };
}

export const INVEST_HELP = "Send the price and the monthly rent, for example: /invest 1.4cr rent 45k\n\nYou can add: down 30%, rate 11%, years 20, growth 6%, rentup 5%, return 9%, service 5k";

/** /invest 1.4cr rent 45k [down 30%] [rate 11%] [years 20] [growth 6%] [rentup 5%] [return 9%] [service 5k] [for 10y] */
export function parseInvest(arg: string): InvestIn | { error: string } {
  const t = arg.toLowerCase().replace(/,/g, "");
  const after = (k: string) => t.match(new RegExp(`\\b${k}\\s*(\\d+(?:\\.\\d+)?\\s*(?:cr|crore|lakh|lac|l|k)?)`))?.[1]?.replace(/\s+/g, "");
  const pctOf = (k: string, dflt: number) => { const v = t.match(new RegExp(`\\b${k}\\s*(\\d+(?:\\.\\d+)?)\\s*%?`))?.[1]; return v ? Number(v) : dflt; };
  const priceWord = t.replace(/\b(rent|service|down|rate|years?|growth|rentup|return|for)\s*\d+(?:\.\d+)?\s*(?:%|cr|crore|lakh|lac|l|k|y|yrs?)?/g, " ").trim().split(/\s+/).join("");
  const price = parseTaka(priceWord.replace(/(\d)(crore|cr|lakh|lac|l|k)/, "$1$2"));
  const rent = after("rent") ? parseTaka(after("rent")!) : NaN;
  if (!Number.isFinite(price) || price < 100_000) return { error: INVEST_HELP };
  if (!Number.isFinite(rent) || rent <= 0) return { error: "What would the same flat cost to rent each month? Add it like this: rent 45k" };
  return {
    price, rentNow: rent,
    downPct: pctOf("down", 30), ratePct: pctOf("rate", 11), loanYears: pctOf("years?", 20),
    growthPct: pctOf("growth", 6), rentGrowthPct: pctOf("rentup", 5), returnPct: pctOf("return", 9),
    serviceMonthly: after("service") ? parseTaka(after("service")!) : 0, buyCostPct: 7,
    years: Math.min(20, Math.max(1, pctOf("for", 10))),
  };
}

export function investCommand(arg: string): Reply {
  if (!arg.trim()) return { text: INVEST_HELP };
  const i = parseInvest(arg);
  if ("error" in i) return { text: i.error };
  const r = rentVsBuy(i);
  return { text: sayInvest(r.rows, r.breakEven, r.monthly, i.years, `This assumes ${i.downPct}% down, a loan at ${i.ratePct}% over ${i.loanYears} years, the flat gaining ${i.growthPct}% a year, rent rising ${i.rentGrowthPct}% a year and savings earning ${i.returnPct}%. Buying costs about 7% on top for registration.`) };
}
