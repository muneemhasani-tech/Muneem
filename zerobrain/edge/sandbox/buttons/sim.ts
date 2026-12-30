// SANDBOX ONLY: walks the real tap menu (src/tapmenu.ts) the way Telegram would show it. Pure: no network, no D1.
import { parseCloudCommand } from "../../src/extras";
import { parseLearnCommand } from "../../src/learn";
import { isPostsAsk } from "../../src/offline";
import { commandFor as realCommandFor, didYouMean, fileButtons, homeScreen as realHome, parentOf, tapScreen, type TapResult } from "../../src/tapmenu";
import { JOBS, type Job } from "./map";
export { didYouMean };

/** Commands the laptop understands (its /help), for jobs that run there. */
export const LAPTOP_COMMANDS = ["/remember", "/forget", "/memory", "/tidy", "/stop", "/resume", "/syllabus", "/ventures", "/venture", "/wrong", "/usage", "/engines", "/skills", "/skill", "/notes", "/meetings", "/recording", "/code", "/status", "/tasks", "/jobs", "/cancel", "/approve", "/deny", "/here", "/claude", "/landlook", "/plotfind"];

export type Button = { text: string; data: string };
export interface Screen { text: string; buttons: Button[][]; kind: "home" | "area" | "step" | "run" | "file" | "prompt" | "other" }

const job = (id: string): Job => {
  const j = JOBS.find((x) => x.id === id);
  if (!j) throw new Error(`no job ${id}`);
  return j;
};
/** Button data as the sim sees it: "t:" taken off (taps), the rest left as it is (prompts, laptop text). */
const strip = (d: string) => (d.startsWith("t:") ? d.slice(2) : d);
function toScreen(r: TapResult, kind?: Screen["kind"]): Screen {
  if (r.kind === "run") return { kind: "run", text: r.command, buttons: r.after.map((row) => row.map(([text, data]) => ({ text, data: strip(data) }))) };
  if (r.kind === "prompt") return { kind: "prompt", text: `(asks him to type: ${r.which})`, buttons: [[{ text: "⌂ Home", data: "h" }]] };
  if (r.kind === "file") return { kind: "run", text: "(file job)", buttons: [[{ text: "⌂ Home", data: "h" }]] };
  const rows = ((r.markup as any).inline_keyboard ?? []) as Array<Array<{ text: string; callback_data: string }>>;
  return { kind: kind ?? (r.kind === "other" ? "other" : "step"), text: r.text, buttons: rows.map((row) => row.map((b) => ({ text: b.text, data: strip(b.callback_data) }))) };
}

export const homeScreen = (): Screen => toScreen(realHome(), "home");
export const areaScreen = (id: string): Screen => toScreen(tapScreen(`a:${id}`), "area");
export const jobScreen = (id: string, picks: number[] = []): Screen => tap(picks.length ? `s:${id}:${picks.join(".")}` : `j:${id}`);
export const areaOf = parentOf;
export const fileScreen = (kind: "photo" | "document"): Screen => toScreen(fileButtons(kind), "file");

/** The command a job runs once every chip is picked ("<key>" where none is picked). */
export function commandFor(id: string, picks: number[]): string {
  const j = job(id);
  const c = realCommandFor(j, picks);
  return (j.steps ?? []).reduce((acc, s, i) => (s.chips[picks[i]] ? acc : acc.replace(/\s+$/, "") + ` <${s.key}>`), c).trim();
}

/** One tap: the callback data of a button (without "t:") -> the next screen. */
export function tap(data: string): Screen {
  if (data === "h") return homeScreen();
  if (/^a:/.test(data)) return areaScreen(data.slice(2));
  const r = tapScreen(data);
  if (r.kind === "file") return { kind: "run", text: (data.match(/^f:(photo|document):(\d+)$/) ? "file" : ""), buttons: [[{ text: "⌂ Home", data: "h" }]] };
  return toScreen(r);
}

/** Does the bot already understand this command, and where? */
export function understood(command: string): "cloud" | "learn" | "posts" | "laptop" | null {
  if (isPostsAsk(command)) return "posts";
  if (parseCloudCommand(command)) return "cloud";
  if (parseLearnCommand(command)) return "learn";
  const head = command.split(/\s+/)[0];
  return LAPTOP_COMMANDS.includes(head) ? "laptop" : null;
}

/** A button the bot reads as a tap (the sim follows it), as opposed to a prompt or laptop text. */
const isTap = (d: string) => /^(h|a:|j:|s:|m:|o:|f:|fm:|fb:)/.test(d);

/** Every path a thumb can take, breadth first: [taps, data path, screen]. Prompts and laptop buttons end a path. */
export function walk(limit = 8): Array<{ taps: number; path: string[]; screen: Screen }> {
  const seen = new Set<string>(["h"]);
  const out: Array<{ taps: number; path: string[]; screen: Screen }> = [];
  const q: Array<{ path: string[]; screen: Screen }> = [{ path: [], screen: homeScreen() }];
  while (q.length) {
    const { path, screen } = q.shift()!;
    out.push({ taps: path.length, path, screen });
    if (path.length >= limit) continue;
    for (const b of screen.buttons.flat()) {
      if (seen.has(b.data)) continue;
      seen.add(b.data);
      if (!isTap(b.data) || b.data.startsWith("o:")) {
        out.push({ taps: path.length + 1, path: [...path, b.data], screen: { kind: "run", text: b.data, buttons: [] } });
        continue;
      }
      q.push({ path: [...path, b.data], screen: tap(b.data) });
    }
  }
  return out;
}

/** Choices on a screen: every button but Back, Home, Settings on Home, Next and Cancel. */
export const NAV = new Set(["‹ Back", "⌂ Home", "⚙️ Settings", "Next ›", "✖ Cancel"]);
export const choices = (s: Screen) => s.buttons.flat().filter((b) => !NAV.has(b.text));

export function didYouMeanScreen(text: string): Screen {
  const ids = didYouMean(text);
  return { kind: "area", text: ids.length ? "I'm not sure what you mean. Is it one of these?" : "I'm not sure what you mean. Tap one, or say it another way.", buttons: [...ids.map((id) => [{ text: job(id).label, data: `j:${id}` }]), [{ text: "⌂ Home", data: "h" }]] };
}

/** A screen as it would look in Telegram, for the preview file. */
export function draw(s: Screen): string {
  const w = Math.max(...s.buttons.flat().map((b) => b.text.length), 10) + 4;
  return [s.text, ...s.buttons.map((r) => r.map((b) => `[ ${b.text} ]`.padEnd(w)).join(" "))].join("\n");
}
