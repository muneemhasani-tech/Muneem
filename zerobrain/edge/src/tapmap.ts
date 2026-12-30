// Everything by tapping: every ZeroBrain job as buttons (tapmenu.ts draws them; sandbox/buttons checks the map).
//
// How it works for him:
// - No screen shows more than 3 choices (his rule, 28 Dec). Home has 3: Today, Property, MRA. Settings sits in
//   Home's bottom row. Back and Home sit under every other screen and are not counted as choices.
// - A question shows 2 likely answers and "Type or say it"; a question that can't be typed pages with "More…".
// - A job either runs at once, or asks its questions as buttons (chips) one at a time: what kind, how much, when.
//   Each chip list ends with "Other" for the rare value that isn't there; that one asks him to type or say it.
// - Every answer ends with buttons for the next likely job, plus Back and Home. He never has to type a command.
// - Typing or speaking still works exactly as before: the buttons sit on top of the same commands, they never
//   replace the understanding of loose messages. When a typed message is unclear, he gets "Did you mean" buttons.
// - After he sends a photo or a file with no caption, ZeroBrain asks what to do with it, as buttons. A voice
//   note is him speaking, so it is answered as before.
//
// Every leaf ends in one command the bot already understands (cloud or laptop), so this adds buttons, not new
// skills. test/tapmenu.test.ts proves each job is reachable in 4 taps or fewer, plus one per question.

import type { PromptKind } from "./buttons";

export type Where = "cloud" | "laptop" | "mac";

/** One question in a job, answered by tapping a chip. `say` fills the answer into the command. */
export interface Step {
  key: string;
  ask: string;
  chips: Array<[label: string, value: string]>;
  /** true: the last chip is "Other", which asks him to type or say the value */
  other?: boolean;
  /** with `other`, the 2 chips shown (indexes; default the first 2). The rest are still typed or said. */
  top?: [number, number];
}

export interface Job {
  id: string;
  label: string; // plain words, no symbol
  does: string; // one line for the preview: what he gets
  where: Where;
  /** the command it runs; {key} is replaced by the chip he picked */
  command: string;
  steps?: Step[];
  /** buttons shown under the answer (job ids) */
  next?: string[];
  /** a job whose only question must be typed: it opens this one-line prompt instead of chips */
  prompt?: PromptKind;
}

export interface Area {
  id: string;
  symbol: string;
  label: string;
  intro: string;
  groups: Array<{ title: string; jobs: string[] }>;
}

const PRICES: Array<[string, string]> = [["50 lakh", "50 lakh"], ["80 lakh", "80 lakh"], ["1 crore", "1cr"], ["1.5 crore", "1.5cr"], ["2 crore", "2cr"], ["3 crore", "3cr"]];
const RENTS: Array<[string, string]> = [["25k", "25k"], ["35k", "35k"], ["45k", "45k"], ["60k", "60k"], ["80k", "80k"], ["1 lakh", "100k"]];
const AREAS: Array<[string, string]> = [["Bashundhara", "bashundhara"], ["Gulshan", "gulshan"], ["Banani", "banani"], ["Dhanmondi", "dhanmondi"], ["Uttara", "uttara"], ["Purbachal", "purbachal"]];
const SIZES: Array<[string, string]> = [["1,200 sqft", "1200 sqft"], ["1,450 sqft", "1450 sqft"], ["1,650 sqft", "1650 sqft"], ["2,000 sqft", "2000 sqft"], ["2,500 sqft", "2500 sqft"]];
const WHEN: Array<[string, string]> = [["In 1 hour", "in 1h"], ["In 3 hours", "in 3h"], ["Tonight 9 PM", "at 21:00"], ["Tomorrow 9 AM", "tomorrow 9:00"], ["Every day 8 AM", "every day 8:00"]];

/** Jobs the owner switched off (30 Dec: no hiring for now). They stay in the code, out of the menus. */
export const PARKED = new Set(["hire", "hire_new", "hire_digest"]);

export const JOBS: Job[] = [
  // ---- my day
  { id: "today", label: "Today", does: "Today's meetings and reminders", where: "cloud", command: "/today", next: ["tomorrow", "remind_new"] },
  { id: "tomorrow", label: "Tomorrow", does: "Tomorrow's meetings", where: "cloud", command: "/tomorrow", next: ["week", "remind_new"] },
  { id: "week", label: "This week", does: "The next 7 days", where: "cloud", command: "/week", next: ["today"] },
  { id: "reminders", label: "My reminders", does: "Every reminder, each with a Delete button", where: "cloud", command: "/reminders", next: ["remind_new"] },
  {
    id: "remind_new", label: "New reminder", does: "Pick when, then what", where: "cloud", command: "/remind {when} {what}", next: ["reminders"],
    steps: [
      { key: "when", ask: "When?", chips: WHEN, top: [0, 3], other: true },
      { key: "what", ask: "What should I remind you about?", chips: [["Call a buyer", "call the buyer back"], ["Site visit", "leave for the site visit"], ["Pay a bill", "pay the bill"], ["Send a document", "send the document"]], other: true },
    ],
  },
  { id: "brief_now", label: "Morning brief now", does: "Today's brief, right now", where: "cloud", command: "/brief now", next: ["today"] },
  { id: "brief_onoff", label: "Morning brief on or off", does: "Turn the 9 AM brief on or off", where: "cloud", command: "/brief {v}", steps: [{ key: "v", ask: "The 9 AM brief:", chips: [["On", "on"], ["Off", "off"]] }] },
  { id: "calendar", label: "Link my calendar", does: "Steps to link Google Calendar from the phone", where: "cloud", command: "/calendar" },

  // ---- property
  {
    id: "cost", label: "Registration cost", does: "Stamp duty, fees and tax for a deed", where: "cloud", command: "/cost {price} {kind}", next: ["emi", "fee", "invest"],
    steps: [
      { key: "kind", ask: "What is being sold?", chips: [["Flat from a developer", "flat developer"], ["Flat, resale", "flat"], ["Land, city", "land city"], ["Land, union", "land union"]] },
      { key: "price", ask: "Deed value?", chips: PRICES, top: [1, 2], other: true },
    ],
  },
  {
    id: "emi", label: "Loan payment", does: "Monthly payment for a home loan", where: "cloud", command: "/emi {price} {rate} {years} down 20%", next: ["invest", "cost"],
    steps: [
      { key: "price", ask: "Price?", chips: PRICES, top: [1, 2], other: true },
      { key: "rate", ask: "Bank rate?", chips: [["9%", "9%"], ["10%", "10%"], ["11%", "11%"], ["12%", "12%"]], top: [1, 2], other: true },
      { key: "years", ask: "For how long?", chips: [["10 years", "10y"], ["15 years", "15y"], ["20 years", "20y"], ["25 years", "25y"]] },
    ],
  },
  { id: "invest", label: "Rent or buy", does: "Which costs less over 10 years", where: "cloud", command: "/invest {price} rent {rent}", next: ["emi", "yield"], steps: [{ key: "price", ask: "Price?", chips: PRICES, top: [1, 2], other: true }, { key: "rent", ask: "Monthly rent for the same home?", chips: RENTS, top: [1, 2], other: true }] },
  { id: "yield", label: "Rental income", does: "What a flat earns a year, after costs", where: "cloud", command: "/yield {price} {rent}", next: ["invest"], steps: [{ key: "price", ask: "Price?", chips: PRICES, top: [1, 2], other: true }, { key: "rent", ask: "Monthly rent?", chips: RENTS, top: [1, 2], other: true }] },
  { id: "rate", label: "Price per sqft", does: "Price per sqft against the area", where: "cloud", command: "/rate {price} {size} {area}", next: ["cost"], steps: [{ key: "area", ask: "Which area?", chips: AREAS, other: true }, { key: "size", ask: "Size?", chips: SIZES, top: [1, 2], other: true }, { key: "price", ask: "Price?", chips: PRICES, top: [1, 2], other: true }] },
  { id: "units", label: "Katha to sqft", does: "Convert land units", where: "cloud", command: "/units {v}", steps: [{ key: "v", ask: "How much?", chips: [["1 katha", "1 katha"], ["3 katha", "3 katha"], ["5 katha", "5 katha"], ["10 decimal", "10 decimal"], ["1 bigha", "1 bigha"]], other: true }] },
  { id: "fee", label: "MRA fee", does: "MRA's fee for a deal", where: "cloud", command: "/fee {price}", steps: [{ key: "price", ask: "Deal value?", chips: PRICES, top: [1, 2], other: true }] },
  { id: "docs", label: "Papers needed", does: "The papers to ask the seller for", where: "cloud", command: "/docs {kind}", steps: [{ key: "kind", ask: "For a:", chips: [["Land", "land"], ["Flat", "flat"], ["Building", "building"]] }], next: ["landcheck"] },
  { id: "landcheck", label: "Check land records", does: "Free steps on DLRMS and RAJUK, with a warning if RAJUK took land in the mouza", where: "cloud", command: "/landcheck mouza {mouza}", steps: [{ key: "mouza", ask: "Which mouza?", chips: [["Badda", "Badda"], ["Purbachal", "Purbachal"], ["Mohakhali", "Mohakhali"], ["Uttara", "Uttara"]], other: true }], next: ["landlook", "plot"] },
  { id: "plotfind", label: "Find a plot", does: "The laptop reads the free DLRMS records and says which dags a project plot most likely sits on", where: "laptop", command: "/plotfind", prompt: "plotfind", next: ["landlook"] },
  { id: "landlook", label: "Look up a khatian or dag", does: "The laptop reads the free DLRMS search and tells you who is on a khatian or a dag", where: "laptop", command: "/landlook", prompt: "landlook", next: ["plotfind"] },
  { id: "plot", label: "Plot report", does: "The khatian and RAJUK report checked against each other", where: "cloud", command: "/plot", prompt: "plot" },
  { id: "listing", label: "Write a listing", does: "A ready-to-post listing", where: "cloud", command: "/listing {beds} bed flat, {area}, {size}, {price}", next: ["post_new"], steps: [{ key: "beds", ask: "How many bedrooms?", chips: [["2", "2"], ["3", "3"], ["4", "4"]] }, { key: "area", ask: "Area?", chips: AREAS, other: true }, { key: "size", ask: "Size?", chips: SIZES, top: [1, 2], other: true }, { key: "price", ask: "Price?", chips: PRICES, top: [1, 2], other: true }] },
  { id: "visits", label: "Plan site visits", does: "The shortest order to visit places", where: "cloud", command: "/visits", prompt: "visits" },
  { id: "place", label: "Nearby places", does: "Schools, hospitals and markets near an area", where: "cloud", command: "/place {area}", steps: [{ key: "area", ask: "Which area?", chips: AREAS, other: true }] },
  { id: "pins", label: "Saved places", does: "Places you saved, each with a map link; tap Save a place to add one", where: "cloud", command: "/pins" },
  // 3D tours (/tour) left the menus on 29 Dec 2026: making one needs a phone scan, a file export and your own
  // hosting, which is not a tap. /tour still answers when typed, and tour pages already shared keep working.

  // ---- jobs
  { id: "work_new", label: "New job", does: "Tell me a job; I plan it and do it step by step", where: "cloud", command: "/work {what}", steps: [{ key: "what", ask: "What should I do?", chips: [["Plan next week's visits", "plan next week's site visits"], ["Follow up quiet buyers", "draft follow ups for buyers who went quiet"], ["Weekly market report", "write this week's Dhaka market report"]], other: true }], next: ["work_list"] },
  { id: "work_list", label: "My jobs", does: "Jobs running and done", where: "cloud", command: "/work" },
  { id: "code", label: "Ask Claude Code", does: "A coding job on the laptop", where: "laptop", command: "/code", prompt: "code" },
  { id: "tasks", label: "Recent tasks", does: "What the laptop did lately", where: "laptop", command: "/tasks" },
  { id: "jobs", label: "Schedules", does: "Things that run by themselves", where: "laptop", command: "/jobs" },
  { id: "skills", label: "Skills", does: "Ready-made routines; tap one to run it", where: "laptop", command: "/skills" },
  { id: "stop", label: "Stop everything", does: "Pause all work now", where: "laptop", command: "/stop", next: ["resume"] },
  { id: "resume", label: "Start again", does: "Carry on after a stop", where: "laptop", command: "/resume" },

  // ---- social
  // Posting starts from the video or photo itself (postwiz.ts): he sends it, then taps where, which words and when.
  // Each platform has its own button; a chip's value is the whole command it runs. Settings that make something go
  // out without his tap (auto replies, test mode off) ask "sure?" first.
  { id: "post_new", label: "Post a video or photo", does: "How to post: send it here, then tap where and when", where: "cloud", command: "/post", next: ["design"] },
  // statics and carousels (28 Dec 2026): the laptop writes the words and draws them in MRA's design, he looks at the
  // pictures in Telegram, then "Use these" opens the same post buttons as a photo he sends (in Jobs; Social is full)
  { id: "design", label: "Make a picture post", does: "A static or carousel in MRA's design from your idea; you approve before it posts", where: "laptop", command: "/skill mra-visual-posts make auto", prompt: "design", next: ["library"] },
  { id: "library", label: "Picture library", does: "MRA's own photos and free photos the designs use: add, find, see", where: "laptop", command: "/skill mra-visual-posts library" },
  { id: "captions", label: "Write captions", does: "Captions for each platform in MRA's voice", where: "cloud", command: "/captions", prompt: "captions", next: ["content"] },
  // MRA's writing tools (30 Dec 2026, mktg.ts): one button with a chip for each tool, under MRA > Post > Write and check
  // (Write captions also offers it under each answer)
  {
    id: "content", label: "Hooks, script and more", does: "Hooks, a script, a score, a call to action, a blog plan, other versions, a caption check", where: "cloud", command: "{v}",
    steps: [{ key: "v", ask: "Which one? Each checks MRA's rules for you.", chips: [["Hooks", "/prompt hooks"], ["Script", "/prompt script"], ["Score it", "/prompt score"], ["Call to action", "/prompt cta"], ["Blog plan", "/prompt blogbrief"], ["Other versions", "/prompt repurpose"], ["Check a caption", "/prompt review"]] }],
  },
  { id: "queue", label: "Waiting posts", does: "Posts waiting for your OK or their time", where: "cloud", command: "/queue" },
  { id: "p_fb", label: "Facebook", does: "Facebook replies and posting", where: "cloud", command: "{v}", steps: [{ key: "v", ask: "Facebook. Replies to comments and messages:", chips: [["Ask me first", "/ig fb on"], ["Off", "/ig fb off"], ["Is it connected?", "/queue check"]] }], next: ["auto_replies", "post_new"] },
  { id: "p_ig", label: "Instagram", does: "Instagram replies and posting", where: "cloud", command: "{v}", steps: [{ key: "v", ask: "Instagram. Replies to comments and messages:", chips: [["Ask me first", "/ig ig on"], ["Off", "/ig ig off"], ["Is it connected?", "/queue check"]] }], next: ["auto_replies", "ig_leads"] },
  { id: "p_th", label: "Threads", does: "Threads posting", where: "cloud", command: "{v}", steps: [{ key: "v", ask: "Threads. To post, send me the video or photo. Check:", chips: [["Is it connected?", "/queue check"], ["Waiting posts", "/queue"]] }], next: ["post_new"] },
  { id: "p_yt", label: "YouTube", does: "YouTube uploads and who can see them", where: "cloud", command: "{v}", steps: [{ key: "v", ask: "YouTube. New videos go up as:", chips: [["Private", "/queue youtube private"], ["Unlisted", "/queue youtube unlisted"], ["Public", "/queue youtube public"], ["Is it connected?", "/queue check"]] }], next: ["post_new"] },
  { id: "p_tt", label: "TikTok", does: "TikTok drafts", where: "cloud", command: "{v}", steps: [{ key: "v", ask: "TikTok. Videos go to your TikTok inbox as drafts; you post them in the app. Check:", chips: [["Is it connected?", "/queue check"], ["Waiting posts", "/queue"]] }], next: ["post_new"] },
  { id: "p_wa", label: "WhatsApp", does: "WhatsApp replies", where: "cloud", command: "{v}", steps: [{ key: "v", ask: "WhatsApp. Replies to messages:", chips: [["Ask me first", "/ig wa on"], ["Off", "/ig wa off"], ["How many are left?", "/ig"]] }], next: ["auto_replies"] },
  { id: "p_all", label: "All platforms", does: "Check, test mode, stop and start", where: "cloud", command: "{v}", steps: [{ key: "v", ask: "All platforms:", chips: [["Check connections", "/queue check"], ["Waiting posts", "/queue"], ["Test mode on", "/queue test on"], ["Is test mode on?", "/queue test"], ["Stop everything", "/ig pause"], ["Start again", "/ig resume"]] }], next: ["test_off", "auto_replies"] },
  { id: "test_off", label: "Post for real", does: "Turn test mode off: approved posts go public", where: "cloud", command: "{v}", steps: [{ key: "v", ask: "Turn test mode off? Posts you approve from now on go out publicly.", chips: [["Yes, post for real", "/queue test off"], ["No, keep testing", "/queue test"]] }] },
  { id: "auto_replies", label: "Auto replies", does: "Keyword replies go out without your tap", where: "cloud", command: "/ig {ch} {ok}", steps: [{ key: "ch", ask: "Auto replies where?", chips: [["Instagram", "ig"], ["Facebook", "fb"], ["WhatsApp", "wa"]] }, { key: "ok", ask: "Keyword replies would go out by themselves, with exactly your words. AI drafts still wait for your tap. Sure?", chips: [["Yes, auto", "auto"], ["No, ask me first", "on"]] }] },
  { id: "ig", label: "Replies overview", does: "Each channel's replies, keywords and drafts", where: "cloud", command: "/ig", next: ["ig_leads"] },
  { id: "ig_leads", label: "Leads", does: "People who asked about a property", where: "cloud", command: "/ig leads" },
  { id: "posts", label: "Post ideas", does: "Post drafts in your voice", where: "laptop", command: "write 3 posts" },
  // Video edits (/edit) left the menus on 29 Dec 2026: they need the Mac worker, which is not connected. /edit still
  // answers when typed; put the line back when the Mac connects.

  // ---- hiring
  { id: "hire", label: "Hiring", does: "Open roles, applicants and links", where: "cloud", command: "/hire", next: ["hire_digest"] },
  { id: "hire_new", label: "Open a role", does: "A role with a public apply link", where: "cloud", command: "/hire new {title}", steps: [{ key: "title", ask: "Which role?", chips: [["Sales agent", "Sales agent"], ["Video editor", "Video editor"], ["Office assistant", "Office assistant"]], other: true }] },
  { id: "hire_digest", label: "New applicants", does: "Today's applicants, best first", where: "cloud", command: "/hire digest" },

  // ---- memory
  { id: "find", label: "Search my notes", does: "Find anything from chats and notes", where: "cloud", command: "/find", prompt: "find" },
  { id: "memory", label: "What you know about me", does: "Facts I keep", where: "laptop", command: "/memory" },
  { id: "remember", label: "Remember this", does: "Save a fact", where: "laptop", command: "/remember", prompt: "remember" },
  { id: "forget", label: "Forget something", does: "Name a fact to delete it", where: "laptop", command: "/forget", prompt: "forget" },
  { id: "ventures", label: "My ventures", does: "What I know about each venture", where: "laptop", command: "/ventures" },
  { id: "tidy", label: "Tidy my notes", does: "Merge repeated facts", where: "laptop", command: "/tidy" },
  { id: "learn", label: "What I learned", does: "Lessons from your ratings", where: "cloud", command: "/learn", next: ["learn_undo"] },
  { id: "learn_undo", label: "Undo last lesson", does: "Take back the last lesson", where: "cloud", command: "/learn undo" },
  { id: "eval", label: "Test questions", does: "Questions I must keep getting right", where: "cloud", command: "/eval" },
  { id: "good", label: "Good answer", does: "Rate my last answer up", where: "cloud", command: "/good" },
  { id: "bad", label: "Wrong answer", does: "Rate it down and tell me the right one", where: "cloud", command: "/bad", next: ["fix"] },
  { id: "fix", label: "Correct me", does: "Tell me the right answer", where: "cloud", command: "/fix", prompt: "fix" },

  // ---- meetings
  { id: "meetings", label: "Recent meetings", does: "Notes from recent meetings", where: "laptop", command: "/meetings" },
  { id: "notes_how", label: "Notes from a recording", does: "Send a recording with the caption notes", where: "laptop", command: "/notes" },
  { id: "recording", label: "Recording notice", does: "What to say before you record, in English and Bangla", where: "laptop", command: "/recording" },

  // ---- laptop
  { id: "status", label: "Is my laptop on?", does: "Laptop and queue", where: "cloud", command: "/status" },
  { id: "usage", label: "Usage", does: "AI use and budget today", where: "laptop", command: "/usage" },
  { id: "engines", label: "AI engines", does: "Each free AI engine today", where: "cloud", command: "/engines" },
  { id: "alerts", label: "Laptop alerts", does: "Tell me when the laptop goes off", where: "cloud", command: "/alerts {v}", steps: [{ key: "v", ask: "Alerts:", chips: [["On", "on"], ["Off", "off"]] }] },
  { id: "teach", label: "Teach now", does: "Claude Code teaches me tonight's lesson now", where: "cloud", command: "/teach" },
  { id: "syllabus", label: "What I'm learning", does: "Each lesson and its score", where: "laptop", command: "/syllabus" },
];

/** The menu as a tree (his rule of 28 Dec: no screen shows more than 3 choices). Each item is a job id or the id of
 *  another menu. Home has 3; Settings opens from /settings (or typing "settings"), not from a screen. Back sits under
 *  every screen and is not counted as a choice; the bottom keyboard is always Home. */
export const MENUS: Area[] = [
  { id: "home", symbol: "⌂", label: "Home", intro: "Tap what you need. You can also just type, or send a voice note.", groups: [{ title: "", jobs: ["day", "property", "mra"] }] },
  { id: "day", symbol: "🗓", label: "My day", intro: "Your day. Tap one.", groups: [{ title: "", jobs: ["calendar_m", "remind_m", "work_m"] }] },
  { id: "calendar_m", symbol: "📅", label: "Calendar", intro: "Which day?", groups: [{ title: "", jobs: ["today", "tomorrow", "week"] }] },
  { id: "remind_m", symbol: "⏰", label: "Remind me", intro: "Reminders and the morning brief.", groups: [{ title: "", jobs: ["remind_new", "reminders", "brief_m"] }] },
  { id: "brief_m", symbol: "☀", label: "Morning brief", intro: "The 9 AM brief.", groups: [{ title: "", jobs: ["brief_now", "brief_onoff", "calendar"] }] },
  { id: "work_m", symbol: "🛠", label: "Do a job", intro: "Jobs I do for you.", groups: [{ title: "", jobs: ["work_new", "myjobs_m", "laptopwork_m"] }] },
  { id: "myjobs_m", symbol: "✅", label: "Check on jobs", intro: "What is running and what ran.", groups: [{ title: "", jobs: ["work_list", "tasks", "jobs"] }] },
  { id: "laptopwork_m", symbol: "🤖", label: "Laptop helpers", intro: "Claude Code, skills, and stop.", groups: [{ title: "", jobs: ["code", "skills", "stop"] }] },
  { id: "property", symbol: "🏠", label: "Property", intro: "Property. Tap one.", groups: [{ title: "", jobs: ["money_m", "land_m", "sell_m"] }] },
  { id: "money_m", symbol: "🧾", label: "Money", intro: "Money questions.", groups: [{ title: "", jobs: ["cost", "loans_m", "pricecheck_m"] }] },
  { id: "loans_m", symbol: "🏦", label: "Loan and rent", intro: "Loans and rent.", groups: [{ title: "", jobs: ["emi", "invest", "yield"] }] },
  { id: "pricecheck_m", symbol: "📏", label: "Price check", intro: "Prices and sizes.", groups: [{ title: "", jobs: ["rate", "units", "fee"] }] },
  { id: "land_m", symbol: "📜", label: "Land", intro: "Land and plots.", groups: [{ title: "", jobs: ["checkplot_m", "papers_m", "places_m"] }] },
  { id: "checkplot_m", symbol: "🔎", label: "Check a plot", intro: "Which check?", groups: [{ title: "", jobs: ["landlook", "plotfind", "plot"] }] },
  { id: "papers_m", symbol: "📑", label: "Papers needed", intro: "Papers and free checks.", groups: [{ title: "", jobs: ["docs", "landcheck"] }] },
  { id: "places_m", symbol: "📍", label: "Saved places", intro: "Nearby places and saved pins.", groups: [{ title: "", jobs: ["place", "pins"] }] },
  { id: "sell_m", symbol: "✍", label: "Sell", intro: "Selling.", groups: [{ title: "", jobs: ["listing", "designs_m", "visits"] }] },
  { id: "designs_m", symbol: "🎬", label: "Post designs", intro: "Picture posts and photos.", groups: [{ title: "", jobs: ["design", "library"] }] },
  { id: "mra", symbol: "📣", label: "MRA", intro: "MRA. To post, just send me the video or photo. Or tap one.", groups: [{ title: "", jobs: ["post_m", "people_m", "platforms_m"] }] },
  { id: "post_m", symbol: "✏", label: "Post", intro: "Posting.", groups: [{ title: "", jobs: ["post_new", "write_m", "postmore_m"] }] },
  { id: "write_m", symbol: "✏", label: "Write and check", intro: "Writing, checked against MRA's rules.", groups: [{ title: "", jobs: ["captions", "content"] }] },
  { id: "postmore_m", symbol: "🗂", label: "Waiting posts", intro: "Waiting posts, ideas and test mode.", groups: [{ title: "", jobs: ["queue", "posts", "test_off"] }] },
  { id: "people_m", symbol: "💼", label: "People", intro: "Leads and meetings.", groups: [{ title: "", jobs: ["leads_m", "meetings_m"] }] },
  { id: "leads_m", symbol: "📸", label: "Replies and leads", intro: "Replies and leads.", groups: [{ title: "", jobs: ["ig", "ig_leads", "auto_replies"] }] },
  { id: "hiring", symbol: "🧑‍💼", label: "Hiring", intro: "Hiring. Tap one.", groups: [{ title: "", jobs: ["hire", "hire_new", "hire_digest"] }] },
  { id: "meetings_m", symbol: "🎙", label: "Meetings", intro: "Meetings.", groups: [{ title: "", jobs: ["meetings", "notes_how", "recording"] }] },
  { id: "platforms_m", symbol: "🔔", label: "Platforms", intro: "Each platform's settings.", groups: [{ title: "", jobs: ["plat1_m", "plat2_m", "p_all"] }] },
  { id: "plat1_m", symbol: "🔔", label: "FB, Insta, WhatsApp", intro: "Which one?", groups: [{ title: "", jobs: ["p_fb", "p_ig", "p_wa"] }] },
  { id: "plat2_m", symbol: "🔔", label: "YouTube, TikTok, more", intro: "Threads, YouTube or TikTok?", groups: [{ title: "", jobs: ["p_th", "p_yt", "p_tt"] }] },
  { id: "settings", symbol: "⚙", label: "Settings", intro: "Settings. Tap one.", groups: [{ title: "", jobs: ["laptop", "memory_m", "learning_m"] }] },
  { id: "laptop", symbol: "💻", label: "Laptop", intro: "Your laptop.", groups: [{ title: "", jobs: ["status", "usage", "laptopset_m"] }] },
  { id: "laptopset_m", symbol: "💻", label: "More laptop", intro: "Engines, alerts and starting again.", groups: [{ title: "", jobs: ["engines", "alerts", "resume"] }] },
  { id: "memory_m", symbol: "🧠", label: "Memory", intro: "What I remember.", groups: [{ title: "", jobs: ["knows_m", "remember", "notes_m"] }] },
  { id: "knows_m", symbol: "🧠", label: "What you know", intro: "What I keep about you.", groups: [{ title: "", jobs: ["memory", "ventures", "forget"] }] },
  { id: "notes_m", symbol: "🔎", label: "Search my notes", intro: "Search and tidy your notes.", groups: [{ title: "", jobs: ["find", "tidy"] }] },
  { id: "learning_m", symbol: "📈", label: "Learning", intro: "What I'm learning.", groups: [{ title: "", jobs: ["learned_m", "teach_m", "fix_m"] }] },
  { id: "learned_m", symbol: "📈", label: "What I learned", intro: "Lessons so far.", groups: [{ title: "", jobs: ["learn", "learn_undo", "syllabus"] }] },
  { id: "teach_m", symbol: "📈", label: "Teach now", intro: "Lessons and tests.", groups: [{ title: "", jobs: ["teach", "eval"] }] },
  { id: "fix_m", symbol: "👍", label: "Correct me", intro: "Rate my last answer.", groups: [{ title: "", jobs: ["good", "bad", "fix"] }] },
];
/** Kept for older code paths: the menus with jobs in them. */
export const AREAS_HOME: Area[] = MENUS;
/** The most choices any screen may show (Back is not a choice). */
export const MAX_CHOICES = 3;

/** After a file arrives with no caption: what to do with it, as buttons. */
export const AFTER_FILE: Record<"photo" | "document", Array<[label: string, caption: string]>> = {
  // the first two show, then More… for the rest (at most 3 choices on a screen)
  photo: [["What is this?", ""], ["Read a floor plan", "floor plan"], ["Khatian", "khatian"], ["RAJUK report", "dap"]],
  document: [["Sum it up", ""], ["Pull out the numbers", "List every number in this file with what it is."], ["Khatian", "khatian"], ["RAJUK report", "dap"]],
};

export const HOME_ROWS: string[][] = [["day", "property", "mra"]];
export const BACK = "‹ Back";
export const HOME = "⌂ Home";
export const OTHER = "Type or say it";
export const MORE = "More…";
