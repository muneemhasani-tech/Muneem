// SANDBOX ONLY: made-up sample data in the shape the live tools would get. Prices per sqft are rough guesses for
// trying the tools, not market figures.
import type { Buyer, Deal, Lead, LandRecord, Listing, Stop } from "./realtor";

let seed = 7;
const rnd = () => ((seed = (seed * 16807) % 2147483647) / 2147483647);
const BAND: Record<string, [number, number]> = { Bashundhara: [9500, 14000], Gulshan: [22000, 34000], Uttara: [8000, 12000], Mirpur: [6000, 9000], Dhanmondi: [15000, 24000], Aftabnagar: [6500, 9500] };
export function sampleListings(seenOn: string, drift = 0): Listing[] {
  const out: Listing[] = [];
  let n = 0;
  for (const [area, [lo, hi]] of Object.entries(BAND)) for (let i = 0; i < 9; i++) {
    const beds = 2 + Math.floor(rnd() * 3), sqft = Math.round((900 + beds * 250 + rnd() * 400) / 10) * 10;
    const per = (lo + rnd() * (hi - lo)) * (1 + drift);
    out.push({ id: `L${++n}`, area, type: "flat", beds, sqft, price: Math.round((per * sqft) / 1e5) * 1e5, seenOn });
  }
  out.push({ id: "L-odd", area: "Bashundhara", type: "flat", beds: 3, sqft: 1500, price: 75_000_000, seenOn }); // far off
  out.push({ id: "P1", area: "Purbachal", type: "land", katha: 5, price: 25_000_000, seenOn }, { id: "P2", area: "Purbachal", type: "land", katha: 3, price: 16_500_000, seenOn }, { id: "P3", area: "Purbachal", type: "land", katha: 10, price: 48_000_000, seenOn });
  return out;
}
export const BUYERS: Buyer[] = [
  { name: "Rahim Uddin", areas: ["Bashundhara", "Aftabnagar"], type: "flat", minBeds: 3, budget: 16_000_000 },
  { name: "Nasrin Akter", areas: ["Uttara"], type: "flat", minBeds: 2, budget: 12_000_000, minSqft: 1100 },
  { name: "Karim Chowdhury", areas: ["Purbachal"], type: "land", budget: 26_000_000 },
  { name: "Farhana Islam", areas: ["Gulshan"], type: "flat", minBeds: 4, budget: 30_000_000 },
];
export const LEADS: Lead[] = [
  { name: "Rahim Uddin", lastContact: "2026-12-18", lastNote: "the Block D flat", stage: "viewing" },
  { name: "Nasrin Akter", lastContact: "2026-12-22", lastNote: "Uttara Sector 7", stage: "new" },
  { name: "Tanvir Hasan", lastContact: "2026-12-15", lastNote: "the 5 katha Purbachal plot", stage: "offer" },
  { name: "Shila Rahman", lastContact: "2026-12-10", lastNote: "a Mirpur flat", stage: "lost" },
  { name: "Imran Kabir", lastContact: "2026-12-19", lastNote: "renting out a flat in Banani", stage: "new" },
];
export const DEED: LandRecord = { khatian: "RS 1245", dag: "3381", mouza: "Purbachal", owners: ["Md. Abdul Karim", "Mst. Rokeya Begum"], areaDecimal: 8.25 };
export const RECORD_OK: LandRecord = { khatian: "RS 1245", dag: "3381", mouza: "Purbachal", owners: ["Abdul Karim", "Rokeya Begum"], areaDecimal: 8.25 };
export const RECORD_BAD: LandRecord = { khatian: "RS 1245", dag: "3318", mouza: "Purbachal", owners: ["Abdul Karim", "Jamal Hossain"], areaDecimal: 7.5 };
export const OFFICE: Stop = { name: "MRA office, Bashundhara", lat: 23.8193, lon: 90.4325 };
export const VISITS: Stop[] = [
  { name: "Gulshan 2 flat", lat: 23.7925, lon: 90.4153 },
  { name: "Uttara Sector 7 flat", lat: 23.8696, lon: 90.3988 },
  { name: "Bashundhara Block D flat", lat: 23.8136, lon: 90.429 },
  { name: "Banani Road 11 flat", lat: 23.7937, lon: 90.4066 },
  { name: "Aftabnagar plot", lat: 23.768, lon: 90.444 },
];
export const VOICE = "Just had a call with Mr Hasan Mahmud, his number is 01712 345678. He wants a three bedroom flat in Bashundhara, budget about 1.6 crore. Visit on Saturday at 11 for the Block D flat.";
export const DEALS: Deal[] = [
  { id: "D1", client: "Rahim Uddin", stage: "papers check", since: "2026-12-05", papers: ["khatian", "land tax receipt"] },
  { id: "D2", client: "Nasrin Akter", stage: "offer", since: "2026-12-20", papers: ["offer letter"], loan: true },
  { id: "D3", client: "Tanvir Hasan", stage: "registration", since: "2026-12-16", papers: ["stamp duty receipt"] },
];
