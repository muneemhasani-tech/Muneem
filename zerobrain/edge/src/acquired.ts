// RAJUK's list of land it has acquired (LA cases), read once a month from RAJUK's public PDF so a land check can
// warn when a mouza is on it. The PDF is a scan in Bangla, so a free model that reads PDFs pulls out the rows,
// a few pages per cron tick. The last good list stays if a read fails. Public government data only.

export interface AcqRow {
  case: string; // L.A. case number, as printed (Bangla digits kept)
  project: string; // project name, as printed
  year: string; // year of the acquisition order
  acres: string; // total land, acres, as printed
  mouza: string; // mouza name, Bangla, as printed
  mouzaEn: string; // the same name in English letters (from the reader)
  district: string;
}

export interface AcqList { rows: AcqRow[]; readAt: number; source: string }

/** RAJUK "acquired land (Estate and Land-01) LA cases included in the gazette", linked from RAJUK's lists page. */
export const RAJUK_LA_PDF =
  "https://objectstorage.ap-dcc-gazipur-1.oraclecloud15.com/n/axvjbnqprylg/b/V2Ministry/o/office-rajuk/2024/12/b28e4822efde4a1c987b0528b82ef610.pdf";

const MONTH = 30 * 86_400_000;
const RETRY = 86_400_000; // a failed read is tried again the next day
const RETRY_BUSY = 30 * 60_000; // the free reader was busy: try again in half an hour, keeping the pages read so far
const PAGES_PER_TICK = 2;
const MAX_PAGES = 60;
const LOCK_MS = 7 * 60_000;
const MIN_ROWS = 20; // fewer than this means the read went wrong: keep the old list
export const MAX_PDF_BYTES = 14 * 1024 * 1024; // inline limit of the free reader, after base64

export interface AcqDeps {
  kvGet(k: string): Promise<string | null>;
  kvSet(k: string, v: string): Promise<void>;
  /** The PDF's bytes, or throw. */
  getPdf(url: string): Promise<Uint8Array>;
  /** Ask the reader for pages [from, to] (1-based); returns the model's raw text. */
  readPages(pdf: Uint8Array, from: number, to: number, prompt: string): Promise<string>;
  now(): number;
}

export const ACQ_PROMPT = (from: number, to: number) =>
  [
    `This PDF is RAJUK's table of land acquisition (L.A.) cases, scanned, in Bangla. Read only pages ${from} to ${to}.`,
    "For every table row on those pages, give: case (L.A. case number), project (project name), year (year of the order),",
    "acres (total land in acres), mouza (mouza name in Bangla), mouzaEn (the mouza name in English letters, the usual spelling),",
    "district. Copy Bangla text exactly as printed; write numbers as printed. Skip the header row. Never guess: use \"\" if a cell is unreadable.",
    `If the PDF has no page ${from}, answer {"end": true}. Otherwise answer only JSON: {"rows": [ {...}, ... ]}`,
  ].join(" ");

/** Pull rows out of the reader's answer; tolerant of code fences and stray text around the JSON. */
export function parseRows(raw: string): { rows: AcqRow[]; end: boolean } {
  const s = raw.replace(/```(?:json)?/gi, "");
  const a = s.indexOf("{");
  const b = s.lastIndexOf("}");
  if (a < 0 || b <= a) throw new Error("no JSON in the answer");
  const j = JSON.parse(s.slice(a, b + 1));
  if (j.end === true && !Array.isArray(j.rows)) return { rows: [], end: true };
  if (!Array.isArray(j.rows)) throw new Error("no rows in the answer");
  const str = (v: unknown) => (typeof v === "string" ? v : typeof v === "number" ? String(v) : "").trim().slice(0, 200);
  const rows = j.rows
    .map((r: any) => ({ case: str(r.case), project: str(r.project), year: str(r.year), acres: str(r.acres), mouza: str(r.mouza), mouzaEn: str(r.mouzaEn), district: str(r.district) }))
    .filter((r: AcqRow) => r.mouza || r.mouzaEn);
  return { rows, end: false };
}

/** Once a minute from cron. Does nothing until the list is a month old (or never read); then reads a few pages per
 *  tick, keeping its progress in kv, and swaps the new list in only when the whole PDF has been read. */
export async function acquiredTick(d: AcqDeps): Promise<string | null> {
  const t = d.now();
  const listAt = Number((await d.kvGet("rajuk_la_at")) || 0);
  const failAt = Number((await d.kvGet("rajuk_la_fail")) || 0);
  const wait = (await d.kvGet("rajuk_la_fail_kind")) === "busy" ? RETRY_BUSY : RETRY;
  if (t - listAt < MONTH || t - failAt < wait) return null;
  // a read takes up to two minutes and cron ticks every minute: one reader at a time
  if (t - Number((await d.kvGet("rajuk_la_lock")) || 0) < LOCK_MS) return null;
  await d.kvSet("rajuk_la_lock", String(t));
  const url = (await d.kvGet("rajuk_la_url")) || RAJUK_LA_PDF;
  const prog = JSON.parse((await d.kvGet("rajuk_la_partial")) || "null") as { page: number; rows: AcqRow[] } | null;
  const page = prog?.page ?? 1;
  const rows = prog?.rows ?? [];
  try {
    const pdf = await d.getPdf(url);
    if (pdf.byteLength > MAX_PDF_BYTES) throw new Error(`the PDF is too large to read (${Math.round(pdf.byteLength / 1e6)} MB)`);
    const to = page + PAGES_PER_TICK - 1;
    const got = parseRows(await d.readPages(pdf, page, to, ACQ_PROMPT(page, to)));
    const all = rows.concat(got.rows);
    const done = got.end || (got.rows.length === 0 && page > 1) || to >= MAX_PAGES;
    if (!done) {
      await d.kvSet("rajuk_la_partial", JSON.stringify({ page: to + 1, rows: all }));
      await d.kvSet("rajuk_la_lock", "0");
      return null;
    }
    await d.kvSet("rajuk_la_partial", "null");
    if (all.length < MIN_ROWS) throw new Error(`only ${all.length} rows came out`);
    const list: AcqList = { rows: all, readAt: t, source: url };
    await d.kvSet("rajuk_la", JSON.stringify(list));
    await d.kvSet("rajuk_la_at", String(t));
    await d.kvSet("rajuk_la_lock", "0");
    return `I read RAJUK's acquired land list: ${all.length} cases. A land check now warns when a mouza is on it.`;
  } catch (e) {
    // the free reader being busy, rate limited or slow is not a broken read: keep the pages and try again soon
    const busy = /^(Error: )?busy:|timed out/i.test(String(e));
    if (!busy) await d.kvSet("rajuk_la_partial", "null");
    await d.kvSet("rajuk_la_fail_kind", busy ? "busy" : "failed");
    await d.kvSet("rajuk_la_fail", String(t));
    await d.kvSet("rajuk_la_lock", "0");
    console.log("rajuk la:", String(e).slice(0, 200));
    return null;
  }
}

/** Read the list again on the next tick (for "/landcheck refresh"). */
export async function refreshAcquired(d: Pick<AcqDeps, "kvSet">): Promise<void> {
  await d.kvSet("rajuk_la_fail_kind", "");
  await d.kvSet("rajuk_la_at", "0");
  await d.kvSet("rajuk_la_fail", "0");
  await d.kvSet("rajuk_la_partial", "null");
  await d.kvSet("rajuk_la_lock", "0");
}

export async function loadAcquired(kvGet: (k: string) => Promise<string | null>): Promise<AcqList | null> {
  try {
    const j = JSON.parse((await kvGet("rajuk_la")) || "null");
    return j && Array.isArray(j.rows) ? (j as AcqList) : null;
  } catch {
    return null;
  }
}

// ---------- matching a mouza ----------

const BN_DIGITS = "০১২৩৪৫৬৭৮৯";
/** Words that only mean "town/city" in front of a mouza name: "শহর খিলগাঁও", "Shahar Khilgaon". */
const PREFIX = /^(?:শহর|sha?har|sohor|city)\s+/iu;

/** Lower case, Bangla digits to ASCII, "town" prefix and punctuation gone, spaces squeezed. */
export function normMouza(s: string): string {
  return [...s.normalize("NFC").toLowerCase()]
    .map((c) => (BN_DIGITS.includes(c) ? String(BN_DIGITS.indexOf(c)) : c))
    .join("")
    .replace(/[^\p{L}\p{M}\p{N}]+/gu, " ")
    .trim()
    .replace(PREFIX, "")
    .replace(/\s+/g, " ");
}

/** English spellings of one Bangla name vary (Mohakhali, Mahakhali; Khilgaon, Khilgao): fold the usual swaps. */
function foldEn(s: string): string {
  return s
    .replace(/\s+/g, "")
    .replace(/oo|ou/g, "u")
    .replace(/[aeiouy]/g, "")
    .replace(/(.)\1+/g, "$1")
    .replace(/w/g, "b")
    .replace(/z/g, "j");
}

function editDistance(a: string, b: string): number {
  const m = a.length;
  const n = b.length;
  let prev = Array.from({ length: n + 1 }, (_, j) => j);
  for (let i = 1; i <= m; i++) {
    const cur = [i];
    for (let j = 1; j <= n; j++) cur[j] = Math.min(prev[j] + 1, cur[j - 1] + 1, prev[j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
    prev = cur;
  }
  return prev[n];
}

/** Rows whose mouza is the one he named, in Bangla or English letters. Whole names only, so "Dhaka" never matches
 *  "শহর ঢাকা" by accident; one typo is forgiven in a long English name. */
export function findMouza(rows: AcqRow[], mouza: string): AcqRow[] {
  const q = normMouza(mouza);
  if (q.length < 3) return [];
  const isBn = /[\u0980-\u09ff]/.test(q);
  const qf = foldEn(q);
  return rows.filter((r) => {
    if (isBn) return normMouza(r.mouza) === q;
    const en = normMouza(r.mouzaEn);
    if (!en) return false;
    if (en === q) return true;
    const ef = foldEn(en);
    if (ef === qf && qf.length >= 3) return true;
    return q.length >= 6 && editDistance(en.replace(/\s/g, ""), q.replace(/\s/g, "")) <= 1;
  });
}

/** The lines a land check adds about the list: a warning when the mouza is on it, a plain "not on it" when it isn't,
 *  nothing when there is no mouza or the list was never read. */
export function acquiredLines(list: AcqList | null, mouza: string | undefined): string[] {
  if (!mouza || !list) return [];
  const hits = findMouza(list.rows, mouza);
  const month = new Date(list.readAt).toLocaleString("en-GB", { month: "short", year: "numeric", timeZone: "Asia/Dhaka" });
  if (!hits.length) return [`Not on RAJUK's acquired land list: mouza ${mouza} (list read ${month}). That list covers only land RAJUK took over itself.`, ""];
  const show = hits.slice(0, 3).map((r) => `• Case ${r.case || "not shown"}: ${r.project || "project not shown"}${r.year ? `, ${r.year}` : ""}${r.acres ? `, ${r.acres} acres` : ""}`);
  const more = hits.length > 3 ? [`• and ${hits.length - 3} more cases`] : [];
  return [
    `⚠️ Warning: RAJUK took over land in mouza ${mouza}.`,
    ...show,
    ...more,
    "This does not mean your dag was taken. Ask the seller to show that the dag is not in these cases, or get RAJUK's release letter, before you pay anything.",
    "",
  ];
}
