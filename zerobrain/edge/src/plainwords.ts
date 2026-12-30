// Plain words instead of slash commands: "remind me in 2 hours to call Karim", "what's on today", "is my laptop on".
// A whole message that clearly asks for one of the bot's commands becomes that command before routing, the same
// way a menu tap does (buttons.ts rewriteTaps). Anything else stays a normal chat message. The rewrite only
// happens when the cloud really knows the command it produces, so an odd phrase can never turn into an error.

import { cloudCommandOf } from "./extras";
import { plainEvery } from "./cloud247";

// a "when" the reminder parser understands, at the start of what follows "remind me"
const WHEN_START = /^(?:in\s+\d|at\s+\d|\d{1,2}(?:[:.]\d{2})?\s*(?:am|pm)\b|\d{1,2}[:.]\d{2}\b|today\b|tonight\b|tomorrow\b|tmrw\b|every\s+|on\s+(?:sun|mon|tue|wed|thu|fri|sat)|(?:sun|mon|tue|wed|thu|fri|sat)[a-z]*\b|\d{4}-\d{2}-\d{2})/i;
// the same "when" at the end, for "remind me to call Karim in 2 hours"
const WHEN_END = /\s+((?:in\s+\d+(?:\.\d+)?\s*(?:days?|d|hours?|hrs?|h|minutes?|mins?|m))|(?:at\s+\d{1,2}(?:[:.]\d{2})?\s*(?:am|pm)?)|(?:(?:today|tonight|tomorrow|tmrw)(?:\s+(?:at\s+)?\d{1,2}(?:[:.]\d{2})?\s*(?:am|pm)?)?)|(?:every\s+(?:day|sun|mon|tue|wed|thu|fri|sat)[a-z]*\s+(?:at\s+)?\d{1,2}(?:[:.]\d{2})?\s*(?:am|pm)?))$/i;

const clean = (s: string) => s.trim().replace(/[.!?।]+$/u, "").replace(/\s+/g, " ");

/** Fixed phrases (the whole message, lower case, without end punctuation) and the command each one means. */
const PHRASES: Array<[RegExp, string]> = [
  [/^(?:show |list |see |check )?(?:my |all )?reminders$|^what (?:are|r) my reminders$|^(?:আমার )?রিমাইন্ডার(?:গুলো)?(?: দেখাও)?$/u, "/reminders"],
  [/^(?:what'?s|what is|whats) (?:on |up )?(?:for )?today$|^(?:my day|today|today'?s (?:schedule|plan|agenda|meetings))$|^what (?:do i have|have i got|is on) today$|^আজ(?:কে)? কী আছে$/u, "/today"],
  [/^(?:what'?s|what is|whats) (?:on |up )?(?:for )?tomorrow$|^tomorrow'?s? (?:schedule|plan|agenda|meetings)$|^what (?:do i have|have i got|is on) tomorrow$|^কাল(?:কে)? কী আছে$/u, "/tomorrow"],
  [/^(?:my week|this week|what'?s on this week|what do i have this week|week'?s? (?:schedule|plan|agenda))$|^এই সপ্তাহে কী আছে$/u, "/week"],
  [/^(?:is )?(?:my )?laptop (?:on|online|running|up|awake)$|^laptop status$|^are you on (?:my |the )?laptop$|^ল্যাপটপ (?:চালু|অন) (?:আছে|কি)\??$/u, "/status"],
  [/^(?:show |open )?(?:the )?(?:menu|buttons)$|^show me the buttons$|^মেনু$/u, "/menu"],
  [/^(?:help|what can you do|how do i use you|commands)$/u, "/help"],
  [/^(?:good answer|that'?s right|correct|perfect|right answer)$/u, "/good"],
  [/^(?:wrong answer|that'?s wrong|wrong|not right|that'?s not right|ভুল(?: উত্তর)?)$/u, "/bad"],
  [/^what (?:did|have) you learn(?:ed|t)?(?: (?:today|lately|so far))?$/u, "/learn"],
  [/^learn now$/u, "/learn now"],
  [/^(?:give me |send me |show me )?(?:the |my )?morning brief(?: now)?$|^brief me$/u, "/brief now"],
  [/^(?:turn off|stop|mute) (?:the )?(?:laptop )?alerts$/u, "/alerts off"],
  [/^(?:turn on|start|unmute) (?:the )?(?:laptop )?alerts$/u, "/alerts on"],
];

/** The command a plain-words message stands for, or null to leave it as chat. */
export function plainCommand(text: string): string | null {
  const raw = clean(text);
  if (!raw || raw.startsWith("/") || raw.length > 300) return null;
  const t = raw.toLowerCase();

  // reminders: "remind me in 2 hours to call Karim", "remind me to call Karim at 5pm", "set a reminder for tomorrow 9am to ..."
  const r = raw.match(/^(?:please\s+)?(?:can you\s+)?(?:remind me|set (?:a )?reminder(?: for)?|reminder:?)\s+(.+)$/i);
  if (r) {
    let rest = r[1].trim();
    if (WHEN_START.test(rest)) return `/remind ${rest}`;
    const task = rest.replace(/^(?:to|that|about)\s+/i, "");
    const w = task.match(WHEN_END);
    if (w && w.index! > 0) return `/remind ${w[1].trim()} ${task.slice(0, w.index).trim()}`;
    return null; // no time given: let the chat ask when
  }

  // a repeating cloud job: "every Monday 9 AM send me a summary of new leads"
  const ev = plainEvery(raw);
  if (ev) return ev;

  // corrections: "wrong, it's 2,160 sq ft" / "actually the answer is ..." / "correction: ..."
  const f = raw.match(/^(?:(?:that'?s\s+)?wrong|no|actually|correction)[\s,.:!-]+(?:it'?s|it is|the (?:right |correct )?answer is|should be|it should be)\s+(.+)$/i) ?? raw.match(/^correction:\s*(.+)$/i);
  if (f) return `/fix ${f[1].trim()}`;

  // search: only when he says to search his notes or chats (a plain "find me a flat" is a question for the chat)
  const s = raw.match(/^(?:search|look up|find)\s+(?:my\s+)?(?:notes|chats|messages|memory)\s+(?:for|about)\s+(.+)$/i) ?? raw.match(/^search(?:\s+for)?\s+(.+)$/i);
  if (s) return `/find ${s[1].trim()}`;

  for (const [re, cmd] of PHRASES) if (re.test(t)) return cmd;
  return null;
}

/** Rewrite a typed message into the command it stands for. Only a command the bot knows is used. */
export function rewritePlainWords(update: any): boolean {
  const m = update?.message;
  if (!m || typeof m.text !== "string" || m.reply_to_message) return false;
  const cmd = plainCommand(m.text);
  if (!cmd) return false;
  // /status, /help, /menu and the learning commands are handled outside cloudCommandOf's list in places; the rest must parse
  if (!["/status", "/help", "/menu", "/good", "/bad"].includes(cmd) && !cloudCommandOf(cmd)) return false;
  m.text = cmd;
  return true;
}
