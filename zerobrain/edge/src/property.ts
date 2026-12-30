// Property tools for a Dhaka agent, answered by the cloud with the laptop on or off (docs/inhouse/property.md).
// Fixed math, no AI: registration cost, loan payment, rental yield, area units, price per unit, MRA's fees and
// the paper checklist. Only /listing asks a model, to write a post from the facts given.
//
// Registration rates differ between sources and change with each budget, so they are settings the owner can
// change (/cost set ...), each answer shows the rates it used, and none is called final.

import { SQFT_PER } from "./spatial";

export type PropDeps = { DB: D1Database; now: () => number; write?: (system: string, prompt: string) => Promise<string> };
export type Reply = { text: string };

export const PROPERTY_HELP = `🏠 Property tools (cloud, laptop on or off):
/cost 1.2cr flat 1450 sqft developer – what the buyer pays to register (also: land, union, pourashava)
/cost rates – the rates it uses; /cost set stamp 1.5 to change one
/emi 80 lakh 11% 20y [down 20%] – the monthly loan payment
/yield 1.2cr 45k [service 5k] [vacant 1] – rental yield and payback
/units 5 katha – the same area in sqft, decimal, bigha, acre and m²
/rate 1.2cr 1450 sqft [bashundhara] – price per sqft and per katha, against your own area figures
/fee 1.2cr [nrb] – MRA's fee for a deal
/docs land | flat | building – papers to check before buying
/listing 3 bed flat, Bashundhara Block D, 1,650 sqft, 1.4cr, south facing – a post ready to share
/visits office, Gulshan 2, Banani Road 11 – the best order for site visits, with drive times
/invest 1.4cr rent 45k – whether buying or renting comes out ahead over 10 years
/landcheck mouza Purbachal dag 3381 – free steps to check the owner, recent sales and what can be built (also: project X)
/plot mouza Purbachal dag 3381 – one report from the khatian and the DAP report you sent for that plot`;

// ---------- money and numbers ----------

/** "1.2cr", "85 lakh", "85L", "৳85,00,000", "45k", "1.25 crore" -> taka. NaN if it is no amount. */
export function parseTaka(s: string): number {
  const t = s.toLowerCase().replace(/[৳,\s]|tk\.?|bdt|taka/g, "");
  const m = t.match(/^(\d+(?:\.\d+)?)(cr|crore|crores|l|lac|lacs|lakh|lakhs|k|thousand|m|mn|million)?$/);
  if (!m) return NaN;
  const n = Number(m[1]);
  const mult: Record<string, number> = { cr: 1e7, crore: 1e7, crores: 1e7, l: 1e5, lac: 1e5, lacs: 1e5, lakh: 1e5, lakhs: 1e5, k: 1e3, thousand: 1e3, m: 1e6, mn: 1e6, million: 1e6 };
  return Math.round(n * (m[2] ? mult[m[2]] : 1));
}

/** Pulls the first amount out of words: "80 lakh 11%" -> 8000000, with the rest of the words. */
export function takeTaka(words: string[]): { amount: number; rest: string[] } {
  for (let i = 0; i < words.length; i++) {
    const two = i + 1 < words.length ? parseTaka(words[i] + words[i + 1]) : NaN;
    if (Number.isFinite(two) && /^[a-z]+$/i.test(words[i + 1]) && !Number.isFinite(parseTaka(words[i + 1]))) {
      return { amount: two, rest: [...words.slice(0, i), ...words.slice(i + 2)] };
    }
    const one = parseTaka(words[i]);
    if (Number.isFinite(one)) return { amount: one, rest: [...words.slice(0, i), ...words.slice(i + 1)] };
  }
  return { amount: NaN, rest: words };
}

/** Taka the way people in Dhaka say it: ৳1.25 crore, ৳85 lakh, ৳45,000. */
export function taka(n: number): string {
  if (!Number.isFinite(n)) return "–";
  const a = Math.abs(n), sign = n < 0 ? "−" : "";
  const trim = (x: number, d: number) => x.toFixed(d).replace(/\.?0+$/, "");
  if (a >= 1e7) return `${sign}৳${trim(a / 1e7, 2)} crore`;
  if (a >= 1e5) return `${sign}৳${trim(a / 1e5, 2)} lakh`;
  return `${sign}৳${Math.round(a).toLocaleString("en-IN")}`;
}
const pct = (x: number, d = 1) => `${Number(x.toFixed(d))}%`;
const words = (arg: string) => arg.trim().split(/\s+/).filter(Boolean);
const num = (s: string) => Number(s.replace(/[%,]/g, ""));

// ---------- registration cost ----------

export type Rates = Record<RateKey, number>;
export type RateKey = "stamp" | "registration" | "localcity" | "localtown" | "localunion" | "vatsmall" | "vatmid" | "vatlarge" | "vatsize" | "vatsize2" | "fixed" | "mutation";
export const DEFAULT_RATES: Rates = {
  stamp: 1.5, // % of deed value (Stamp Act 1899)
  registration: 1, // %
  localcity: 2, // % local government tax in a city corporation (FY2025-26 budget, TBS 2 Jun 2025; MRA Data Center)
  localtown: 2, // % in a pourashava (same)
  localunion: 3, // % in a union parishad (same)
  vatsmall: 1, // % VAT on a developer flat up to vatsize sqft (FY2025-26 budget)
  vatmid: 2, // % from vatsize to vatsize2 sqft
  vatlarge: 3, // % above vatsize2
  vatsize: 1600, // sqft
  vatsize2: 2400, // sqft
  fixed: 20000, // ৳ deed writing, e-fee, N-fee, affidavit and chalan, a rough middle of ৳15,000 to ৳25,000
  mutation: 1170, // ৳ e-namjari: application 70, notice 50, khatian 100, DCR 950
};
const RATE_NAMES: Record<RateKey, string> = {
  stamp: "Stamp duty (%)", registration: "Registration fee (%)", localcity: "Local government tax, city corporation (%)",
  localtown: "Local government tax, pourashava (%)", localunion: "Local government tax, union parishad (%)", vatsmall: "VAT, developer flat up to the size (%)", vatmid: "VAT, developer flat between the two sizes (%)",
  vatlarge: "VAT, developer flat above the size (%)", vatsize: "VAT size line (sqft)", vatsize2: "VAT upper size line (sqft)", fixed: "Deed writing and small fees (৳)", mutation: "Mutation, e-namjari (৳)",
};
const RATES_KEY = "property_rates";
export const RATES_SOURCE = "Defaults from MRA's Data Center (checked 23 Dec 2026): stamp duty on flats 1.5% (owner's rule), FY2025-26 budget rates for the rest. Resale between private owners has no VAT. Source tax is extra (5% of deed value or the area minimum for land; 8% for a flat). The Oct 2026 panel proposal to cut fees is not law.";

let ready = false;
async function schema(DB: D1Database) {
  if (ready) return;
  await DB.prepare("CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT)").run();
  ready = true;
}
export function resetPropertySchema() {
  ready = false;
}

export async function loadRates(DB: D1Database): Promise<{ rates: Rates; changed: string | null }> {
  await schema(DB);
  const r = await DB.prepare("SELECT v FROM kv WHERE k = ?").bind(RATES_KEY).first<{ v: string }>();
  try {
    const saved = r ? JSON.parse(r.v) : null;
    return { rates: { ...DEFAULT_RATES, ...(saved?.rates ?? {}) }, changed: saved?.at ?? null };
  } catch {
    return { rates: { ...DEFAULT_RATES }, changed: null };
  }
}

export type CostInput = { price: number; kind: "flat" | "land"; sqft?: number; developer: boolean; area: "city" | "town" | "union" };
export type CostLine = { name: string; amount: number; note?: string };

export function registrationCost(i: CostInput, r: Rates): { lines: CostLine[]; total: number; share: number } {
  const local = i.area === "union" ? r.localunion : i.area === "town" ? r.localtown : r.localcity;
  const lines: CostLine[] = [
    { name: "Stamp duty", amount: (i.price * r.stamp) / 100, note: pct(r.stamp, 2) },
    { name: "Registration fee", amount: (i.price * r.registration) / 100, note: pct(r.registration, 2) },
    { name: "Local government tax", amount: (i.price * local) / 100, note: `${pct(local, 2)}, ${i.area === "union" ? "union parishad" : i.area === "town" ? "pourashava" : "city corporation"}` },
  ];
  if (i.kind === "flat" && i.developer) {
    if (i.sqft) {
      const v = i.sqft > r.vatsize2 ? r.vatlarge : i.sqft > r.vatsize ? r.vatmid : r.vatsmall;
      const band = i.sqft > r.vatsize2 ? `over ${r.vatsize2}` : i.sqft > r.vatsize ? `${r.vatsize + 1} to ${r.vatsize2}` : `up to ${r.vatsize}`;
      lines.push({ name: "VAT on a developer flat", amount: (i.price * v) / 100, note: `${pct(v, 2)}, ${band} sqft` });
    } else {
      lines.push({ name: "VAT on a developer flat", amount: (i.price * r.vatsmall) / 100, note: `${pct(r.vatsmall, 2)} up to ${r.vatsize} sqft, ${pct(r.vatmid, 2)} to ${r.vatsize2}, ${pct(r.vatlarge, 2)} above: give the size` });
    }
  }
  lines.push({ name: "Deed writing and small fees", amount: r.fixed, note: "rough" });
  if (i.kind === "land") lines.push({ name: "Mutation (e-namjari)", amount: r.mutation });
  const total = lines.reduce((s, l) => s + l.amount, 0);
  return { lines, total, share: (total / i.price) * 100 };
}

export function parseCost(arg: string): CostInput | { error: string } {
  const w = words(arg.toLowerCase());
  const { amount, rest } = takeTaka(w);
  if (!Number.isFinite(amount) || amount < 10000) return { error: "Give the deed value, for example: 1.2cr flat 1450 sqft developer" };
  const sqIdx = rest.findIndex((x) => /^(sqft|sft|sq\.?ft|ft)$/.test(x));
  const inline = rest.map((x) => x.match(/^(\d{3,5})(sqft|sft)$/)).find(Boolean);
  const sqft = inline ? Number(inline[1]) : sqIdx > 0 ? num(rest[sqIdx - 1]) : undefined;
  const kind = rest.some((x) => /^(land|plot|jomi|katha)$/.test(x)) ? "land" : "flat";
  const developer = rest.some((x) => /^(developer|new|dev)$/.test(x));
  const area = rest.some((x) => /^(union|village|rural)$/.test(x)) ? "union" : rest.some((x) => /^(pourashava|paurashava|town|municipality)$/.test(x)) ? "town" : "city";
  return { price: amount, kind, sqft: sqft && Number.isFinite(sqft) ? sqft : undefined, developer, area };
}

export async function costCommand(d: PropDeps, arg: string): Promise<Reply> {
  const w = words(arg.toLowerCase());
  if (w[0] === "rates") return { text: await ratesText(d) };
  if (w[0] === "set") return { text: await setRate(d, w[1], w[2]) };
  if (w[0] === "reset") return { text: await resetRates(d) };
  const p = parseCost(arg);
  if ("error" in p) return { text: p.error };
  const { rates, changed } = await loadRates(d.DB);
  const c = registrationCost(p, rates);
  const lines = c.lines.map((l) => `• ${l.name}: ${taka(l.amount)}${l.note ? ` (${l.note})` : ""}`);
  const head = `🏠 Registering a ${p.developer ? "developer " : ""}${p.kind}${p.sqft ? ` of ${p.sqft.toLocaleString("en-IN")} sqft` : ""} at ${taka(p.price)}: about ${taka(c.total)} (${pct(c.share)}) for the buyer.`;
  const tail = [
    changed
      ? `_The seller usually pays the source (gain) tax. Rates as you set them on ${changed.slice(0, 10)}._`
      : "_The seller usually pays the source (gain) tax. Rates are the 2026 defaults; your deed writer confirms them._",
  ];
  return { text: [head, "", ...lines, "", ...tail].join("\n") };
}

async function ratesText(d: PropDeps): Promise<string> {
  const { rates, changed } = await loadRates(d.DB);
  const rows = (Object.keys(RATE_NAMES) as RateKey[]).map((k) => `• ${RATE_NAMES[k]}: ${k === "fixed" || k === "mutation" ? taka(rates[k]) : rates[k]} (/cost set ${k} …)`);
  return ["🏠 Registration rates in use", ...rows, "", changed ? `Last changed ${changed.slice(0, 10)}. /cost reset goes back to the defaults.` : RATES_SOURCE].join("\n");
}

async function setRate(d: PropDeps, key?: string, value?: string): Promise<string> {
  if (!key || !(key in DEFAULT_RATES)) return `Which rate? One of: ${Object.keys(DEFAULT_RATES).join(", ")}. For example: /cost set stamp 1`;
  const k = key as RateKey;
  const v = k === "fixed" || k === "mutation" ? parseTaka(value ?? "") : num(value ?? "");
  const max = k === "vatsize" ? 10000 : k === "fixed" || k === "mutation" ? 500000 : 20;
  if (!Number.isFinite(v) || v < 0 || v > max) return `That value doesn't look right for ${RATE_NAMES[k]}. For example: /cost set ${k} ${DEFAULT_RATES[k]}`;
  const { rates } = await loadRates(d.DB);
  rates[k] = v;
  const at = new Date(d.now()).toISOString();
  await d.DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(RATES_KEY, JSON.stringify({ rates, at })).run();
  return `Saved: ${RATE_NAMES[k]} is now ${k === "fixed" || k === "mutation" ? taka(v) : v}. Every /cost uses it from now on.`;
}

async function resetRates(d: PropDeps): Promise<string> {
  await schema(d.DB);
  await d.DB.prepare("DELETE FROM kv WHERE k = ?").bind(RATES_KEY).run();
  return "Back to the default registration rates. /cost rates shows them.";
}

// ---------- loan payment ----------

export function emi(principal: number, ratePct: number, years: number): { monthly: number; total: number; interest: number } {
  const n = Math.round(years * 12), r = ratePct / 1200;
  const monthly = r === 0 ? principal / n : (principal * r * (1 + r) ** n) / ((1 + r) ** n - 1);
  return { monthly, total: monthly * n, interest: monthly * n - principal };
}

export function emiCommand(arg: string): Reply {
  const w = words(arg.toLowerCase());
  const di = w.findIndex((x) => x === "down");
  let down = 0, downText = "";
  let base = w;
  if (di >= 0 && w[di + 1]) {
    const unit = w[di + 2] && /^(cr|crore|crores|lakh|lakhs|lac|lacs|l|k|m)$/.test(w[di + 2]);
    downText = unit ? w[di + 1] + w[di + 2] : w[di + 1];
    base = [...w.slice(0, di), ...w.slice(di + (unit ? 3 : 2))];
  }
  const { amount, rest } = takeTaka(base);
  const rate = rest.map((x) => x.match(/^(\d+(?:\.\d+)?)%$/)).find(Boolean);
  const yrs = rest.map((x) => x.match(/^(\d+(?:\.\d+)?)(y|yr|yrs|year|years)$/)).find(Boolean) ?? (() => {
    const i = rest.findIndex((x) => /^(y|yr|yrs|year|years)$/.test(x));
    return i > 0 ? [rest[i - 1], rest[i - 1]] : null;
  })();
  if (!Number.isFinite(amount) || !rate || !yrs) return { text: "Give the price, the yearly rate and the years, for example: 80 lakh 11% 20y down 20%" };
  if (downText) down = downText.endsWith("%") ? (amount * num(downText)) / 100 : parseTaka(downText);
  if (!Number.isFinite(down) || down < 0 || down >= amount) return { text: "The down payment must be less than the price, for example: down 20% or down 15 lakh" };
  const years = Number(yrs[1]), r = Number(rate[1]);
  if (!(years > 0 && years <= 40) || !(r >= 0 && r <= 40)) return { text: "Years go up to 40 and the rate up to 40%." };
  const loan = amount - down, e = emi(loan, r, years);
  return {
    text: [
      `🏦 ${taka(e.monthly)} a month for ${years} years at ${pct(r, 2)} on a loan of ${taka(loan)}.`,
      "",
      down ? `• Down payment: ${taka(down)}` : null,
      `• Total paid: ${taka(e.total)}`,
      `• Of that, interest: ${taka(e.interest)}`,
      "",
      "_Banks lend a share of the price and add fees. Islamic home finance uses rent instead of interest, with a similar monthly figure._",
    ].filter((x) => x !== null).join("\n"),
  };
}

// ---------- rental yield ----------

export function rentalYield(price: number, rent: number, service = 0, vacantMonths = 0) {
  const gross = (rent * 12 * 100) / price;
  const netYear = rent * (12 - vacantMonths) - service * 12;
  return { gross, net: (netYear * 100) / price, netYear, payback: netYear > 0 ? price / netYear : Infinity };
}

export const DEFAULT_VACANT_MONTHS = 1;

export function yieldCommand(arg: string): Reply {
  const w = words(arg.toLowerCase());
  const pick = (word: string, dflt = 0): number => {
    const i = w.findIndex((x) => x === word);
    if (i < 0 || !w[i + 1]) return dflt;
    const v = word === "vacant" ? num(w[i + 1]) : parseTaka(w[i + 1]);
    w.splice(i, 2);
    return v;
  };
  // net means after costs: with no "vacant" given, count 1 empty month a year (said out loud below)
  const service = pick("service"), vacant = pick("vacant", DEFAULT_VACANT_MONTHS);
  const vacantSaid = /\bvacant\b/.test(arg.toLowerCase());
  const a = takeTaka(w), b = takeTaka(a.rest);
  if (!Number.isFinite(a.amount) || !Number.isFinite(b.amount) || b.amount >= a.amount) return { text: "Give the price, then the monthly rent, for example: 1.2cr 45k" };
  if (!Number.isFinite(service) || !Number.isFinite(vacant) || vacant > 11) return { text: "service is a monthly amount, vacant is months a year (0 to 11)." };
  const y = rentalYield(a.amount, b.amount, service, vacant);
  return {
    text: [
      `📈 Gross yield ${pct(y.gross, 2)}, net ${pct(y.net, 2)} on ${taka(a.amount)} at ${taka(b.amount)} a month.`,
      "",
      `• Net rent a year: ${taka(y.netYear)}${service ? ` after ${taka(service)} a month service charge` : ""}${vacant ? ` and ${vacant} empty month${vacant === 1 ? "" : "s"}` : ""}`,
      `• Pays back the price in ${Number.isFinite(y.payback) ? `${y.payback.toFixed(1)} years` : "never at this rent"}, before tax and repairs`,
      ...(vacantSaid ? [] : ["", `Net counts ${DEFAULT_VACANT_MONTHS} empty month a year${service ? "" : " and no service charge"}. Add "vacant 0" or "service 5k" to change it.`]),
    ].join("\n"),
  };
}

// ---------- area units and price per unit ----------

const UNIT_ALIASES: Record<string, string> = {
  sqft: "sqft", sft: "sqft", ft: "sqft", "sq.ft": "sqft", sqm: "sqm", m2: "sqm", "m²": "sqm", katha: "katha", kata: "katha", kotha: "katha",
  decimal: "decimal", decimals: "decimal", shotok: "decimal", shatak: "decimal", satak: "decimal", bigha: "bigha", bighas: "bigha", acre: "acre", acres: "acre",
};
export function unitOf(s: string): string | null {
  return UNIT_ALIASES[s.toLowerCase().replace(/s$/, "")] ?? UNIT_ALIASES[s.toLowerCase()] ?? null;
}

export function unitsCommand(arg: string): Reply {
  const m = arg.trim().toLowerCase().match(/^(\d+(?:\.\d+)?)\s*([a-z.²0-9]+)$/);
  const u = m ? unitOf(m[2]) : null;
  if (!m || !u) return { text: "Give a number and a unit, for example: 5 katha (katha, decimal, bigha, acre, sqft, sqm)" };
  const sqft = Number(m[1]) * SQFT_PER[u];
  const show = (unit: string, label: string, d: number) => `• ${Number((sqft / SQFT_PER[unit]).toFixed(d)).toLocaleString("en-IN")} ${label}`;
  return {
    text: [
      `📐 ${m[1]} ${u} is ${Math.round(sqft).toLocaleString("en-IN")} sqft.`,
      "",
      show("katha", "katha", 2), show("decimal", "decimal (shatak)", 2), show("bigha", "bigha", 3), show("acre", "acre", 3), show("sqm", "m²", 1),
      "",
      "Dhaka measures: 1 katha = 720 sqft, 1 bigha = 20 katha. Village bigha sizes can differ.",
    ].join("\n"),
  };
}

// The owner's own area figures (his notes, mid-2026). Shown as his, never as market data.
export const BENCHMARKS: Record<string, { label: string; flatSqft?: [number, number]; landKatha?: [number, number] }> = {
  bashundhara: { label: "Bashundhara", flatSqft: [9000, 11000], landKatha: [60e5, 110e5] },
  purbachal: { label: "Purbachal", landKatha: [76e5, 76e5] },
};

export function rateCommand(arg: string): Reply {
  const w = words(arg.toLowerCase());
  const { amount, rest } = takeTaka(w);
  const ui = rest.findIndex((x) => unitOf(x));
  const size = ui > 0 ? num(rest[ui - 1]) : NaN;
  if (!Number.isFinite(amount) || !(size > 0)) return { text: "Give the price and the size, for example: 1.2cr 1450 sqft bashundhara, or 3.8cr 5 katha purbachal" };
  const unit = unitOf(rest[ui])!;
  const sqft = size * SQFT_PER[unit];
  const perSqft = amount / sqft, perKatha = amount / (sqft / 720);
  const area = rest.map((x) => BENCHMARKS[x]).find(Boolean);
  const lines = [`📏 ${taka(perSqft)} per sqft, ${taka(perKatha)} per katha (${size} ${unit} at ${taka(amount)}).`];
  if (area) {
    const isLand = unit !== "sqft" && unit !== "sqm";
    const band = isLand ? area.landKatha : area.flatSqft;
    const value = isLand ? perKatha : perSqft;
    if (band) {
      const where = value < band[0] ? "below" : value > band[1] ? "above" : "inside";
      const range = band[0] === band[1] ? taka(band[0]) : `${taka(band[0])} to ${taka(band[1])}`;
      lines.push("", `Your own ${area.label} figure for ${isLand ? "land" : "flats"} is ${range} per ${isLand ? "katha" : "sqft"}: this is ${where} it. Those are your mid-2026 notes, not today's market.`);
    }
  }
  return { text: lines.join("\n") };
}

// ---------- MRA's fees ----------

export function feeCommand(arg: string): Reply {
  const w = words(arg.toLowerCase());
  const { amount, rest } = takeTaka(w);
  if (!Number.isFinite(amount)) return { text: "Give the deal value, for example: 1.2cr (or 1.2cr nrb)" };
  const nrb = rest.includes("nrb");
  const lines = nrb
    ? [`💼 NRB Concierge bundle at 3% to 3.5%: ${taka(amount * 0.03)} to ${taka(amount * 0.035)} on ${taka(amount)}.`]
    : [
        `💼 MRA's fee on ${taka(amount)}: ${taka(amount * 0.0275)} in all.`,
        "",
        `• Brokerage, 2%: ${taka(amount * 0.02)}`,
        `• Due diligence, 0.75%: ${taka(amount * 0.0075)}`,
      ];
  lines.push("", "_From your fee stack. VAT on the service is not included._");
  return { text: lines.join("\n") };
}

// ---------- paper checklist ----------

const DOCS: Record<string, { title: string; items: string[] }> = {
  land: {
    title: "Land or plot",
    items: [
      "The chain of sale deeds (bia dolil) back 25 years or more, each one registered",
      "Khatians: CS, SA, RS and BS (City jorip in Dhaka), with the seller's name on the latest",
      "Mutation (namjari) khatian and DCR in the seller's name",
      "Land development tax (khajna) receipts, paid up to this year",
      "Search at the sub-registry office: no mortgage, sale or agreement on it (non-encumbrance)",
      "Mouza map and a surveyor's measurement on site: the plot matches the papers",
      "No case in court, and no acquisition notice from the government",
      "Heirs' certificate (warish) and every heir signing, if the land was inherited",
      "A valid, registered power of attorney if someone sells for the owner",
      "Red flag: khatian No. 1 is government (khas) land",
      "RAJUK or the local authority's land use clearance before building",
    ],
  },
  flat: {
    title: "Flat (ready)",
    items: [
      "The land papers of the building, as for land",
      "Joint venture agreement between the landowner and the developer",
      "RAJUK approved plan and building permit; the floors built match it",
      "Occupancy certificate for a finished building",
      "Allotment letter and every payment receipt",
      "Sale deed for the flat with its share of the land, and mutation of that share",
      "No bank loan on the project, or the bank's no objection letter",
      "Utility bills and connections paid up; service charge and owners' association rules",
    ],
  },
  building: {
    title: "Flat under construction",
    items: [
      "The developer is registered under the Real Estate Development and Management Act 2010, and is a REHAB member",
      "Land papers and the joint venture agreement",
      "RAJUK approved plan and permit for the floors being sold",
      "Handover date and a penalty for delay in the agreement",
      "Payment schedule tied to the stage of building",
      "Specification list (fittings, lift, generator, parking) attached to the agreement",
      "No bank loan on the land or project, or the bank's no objection letter",
      "The developer's other finished projects: visit one and ask the owners",
    ],
  },
};

export function docsCommand(arg: string): Reply {
  const k = (words(arg.toLowerCase())[0] ?? "").replace(/^plot$/, "land").replace(/^(apartment|ready)$/, "flat").replace(/^(construction|under|new)$/, "building");
  const d = DOCS[k];
  if (!d) return { text: "Which kind? /docs land, /docs flat or /docs building (under construction)" };
  return { text: [`📑 Papers to check: ${d.title}`, ...d.items.map((x, i) => `${i + 1}. ${x}`), "", "_A general list. A property lawyer confirms each paper and its originals._"].join("\n") };
}

// ---------- a listing post ----------

export const LISTING_SYSTEM = `You write property listings for MRA Real Estate in Dhaka. Use only the facts given; never add a feature,
price, size, road or view that is not in them. Full English, simple words, no Banglish. Output exactly:
a title line under 70 characters; a blank line; 4 to 6 lines that each start with "• " and hold one fact;
a blank line; one closing line inviting the reader to message MRA Real Estate to book a visit. No hashtags, no emoji
except the bullets, no claims like "best" or "guaranteed".`;

export async function listingCommand(d: PropDeps, arg: string): Promise<Reply> {
  const facts = arg.trim();
  if (facts.length < 12) return { text: "Give the facts in one line, for example: 3 bed flat, Bashundhara Block D, 1,650 sqft, 1.4cr, south facing, 2 parking" };
  if (facts.length > 800) return { text: "That's long for one listing: give the main facts in under 800 characters." };
  if (!d.write) return { text: "Writing listings isn't set up here." };
  // every free engine busy or down: say so, instead of failing silently and being retried behind his back
  const out = (await d.write(LISTING_SYSTEM, `Facts: ${facts}`).catch(() => "")).trim();
  return { text: out ? `${out}\n\n_Written from your facts only. Check each line before you post._` : "No engine answered just now. Try again in a minute." };
}
