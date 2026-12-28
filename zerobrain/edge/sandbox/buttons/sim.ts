// SANDBOX ONLY: walks the button map the way Telegram would show it. Pure: no network, no D1.
import { parseCloudCommand } from "../../src/extras";
import { parseLearnCommand } from "../../src/learn";
import { isPostsAsk } from "../../src/offline";
import { AFTER_FILE, AREAS_HOME, BACK, HOME, HOME_ROWS, JOBS, OTHER, type Area, type Job } from "./map";

/** Commands the laptop understands (its /help), for jobs that run there. */
export const LAPTOP_COMMANDS = ["/remember", "/forget", "/memory", "/tidy", "/stop", "/resume", "/syllabus", "/ventures", "/venture", "/wrong", "/usage", "/engines", "/skills", "/skill", "/notes", "/meetings", "/recording", "/code", "/status", "/tasks", "/jobs", "/cancel", "/approve", "/deny", "/here", "/claude", "/landlook", "/plotfind"];

export type Button = { text: string; data: string };
export interface Screen { text: string; buttons: Button[][]; kind: "home" | "area" | "step" | "run" | "everything" | "file" }

const job = (id: string): Job => {
  const j = JOBS.find((x) => x.id === id);
  if (!j) throw new Error(`no job ${id}`);
  return j;
};
const area = (id: string): Area => {
  const a = AREAS_HOME.find((x) => x.id === id);
  if (!a) throw new Error(`no area ${id}`);
  return a;
};
const rows = (bs: Button[], per = 2): Button[][] => bs.reduce<Button[][]>((acc, b, i) => (i % per ? acc[acc.length - 1].push(b) : acc.push([b]), acc), []);
const nav = (back: string): Button[] => [{ text: BACK, data: back }, { text: HOME, data: "h" }];

/** The keyboard at the bottom of the chat. */
export function homeScreen(): Screen {
  const label = (id: string) => (id === "everything" ? "☰ Everything" : `${area(id).symbol} ${area(id).label}`);
  return { kind: "home", text: "Tap what you need. You can also just type or send a voice note.", buttons: HOME_ROWS.map((r) => r.map((id) => ({ text: label(id), data: id === "everything" ? "e" : `a:${id}` }))) };
}

export function areaScreen(id: string): Screen {
  const a = area(id);
  const bs = a.groups.flatMap((g) => g.jobs.map((j) => ({ text: job(j).label, data: `j:${j}` })));
  return { kind: "area", text: `${a.symbol} ${a.intro}`, buttons: [...rows(bs), [{ text: HOME, data: "h" }]] };
}

/** Every job, A to Z, 8 to a page. */
export function everythingScreen(page = 0): Screen {
  const all = [...JOBS].sort((x, y) => x.label.localeCompare(y.label));
  const per = 8;
  const pages = Math.ceil(all.length / per);
  const bs = all.slice(page * per, page * per + per).map((j) => ({ text: j.label, data: `j:${j.id}` }));
  const turn: Button[] = [];
  if (page > 0) turn.push({ text: "‹ Before", data: `e:${page - 1}` });
  if (page < pages - 1) turn.push({ text: "More ›", data: `e:${page + 1}` });
  return { kind: "everything", text: `Everything I can do (${page + 1} of ${pages}). Tap one.`, buttons: [...rows(bs), turn, [{ text: HOME, data: "h" }]].filter((r) => r.length) };
}

/** Picks so far are chip indexes, so the callback data stays short: "s:cost:1.3" = kind chip 1, price chip 3. */
export function jobScreen(id: string, picks: number[] = []): Screen {
  const j = job(id);
  const steps = j.steps ?? [];
  if (picks.length < steps.length) {
    const s = steps[picks.length];
    const base = `s:${j.id}:${picks.join(".")}`;
    const chips = s.chips.map(([label], i) => ({ text: label, data: `${base}${picks.length ? "." : ""}${i}` }));
    if (s.other) chips.push({ text: OTHER, data: `o:${j.id}:${picks.join(".")}` });
    const back = picks.length ? `s:${j.id}:${picks.slice(0, -1).join(".")}` : `a:${areaOf(j.id)}`;
    return { kind: "step", text: s.ask, buttons: [...rows(chips, s.chips.length > 4 ? 3 : 2), nav(back)] };
  }
  const command = commandFor(j.id, picks);
  const next = (j.next ?? []).map((n) => ({ text: job(n).label, data: `j:${n}` }));
  return { kind: "run", text: command, buttons: [...rows(next), nav(`a:${areaOf(j.id)}`)].filter((r) => r.length) };
}

export function areaOf(jobId: string): string {
  return AREAS_HOME.find((a) => a.groups.some((g) => g.jobs.includes(jobId)))?.id ?? "day";
}

/** The command a job runs once every chip is picked. */
export function commandFor(id: string, picks: number[]): string {
  const j = job(id);
  let c = j.command;
  (j.steps ?? []).forEach((s, i) => {
    const chip = s.chips[picks[i]];
    c = c.replace(`{${s.key}}`, chip ? chip[1] : `<${s.key}>`);
  });
  return c.replace(/\s+/g, " ").trim();
}

/** One tap: the callback data of a button -> the next screen. */
export function tap(data: string): Screen {
  if (data === "h") return homeScreen();
  if (data === "e") return everythingScreen(0);
  let m = data.match(/^e:(\d+)$/);
  if (m) return everythingScreen(Number(m[1]));
  m = data.match(/^a:(\w+)$/);
  if (m) return areaScreen(m[1]);
  m = data.match(/^j:(\w+)$/);
  if (m) return jobScreen(m[1]);
  m = data.match(/^s:(\w+):([\d.]*)$/);
  if (m) return jobScreen(m[1], m[2] ? m[2].split(".").map(Number) : []);
  m = data.match(/^o:(\w+):/);
  if (m) return { kind: "step", text: "Type it or send a voice note. I'll carry on from there.", buttons: [nav(`j:${m[1]}`)] };
  m = data.match(/^f:(photo|document|voice):(\d+)$/);
  if (m) return { kind: "run", text: AFTER_FILE[m[1] as "photo"][Number(m[2])][1] || "(answer the file as it is)", buttons: [nav("h")] };
  throw new Error(`unknown tap ${data}`);
}

/** What ZeroBrain shows after a file with no caption. */
export function fileScreen(kind: "photo" | "document" | "voice"): Screen {
  return { kind: "file", text: kind === "voice" ? "Got your voice note. What should I do with it?" : `Got your ${kind === "photo" ? "photo" : "file"}. What should I do with it?`, buttons: [...rows(AFTER_FILE[kind].map(([label], i) => ({ text: label, data: `f:${kind}:${i}` }))), [{ text: HOME, data: "h" }]] };
}

/** Does the bot already understand this command, and where? */
export function understood(command: string): "cloud" | "learn" | "posts" | "laptop" | null {
  if (isPostsAsk(command)) return "posts";
  if (parseCloudCommand(command)) return "cloud";
  if (parseLearnCommand(command)) return "learn";
  const head = command.split(/\s+/)[0];
  return LAPTOP_COMMANDS.includes(head) ? "laptop" : null;
}

/** Every path a thumb can take, breadth first: [taps, data path, screen]. */
export function walk(limit = 6): Array<{ taps: number; path: string[]; screen: Screen }> {
  const seen = new Set<string>();
  const out: Array<{ taps: number; path: string[]; screen: Screen }> = [];
  const q: Array<{ path: string[]; screen: Screen }> = [{ path: [], screen: homeScreen() }];
  while (q.length) {
    const { path, screen } = q.shift()!;
    out.push({ taps: path.length, path, screen });
    if (path.length >= limit) continue;
    for (const b of screen.buttons.flat()) {
      if (b.data === "h" || b.data.startsWith("o:") || seen.has(b.data)) continue;
      seen.add(b.data);
      q.push({ path: [...path, b.data], screen: tap(b.data) });
    }
  }
  return out;
}

// ---------- typed messages: "did you mean" buttons ----------

const HINTS: Array<[RegExp, string[]]> = [
  [/remind|reminder|alarm|don'?t let me forget|mone kor/i, ["remind_new", "reminders"]],
  [/today|tomorrow|tmrw|meeting|calendar|schedule for|my day|agenda|aj ki/i, ["today", "tomorrow", "week"]],
  [/stamp|registration|reg cost|deed|duty|mutation fee/i, ["cost", "docs"]],
  [/emi|loan|installment|kisti|bank rate|mortgage/i, ["emi", "invest"]],
  [/rent or buy|buy or rent|should i buy|invest/i, ["invest", "yield"]],
  [/rent|yield|income|bhara/i, ["yield", "invest"]],
  [/sqft|per sq|price check|rate|dam/i, ["rate", "cost"]],
  [/katha|bigha|decimal|shotangsho|convert/i, ["units"]],
  [/khatian|porcha|dag|mouza|dlrms|rajuk|dap|land record|jomi/i, ["landcheck", "plot", "docs"]],
  [/paper|document|deed list|kagoj/i, ["docs"]],
  [/listing|caption for|post for (the|a) flat/i, ["listing", "post_new"]],
  [/visit|route|site tour|which order/i, ["visits", "place"]],
  [/near|school|hospital|market|mosque/i, ["place"]],
  [/insta|ig\b|dm|comment/i, ["ig", "ig_leads"]],
  [/post|facebook|linkedin|queue/i, ["post_new", "queue", "posts"]],
  [/hire|hiring|applicant|cv|job post|candidate/i, ["hire", "hire_digest", "hire_new"]],
  [/search|find|look for|where is|number of|khujo/i, ["find", "memory"]],
  [/remember|note this|save this/i, ["remember"]],
  [/forget|delete (that|this) fact/i, ["forget"]],
  [/meeting notes|recording|transcript/i, ["meetings", "notes_how"]],
  [/laptop|pc|computer|online|offline|status/i, ["status", "alerts"]],
  [/usage|budget|tokens|engine/i, ["usage", "engines"]],
  [/wrong|incorrect|not right|bhul/i, ["bad", "fix"]],
  [/stop|pause|enough/i, ["stop"]],
  [/video|premiere|edit/i, ["edit"]],
  [/code|bug|script|website/i, ["code"]],
  [/brief|morning/i, ["brief_now"]],
];

/** Up to 3 jobs a loose message most likely means. Typed messages still go to the bot as before; these buttons
 *  are only offered when the bot can't tell what was meant. */
export function didYouMean(text: string): string[] {
  const scores = new Map<string, number>();
  HINTS.forEach(([re, ids], rank) => {
    if (!re.test(text)) return;
    ids.forEach((id, i) => scores.set(id, (scores.get(id) ?? 0) + 10 - i - rank / 100));
  });
  return [...scores].sort((a, b) => b[1] - a[1]).slice(0, 3).map(([id]) => id);
}

export function didYouMeanScreen(text: string): Screen {
  const ids = didYouMean(text);
  return { kind: "area", text: ids.length ? "I'm not sure what you mean. Is it one of these?" : "I'm not sure what you mean. Tap an area, or say it another way.", buttons: [...rows(ids.map((id) => ({ text: job(id).label, data: `j:${id}` }))), [{ text: "☰ Everything", data: "e" }, { text: HOME, data: "h" }]] };
}

/** A screen as it would look in Telegram, for the preview file. */
export function draw(s: Screen): string {
  const w = Math.max(...s.buttons.flat().map((b) => b.text.length), 10) + 4;
  return [s.text, ...s.buttons.map((r) => r.map((b) => `[ ${b.text} ]`.padEnd(w)).join(" "))].join("\n");
}
