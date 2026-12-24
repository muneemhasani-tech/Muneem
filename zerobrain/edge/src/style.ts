// How ZeroBrain looks in Telegram (pure). Every message goes out through `look()` just before it is sent, so the
// whole bot reads one way, in line with the MRA site: calm, exact, no decoration.
// - The first line is the point, in bold, when more follows.
// - No emoji at the start of a line (they were used as decoration); emoji inside a sentence stay.
// - "• Label: value" lines get a bold label, like the site's fact rows.
// - Model Markdown (**bold**, *italic*, `code`, ```blocks```, # headings, - bullets) becomes Telegram HTML.
// - Everything else is escaped, so nothing a user or a model writes can break the message.
// `plainLook()` is the same text with no marks, for when Telegram refuses the HTML.
// The laptop does the same in src/tgformat.rs; keep the two in step.

/** The style the models are asked to write in, on the laptop and in the cloud. */
export const STYLE_RULE =
  "Write like MRA Real Estate's website: calm, exact, confident. Open with the answer in one short sentence. Then at most two short paragraphs, or a short list where each line starts with a bold label and a colon, like - **Stamp duty:** 1.5%. Bold only labels and the one figure that matters. No emoji, no headings, no exclamation marks, no filler.";

const LEAD_EMOJI = /^(?:[\p{Extended_Pictographic}\p{Regional_Indicator}](?:\uFE0F|\u20E3|[\u{1F3FB}-\u{1F3FF}]|\u200D[\p{Extended_Pictographic}])*\uFE0F?\s*)+/u;
const RULE_LINE = /^\s*(?:[-_=—–]\s*){3,}$/;

/** A line without the emoji that start it. */
export function stripLeadEmoji(line: string): string {
  const t = line.trimStart();
  const m = t.match(LEAD_EMOJI);
  if (!m) return line;
  return line.slice(0, line.length - t.length) + t.slice(m[0].length);
}

export const escapeHtml = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");

/** Inline marks on one line; a mark counts only with a matching closer that hugs text (see tgformat.rs). */
function inline(s: string, html: boolean): string {
  const c = [...s];
  let out = "";
  const push = (ch: string) => (out += html ? escapeHtml(ch) : ch);
  const starts = (i: number, m: string) => c.slice(i, i + m.length).join("") === m;
  const find = (from: number, m: string) => {
    for (let k = from; k < c.length; k++) if (starts(k, m)) return k;
    return -1;
  };
  const ws = (ch: string | undefined) => ch === undefined || /\s/.test(ch);
  const alnum = (ch: string | undefined) => ch !== undefined && /[\p{L}\p{N}]/u.test(ch);
  let i = 0;
  outer: while (i < c.length) {
    if (c[i] === "`") {
      const j = find(i + 1, "`");
      if (j > i + 1) {
        const body = c.slice(i + 1, j).join("");
        out += html ? `<code>${escapeHtml(body)}</code>` : body;
        i = j + 1;
        continue;
      }
    }
    for (const m of ["**", "__"]) {
      if (starts(i, m) && i + 2 < c.length && !ws(c[i + 2])) {
        const j = find(i + 2, m);
        if (j > i + 2 && !ws(c[j - 1])) {
          const inner = inline(c.slice(i + 2, j).join(""), html);
          out += html ? `<b>${inner}</b>` : inner;
          i = j + 2;
          continue outer;
        }
      }
    }
    if ((c[i] === "*" || c[i] === "_") && c[i + 1] !== c[i]) {
      const m = c[i];
      if ((i === 0 || !alnum(c[i - 1])) && i + 1 < c.length && !ws(c[i + 1])) {
        const j = find(i + 1, m);
        if (j > i + 1 && !ws(c[j - 1]) && !alnum(c[j + 1])) {
          const inner = inline(c.slice(i + 1, j).join(""), html);
          out += html ? `<i>${inner}</i>` : inner;
          i = j + 1;
          continue;
        }
      }
    }
    if (starts(i, "**") || starts(i, "__")) {
      push(c[i]);
      push(c[i + 1]);
      i += 2;
      continue;
    }
    push(c[i]);
    i += 1;
  }
  return out;
}

/** "Label: value" where the label is a short name (1 to 5 words, no sentence inside). */
function splitLabel(s: string): [string, string] | null {
  const m = s.match(/^([^:*_`]{1,40}?):\s+(\S.*)$/);
  if (!m) return null;
  const label = m[1].trim();
  if (!label || /[,.!?;]/.test(label) || label.split(/\s+/).length > 5 || /[.!?]$/.test(label) || /^https?$/i.test(label) || /^\d+$/.test(label)) return null;
  return [label, m[2]];
}

function block(line: string, html: boolean): string {
  const t = line.trimStart();
  const indent = line.slice(0, line.length - t.length);
  const hashes = t.match(/^(#{1,6}) /);
  if (hashes) {
    const body = inline(t.slice(hashes[0].length).trim(), html);
    return html ? `${indent}<b>${body}</b>` : `${indent}${body}`;
  }
  const bullet = t.match(/^(?:[-*+•·]|\d{1,2}[.)])\s+/);
  if (bullet) {
    const mark = /^\d/.test(bullet[0]) ? bullet[0].trim() : "•";
    const rest = t.slice(bullet[0].length);
    const lv = !/^\*\*|^__/.test(rest) ? splitLabel(rest) : null;
    if (lv) return html ? `${indent}${mark} <b>${inline(lv[0], html)}:</b> ${inline(lv[1], html)}` : `${indent}${mark} ${inline(lv[0], false)}: ${inline(lv[1], false)}`;
    return `${indent}${mark} ${inline(rest, html)}`;
  }
  return `${indent}${inline(t, html)}`;
}

/** The lines of a message, tidied: no lead emoji, no rule lines, at most one empty line in a row, no empty ends. */
function tidy(text: string): string[] {
  const out: string[] = [];
  let inCode = false;
  for (const raw of text.replace(/\r\n?/g, "\n").split("\n")) {
    if (raw.trimStart().startsWith("```")) inCode = !inCode;
    const line = inCode || raw.trimStart().startsWith("```") ? raw : stripLeadEmoji(raw).replace(/\s+$/, "");
    if (!inCode && RULE_LINE.test(line)) continue;
    if (!line.trim() && (!out.length || !out[out.length - 1].trim())) continue;
    out.push(line);
  }
  while (out.length && !out[out.length - 1].trim()) out.pop();
  return out;
}

/** Whether the first line is a short lead worth setting in bold. */
function boldLead(lines: string[]): boolean {
  if (lines.length < 2) return false;
  const first = lines[0].trim();
  return first.length > 0 && first.length <= 160 && !/^(?:[-*+•·#/`]|\d{1,2}[.)]\s)/.test(first) && !/\*\*|__/.test(first);
}

/** Telegram HTML for a message, in ZeroBrain's style. */
export function look(text: string): string {
  const lines = tidy(text);
  const lead = boldLead(lines);
  const out: string[] = [];
  let inCode = false;
  lines.forEach((line, i) => {
    const t = line.trimStart();
    if (t.startsWith("```")) {
      out.push(inCode ? "</pre>" : "<pre>");
      inCode = !inCode;
      return;
    }
    if (inCode) return out.push(escapeHtml(line));
    if (i === 0 && lead) {
      out.push(`<b>${inline(t, true)}</b>`);
      // the point stands alone: an empty line under it, also when a list follows straight away
      if (lines[1]?.trim()) out.push("");
      return;
    }
    out.push(block(line, true));
  });
  if (inCode) out.push("</pre>");
  return out.join("\n").replace(/<pre>\n/g, "<pre>").replace(/\n<\/pre>/g, "</pre>");
}

/** The same message with no marks, for when Telegram refuses the HTML. */
export function plainLook(text: string): string {
  const lines = tidy(text);
  const out = lines.filter((l) => !l.trimStart().startsWith("```")).map((l) => block(l, false));
  if (boldLead(lines) && lines[1]?.trim()) out.splice(1, 0, "");
  return out.join("\n");
}

// A button whose emoji was its verb keeps the verb as a word ("🗑 #12" -> "Delete #12").
const ICON_WORD: Record<string, string> = { "🗑": "Delete", "❌": "Remove", "▶": "Start", "⏸": "Pause", "⏹": "Stop", "✅": "Done", "➕": "Add", "🔁": "Retry", "↩": "Undo", "✏": "Edit", "🔒": "Close", "🔓": "Reopen" };

/** The symbols a button may carry, one meaning each (see buttons.ts). Any other emoji on a button is taken off. */
export const BUTTON_SYMBOLS = ["📅", "⏰", "🔎", "🏠", "🛠", "💻", "👍", "👎", "☰", "🗓", "🌅", "☀", "🔔", "🧠", "✅", "📸", "🗂", "🧑‍💼", "🤖", "📍", "🗺", "🧊", "🎬", "⚙", "🧾", "🏦", "📈", "📏", "📐", "💼", "📑", "✍", "🚗", "⚖", "📜", "📣", "🎙", "✏"];

/** The symbol a label starts with, without its variation mark, or "". */
function leadSymbol(t: string): string {
  const rest = stripLeadEmoji(t);
  return rest === t ? "" : t.slice(0, t.length - rest.trimStart().length).trim().replace(/\uFE0F/g, "");
}

/** A button label in ZeroBrain's style: plain words, led by one symbol from BUTTON_SYMBOLS when it has one. */
export function buttonLabel(s: string): string {
  const t = s.trim();
  if (/^(?:✓\s*)?(?:👍|👎)$/u.test(t)) return t;
  const thumb = t.match(/^✅\uFE0F?\s*(👍|👎)$/u);
  if (thumb) return `✓ ${thumb[1]}`;
  const sym = leadSymbol(t);
  if (sym && BUTTON_SYMBOLS.includes(sym) && stripLeadEmoji(t).trim()) return t;
  const rest = stripLeadEmoji(t).trim();
  if (rest === t) return t;
  const icon = t.slice(0, t.length - stripLeadEmoji(t).trimStart().length).trim().replace(/\uFE0F/g, "");
  const word = ICON_WORD[[...icon][0] ?? ""];
  if (word && (!rest || !/^\p{Lu}/u.test(rest))) return rest ? `${word} ${rest}` : word;
  return rest || t;
}

/** The same markup with every inline button label in ZeroBrain's style. */
export function lookMarkup<T>(markup: T): T {
  const m = markup as any;
  if (!m || !Array.isArray(m.inline_keyboard)) return markup;
  return { ...m, inline_keyboard: m.inline_keyboard.map((row: any[]) => row.map((b) => (typeof b?.text === "string" ? { ...b, text: buttonLabel(b.text) } : b))) } as T;
}
