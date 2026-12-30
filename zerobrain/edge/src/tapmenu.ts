// Everything by tapping (pure: no D1, no network). Draws the menu tree of tapmap.ts as Telegram buttons.
// His rule (28 Dec): no screen shows more than 3 choices. Back and Home sit in the last row and are not choices.
//
// Callback data is "t:" + one of:
//   h            Home (Today, Property, MRA)   a:<menu>       a menu (3 choices; "settings" is one too)
//   j:<job>      start a job (runs at once when it has no questions)
//   s:<job>:<p>  answers so far         m:<job>:<p>:<n>  page n of a question's answers ("More…")
//   o:<job>:<p>  "Type or say it": he types the value (force reply)
//   f:<kind>:<i> what to do with the photo or file he just sent       fm:<kind>  the rest of those choices
// <p> is the chips picked so far, "." between them: a chip number, or "t" for a value he typed (kept in kv by
// index.ts). Laptop jobs with no questions carry their command itself as the data, which the laptop reads as text.

import type { Btn, Markup, PromptKind } from "./buttons";
import { AFTER_FILE, BACK, HOME, MAX_CHOICES, MENUS, MORE, JOBS, OTHER, PARKED, type Area, type Job, type Step } from "./tapmap";

export type Pick = number | "t";
export type Typed = Record<number, string>;

export type TapResult =
  | { kind: "screen"; text: string; markup: Markup }
  | { kind: "run"; command: string; job: Job; after: Btn[][] }
  | { kind: "other"; job: Job; picks: Pick[]; text: string; markup: Markup }
  | { kind: "file"; which: "photo" | "document"; index: number }
  | { kind: "prompt"; which: PromptKind };

export const OTHER_MARK = "✏️";
export const SETTINGS = "Settings ›";
const T = (d: string) => `t:${d}`;

const findJob = (id: string): Job | undefined => JOBS.find((j) => j.id === id);
const findMenu = (id: string): Area | undefined => MENUS.find((a) => a.id === id);
const items = (m: Area) => m.groups.flatMap((g) => g.jobs);
/** The menu a job or menu sits in ("home" for the top ones, and for Settings). */
export const parentOf = (id: string): string => (id === "settings" ? "home" : MENUS.find((m) => items(m).includes(id))?.id ?? "home");
export const areaOfJob = parentOf;
/** Menus of the old 9-area keyboard, still on phones until the new one arrives. */
const OLD_AREAS: Record<string, string> = { jobs: "work_m", social: "mra", memory: "memory_m", meetings: "meetings_m" };

function ik(rows: Btn[][]): Markup {
  return { inline_keyboard: rows.filter((r) => r.length).map((r) => r.map(([text, callback_data]) => ({ text, callback_data }))) };
}
const col = (bs: Btn[]): Btn[][] => bs.map((b) => [b]); // one choice to a row: calm, and easy to hit
const menuData = (id: string) => (id === "home" ? T("h") : T(`a:${id}`));
/** Back to `back` and Home; at the top level Back and Home are the same, so only Home shows. */
function nav(back: string): Btn[] {
  return back === "h" || back === "a:home" ? [[HOME, T("h")]] : [[BACK, T(back)], [HOME, T("h")]];
}

/** The button that starts a job, or opens a menu. */
export function jobButton(j: Job): Btn {
  if (j.prompt) return [j.label, `p:${j.prompt}`];
  if (j.where === "laptop" && !j.steps?.length) return [j.label, j.command]; // the laptop reads it as typed text
  return [j.label, T(`j:${j.id}`)];
}
// Plain words, no emoji (his Telegram look of 22 Dec, matching mrarealestatebd.com); "›" marks a button that opens
// more choices, so he can tell a menu from a job.
export const menuLabel = (id: string) => `${findMenu(id)!.label} ›`;
export const areaButtonLabel = menuLabel;
function itemButton(id: string): Btn {
  if (findMenu(id)) return [menuLabel(id), menuData(id)];
  return jobButton(findJob(id)!);
}

export function homeScreen(): TapResult {
  const home = findMenu("home")!;
  return { kind: "screen", text: home.intro, markup: ik([...col(items(home).map(itemButton)), [[SETTINGS, T("a:settings")]]]) };
}

function menuScreen(m: Area): TapResult {
  if (m.id === "home") return homeScreen();
  const back = parentOf(m.id);
  return { kind: "screen", text: m.intro, markup: ik([...col(items(m).map(itemButton)), nav(back === "home" ? "h" : `a:${back}`)]) };
}

const picksText = (p: Pick[]) => p.join(".");
function parsePicks(s: string): Pick[] {
  return s ? s.split(".").map((x) => (x === "t" ? "t" : Number(x))) : [];
}

/** The command once every question is answered. A typed value is used as he wrote it. */
export function commandFor(j: Job, picks: Pick[], typed: Typed = {}): string {
  let c = j.command;
  (j.steps ?? []).forEach((s, i) => {
    const p = picks[i];
    const v = p === "t" ? typed[i] ?? "" : s.chips[p as number]?.[1] ?? "";
    c = c.replace(`{${s.key}}`, v.replace(/[\r\n]+/g, " ").trim());
  });
  return c.replace(/\s+/g, " ").trim();
}

/** Which chips a question shows on page `page`, and whether a More… follows. At most 3 choices in all. */
export function shownChips(s: Step, page = 0): { idx: number[]; more: boolean; other: boolean } {
  const n = s.chips.length;
  const other = !!s.other || !n;
  if (other) {
    if (n + 1 <= MAX_CHOICES) return { idx: s.chips.map((_, i) => i), more: false, other };
    return { idx: (s.top ?? [0, 1]).filter((i) => i < n), more: false, other };
  }
  if (n <= MAX_CHOICES) return { idx: s.chips.map((_, i) => i), more: false, other };
  // no typing for this one: 2 to a page, then More…; the last page may show 3
  const start = page * 2;
  if (n - start <= MAX_CHOICES) return { idx: s.chips.map((_, i) => i).slice(start), more: false, other };
  return { idx: [start, start + 1], more: true, other };
}

function stepScreen(j: Job, picks: Pick[], typed: Typed, page = 0): TapResult {
  const steps = j.steps ?? [];
  if (picks.length >= steps.length) {
    const next = (j.next ?? []).map((id) => findJob(id)).filter((x): x is Job => !!x).slice(0, MAX_CHOICES).map(jobButton);
    return { kind: "run", command: commandFor(j, picks, typed), job: j, after: [...col(next), nav(`a:${parentOf(j.id)}`)] };
  }
  const s = steps[picks.length];
  const pt = picksText(picks);
  const base = `s:${j.id}:${pt}${picks.length ? "." : ""}`;
  const show = shownChips(s, page);
  const chips: Btn[] = show.idx.map((i) => [s.chips[i][0], T(`${base}${i}`)]);
  if (show.more) chips.push([MORE, T(`m:${j.id}:${pt}:${page + 1}`)]);
  if (show.other) chips.push([OTHER, T(`o:${j.id}:${pt}`)]);
  const back = page > 0 ? (page > 1 ? `m:${j.id}:${pt}:${page - 1}` : `s:${j.id}:${pt}`) : picks.length ? `s:${j.id}:${picksText(picks.slice(0, -1))}` : `a:${parentOf(j.id)}`;
  const so = picks.map((p, i) => (p === "t" ? typed[i] : steps[i].chips[p as number]?.[0])).filter(Boolean);
  const head = picks.length ? `${j.label}: ${so.join(", ")}\n\n${s.ask}` : `${j.label}\n\n${s.ask}`;
  return { kind: "screen", text: head, markup: ik([...col(chips), nav(back)]) };
}

/** One tap -> what to show or run. `typed` holds values he typed for the job in progress. */
export function tapScreen(data: string, typed: Typed = {}): TapResult {
  if (data === "h" || data === "e" || /^e:\d+$/.test(data)) return homeScreen(); // "e" was the old A to Z list
  let m = data.match(/^a:(\w+)$/);
  if (m) {
    const menu = findMenu(OLD_AREAS[m[1]] ?? m[1]);
    // a menu whose jobs are all switched off (Hiring, on old phones) opens Home instead
    if (menu && items(menu).every((id) => PARKED.has(id))) return homeScreen();
    if (menu) return menuScreen(menu);
  }
  m = data.match(/^[js]:(\w+)(?::([\dt.]*))?$/);
  if (m && findJob(m[1])) {
    const j = findJob(m[1])!;
    if (data.startsWith("j:") && j.prompt) return { kind: "prompt", which: j.prompt };
    return stepScreen(j, parsePicks(m[2] ?? ""), typed);
  }
  m = data.match(/^m:(\w+):([\dt.]*):(\d+)$/);
  if (m && findJob(m[1])) return stepScreen(findJob(m[1])!, parsePicks(m[2]), typed, Number(m[3]));
  m = data.match(/^o:(\w+):([\dt.]*)$/);
  if (m && findJob(m[1])) {
    const j = findJob(m[1])!;
    const picks = parsePicks(m[2]);
    const s = (j.steps ?? [])[picks.length];
    if (!s) return stepScreen(j, picks, typed);
    return { kind: "other", job: j, picks, text: `${OTHER_MARK} ${j.label}: ${s.ask} Type it below.`, markup: { force_reply: true, input_field_placeholder: s.chips[0]?.[1] ?? "" } };
  }
  m = data.match(/^f:(photo|document):(\d+)$/);
  if (m && AFTER_FILE[m[1] as "photo"][Number(m[2])]) return { kind: "file", which: m[1] as "photo", index: Number(m[2]) };
  m = data.match(/^fm:(photo|document)$/);
  if (m) return fileButtons(m[1] as "photo", true);
  m = data.match(/^fb:(photo|document)$/);
  if (m) return fileButtons(m[1] as "photo");
  return homeScreen();
}

/** The caption a file button stands for ("" = answer the file as it is). */
export const fileCaption = (which: "photo" | "document", i: number) => AFTER_FILE[which][i]?.[1] ?? "";

/** After a photo or file with no caption: 2 likely jobs and More…, then the rest. */
export function fileButtons(which: "photo" | "document", more = false): TapResult {
  const all: Btn[] = AFTER_FILE[which].map(([label], i) => [label, T(`f:${which}:${i}`)]);
  const first = all.length <= MAX_CHOICES ? all : [...all.slice(0, 2), [MORE, T(`fm:${which}`)] as Btn];
  const bs = more ? all.slice(2) : first;
  const text = which === "photo" ? "Got your photo. What should I do with it?" : "Got your file. What should I do with it?";
  return { kind: "screen", text, markup: ik([...col(bs), ...(more ? [[[BACK, T(`fb:${which}`)] as Btn]] : [])]) };
}

/** Rows to add under an answer. */
export const afterMarkup = (after: Btn[][], existing?: Markup): Markup | undefined => {
  const old = (existing as any)?.inline_keyboard as Array<Array<{ text: string; callback_data: string }>> | undefined;
  if (existing && !old) return existing; // a reply box or the bottom keyboard: leave it
  const add = ik(after).inline_keyboard as unknown[];
  const rows = [...(old ?? []), ...add];
  return rows.length ? { inline_keyboard: rows } : undefined;
};

// ---------- typed messages ----------

const norm = (t: string) => t.toLowerCase().replace(/[^\p{L}\p{N}\s]/gu, " ").replace(/\s+/g, " ").trim();
const ALIASES: Record<string, string> = {
  loan: "emi", emi: "emi", kisti: "emi", "loan payment": "emi",
  khatian: "landcheck", "khatian check": "landcheck", "land check": "landcheck", "check land": "landcheck", porcha: "landcheck", "land records": "landcheck",
  "reg cost": "cost", registration: "cost", "stamp duty": "cost", "registration cost": "cost",
  "rent or buy": "invest", "buy or rent": "invest",
  "rental income": "yield", yield: "yield",
  insta: "ig", instagram: "ig",
  reminder: "remind_new", "new reminder": "remind_new", "set reminder": "remind_new",
  hiring: "hire", applicants: "hire_digest", "new applicants": "hire_digest",
  listing: "listing", "write listing": "listing",
  "site visits": "visits", "plan visits": "visits",
  "plot report": "plot", plot: "plot",
  "post queue": "queue", "schedule post": "post_new",
  "papers": "docs", "documents needed": "docs", "papers needed": "docs",
  "katha to sqft": "units", "convert units": "units",
  "mra fee": "fee", "my fee": "fee",
  "price per sqft": "rate", "sqft rate": "rate",
};
const AREA_WORDS: Record<string, string> = { property: "property", "my day": "day", jobs: "work_m", social: "mra", mra: "mra", memory: "memory_m", meetings: "meetings_m", laptop: "laptop", settings: "settings", hiring: "hiring", learning: "learning_m", everything: "home", menu: "home", home: "home" };

/** A short message that names a job or an area ("loan", "khatian check", "property") opens it as buttons.
 *  Anything with numbers or more than 3 words is a real message and goes on as before. */
export function tapShortcut(text: string): string | null {
  const t = norm(text);
  if (!t || /\d/.test(t) || t.split(" ").length > 3 || text.trim().startsWith("/")) return null;
  const area = AREA_WORDS[t];
  if (area) return area === "home" ? "h" : findMenu(area) && items(findMenu(area)!).every((id) => PARKED.has(id)) ? null : `a:${area}`;
  const byLabel = JOBS.find((j) => norm(j.label) === t);
  const id = ALIASES[t] ?? byLabel?.id;
  return id && !PARKED.has(id) ? `j:${id}` : null;
}

const HINTS: Array<[RegExp, string[]]> = [
  [/remind|reminder|alarm|don'?t let me forget/i, ["remind_new", "reminders"]],
  [/today|tomorrow|tmrw|meeting|calendar|my day|agenda/i, ["today", "tomorrow", "week"]],
  [/stamp|registration|reg cost|deed|duty/i, ["cost", "docs"]],
  [/emi|loan|installment|kisti|mortgage/i, ["emi", "invest"]],
  [/rent or buy|buy or rent|should i buy|invest/i, ["invest", "yield"]],
  [/\brent\b|yield|income|bhara/i, ["yield", "invest"]],
  [/sqft|per sq|price check/i, ["rate", "cost"]],
  [/katha|bigha|decimal|convert/i, ["units"]],
  [/khatian|porcha|\bdag\b|mouza|dlrms|rajuk|\bdap\b|land record/i, ["landcheck", "plot", "docs"]],
  [/papers|documents/i, ["docs"]],
  [/listing/i, ["listing", "post_new"]],
  [/visit|route/i, ["visits", "place"]],
  [/near|school|hospital|market|mosque/i, ["place"]],
  [/insta|\big\b|\bdm/i, ["ig", "ig_leads"]],
  [/\bposts?\b|facebook|linkedin|queue/i, ["post_new", "queue", "posts"]],
  [/hire|hiring|applicant|\bcv\b|candidate/i, ["hire", "hire_digest", "hire_new"]],
  [/search|find|look for/i, ["find", "memory"]],
  [/laptop|computer|online|offline/i, ["status", "alerts"]],
  [/usage|budget|tokens|engine/i, ["usage", "engines"]],
  [/wrong|incorrect|not right/i, ["bad", "fix"]],
  [/\bcode\b|\bbug\b|script|website/i, ["code"]],
  [/brief|morning/i, ["brief_now"]],
  [/^\s*(stop|pause)\b/i, ["stop", "resume"]],
];

/** Up to 3 jobs a loose message may be about, best first. */
export function didYouMean(text: string): string[] {
  const scores = new Map<string, number>();
  HINTS.forEach(([re, ids], rank) => {
    if (!re.test(text)) return;
    ids.forEach((id, i) => scores.set(id, (scores.get(id) ?? 0) + 10 - i - rank / 100));
  });
  return [...scores].sort((a, b) => b[1] - a[1]).slice(0, 3).map(([id]) => id);
}

/** "Also useful" buttons under a cloud answer to a loose message. */
export function relatedRows(text: string): Btn[][] {
  // a switched-off job (tapmap.ts PARKED, hiring since 30 Dec) is never offered
  const bs = didYouMean(text).filter((id) => !PARKED.has(id)).map((id) => jobButton(findJob(id)!));
  return bs.length ? col(bs) : [];
}

