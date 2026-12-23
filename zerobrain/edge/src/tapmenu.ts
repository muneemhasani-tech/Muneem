// Everything by tapping (pure: no D1, no network). Draws the screens of the map in tapmap.ts as Telegram buttons.
//
// Callback data is "t:" + one of:
//   h            the 9 areas            e / e:<page>   every job, A to Z
//   a:<area>     one area's jobs        j:<job>        start a job (runs at once when it has no questions)
//   s:<job>:<p>  answers so far         o:<job>:<p>    "Other": he types the value (force reply)
//   f:<kind>:<i> what to do with the photo or file he just sent
// <p> is the chips picked so far, "." between them: a chip number, or "t" for a value he typed (kept in kv by
// index.ts). Laptop jobs with no questions carry their command itself as the data, which the laptop reads as text.

import type { Btn, Markup, PromptKind } from "./buttons";
import { AFTER_FILE, AREAS_HOME, BACK, HOME, HOME_ROWS, JOBS, OTHER, type Area, type Job } from "./tapmap";

export type Pick = number | "t";
export type Typed = Record<number, string>;

export type TapResult =
  | { kind: "screen"; text: string; markup: Markup }
  | { kind: "run"; command: string; job: Job; after: Btn[][] }
  | { kind: "other"; job: Job; picks: Pick[]; text: string; markup: Markup }
  | { kind: "file"; which: "photo" | "document"; index: number }
  | { kind: "prompt"; which: PromptKind };

export const OTHER_MARK = "✏️";
const T = (d: string) => `t:${d}`;

const findJob = (id: string): Job | undefined => JOBS.find((j) => j.id === id);
const findArea = (id: string): Area | undefined => AREAS_HOME.find((a) => a.id === id);
export const areaOfJob = (id: string): string => AREAS_HOME.find((a) => a.groups.some((g) => g.jobs.includes(id)))?.id ?? "day";

function ik(rows: Btn[][]): Markup {
  return { inline_keyboard: rows.filter((r) => r.length).map((r) => r.map(([text, callback_data]) => ({ text, callback_data }))) };
}
const pairs = (bs: Btn[], per = 2): Btn[][] => bs.reduce<Btn[][]>((acc, b, i) => (i % per ? acc[acc.length - 1].push(b) : acc.push([b]), acc), []);
const nav = (back: string): Btn[] => [[BACK, T(back)], [HOME, T("h")]];

/** The button that starts a job. */
export function jobButton(j: Job): Btn {
  if (j.prompt) return [j.label, `p:${j.prompt}`];
  if (j.where === "laptop" && !j.steps?.length) return [j.label, j.command]; // the laptop reads it as typed text
  return [j.label, T(`j:${j.id}`)];
}

export const areaButtonLabel = (id: string) => (id === "everything" ? "☰ Everything" : `${findArea(id)!.symbol} ${findArea(id)!.label}`);

export function homeScreen(): TapResult {
  return { kind: "screen", text: "Tap what you need. You can also just type, or send a voice note.", markup: ik(HOME_ROWS.map((r) => r.map((id) => [areaButtonLabel(id), T(id === "everything" ? "e" : `a:${id}`)] as Btn))) };
}

function areaScreen(a: Area): TapResult {
  const jobs = a.groups.flatMap((g) => g.jobs).map((id) => jobButton(findJob(id)!));
  return { kind: "screen", text: `${a.symbol} ${a.intro}`, markup: ik([...pairs(jobs), [[HOME, T("h")]]]) };
}

const PER_PAGE = 8;
function everythingScreen(page: number): TapResult {
  const all = [...JOBS].sort((x, y) => x.label.localeCompare(y.label));
  const pages = Math.ceil(all.length / PER_PAGE);
  const p = Math.min(Math.max(page, 0), pages - 1);
  const turn: Btn[] = [];
  if (p > 0) turn.push(["‹ Before", T(`e:${p - 1}`)]);
  if (p < pages - 1) turn.push(["More ›", T(`e:${p + 1}`)]);
  return { kind: "screen", text: `Everything I can do (${p + 1} of ${pages}). Tap one.`, markup: ik([...pairs(all.slice(p * PER_PAGE, (p + 1) * PER_PAGE).map(jobButton)), turn, [[HOME, T("h")]]]) };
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

function stepScreen(j: Job, picks: Pick[], typed: Typed): TapResult {
  const steps = j.steps ?? [];
  if (picks.length >= steps.length) {
    const next = (j.next ?? []).map((id) => findJob(id)).filter((x): x is Job => !!x).map(jobButton);
    return { kind: "run", command: commandFor(j, picks, typed), job: j, after: [...pairs(next), nav(`a:${areaOfJob(j.id)}`)] };
  }
  const s = steps[picks.length];
  const base = `s:${j.id}:${picksText(picks)}${picks.length ? "." : ""}`;
  const chips: Btn[] = s.chips.map(([label], i) => [label, T(`${base}${i}`)]);
  if (s.other || !s.chips.length) chips.push([OTHER, T(`o:${j.id}:${picksText(picks)}`)]);
  const back = picks.length ? `s:${j.id}:${picksText(picks.slice(0, -1))}` : `a:${areaOfJob(j.id)}`;
  const so = picks.map((p, i) => (p === "t" ? typed[i] : steps[i].chips[p as number]?.[0])).filter(Boolean);
  const head = picks.length ? `${j.label}: ${so.join(", ")}\n\n${s.ask}` : `${j.label}\n\n${s.ask}`;
  return { kind: "screen", text: head, markup: ik([...pairs(chips, s.chips.length > 4 ? 3 : 2), nav(back)]) };
}

/** One tap -> what to show or run. `typed` holds values he typed for the job in progress. */
export function tapScreen(data: string, typed: Typed = {}): TapResult {
  if (data === "h") return homeScreen();
  if (data === "e") return everythingScreen(0);
  let m = data.match(/^e:(\d+)$/);
  if (m) return everythingScreen(Number(m[1]));
  m = data.match(/^a:(\w+)$/);
  if (m && findArea(m[1])) return areaScreen(findArea(m[1])!);
  m = data.match(/^[js]:(\w+)(?::([\dt.]*))?$/);
  if (m && findJob(m[1])) {
    const j = findJob(m[1])!;
    if (data.startsWith("j:") && j.prompt) return { kind: "prompt", which: j.prompt };
    return stepScreen(j, parsePicks(m[2] ?? ""), typed);
  }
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
  return homeScreen();
}

/** The caption a file button stands for ("" = answer the file as it is). */
export const fileCaption = (which: "photo" | "document", i: number) => AFTER_FILE[which][i]?.[1] ?? "";

export function fileButtons(which: "photo" | "document"): TapResult {
  const bs: Btn[] = AFTER_FILE[which].map(([label], i) => [label, T(`f:${which}:${i}`)]);
  return { kind: "screen", text: which === "photo" ? "Got your photo. What should I do with it?" : "Got your file. What should I do with it?", markup: ik(pairs(bs)) };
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
const AREA_WORDS: Record<string, string> = { property: "property", "my day": "day", jobs: "jobs", social: "social", memory: "memory", meetings: "meetings", laptop: "laptop", everything: "everything", menu: "home", home: "home" };

/** A short message that names a job or an area ("loan", "khatian check", "property") opens it as buttons.
 *  Anything with numbers or more than 3 words is a real message and goes on as before. */
export function tapShortcut(text: string): string | null {
  const t = norm(text);
  if (!t || /\d/.test(t) || t.split(" ").length > 3 || text.trim().startsWith("/")) return null;
  const area = AREA_WORDS[t];
  if (area) return area === "home" ? "h" : area === "everything" ? "e" : `a:${area}`;
  const byLabel = JOBS.find((j) => norm(j.label) === t);
  const id = ALIASES[t] ?? byLabel?.id;
  return id ? `j:${id}` : null;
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
  [/video|premiere/i, ["edit"]],
  [/\bcode\b|\bbug\b|script|website/i, ["code"]],
  [/brief|morning/i, ["brief_now"]],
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
  const bs = didYouMean(text).map((id) => jobButton(findJob(id)!));
  return bs.length ? pairs(bs, 3) : [];
}

