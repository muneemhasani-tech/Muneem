// The cloud's safety layer (research-safe-dayplan §1f, §1g):
// - One global stop. /stop (from Telegram, or relayed by the laptop through /edge/ctl) sets one flag; the
//   every-minute cron checks it FIRST and every outbound path checks it again (publishing and replies through
//   outboundPaused in instagram.ts). /resume clears it. The post queue's own pause (/queue pause) still works on its
//   own; a global stop covers it too.
// - Per-job switches: kv rows job_off:<name> = "1" (a missing row means on). /job off <name>, /job on <name>,
//   /cloudjobs shows them.
// - The message limiter for messages automatic jobs send the owner: at most 3 planned digests a day, 1 alert per job
//   per day and 4 alerts a day; nothing 23:00-08:00 (held, sent from 08:00). Messages over a limit are folded into
//   the next digest. His own replies, his reminders and the results of jobs he started are never limited.
// The kv table is the D1 one every other module uses.

export type Raw = (text: string, markup?: unknown) => Promise<boolean>;

const get = async (DB: D1Database, k: string) => (await DB.prepare("SELECT v FROM kv WHERE k = ?").bind(k).first<{ v: string }>())?.v ?? null;
const put = (DB: D1Database, k: string, v: string) => DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(k, v).run();
const del = (DB: D1Database, k: string) => DB.prepare("DELETE FROM kv WHERE k = ?").bind(k).run();

// ---------- the global stop ----------

/** The flag itself: the ms it was set, "" when running (the key the cloud's /stop has always used). */
export const STOP_KEY = "paused";
/** When the last /stop or /resume was given, and by whom: an older command never overrides a newer one. */
const STOP_AT = "stop_cmd_at";
const STOP_BY = "stop_by";

export type StopBy = "telegram" | "laptop";
export interface StopState {
  stopped: boolean;
  /** when the newest /stop or /resume was given (ms), 0 if never */
  at: number;
  by: StopBy | "";
}

export async function isStopped(DB: D1Database): Promise<boolean> {
  return !!(await get(DB, STOP_KEY));
}
export async function stopState(DB: D1Database): Promise<StopState> {
  const by = (await get(DB, STOP_BY)) ?? "";
  return { stopped: await isStopped(DB), at: Number((await get(DB, STOP_AT)) ?? 0) || 0, by: by === "telegram" || by === "laptop" ? by : "" };
}

/** Applies a /stop or /resume given at `at` (ms). An older command than the newest one seen changes nothing, so a
 *  /stop the laptop relays late can't undo a /resume he sent after it. Returns the state after, and whether it
 *  changed. */
export async function setStop(DB: D1Database, on: boolean, at: number, by: StopBy, nowMs: number): Promise<{ state: StopState; changed: boolean; stale: boolean }> {
  const before = await stopState(DB);
  if (at < before.at) return { state: before, changed: false, stale: true };
  if (on && !before.stopped) await put(DB, STOP_KEY, String(nowMs));
  if (!on && before.stopped) await put(DB, STOP_KEY, "");
  await put(DB, STOP_AT, String(at));
  await put(DB, STOP_BY, by);
  return { state: await stopState(DB), changed: before.stopped !== on, stale: false };
}

/** "/stop" or "/resume" (typed, from the bottom menu or the button), else null. */
export function stopCommandOf(text: string): "stop" | "resume" | null {
  const m = (text ?? "").trim().match(/^\/(stop|resume)(?:@\S+)?$/i);
  return m ? (m[1].toLowerCase() as "stop" | "resume") : null;
}

// ---------- per-job switches ----------

/** Every automatic cloud job, by the name /job uses. */
export const JOBS = {
  brief: "Morning brief",
  reminders: "Reminders",
  alerts: "Laptop-off alerts",
  learning: "Nightly learning",
  work: "Cloud work jobs",
  hiring: "Hiring scoring and digest",
  replies: "Instagram, Facebook and WhatsApp replies",
  posting: "Post queue (publishing)",
  rajuk: "RAJUK land list",
} as const;
export type JobName = keyof typeof JOBS;
export const JOB_NAMES = Object.keys(JOBS) as JobName[];
const JOB_ALIAS: Record<string, JobName> = {
  brief: "brief", morning: "brief",
  reminders: "reminders", reminder: "reminders",
  alerts: "alerts", alert: "alerts", laptop: "alerts",
  learning: "learning", learn: "learning", lessons: "learning",
  work: "work", jobs: "work",
  hiring: "hiring", hire: "hiring",
  replies: "replies", instagram: "replies", ig: "replies", facebook: "replies", fb: "replies", whatsapp: "replies", wa: "replies",
  posting: "posting", posts: "posting", queue: "posting", publishing: "posting",
  rajuk: "rajuk", land: "rajuk",
};
export const jobOf = (word: string): JobName | null => JOB_ALIAS[(word ?? "").trim().toLowerCase()] ?? null;
const jobKey = (j: JobName) => `job_off:${j}`;

/** Jobs that are off until he switches them on (30 Dec: no hiring for now). */
export const OFF_BY_DEFAULT: ReadonlySet<JobName> = new Set<JobName>(["hiring"]);

/** Stored "1" is off and "0" is on; with nothing stored the job's default holds. */
export async function jobOn(DB: D1Database, j: JobName): Promise<boolean> {
  const v = await get(DB, jobKey(j));
  return v === null ? !OFF_BY_DEFAULT.has(j) : v !== "1";
}
export async function setJob(DB: D1Database, j: JobName, on: boolean) {
  if (on && !OFF_BY_DEFAULT.has(j)) await del(DB, jobKey(j));
  else await put(DB, jobKey(j), on ? "0" : "1");
}
export async function jobsOff(DB: D1Database): Promise<JobName[]> {
  const out: JobName[] = [];
  for (const j of JOB_NAMES) if (!(await jobOn(DB, j))) out.push(j);
  return out;
}

// ---------- the message limiter ----------

export type MsgClass = "digest" | "alert" | "inbox";
export const LIMITS = { digests: 3, alerts: 4, quietFrom: 23, quietTo: 8, foldLines: 5 };

export interface GovDeps {
  DB: D1Database;
  now(): number;
  /** minutes east of UTC (Dhaka 360) */
  off: number;
  raw: Raw;
  /** GOVERNOR=pass: the old direct sends (the stop and the job switches still hold) */
  pass?: boolean;
}

const ready = new WeakSet<object>();
async function govSchema(DB: D1Database) {
  if (ready.has(DB)) return;
  await DB.prepare("CREATE TABLE IF NOT EXISTS gov_outbox (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, cls TEXT NOT NULL, job TEXT NOT NULL, text TEXT NOT NULL, markup TEXT, state TEXT NOT NULL)").run();
  ready.add(DB);
}

const localHour = (t: number, off: number) => new Date(t + off * 60_000).getUTCHours();
const dayKey = (t: number, off: number) => new Date(t + off * 60_000).toISOString().slice(0, 10);
export const isQuiet = (t: number, off: number) => {
  const h = localHour(t, off);
  return h >= LIMITS.quietFrom || h < LIMITS.quietTo;
};

/** Takes one of `max` slots for the day, atomically; false when they are all used. */
async function takeSlot(DB: D1Database, k: string, max: number): Promise<boolean> {
  const r = await DB.prepare("INSERT INTO kv (k, v) VALUES (?, '1') ON CONFLICT(k) DO UPDATE SET v = CAST(CAST(kv.v AS INTEGER) + 1 AS TEXT) WHERE CAST(kv.v AS INTEGER) < ? RETURNING v").bind(k, max).first();
  return !!r;
}
async function giveSlot(DB: D1Database, k: string) {
  await DB.prepare("UPDATE kv SET v = CAST(MAX(0, CAST(v AS INTEGER) - 1) AS TEXT) WHERE k = ?").bind(k).run();
}
/** Claims a key once (true the first time). */
async function claim(DB: D1Database, k: string): Promise<boolean> {
  return !!(await DB.prepare("INSERT INTO kv (k, v) VALUES (?, '1') ON CONFLICT(k) DO NOTHING RETURNING k").bind(k).first());
}

async function park(g: GovDeps, cls: MsgClass, job: string, text: string, markup: unknown, state: "held" | "folded") {
  await govSchema(g.DB);
  await g.DB.prepare("INSERT INTO gov_outbox (at, cls, job, text, markup, state) VALUES (?, ?, ?, ?, ?, ?)").bind(g.now(), cls, job, text, markup === undefined ? null : JSON.stringify(markup), state).run();
}

/** Lines for messages that were over a limit, added under the next digest; `upTo` is the last row used (deleted once
 *  the digest went out). */
async function foldedLines(g: GovDeps): Promise<{ text: string; upTo: number }> {
  await govSchema(g.DB);
  const rows = (await g.DB.prepare("SELECT id, text FROM gov_outbox WHERE state = 'folded' ORDER BY id").all<{ id: number; text: string }>()).results;
  if (!rows.length) return { text: "", upTo: 0 };
  const first = (t: string) => {
    const l = t.split("\n").find((x) => x.trim()) ?? "";
    return l.length > 100 ? `${l.slice(0, 99)}…` : l;
  };
  const shown = rows.slice(0, LIMITS.foldLines).map((r) => `• ${first(r.text)}`);
  const more = rows.length > LIMITS.foldLines ? [`• and ${rows.length - LIMITS.foldLines} more`] : [];
  return { text: `\n\nAlso, held back earlier:\n${[...shown, ...more].join("\n")}`, upTo: rows[rows.length - 1].id };
}

/** Sends a message an automatic job made, within the limits. true means it is handled (sent, held for 08:00, or
 *  folded into the next digest), so the job never sends it again; false only when Telegram refused it. */
export async function governedSend(g: GovDeps, cls: MsgClass, job: JobName, text: string, markup?: unknown): Promise<boolean> {
  if (await isStopped(g.DB)) {
    // only a webhook (an inbound message, a finished video) gets here while stopped: kept, sent after /resume
    await park(g, cls, job, text, markup, "held");
    return true;
  }
  // a job switched off sends nothing (its cron tick doesn't run either); inbox messages answer something that came
  // in (a comment, a failed WhatsApp reply, a finished video) and are never dropped
  if (cls !== "inbox" && !(await jobOn(g.DB, job))) {
    console.log("job switched off: not sent", job);
    return true;
  }
  if (g.pass) return g.raw(text, markup);
  const t = g.now();
  if (isQuiet(t, g.off)) {
    await park(g, cls, job, text, markup, "held");
    return true;
  }
  if (cls === "inbox") return g.raw(text, markup);
  const day = dayKey(t, g.off);
  if (cls === "digest") {
    // one digest may be several messages (the hiring digest is a header and a card each): the job's first message
    // today takes a slot, the rest of that job's messages today ride on it
    const mine = `gov:${day}:digest:${job}`;
    if (await get(g.DB, mine)) return g.raw(text, markup);
    if (!(await takeSlot(g.DB, `gov:${day}:digests`, LIMITS.digests))) {
      await park(g, cls, job, text, markup, "folded");
      return true;
    }
    await put(g.DB, mine, "1");
    const extra = await foldedLines(g);
    const ok = await g.raw(`${text}${extra.text}`, markup);
    if (ok && extra.upTo) await g.DB.prepare("DELETE FROM gov_outbox WHERE state = 'folded' AND id <= ?").bind(extra.upTo).run();
    if (!ok) {
      await del(g.DB, mine);
      await giveSlot(g.DB, `gov:${day}:digests`);
    }
    return ok;
  }
  // alert: one per job a day, four a day in all
  const mine = `gov:${day}:alert:${job}`;
  if (!(await claim(g.DB, mine))) {
    await park(g, cls, job, text, markup, "folded");
    return true;
  }
  if (!(await takeSlot(g.DB, `gov:${day}:alerts`, LIMITS.alerts))) {
    await park(g, cls, job, text, markup, "folded");
    return true;
  }
  const ok = await g.raw(text, markup);
  if (!ok) {
    await del(g.DB, mine);
    await giveSlot(g.DB, `gov:${day}:alerts`);
  }
  return ok;
}

/** From 08:00: messages held overnight go out, oldest first, through the same limits. Called every minute. */
export async function flushHeld(g: GovDeps, max = 10): Promise<number> {
  if (isQuiet(g.now(), g.off) || (await isStopped(g.DB))) return 0;
  await govSchema(g.DB);
  const rows = (await g.DB.prepare("SELECT * FROM gov_outbox WHERE state = 'held' ORDER BY id LIMIT ?").bind(max).all<any>()).results;
  let n = 0;
  for (const r of rows) {
    const took = await g.DB.prepare("UPDATE gov_outbox SET state = 'sending' WHERE id = ? AND state = 'held' RETURNING id").bind(r.id).first();
    if (!took) continue;
    const job = (jobOf(r.job) ?? "alerts") as JobName;
    const ok = await governedSend(g, r.cls as MsgClass, job, r.text, r.markup ? JSON.parse(r.markup) : undefined);
    if (ok) {
      await g.DB.prepare("DELETE FROM gov_outbox WHERE id = ?").bind(r.id).run();
      n++;
    } else await g.DB.prepare("UPDATE gov_outbox SET state = 'held' WHERE id = ?").bind(r.id).run();
  }
  // a send cut off mid-way goes back to waiting; folded lines older than 3 days are of no use any more
  await g.DB.prepare("UPDATE gov_outbox SET state = 'held' WHERE state = 'sending' AND at < ?").bind(g.now() - 10 * 60_000).run();
  await g.DB.prepare("DELETE FROM gov_outbox WHERE state = 'folded' AND at < ?").bind(g.now() - 3 * 86_400_000).run();
  return n;
}

/** Today's counts, for /cloudjobs. */
export async function govToday(g: Pick<GovDeps, "DB" | "now" | "off">): Promise<{ digests: number; alerts: number; held: number; folded: number }> {
  await govSchema(g.DB);
  const day = dayKey(g.now(), g.off);
  const n = async (k: string) => Number((await get(g.DB, k)) ?? 0) || 0;
  const c = async (state: string) => Number((await g.DB.prepare("SELECT COUNT(*) AS n FROM gov_outbox WHERE state = ?").bind(state).first<{ n: number }>())?.n ?? 0);
  return { digests: await n(`gov:${day}:digests`), alerts: await n(`gov:${day}:alerts`), held: await c("held"), folded: await c("folded") };
}

/** Old counters go (they are per day). */
export async function govHousekeeping(DB: D1Database, nowMs: number, off: number) {
  const keep = new Set([dayKey(nowMs, off), dayKey(nowMs - 86_400_000, off)]);
  const rows = (await DB.prepare("SELECT k FROM kv WHERE k LIKE 'gov:%'").all<{ k: string }>()).results;
  for (const r of rows) if (!keep.has(r.k.slice(4, 14))) await del(DB, r.k);
}

// ---------- /cloudjobs and /job ----------

export async function jobsText(g: Pick<GovDeps, "DB" | "now" | "off">, pass = false): Promise<string> {
  const st = await stopState(g.DB);
  const lines = ["☁️ Cloud jobs (they run by themselves):"];
  for (const j of JOB_NAMES) lines.push(`${(await jobOn(g.DB, j)) ? "✅" : "⏸"} ${JOBS[j]} (${j})`);
  if (st.stopped) lines.unshift("⏹ Everything is stopped. Nothing runs or goes out until you tap Start again.", "");
  const c = await govToday(g);
  lines.push("", `Messages from these jobs today: ${c.digests} of ${LIMITS.digests} planned, ${c.alerts} of ${LIMITS.alerts} alerts.${c.held ? ` ${c.held} waiting for 8 AM.` : ""}${c.folded ? ` ${c.folded} held back for the next digest.` : ""}`);
  if (pass) lines.push("The message limit is off (GOVERNOR=pass).");
  lines.push("", "To switch one off: /job off brief. To switch it back on: /job on brief.");
  return lines.join("\n");
}

/** /job on <name>, /job off <name>. */
export async function jobCommand(g: Pick<GovDeps, "DB" | "now" | "off">, arg: string): Promise<string> {
  const parts = (arg ?? "").trim().split(/\s+/).filter(Boolean);
  const i = parts.findIndex((p) => /^(on|off)$/i.test(p));
  if (parts.length !== 2 || i < 0) return jobsText(g);
  const onOff = parts[i].toLowerCase();
  const word = parts[1 - i];
  const j = jobOf(word);
  if (!j) return `I don't know a cloud job called "${word.slice(0, 30)}". They are: ${JOB_NAMES.join(", ")}.`;
  await setJob(g.DB, j, onOff === "on");
  return onOff === "on" ? `▶️ ${JOBS[j]} is on again.` : `⏸ ${JOBS[j]} is off. It stays off until you send /job on ${j}.`;
}
