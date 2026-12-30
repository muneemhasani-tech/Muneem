// Buttons, so the owner taps instead of typing (pure: no D1, no network).
// - A menu keyboard that stays at the bottom of the chat (/menu). Its buttons send short texts that are turned
//   into the matching command before anything else sees them, so the laptop understands them too.
// - Inline buttons under answers. Their callback data is one of:
//     "fb:+:<id>" / "fb:-:<id>"  rate a cloud answer
//     "c:<command>"              run a cloud command, exactly as if typed (only cloud and learning commands)
//     "p:<prompt>"               ask for one line of text (Telegram shows a reply box); the reply runs the command
//   Telegram allows at most 64 bytes of callback data, so every "c:" command is checked against that.

import { plainLook } from "./style";

export type Markup = Record<string, unknown>;
export type Btn = [label: string, data: string];

/** Inline keyboard from rows of [label, callback data]; buttons whose data is too long are dropped. */
export function kb(rows: Btn[][]): Markup | undefined {
  const out = rows.map((r) => r.filter(([, d]) => new TextEncoder().encode(d).length <= 64).map(([text, callback_data]) => ({ text, callback_data }))).filter((r) => r.length);
  return out.length ? { inline_keyboard: out } : undefined;
}
export const cmdBtn = (label: string, command: string): Btn => [label, `c:${command}`];
export const promptBtn = (label: string, which: PromptKind): Btn => [label, `p:${which}`];

// ---------- the menu keyboard ----------

// Each button does one useful thing, says it in plain words, and carries one symbol that means only that
// (the symbols are listed in style.ts BUTTON_SYMBOLS; any other emoji on a button is taken off when it is sent).
// The 3 parts of the tap menu (tapmap.ts), his rule of 28 Dec: no screen shows more than 3 choices. Each opens
// its menu as buttons under the reply. Settings sits in the bottom row of Home (send /menu or "settings").
const MENU: Array<Array<[string, string]>> = [
  [
    ["My day", "/tap a:day"],
    ["Property", "/tap a:property"],
    ["MRA", "/tap a:mra"],
  ],
];
/** Bumped when the menu changes: the next cloud reply sends the new buttons to the phone by itself. */
export const MENU_VERSION = "2026-12-30";
// labels of earlier menus, still on phones until the new one arrives
const OLD_MENU: Array<[string, string]> = [
  ["🗓 Today", "/tap a:day"], ["🏠 Property", "/tap a:property"], ["📣 MRA", "/tap a:mra"],
  ["📅 My day", "/tap a:day"], ["🛠 Jobs", "/tap a:jobs"], ["📣 Social", "/tap a:social"], ["🧑‍💼 Hiring", "/tap a:hiring"],
  ["🧠 Memory", "/tap a:memory"], ["🎙 Meetings", "/tap a:meetings"], ["💻 Laptop", "/tap a:laptop"], ["☰ Everything", "/tap h"],
  ["⚙️ Settings", "/tap a:settings"], ["⚙ Settings", "/tap a:settings"],
  ["⏰ Reminders", "/reminders"], ["🔎 Search", "/prompt find"], ["🛠 Do a task", "/prompt work"], ["💻 Laptop on?", "/status"],
  ["👍 Good answer", "/good"], ["👎 Wrong answer", "/bad"],
  ["👍 Good", "/good"], ["👎 Bad", "/bad"], ["📅 Today", "/today"], ["🔎 Find", "/prompt find"],
  ["📊 Status", "/status"], ["🧠 Learn", "/learn"], ["🧪 Tests", "/eval"], ["☰ More", "/more"],
  ["👍", "/good"], ["👎", "/bad"], ["Today", "/today"], ["Reminders", "/reminders"], ["Find", "/prompt find"],
  ["Status", "/status"], ["Learn", "/learn"], ["Tests", "/eval"], ["More", "/more"],
];
const MENU_MAP = new Map([...MENU.flat(), ...OLD_MENU].map(([label, cmd]) => [label, cmd]));

export const MENU_KEYBOARD: Markup = {
  keyboard: MENU.map((r) => r.map(([text]) => ({ text }))),
  is_persistent: true,
  resize_keyboard: true,
  input_field_placeholder: "Ask anything, or tap a button",
};
export const MENU_TEXT = [
  "Your buttons are under the chat. Tap one of the 3, then tap what you need.",
  "",
  "• *My day:* your calendar, reminders, and jobs I do for you",
  "• *Property:* money, land and selling",
  "• *MRA:* posts, leads and meetings",
  "",
  "*Settings* (laptop, memory, learning): type settings, or tap Home on any screen.",
  "Every screen has 3 choices or fewer. When I ask a question, tap an answer, or tap Type or say it.",
  "You can still just type or send a voice note, like \"remind me in 2 hours to call Karim\".",
  "",
  "_Send /menu if the buttons disappear._",
].join("\n");

export const MORE_KEYBOARD = kb([
  [cmdBtn("🗓 This week", "/week"), cmdBtn("🌅 Tomorrow", "/tomorrow")],
  [cmdBtn("☀️ Morning brief", "/brief now"), cmdBtn("🔔 Laptop alerts", "/alerts")],
  [cmdBtn("🧠 What I learned", "/learn"), cmdBtn("✅ Check my answers", "/eval")],
  [cmdBtn("📸 Instagram", "/ig"), cmdBtn("🗂 Post queue", "/queue")],
  [cmdBtn("🤖 AI engines", "/engines")], // Hiring left out: switched off (30 Dec)
  [cmdBtn("📍 Saved places", "/pins"), cmdBtn("🎬 Video edits", "/edit")],
  [cmdBtn("⚙️ Brief settings", "/brief")],
]);

export const PROPERTY_KEYBOARD = kb([
  [promptBtn("🧾 Registration cost", "cost"), promptBtn("🏦 Loan payment", "emi")],
  [promptBtn("📈 Rental income", "yield"), promptBtn("📏 Price per sqft", "rate")],
  [promptBtn("📐 Katha to sqft", "units"), promptBtn("💼 MRA fee", "fee")],
  [cmdBtn("📑 Land papers", "/docs land"), cmdBtn("📑 Flat papers", "/docs flat"), cmdBtn("📑 Building papers", "/docs building")],
  [promptBtn("✍️ Write a listing", "listing"), cmdBtn("🗺 Nearby places", "/place")],
  [promptBtn("🚗 Plan site visits", "visits"), promptBtn("⚖️ Rent or buy", "invest")],
  [promptBtn("📜 Check land records", "landcheck")],
]);

// ---------- one-line prompts ----------

export type PromptKind = "fix" | "find" | "remind" | "evaladd" | "work" | "hirecard" | "cost" | "emi" | "yield" | "rate" | "units" | "fee" | "listing" | "visits" | "invest" | "landcheck" | "plot" | "code" | "remember" | "forget" | "postcaption" | "postidea" | "captions" | "design" | "designedit" | "libfind" | "landlook" | "plotfind" | "pin" | "hireown" | "igkey" | "hooks" | "script" | "score" | "cta" | "blogbrief" | "repurpose" | "review";
export const PROMPTS: Record<PromptKind, { text: string; command: string; placeholder: string }> = {
  fix: { text: "What should the answer have been? Reply here and I'll learn it tonight.", command: "/fix", placeholder: "The right answer is…" },
  find: { text: "What should I look for? Reply here.", command: "/find", placeholder: "a name, a word, a topic" },
  remind: { text: "What, and when? Reply here, for example: tomorrow 9am call Rahim", command: "/remind", placeholder: "in 2h check the deposit" },
  work: { text: "What should I work on? Reply here. I'll plan it, do it step by step and check it, even with the laptop off.", command: "/work", placeholder: "plan next week's site visits" },
  hirecard: {
    text: "Reply with the scorecard for the role you just started: must: ...; ... | nice: ... | questions: ...?; ...?",
    command: "/hire card",
    placeholder: "must: has sold property; visits sites | nice: drives",
  },
  cost: { text: "Reply with the deed value and the kind, for example: 1.2cr flat 1450 sqft developer (or: 85 lakh land union)", command: "/cost", placeholder: "1.2cr flat 1450 sqft developer" },
  emi: { text: "Reply with the price, the yearly rate and the years, for example: 80 lakh 11% 20y down 20%", command: "/emi", placeholder: "80 lakh 11% 20y down 20%" },
  yield: { text: "Reply with the price and the monthly rent, for example: 1.2cr 45k service 5k vacant 1", command: "/yield", placeholder: "1.2cr 45k service 5k" },
  rate: { text: "Reply with the price, the size and the area, for example: 1.2cr 1450 sqft bashundhara", command: "/rate", placeholder: "3.8cr 5 katha purbachal" },
  units: { text: "Reply with a number and a unit, for example: 5 katha", command: "/units", placeholder: "5 katha" },
  fee: { text: "Reply with the deal value, for example: 1.2cr (add nrb for the NRB bundle)", command: "/fee", placeholder: "1.2cr" },
  visits: { text: "Reply with the places, split by commas. The first one is where you start. For example: MRA office Bashundhara, Gulshan 2, Banani Road 11", command: "/visits", placeholder: "Bashundhara office, Gulshan 2, Banani 11" },
  landcheck: { text: "Reply with what you know about the plot, for example: mouza Purbachal dag 3381 (or: project Sunvalley)", command: "/landcheck", placeholder: "mouza Purbachal dag 3381" },
  invest: { text: "Reply with the price and the monthly rent, for example: 1.4cr rent 45k", command: "/invest", placeholder: "1.4cr rent 45k" },
  plot: { text: "Reply with the mouza and the dag, for example: mouza Badda dag 3381", command: "/plot", placeholder: "mouza Badda dag 3381" },
  code: { text: "What should Claude Code do on the laptop? Reply here.", command: "/code", placeholder: "fix the contact form on the website" },
  remember: { text: "What should I remember? Reply here.", command: "/remember", placeholder: "Karim's budget is 1.2cr" },
  forget: { text: "Which fact should I forget? Reply with its name. Memory > What you know about me shows the names.", command: "/forget", placeholder: "karim budget" },
  listing: { text: "Reply with the facts in one line, for example: 3 bed flat, Bashundhara Block D, 1,650 sqft, 1.4cr, south facing", command: "/listing", placeholder: "3 bed, Block D, 1,650 sqft, 1.4cr" },
  postcaption: { text: "Type the caption for your post. Reply here.", command: "/tap w:cap", placeholder: "BUYING COSTS. RATED BY SURPRISE." },
  postidea: { text: "Type your idea, or paste the script. I'll write a caption for each platform in MRA's voice. Reply here.", command: "/tap w:idea", placeholder: "Stamp duty, registration and mutation: the costs buyers forget" },
  captions: { text: "Paste the script or the idea. I'll write captions for Facebook, Instagram, Threads, YouTube and TikTok in MRA's voice. Reply here.", command: "/captions", placeholder: "Stamp duty, registration and mutation: the costs buyers forget" },
  design: { text: "What is the post about? Reply here, with any facts it must use. I'll make it in MRA's design. For swipe slides, say carousel and how many, for example: carousel, 5 slides", command: "/skill mra-visual-posts make auto", placeholder: "why buyers should check the khatian first" },
  plotfind: { text: "Send these in one message: the project, the plot size in katha and the plot's own mouza from its own deed (or mouza unknown); the plot number, its block and road, and which side faces it (two sides for a corner); if the developer's layout plan draws dag lines, the dag you read off it (plan dag 19058); one deed plot in the same sector with its dags, the side its road is on, and its own mouza if it differs (in Boro Kathaldia); which way plot numbers rise; and a map pin if you have one. For example: United City size 10 katha mouza Boro Kathaldia plot 12 road 113 face north east known 04 dags 19056 19061 19062 north 113 rise east", command: "/plotfind", placeholder: "United City size 10 katha mouza Boro Kathaldia plot 12 road 113 face north east known 04 dags 19056 19061 19062 north 113 rise east" },
  landlook: { text: "Send the place, the mouza and a khatian or dag number. For example: United City mutation mouza Boro Kathaldia dag 19064, or Narayanganj Araihazar RS mouza 9 khatian 5", command: "/landlook", placeholder: "United City mutation mouza Boro Kathaldia dag 19064" },
  libfind: { text: "What should the free photos show? A few words.", command: "/skill mra-visual-posts library find", placeholder: "dhaka apartment balcony" },
  designedit: { text: "What should change in the design? Reply here, one change at a time.", command: "/skill mra-visual-posts edit last", placeholder: "make the headline shorter" },
  pin: { text: "Which place should I save? Reply with a name and the area, for example: Rupganj plot, Rupganj", command: "/pin", placeholder: "Rupganj plot, Rupganj" },
  hireown: { text: "What must a good applicant have or be able to do? Reply with 3 to 6 things, split by commas.", command: "/hire mine", placeholder: "has sold property, visits sites, speaks English" },
  igkey: { text: "Which word should people send, and what should I reply? Put the word first, then a colon. For example: PRICE: Here is our price list for Bashundhara", command: "/ig key", placeholder: "PRICE: Here is our price list for Bashundhara" },
  // MRA's writing tools (mktg.ts), from Social > Write and check
  hooks: { text: "What is the video about? Reply with the topic. I'll write 3 hooks: what to say, the words on screen and the first move.", command: "/hooks", placeholder: "Stamp duty and the costs buyers forget" },
  script: { text: "What is the video about? Reply with the topic and any facts it must use. I'll write a 30 second script, beat by beat.", command: "/script", placeholder: "Why the khatian must match the seller's name" },
  score: { text: "Paste the script or the caption. I'll score it out of 100 and give the top 3 fixes.", command: "/score", placeholder: "MOST BUYERS MISS THIS FEE. Check the papers first. Save this." },
  cta: { text: "What is the video about? Reply with the topic. If people should comment a word, put it first, like FLAT: buying a flat.", command: "/cta", placeholder: "FLAT: buying a flat in Bashundhara" },
  blogbrief: { text: "What should the blog post be about? Reply with the topic. I'll plan the keyword, title, link name and outline.", command: "/blogbrief", placeholder: "Ready flat or under construction in Bashundhara" },
  repurpose: { text: "Paste the finished script. I'll make a carousel, a LinkedIn post, a WhatsApp message, a Story and a new hook from it.", command: "/repurpose", placeholder: "Imagine you pay for a flat and the papers name someone else" },
  review: { text: "Paste the caption. Put the platform first if you like, like instagram: then the caption. I'll check it against MRA's rules.", command: "/review", placeholder: "Buying a flat? Read the installment sheet first. Save this." },
  evaladd: { text: "Reply with a test question, then | must: words the right answer needs. For example: Stamp duty on a flat? | must: 1%", command: "/eval add", placeholder: "question | must: word, word" },
};
export const isPromptKind = (s: string): s is PromptKind => s in PROMPTS;
export function promptMarkup(k: PromptKind): Markup {
  return { force_reply: true, input_field_placeholder: PROMPTS[k].placeholder };
}

/** Turns a menu tap or a reply to one of the prompts above into the command it stands for, in the update itself,
 *  before it is stored (so the laptop, the cloud and the logs all see the same command). Returns true if changed. */
export function rewriteTaps(update: any, botPrompts = PROMPTS): boolean {
  const m = update?.message;
  if (!m || typeof m.text !== "string") return false;
  const t = m.text.trim();
  const cmd = MENU_MAP.get(t);
  if (cmd) {
    m.text = cmd;
    return true;
  }
  const r = m.reply_to_message;
  // "Other…": the question ends "Type it below." (ZeroBrain's look takes a leading emoji off, so the words are the mark)
  if (r && r.from?.is_bot && typeof r.text === "string" && !t.startsWith("/") && /Type it below\.\s*$/.test(r.text)) {
    m.text = `/tap typed ${t}`;
    return true;
  }
  if (r && r.from?.is_bot && typeof r.text === "string" && !t.startsWith("/")) {
    for (const p of Object.values(botPrompts)) {
      if (r.text === p.text || r.text === plainLook(p.text)) {
        m.text = `${p.command} ${t}`;
        return true;
      }
    }
  }
  return false;
}

// ---------- inline buttons for each kind of answer ----------

export const AGENDA_BUTTONS = kb([[cmdBtn("Today", "/today"), cmdBtn("Tomorrow", "/tomorrow"), cmdBtn("This week", "/week")]]);
export const BRIEF_BUTTONS = kb([[cmdBtn("🗓 This week", "/week"), cmdBtn("⏰ Reminders", "/reminders"), cmdBtn("🧠 What I learned", "/learn")]]);
export const ALERT_BUTTONS = kb([[cmdBtn("💻 Laptop on?", "/status"), cmdBtn("🔔 Stop laptop alerts", "/alerts off")]]);
export const FEEDBACK_FIX_BUTTONS = kb([[promptBtn("Tell me the right answer", "fix")]]);
export const EVAL_BUTTONS = kb([[cmdBtn("✅ Check now", "/eval run"), cmdBtn("See questions", "/eval list"), promptBtn("Add a question", "evaladd")]]);

export function remindersButtons(ids: number[]): Markup | undefined {
  const rows: Btn[][] = [];
  const del = ids.slice(0, 12).map((id) => cmdBtn(`Remove #${id}`, `/unremind ${id}`));
  for (let i = 0; i < del.length; i += 4) rows.push(del.slice(i, i + 4));
  rows.push([promptBtn("⏰ New reminder", "remind")]);
  return kb(rows);
}
export function firedReminderButtons(id: number): Markup | undefined {
  return kb([[cmdBtn("+10 min", `/snooze ${id} 10m`), cmdBtn("+1 hour", `/snooze ${id} 1h`), cmdBtn("Tomorrow", `/snooze ${id} tomorrow`)]]);
}
export function toggleButtons(command: string, on: boolean): Markup | undefined {
  return kb([[cmdBtn(on ? "Turn off" : "Turn on", `${command} ${on ? "off" : "on"}`)]]);
}
export function learnButtons(on: boolean, _canUndo: boolean): Markup | undefined {
  // 3 choices (his rule, 28 Dec). Undo, Teach now and the test questions sit under Settings > Learning.
  return kb([[cmdBtn("See lessons", "/learn lessons")], [cmdBtn("Learn now", "/learn now")], [cmdBtn(on ? "Pause learning" : "Resume learning", on ? "/learn off" : "/learn on")]]);
}
export function lessonsButtons(topics: string[]): Markup | undefined {
  const rows: Btn[][] = [];
  const del = topics.slice(0, 10).map((t) => cmdBtn(`Forget ${t.replace(/-/g, " ").slice(0, 24)}`, `/learn forget ${t}`));
  for (let i = 0; i < del.length; i += 2) rows.push(del.slice(i, i + 2));
  return kb(rows);
}
export function evalListButtons(ids: number[]): Markup | undefined {
  const rows: Btn[][] = [];
  const del = ids.slice(0, 12).map((id) => cmdBtn(`Delete #${id}`, `/eval del ${id}`));
  for (let i = 0; i < del.length; i += 4) rows.push(del.slice(i, i + 4));
  rows.push([cmdBtn("✅ Check now", "/eval run"), promptBtn("Add a question", "evaladd")]);
  return kb(rows);
}

/** "c:" and "p:" callback data, or null when the data belongs to something else (laptop approvals, ratings). */
export function tapData(data: string): { command: string } | { prompt: PromptKind } | null {
  if (data.startsWith("c:/")) return { command: data.slice(2) };
  if (data.startsWith("t:")) return { command: `/tap ${data.slice(2)}` };
  if (data.startsWith("p:") && isPromptKind(data.slice(2))) return { prompt: data.slice(2) as PromptKind };
  return null;
}
