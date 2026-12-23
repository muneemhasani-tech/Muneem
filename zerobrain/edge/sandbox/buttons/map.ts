// SANDBOX ONLY, not wired into the bot. The plan for "everything by tapping": every ZeroBrain job as buttons.
//
// How it works for him:
// - The bottom keyboard (always there) has 9 areas. Tapping one shows that area's jobs as buttons under the reply.
// - A job either runs at once, or asks its questions as buttons (chips) one at a time: what kind, how much, when.
//   Each chip list ends with "Other" for the rare value that isn't there; that one asks him to type or say it.
// - Every answer ends with buttons for the next likely job, plus Back and Home. He never has to type a command.
// - Typing or speaking still works exactly as before: the buttons sit on top of the same commands, they never
//   replace the understanding of loose messages. When a typed message is unclear, he gets "Did you mean" buttons.
// - After he sends a photo, a file or a voice note with no caption, ZeroBrain asks what to do with it, as buttons.
//
// Every leaf ends in one command the bot already understands (cloud or laptop), so building this adds buttons,
// not new skills. The checks in buttons.test.ts prove each job is reachable in 3 taps or fewer.

export type Where = "cloud" | "laptop" | "mac";

/** One question in a job, answered by tapping a chip. `say` fills the answer into the command. */
export interface Step {
  key: string;
  ask: string;
  chips: Array<[label: string, value: string]>;
  /** true: the last chip is "Other", which asks him to type or say the value */
  other?: boolean;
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

export const JOBS: Job[] = [
  // ---- my day
  { id: "today", label: "Today", does: "Today's meetings and reminders", where: "cloud", command: "/today", next: ["tomorrow", "remind_new"] },
  { id: "tomorrow", label: "Tomorrow", does: "Tomorrow's meetings", where: "cloud", command: "/tomorrow", next: ["week", "remind_new"] },
  { id: "week", label: "This week", does: "The next 7 days", where: "cloud", command: "/week", next: ["today"] },
  { id: "reminders", label: "My reminders", does: "Every reminder, each with a Delete button", where: "cloud", command: "/reminders", next: ["remind_new"] },
  {
    id: "remind_new", label: "New reminder", does: "Pick when, then what", where: "cloud", command: "/remind {when} {what}", next: ["reminders"],
    steps: [
      { key: "when", ask: "When?", chips: WHEN, other: true },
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
      { key: "price", ask: "Deed value?", chips: PRICES, other: true },
    ],
  },
  {
    id: "emi", label: "Loan payment", does: "Monthly payment for a home loan", where: "cloud", command: "/emi {price} {rate} {years} down 20%", next: ["invest", "cost"],
    steps: [
      { key: "price", ask: "Price?", chips: PRICES, other: true },
      { key: "rate", ask: "Bank rate?", chips: [["9%", "9%"], ["10%", "10%"], ["11%", "11%"], ["12%", "12%"]], other: true },
      { key: "years", ask: "For how long?", chips: [["10 years", "10y"], ["15 years", "15y"], ["20 years", "20y"], ["25 years", "25y"]] },
    ],
  },
  { id: "invest", label: "Rent or buy", does: "Which costs less over 10 years", where: "cloud", command: "/invest {price} rent {rent}", next: ["emi", "yield"], steps: [{ key: "price", ask: "Price?", chips: PRICES, other: true }, { key: "rent", ask: "Monthly rent for the same home?", chips: RENTS, other: true }] },
  { id: "yield", label: "Rental income", does: "What a flat earns a year, after costs", where: "cloud", command: "/yield {price} {rent}", next: ["invest"], steps: [{ key: "price", ask: "Price?", chips: PRICES, other: true }, { key: "rent", ask: "Monthly rent?", chips: RENTS, other: true }] },
  { id: "rate", label: "Price per sqft", does: "Price per sqft against the area", where: "cloud", command: "/rate {price} {size} {area}", next: ["cost"], steps: [{ key: "area", ask: "Which area?", chips: AREAS, other: true }, { key: "size", ask: "Size?", chips: SIZES, other: true }, { key: "price", ask: "Price?", chips: PRICES, other: true }] },
  { id: "units", label: "Katha to sqft", does: "Convert land units", where: "cloud", command: "/units {v}", steps: [{ key: "v", ask: "How much?", chips: [["1 katha", "1 katha"], ["3 katha", "3 katha"], ["5 katha", "5 katha"], ["10 decimal", "10 decimal"], ["1 bigha", "1 bigha"]], other: true }] },
  { id: "fee", label: "MRA fee", does: "MRA's fee for a deal", where: "cloud", command: "/fee {price}", steps: [{ key: "price", ask: "Deal value?", chips: PRICES, other: true }] },
  { id: "docs", label: "Papers needed", does: "The papers to ask the seller for", where: "cloud", command: "/docs {kind}", steps: [{ key: "kind", ask: "For a:", chips: [["Land", "land"], ["Flat", "flat"], ["Building", "building"]] }], next: ["landcheck"] },
  { id: "landcheck", label: "Check land records", does: "Free steps on DLRMS and RAJUK, with a warning if RAJUK took land in the mouza", where: "cloud", command: "/landcheck mouza {mouza}", steps: [{ key: "mouza", ask: "Which mouza?", chips: [["Badda", "Badda"], ["Purbachal", "Purbachal"], ["Mohakhali", "Mohakhali"], ["Uttara", "Uttara"]], other: true }], next: ["plot"] },
  { id: "plot", label: "Plot report", does: "The khatian and RAJUK report checked against each other", where: "cloud", command: "/plot mouza {mouza} dag {dag}", steps: [{ key: "mouza", ask: "Which mouza? (plots you sent papers for come first)", chips: [], other: true }, { key: "dag", ask: "Which dag?", chips: [], other: true }] },
  { id: "listing", label: "Write a listing", does: "A ready-to-post listing", where: "cloud", command: "/listing {beds} bed flat, {area}, {size}, {price}", next: ["post_new"], steps: [{ key: "beds", ask: "How many bedrooms?", chips: [["2", "2"], ["3", "3"], ["4", "4"]] }, { key: "area", ask: "Area?", chips: AREAS, other: true }, { key: "size", ask: "Size?", chips: SIZES, other: true }, { key: "price", ask: "Price?", chips: PRICES, other: true }] },
  { id: "visits", label: "Plan site visits", does: "The shortest order to visit places", where: "cloud", command: "/visits {places}", steps: [{ key: "places", ask: "Which places? Tap the saved ones, or type them", chips: [], other: true }] },
  { id: "place", label: "Nearby places", does: "Schools, hospitals and markets near an area", where: "cloud", command: "/place {area}", steps: [{ key: "area", ask: "Which area?", chips: AREAS, other: true }] },
  { id: "pins", label: "Saved places", does: "Places you saved, on a map", where: "cloud", command: "/pins" },
  { id: "tour", label: "3D tours", does: "3D tours made from floor plans", where: "cloud", command: "/tour" },

  // ---- jobs
  { id: "work_new", label: "New job", does: "Tell me a job; I plan it and do it step by step", where: "cloud", command: "/work {what}", steps: [{ key: "what", ask: "What should I do?", chips: [["Plan next week's visits", "plan next week's site visits"], ["Follow up quiet buyers", "draft follow ups for buyers who went quiet"], ["Weekly market report", "write this week's Dhaka market report"]], other: true }], next: ["work_list"] },
  { id: "work_list", label: "My jobs", does: "Jobs running and done", where: "cloud", command: "/work" },
  { id: "code", label: "Ask Claude Code", does: "A coding job on the laptop", where: "laptop", command: "/code {what}", steps: [{ key: "what", ask: "What should Claude Code do?", chips: [], other: true }] },
  { id: "tasks", label: "Recent tasks", does: "What the laptop did lately", where: "laptop", command: "/tasks" },
  { id: "jobs", label: "Schedules", does: "Things that run by themselves", where: "laptop", command: "/jobs" },
  { id: "skills", label: "Skills", does: "Ready-made routines; tap one to run it", where: "laptop", command: "/skills" },
  { id: "stop", label: "Stop everything", does: "Pause all work now", where: "laptop", command: "/stop", next: ["resume"] },
  { id: "resume", label: "Start again", does: "Carry on after a stop", where: "laptop", command: "/resume" },

  // ---- social
  { id: "ig", label: "Instagram replies", does: "Auto-replies, leads and drafts", where: "cloud", command: "/ig", next: ["ig_leads"] },
  { id: "ig_leads", label: "Instagram leads", does: "People who asked about a property", where: "cloud", command: "/ig leads" },
  { id: "queue", label: "Post queue", does: "Posts waiting to go out", where: "cloud", command: "/queue" },
  { id: "post_new", label: "Schedule a post", does: "Send a photo, then pick where and when", where: "cloud", command: "/schedule {when} {where}", steps: [{ key: "where", ask: "Where?", chips: [["Instagram", "ig"], ["Facebook", "fb"], ["LinkedIn", "li"], ["All", "all"]] }, { key: "when", ask: "When?", chips: [["Now", "now"], ["Today 8 PM", "today 20:00"], ["Tomorrow 10 AM", "tomorrow 10:00"]], other: true }] },
  { id: "posts", label: "Post ideas", does: "Post drafts in your voice", where: "cloud", command: "write 3 posts" },
  { id: "edit", label: "Video edits", does: "Premiere edits on the Mac", where: "mac", command: "/edit" },

  // ---- hiring
  { id: "hire", label: "Hiring", does: "Open roles, applicants and links", where: "cloud", command: "/hire", next: ["hire_digest"] },
  { id: "hire_new", label: "Open a role", does: "A role with a public apply link", where: "cloud", command: "/hire new {title}", steps: [{ key: "title", ask: "Which role?", chips: [["Sales agent", "Sales agent"], ["Video editor", "Video editor"], ["Office assistant", "Office assistant"]], other: true }] },
  { id: "hire_digest", label: "New applicants", does: "Today's applicants, best first", where: "cloud", command: "/hire digest" },

  // ---- memory
  { id: "find", label: "Search my notes", does: "Find anything from chats and notes", where: "cloud", command: "/find {q}", steps: [{ key: "q", ask: "Look for:", chips: [], other: true }] },
  { id: "memory", label: "What you know about me", does: "Facts I keep", where: "laptop", command: "/memory" },
  { id: "remember", label: "Remember this", does: "Save a fact", where: "laptop", command: "/remember {fact}", steps: [{ key: "fact", ask: "What should I remember?", chips: [], other: true }] },
  { id: "forget", label: "Forget something", does: "Tap a fact to delete it", where: "laptop", command: "/forget {name}", steps: [{ key: "name", ask: "Which one? (your saved facts show as buttons)", chips: [], other: true }] },
  { id: "ventures", label: "My ventures", does: "What I know about each venture", where: "laptop", command: "/ventures" },
  { id: "tidy", label: "Tidy my notes", does: "Merge repeated facts", where: "laptop", command: "/tidy" },
  { id: "learn", label: "What I learned", does: "Lessons from your ratings", where: "cloud", command: "/learn", next: ["learn_undo"] },
  { id: "learn_undo", label: "Undo last lesson", does: "Take back the last lesson", where: "cloud", command: "/learn undo" },
  { id: "eval", label: "Test questions", does: "Questions I must keep getting right", where: "cloud", command: "/eval" },
  { id: "good", label: "Good answer", does: "Rate my last answer up", where: "cloud", command: "/good" },
  { id: "bad", label: "Wrong answer", does: "Rate it down and tell me the right one", where: "cloud", command: "/bad", next: ["fix"] },
  { id: "fix", label: "Correct me", does: "Tell me the right answer", where: "cloud", command: "/fix {right}", steps: [{ key: "right", ask: "What is right?", chips: [], other: true }] },

  // ---- meetings
  { id: "meetings", label: "Recent meetings", does: "Notes from recent meetings", where: "laptop", command: "/meetings" },
  { id: "notes_how", label: "Notes from a recording", does: "Send a recording; I tap out notes", where: "cloud", command: "/notes" },
  { id: "recording", label: "Recording notice", does: "What to say before you record, in English and Bangla", where: "laptop", command: "/recording" },

  // ---- laptop
  { id: "status", label: "Is my laptop on?", does: "Laptop and queue", where: "cloud", command: "/status" },
  { id: "usage", label: "Usage", does: "AI use and budget today", where: "laptop", command: "/usage" },
  { id: "engines", label: "AI engines", does: "Each free AI engine today", where: "cloud", command: "/engines" },
  { id: "alerts", label: "Laptop alerts", does: "Tell me when the laptop goes off", where: "cloud", command: "/alerts {v}", steps: [{ key: "v", ask: "Alerts:", chips: [["On", "on"], ["Off", "off"]] }] },
  { id: "teach", label: "Teach now", does: "Claude Code teaches me tonight's lesson now", where: "cloud", command: "/teach" },
  { id: "syllabus", label: "What I'm learning", does: "Each lesson and its score", where: "laptop", command: "/syllabus" },
];

export const AREAS_HOME: Area[] = [
  { id: "day", symbol: "📅", label: "My day", intro: "Your day. Tap one.", groups: [{ title: "Calendar", jobs: ["today", "tomorrow", "week"] }, { title: "Reminders", jobs: ["reminders", "remind_new"] }, { title: "Brief", jobs: ["brief_now", "brief_onoff", "calendar"] }] },
  { id: "property", symbol: "🏠", label: "Property", intro: "Property. Tap one.", groups: [{ title: "Money", jobs: ["cost", "emi", "invest", "yield", "rate", "fee"] }, { title: "Land", jobs: ["landcheck", "plot", "docs", "units"] }, { title: "Selling", jobs: ["listing", "visits", "place", "pins", "tour"] }] },
  { id: "jobs", symbol: "🛠", label: "Jobs", intro: "Jobs I do for you. Tap one.", groups: [{ title: "Jobs", jobs: ["work_new", "work_list", "code"] }, { title: "Laptop work", jobs: ["tasks", "jobs", "skills", "stop", "resume"] }] },
  { id: "social", symbol: "📣", label: "Social", intro: "Social media. Tap one.", groups: [{ title: "Posts", jobs: ["post_new", "queue", "posts"] }, { title: "Instagram", jobs: ["ig", "ig_leads"] }, { title: "Video", jobs: ["edit"] }] },
  { id: "hiring", symbol: "🧑‍💼", label: "Hiring", intro: "Hiring. Tap one.", groups: [{ title: "Hiring", jobs: ["hire", "hire_new", "hire_digest"] }] },
  { id: "memory", symbol: "🧠", label: "Memory", intro: "What I remember. Tap one.", groups: [{ title: "Notes", jobs: ["find", "memory", "remember", "forget", "ventures", "tidy"] }, { title: "Learning", jobs: ["good", "bad", "fix", "learn", "learn_undo", "eval"] }] },
  { id: "meetings", symbol: "🎙", label: "Meetings", intro: "Meetings. Tap one.", groups: [{ title: "Meetings", jobs: ["meetings", "notes_how", "recording"] }] },
  { id: "laptop", symbol: "💻", label: "Laptop", intro: "Your laptop. Tap one.", groups: [{ title: "Laptop", jobs: ["status", "usage", "engines", "alerts"] }, { title: "Teaching", jobs: ["teach", "syllabus"] }] },
];

/** After a file arrives with no caption: what to do with it, as buttons. */
export const AFTER_FILE: Record<"photo" | "document" | "voice", Array<[label: string, caption: string]>> = {
  photo: [["What is this?", ""], ["Floor plan to 3D", "floor plan"], ["Khatian", "khatian"], ["RAJUK report", "dap"], ["Schedule as a post", "/schedule"]],
  document: [["Sum it up", "summary"], ["Khatian", "khatian"], ["RAJUK report", "dap"], ["Pull out the numbers", "list every number with what it is"]],
  voice: [["Do what I said", ""], ["Make meeting notes", "notes"], ["Remind me of it", "/remind"]],
};

export const HOME_ROWS: string[][] = [["day", "property", "jobs"], ["social", "hiring", "memory"], ["meetings", "laptop", "everything"]];
export const BACK = "‹ Back";
export const HOME = "⌂ Home";
export const OTHER = "Other…";
