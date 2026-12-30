// The cron budget (audit finding 9). Every cron job shares ONE scheduled() invocation a minute, and the Worker is on
// Cloudflare's free plan. Limits per invocation, read 31 Dec 2026:
//   - 50 external subrequests (fetch)                       https://developers.cloudflare.com/workers/platform/limits/#subrequests
//   - 1,000 subrequests to Cloudflare services (D1, KV, AI)  same page
//   - D1 "Queries per Worker invocation": 1,000 on Free; a db.batch() counts as ONE query
//                                                            https://developers.cloudflare.com/d1/platform/limits/
//   - 10 ms CPU (not measured here: node is not the Workers runtime)
// The test D1 (d1.ts) has no limits, so this file counts instead.
//
// THE GATES (31 Dec 2026): 900 D1 queries and 45 fetches per minute, each 90% of Cloudflare's hard limit, so a
// minute always keeps a tenth spare for what this file cannot see (a Telegram text split in two, an AI engine
// retried, a slow answer). The first version gated 40 D1 queries and 40 fetches. 40 D1 queries could never pass:
// the idle minute alone is about 130 (single-key kv reads, the engine-choice queries), and the real limit is 1,000,
// so only that number was changed, to 900. The fetch gate was moved from 40 to 45 (90% of 50) with it; no other
// limit in the Worker was raised.
//
// THE MINUTES. One busy minute, laptop off: two messages waiting for the cloud, three reminders due (one a repeating
// /every cloud job), a cloud job running, two approved posts due on Facebook and Instagram, Instagram, Facebook and
// WhatsApp replies on with new comments, DMs and WhatsApp messages, one job application to score, the chiefs' news
// radar on its weekly round. Hiring and the radar are off by default; the owner may switch them on, so they are on
// here (the costlier case), with PRIVATE_ENGINES naming Workers AI so the application is really scored. The last
// scenario repeats the worst case with the shipped defaults. The RAJUK list is read monthly, so it is fresh. Every
// outside service answers 200, so no job backs off and looks cheap. Each scenario then runs the same load again a
// minute later (no daily job), a minute with nothing new (the backlog drains) and an idle minute (T+15).
// The daily jobs, at their live hours (wrangler.live.toml): learning 03:00, brief and hiring digest 09:00, lead
// digest 20:00, and at 08:00 what the quiet hours held goes out (12 held messages here). The worst case moves every
// daily job to 08:00, so all of them fall in the busy minute at once.
//
// Measured 31 Dec 2026 (fetches; D1 queries in brackets).            T (busy)   T+1 (again)  T+2 (drain)  T+15 (idle)
//   before (ee75383 + this harness):
//     08:00 every daily job at once (worst case)                     54 (613)    36 (384)     29 (270)      7 (138)
//     03:00 nightly learning                                          36 (584)    27 (388)     20 (274)      7 (133)
//     08:00 the night's held messages go out                          54 (477)    39 (391)     29 (268)      7 (136)
//     09:00 morning brief and hiring digest                           47 (475)    36 (382)     29 (268)      7 (136)
//     20:00 lead digest                                               45 (454)    36 (383)     29 (269)      7 (137)
//     08:00 worst case, shipped defaults (hiring off, radar off)      51 (573)    35 (361)     28 (264)      6 (132)
//   Worst-case busy minute by job: socialJob 36 fetches (igTick 15 Graph + 14 Telegram cards, schedTick 7),
//   sweep 9, learnJob 5, hiringJob 2, workJob 1, chiefJob 1. The Graph Budget (Instagram 12 + Facebook 10 +
//   WhatsApp 6) counted only Graph calls, not the card each new message gets.
//   after (zb/cronbudget2): one shared allowance a minute for Instagram, Facebook and WhatsApp (SOCIAL_TICK_CALLS
//   18: Graph calls, Telegram cards and HTTPS drafts together; an event is only claimed with room for all three),
//   the first channel turning every minute; and no round in a daily job's minute (index.ts pollMode), never two
//   minutes in a row, a small round (10) while the learning runs. What does not fit waits; nothing is dropped.
//     08:00 every daily job at once (worst case)                     26 (362)    41 (398)     26 (292)      8 (156)
//     03:00 nightly learning                                          21 (326)    30 (402)     17 (294)      8 (149)
//     08:00 the night's held messages go out                          26 (231)    36 (302)     28 (319)      8 (152)
//     09:00 morning brief and hiring digest                           19 (224)    41 (394)     26 (288)      8 (152)
//     20:00 lead digest                                               17 (207)    41 (396)     26 (290)      8 (154)
//     08:00 worst case, shipped defaults (hiring off, radar off)      23 (326)    40 (371)     25 (285)      7 (149)
//   T+1 is now the busiest minute: the full round (18) plus the post queue (12 Graph, 2 Telegram), reminders and the
//   laptop relay, with T's comments read then. Not bounded here, and left as they were: the post queue's own Graph
//   Budget (14), up to 20 reminders and 20 relayed messages a minute in sweep.
//
// Run `npm run cronbudget` (sandbox/cronbudget.sh) on any branch to print the per-job table.
// It imports only ./d1 and the Worker's default export, so it keeps working when internals are renamed.
import { afterAll, describe, expect, it, vi } from "vitest";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { d1 } from "./d1";

export const BUDGET = { d1: 900, fetch: 45 };

/** The secret NAMES on the live Worker (as in cloudjobs.test.ts) with dummy values. Nothing real. */
const LIVE = Object.fromEntries(
  ["FB_PAGE_ID", "FB_PAGE_TOKEN", "IG_USER_ID", "LLM_API_KEY", "THREADS_TOKEN", "THREADS_USER_ID", "TIKTOK_CLIENT_KEY", "TIKTOK_CLIENT_SECRET", "TIKTOK_REFRESH_TOKEN", "WA_APP_SECRET", "WA_PHONE_NUMBER_ID", "WA_TOKEN", "WA_VERIFY_TOKEN", "YT_CLIENT_ID", "YT_CLIENT_SECRET", "YT_REFRESH_TOKEN"].map((k) => [k, `dummy-${k.toLowerCase()}`]),
);
const MIN = 60_000;
/** h:00:30 on 31 Dec 2026 in Dhaka (+06:00). */
const at = (h: number) => Date.UTC(2026, 11, 31, h - 6, 0, 30);
/** The local date in Dhaka. */
const dhakaDate = (t: number) => new Date(t + 6 * 3600_000).toISOString().slice(0, 10);

/** Job names as they appear in stack traces, most specific first. A call is booked to the first that matches. */
const SUBJOBS = ["fireReminders", "morningBrief", "laptopAlerts", "flushHeld", "memoryHousekeeping", "ensureWebhookUpdates", "edgeHandle", "igTick", "schedTick", "morningDigest", "hireTick", "retentionSweep", "learnTick", "workTick", "ledgerHousekeeping", "acquiredTick", "radarTick", "pollMode"];
// "gate" is the job-switch check in scheduled() (one jobOn read per gated job); the jobs it starts match first
const JOBS = ["sweep", "learnJob", "workJob", "hiringJob", "socialJob", "acqJob", "chiefJob", "pollMode", "gate"];
/** A call whose stack lost its job (a promise chain cut it short) is booked by the file it came from. */
const FILES: Array<[RegExp, string, string]> = [
  [/src[\\/]scheduler\.ts/, "socialJob", "schedTick"],
  [/src[\\/](instagram|whatsapp)\.ts/, "socialJob", "igTick"],
  [/src[\\/]learn(loop)?\.ts/, "learnJob", "learnTick"],
  [/src[\\/]hiring\.ts/, "hiringJob", "hireTick"],
  [/src[\\/]chief\.ts/, "chiefJob", "radarTick"],
];

type Tally = { d1: number; fetch: number; internal: number };
interface Count {
  total: Tally;
  byJob: Record<string, Tally>;
  bySub: Record<string, Tally>;
  byHost: Record<string, number>;
  bySql: Record<string, number>;
}
const zero = (): Tally => ({ d1: 0, fetch: 0, internal: 0 });

function who(): { job: string; sub: string } {
  const st = new Error().stack ?? "";
  const has = (n: string) => new RegExp(`\\bat (async )?(Object\\.)?${n} `).test(st);
  // a job another branch adds is named by its outermost function in src/index.ts (scheduled itself excluded)
  const outer = [...st.matchAll(/at (?:async )?(?:Object\.)?([\w$]+) \([^)]*src[\\/]index\.ts/g)].map((m) => m[1]).filter((n) => n !== "scheduled").at(-1);
  const job = JOBS.find(has);
  const file = job ? undefined : FILES.find(([re]) => re.test(st));
  if (file) return { job: file[1], sub: SUBJOBS.find(has) ?? file[2] };
  return { job: job ?? (outer ? `${outer}?` : "(unattributed)"), sub: SUBJOBS.find(has) ?? "(rest of job)" };
}
const bump = (o: Record<string, number>, k: string) => void (o[k] = (o[k] ?? 0) + 1);

function counter(): Count & { add: (k: keyof Tally, what?: string) => void } {
  const c: Count = { total: zero(), byJob: {}, bySub: {}, byHost: {}, bySql: {} };
  return Object.assign(c, {
    /** `what` is the host of a fetch, or the SQL of a query (its first 90 characters, one line). */
    add(k: keyof Tally, what?: string) {
      const w = who();
      c.total[k]++;
      (c.byJob[w.job] ??= zero())[k]++;
      (c.bySub[`${w.job} > ${w.sub}`] ??= zero())[k]++;
      if (k === "fetch" && what) bump(c.byHost, `${w.job} > ${w.sub} @ ${what}`);
      if (k === "d1" && what) bump(c.bySql, what.replace(/\s+/g, " ").slice(0, 90));
    },
  });
}

/** The test D1 with every executed query counted (first/all/run/raw). A db.batch() is one query, as on Cloudflare. */
function countedDB(raw: any, count: () => ReturnType<typeof counter>) {
  const wrap = (s: any, sql: string): any => ({
    inner: s,
    bind: (...a: unknown[]) => wrap(s.bind(...a), sql),
    first: (...a: unknown[]) => (count().add("d1", sql), s.first(...a)),
    all: () => (count().add("d1", sql), s.all()),
    run: () => (count().add("d1", sql), s.run()),
    raw: () => (count().add("d1", sql), s.all().then((r: any) => r.results.map((x: any) => Object.values(x)))),
  });
  return {
    raw: raw.raw,
    prepare: (sql: string) => wrap(raw.prepare(sql), sql),
    batch: (stmts: any[]) => (count().add("d1", `(batch of ${stmts.length})`), raw.batch(stmts.map((s) => s.inner ?? s))),
    exec: async (sql: string) => (count().add("d1", sql), raw.raw.exec(sql), { count: 1, duration: 0 }),
  };
}

// ---------- outside services: plausible 200s for everything a busy minute calls ----------

const j = (b: unknown, h: Record<string, string> = {}) => new Response(JSON.stringify(b), { status: 200, headers: { "content-type": "application/json", ...h } });
const iso = (ms: number) => new Date(ms).toISOString().replace(/\.\d{3}Z$/, "+0000");
let seq = 0;
/** false: the platforms have nothing new (a quiet minute). */
let fresh = true;
/** The minutes new comments and DMs arrived in. As on Graph, they stay listed after they arrive (newest first), so a
 *  minute that did not read a channel finds them the minute after: the harness never hides what a poll missed. */
let arrivals: number[] = [];
const ts = (tag: number, i = 0) => iso(tag * MIN + 10_000 - i * 1000);

function graph(url: URL, method: string): Response {
  const p = url.pathname.replace(/^\/v\d+\.\d+/, "");
  const now = Date.now();
  const recent = now - 20_000;
  const tags = [...arrivals].reverse();
  if (p.includes("refresh_access_token") || p.includes("oauth")) return j({ access_token: "dummy-refreshed", expires_in: 5_184_000, token_type: "bearer" });
  if (method === "POST") return j({ id: `p${++seq}`, post_id: `pp${seq}`, message_id: `m${seq}`, recipient_id: "r1", messages: [{ id: `wamid.${seq}` }] });
  if (/\/(media|posts)$/.test(p)) return j({ data: [0, 1, 2].map((i) => ({ id: `md${i}`, timestamp: iso(recent - i * 3600_000), created_time: iso(recent - i * 3600_000) })) });
  if (/\/comments$/.test(p)) {
    const m = p.split("/")[1];
    return j({
      data: tags.flatMap((tag) => [0, 1, 2, 3].map((i) => ({
        id: `c-${tag}-${m}-${i}`,
        text: i % 2 ? "PRICE please, how much is the 3 bed flat?" : "Is this still available?",
        message: i % 2 ? "PRICE please, how much is the 3 bed flat?" : "Is this still available?",
        timestamp: ts(tag, i),
        created_time: ts(tag, i),
        username: `buyer_${m}_${i}`,
        from: { id: `u-${tag}-${m}-${i}`, username: `buyer_${m}_${i}`, name: `Buyer ${i}` },
        can_reply_privately: true,
      }))).slice(0, 50),
    });
  }
  if (/\/conversations$/.test(p)) return j({ data: tags.flatMap((tag) => [0, 1].map((i) => ({ id: `cv${tag}-${i}`, updated_time: ts(tag, i) }))).slice(0, 10) });
  if (/\/messages$/.test(p)) {
    const cv = p.split("/")[1];
    const [tag, i] = cv.slice(2).split("-").map(Number);
    return j({ data: [{ id: `dm-${cv}`, created_time: ts(tag, i), from: { id: `du-${cv}`, username: `dm_${cv}` }, message: "Hi, PRICE for the Bashundhara flat?" }] });
  }
  // a single object: an account, a container's status, a published post's link, a limit check
  return j({ id: p.split("/")[1] || "1", user_id: "1", username: "mra_test", name: "MRA test", status_code: "FINISHED", status: "FINISHED", permalink: "https://example.com/p/1", messages: { data: [] }, data: [{ quota_usage: 1, config: { quota_total: 50 } }] });
}

const LLM_TEXT = "Thanks for asking. The 3 bed flat in Bashundhara is available; MRA Real Estate will call you today.";
function outside(u: string, method: string): Response {
  const url = new URL(u);
  if (url.hostname === "tg.example") return j({ ok: true, result: { message_id: ++seq, url: "https://zb.example.workers.dev/tg/webhook", allowed_updates: [] } });
  if (url.hostname.startsWith("graph.")) return graph(url, method);
  if (url.pathname.endsWith("/chat/completions")) return j({ choices: [{ message: { role: "assistant", content: LLM_TEXT } }], usage: { prompt_tokens: 10, completion_tokens: 10 } });
  if (url.hostname.includes("googleapis.com") && url.pathname.includes(":generateContent")) return j({ candidates: [{ content: { parts: [{ text: LLM_TEXT }] } }] });
  if (url.hostname.includes("tiktok")) return j({ access_token: "dummy-tt", refresh_token: "dummy-tt-r", expires_in: 86_400, refresh_expires_in: 31_536_000, open_id: "o1", data: {} });
  if (url.hostname.includes("oauth2.googleapis.com")) return j({ access_token: "dummy-yt", expires_in: 3600 });
  return j({ ok: true });
}

// ---------- the busy minute ----------

interface Opts {
  /** hiring switched on by the owner (off by default since 30 Dec); on is the costlier case */
  hiring: boolean;
  /** the chiefs' news radar switched on (off by default); on, it reads one feed a minute during its weekly round */
  radar: boolean;
  /** messages the quiet hours (23:00-08:00) held, waiting for 08:00 */
  held?: number;
  /** PRIVATE_ENGINES names the Workers AI engine, so applications are scored and customer messages drafted */
  private?: boolean;
}
async function seed(DB: any, t: number, o: Opts) {
  const q = (sql: string, ...a: unknown[]) => DB.prepare(sql).bind(...a).run();
  const kv = (k: string, v: string) => q("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v", k, v);
  // laptop off for ten minutes
  await kv("laptop_seen", String(t - 10 * MIN));
  await kv("brain_seen", String(t - 10 * MIN));
  // two messages the laptop never picked up
  for (const id of [9001, 9002]) {
    const body = { update_id: id + seq, message: { message_id: id, from: { id: 42 }, chat: { id: 42, type: "private" }, date: 1, text: `What do I have to pay to register a flat? (${id})` } };
    await q("INSERT INTO updates (update_id, body, state, received_at) VALUES (?, ?, 'queued', ?)", body.update_id, JSON.stringify(body), t - 2 * MIN);
  }
  // reminders: two plain ones and a repeating cloud job (/every)
  await q("INSERT INTO reminders (due, text, repeat, created) VALUES (?, 'Call the Gulshan buyer', NULL, ?)", t - 30_000, t - 86_400_000);
  await q("INSERT INTO reminders (due, text, repeat, created) VALUES (?, 'Send the Banani deed to the lawyer', NULL, ?)", t - 20_000, t - 86_400_000);
  await q("INSERT INTO reminders (due, text, repeat, created) VALUES (?, 'JOB|Summarise new leads from this week', 'day', ?)", t - 10_000, t - 86_400_000);
  // a cloud job already running
  await q("INSERT INTO work_jobs (at, ask, kind, state, phase, started) VALUES (?, 'List flats under 80 lakh in Bashundhara from my notes', 'chat', 'running', 'plan', ?)", t - 2 * MIN, t - 2 * MIN);
  // two approved posts due now, each on Facebook and Instagram
  for (const i of [1, 2]) {
    const post = await DB.prepare("INSERT INTO sched_posts (due_at, platforms, caption, state, created_at, approved_at) VALUES (?, 'facebook,instagram', ?, 'queued', ?, ?) RETURNING id")
      .bind(t - 30_000, `New listing ${i}: 3 bed flat in Bashundhara.`, t - 86_400_000, t - 3600_000)
      .first();
    await q("INSERT INTO sched_media (post_id, url, kind, mime) VALUES (?, ?, 'photo', 'image/jpeg')", post.id, `https://example.com/listing${i}.jpg`);
  }
  // replies on for all three channels, a keyword rule, and three WhatsApp messages the webhook stored
  for (const ch of ["instagram", "facebook", "whatsapp"]) await kv(`inbox_${ch}`, "ask");
  for (const p of ["ig", "fb", "wa"]) await kv(`${p}_baseline`, String(t - 3600_000));
  await q("INSERT OR IGNORE INTO ig_rules (keyword, reply, active, at) VALUES ('PRICE', 'Thanks! Here is our price list.', 1, ?)", t - 86_400_000);
  for (const i of [1, 2, 3])
    await q("INSERT INTO ig_events (ext_id, kind, user_id, username, text, at, state, seen, channel) VALUES (?, 'dm', ?, ?, 'PRICE for the Uttara flat?', ?, 'new', ?, 'whatsapp')", `wamid.${t}.${i}`, `88017000000${i}`, `Buyer ${i}`, t - 40_000, t - 40_000);
  // earlier leads for the evening... here morning digest: the lead digest is due at the same hour
  await q("INSERT INTO ig_leads (username, comment, keyword, source, at, channel) VALUES ('buyer_x', 'PRICE?', 'PRICE', 'comment', ?, 'instagram')", t - 3600_000);
  // one job application to score
  const role = await DB.prepare("INSERT INTO hr_roles (slug, title, card, status, created) VALUES (?, 'Sales agent', ?, 'open', ?) RETURNING id").bind(`agent-${t}`, JSON.stringify({ must: ["has sold property"], nice: ["can drive"], questions: ["Tell us about a sale you closed"], venture: "MRA Real Estate", github: false }), t - 86_400_000).first();
  await q("INSERT INTO hr_apps (role_id, ref, name, contact, answers, consent_at, created) VALUES (?, ?, 'Test Applicant', 'applicant@example.com', '[{\"q\":\"Tell us about a sale you closed\",\"a\":\"I sold 12 flats last year\"}]', ?, ?)", role.id, `ref-${t}`, t - MIN, t - MIN);
  // the brief and the learning last ran yesterday, so each is due at its hour; RAJUK's monthly list is fresh
  const yesterday = dhakaDate(t - 86_400_000);
  if ((await DB.prepare("SELECT v FROM kv WHERE k = 'brief_date'").first())?.v !== dhakaDate(t)) await kv("brief_date", yesterday);
  if ((await DB.prepare("SELECT v FROM kv WHERE k = 'learn_date'").first())?.v !== dhakaDate(t)) await kv("learn_date", yesterday);
  await kv("rajuk_la_at", String(t - 86_400_000));
  if (o.hiring) await kv("job_off:hiring", "0");
  if (o.radar) await kv("chief_radar_on", "1");
  if (o.held) {
    await q("CREATE TABLE IF NOT EXISTS gov_outbox (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, cls TEXT NOT NULL, job TEXT NOT NULL, text TEXT NOT NULL, markup TEXT, state TEXT NOT NULL)");
    for (let i = 0; i < o.held; i++) await q("INSERT INTO gov_outbox (at, cls, job, text, markup, state) VALUES (?, 'inbox', 'replies', ?, NULL, 'held')", t - 5 * 3600_000 + i, `Held overnight ${i}`);
  }
}

interface Hours { brief: number; learn: number; digest: number }
async function harness(hours: Hours, o: Opts) {
  vi.resetModules(); // a fresh Worker: its "schema made" flags live in the module (a cold isolate)
  const worker = (await import("../src/index")).default;
  const raw = d1();
  raw.raw.exec(readFileSync(join(__dirname, "..", "schema.sql"), "utf8"));
  let c = counter();
  const DB = countedDB(raw, () => c);
  /** Telegram texts sent, to check every draft got its card. */
  const sent: string[] = [];
  vi.stubGlobal("fetch", async (input: any, init: any = {}) => {
    const u = String(input?.url ?? input);
    c.add("fetch", new URL(u).hostname);
    if (new URL(u).hostname === "tg.example" && typeof init.body === "string") {
      try {
        sent.push(String(JSON.parse(init.body).text ?? ""));
      } catch {}
    }
    return outside(u, String(init.method ?? input?.method ?? "GET").toUpperCase());
  });
  const internal = () => c.add("internal");
  // the private engine (Workers AI) scores job applications: a scoring prompt gets a scorecard, as on live
  const SCORE = JSON.stringify({ points: [{ n: 1, score: 2, quote: "I sold 12 flats last year", reason: "sold flats" }, { n: 2, score: 0, quote: "", reason: "not said" }] });
  const AI = {
    run: async (_m: string, input: unknown) => {
      internal();
      const text = /score|points/i.test(JSON.stringify(input ?? "")) ? SCORE : LLM_TEXT;
      return { response: text, choices: [{ message: { content: text } }] };
    },
  };
  const store = new Map<string, unknown>();
  const MEDIA_KV = { get: async (k: string) => (internal(), store.get(k) ?? null), put: async (k: string, v: unknown) => (internal(), store.set(k, v)), delete: async (k: string) => (internal(), store.delete(k)), getWithMetadata: async (k: string) => (internal(), { value: store.get(k) ?? null, metadata: null }) };
  const env: any = {
    DB, AI, MEDIA_KV, ...LIVE,
    TELEGRAM_BOT_TOKEN: "t", TELEGRAM_USER_ID: "42", WEBHOOK_SECRET: "s", EDGE_KEY: "k", TELEGRAM_API_BASE: "https://tg.example",
    LLM_BASE_URL: "https://generativelanguage.googleapis.com/v1beta/openai", LLM_MODEL: "gemini-3.5-flash-lite", WORKERS_AI_MODEL: "@cf/zai-org/glm-4.7-flash",
    LAPTOP_TIMEOUT_S: "90", SWEEP_AFTER_S: "60", TZ_OFFSET: "+06:00", BRIEF_HOUR: String(hours.brief), LEARN_HOUR: String(hours.learn), IG_DIGEST_HOUR: String(hours.digest),
    PUBLIC_URL: "https://zb.example.workers.dev",
    // his opt-in for applicant (and customer) data: the Workers AI binding only, which is not a fetch
    ...(o.private ? { PRIVATE_ENGINES: "workers-ai-llama" } : {}),
  };
  const failed: string[] = [];
  vi.spyOn(console, "log").mockImplementation((...a: unknown[]) => {
    const line = a.map(String).join(" ");
    if (/fail|error/i.test(line)) failed.push(line.slice(0, 300));
  });
  /** One cron minute at `t`; returns what it cost. `jobs` limits it to some jobs (for per-job costs). */
  const tick = async (t: number) => {
    c = counter();
    vi.setSystemTime(t);
    if (fresh) arrivals.push(Math.floor(t / MIN));
    const waits: Promise<unknown>[] = [];
    await worker.scheduled!({ scheduledTime: t, cron: "* * * * *", noRetry() {} } as any, env, { waitUntil: (p: Promise<unknown>) => waits.push(p), passThroughOnException() {} } as any);
    await Promise.all(waits);
    return c as Count;
  };
  // the seed goes in uncounted (plain), so it never lands in a tick's numbers
  return { raw: raw.raw, plain: raw, DB, env, tick, failed, sent };
}

/** The table another agent reads (npm run cronbudget). Written to CRONBUDGET_OUT when set. */
function report(label: string, r: Count) {
  const rows = (o: Record<string, Tally>) =>
    Object.entries(o)
      .sort((a, b) => b[1].d1 + b[1].fetch - (a[1].d1 + a[1].fetch))
      .map(([k, v]) => `  ${k.padEnd(44)} ${String(v.d1).padStart(4)} ${String(v.fetch).padStart(6)} ${String(v.internal).padStart(6)}`);
  const head = `  ${"job".padEnd(44)} ${"D1".padStart(4)} ${"fetch".padStart(6)} ${"KV/AI".padStart(6)}`;
  const top = (o: Record<string, number>, n: number) => Object.entries(o).sort((a, b) => b[1] - a[1]).slice(0, n).map(([k, v]) => `  ${String(v).padStart(4)}  ${k}`);
  const over = (n: number, b: number, hard: number) => (n > hard ? `OVER Cloudflare's free limit (${hard})` : n > b ? `over the safe budget (${b}), inside Cloudflare's ${hard}` : "ok");
  return [
    `== ${label} ==`,
    `TOTAL  D1 queries ${r.total.d1}: ${over(r.total.d1, BUDGET.d1, 1000)}`,
    `       fetches    ${r.total.fetch}: ${over(r.total.fetch, BUDGET.fetch, 50)}`,
    `       KV and Workers AI binding calls ${r.total.internal} (with D1 they share Cloudflare's 1000 internal subrequests)`,
    head,
    ...rows(r.byJob),
    "  -- by part --",
    ...rows(r.bySub),
    "  -- fetches by part and host --",
    ...top(r.byHost, 40),
    "  -- most-run SQL (top 12) --",
    ...top(r.bySql, 12),
    "",
  ].join("\n");
}
const NOTE = "Not measured: CPU time (free plan: 10 ms per invocation). A job this file seeds no data for counts at its idle cost (a lower bound).\n";
const out: string[] = [];
function emit(label: string, r: Count) {
  out.push(report(label, r));
  if (process.env.CRONBUDGET_OUT) writeFileSync(process.env.CRONBUDGET_OUT, out.join("\n") + NOTE);
}

interface Scenario {
  key: string;
  /** the local hour of the busy minute */
  hour: number;
  hours: Hours;
  opts: Opts;
  /** the daily jobs due in the busy minute (checked to have really run) */
  daily: Array<"brief" | "learn" | "hireDigest" | "leadDigest">;
}
/** The live hours (wrangler.live.toml): learning 03:00, brief and hiring digest 09:00, lead digest 20:00. */
const LIVE_HOURS: Hours = { brief: 9, learn: 3, digest: 20 };
const ALL: Opts = { hiring: true, radar: true, private: true };
export const SCENARIOS: Scenario[] = [
  // the old busy minute: every daily job moved to 08:00, so all of them land on the busy load at once
  { key: "08:00, every daily job at once (worst case)", hour: 8, hours: { brief: 8, learn: 8, digest: 8 }, opts: ALL, daily: ["brief", "learn", "hireDigest", "leadDigest"] },
  { key: "03:00 nightly learning (live hours)", hour: 3, hours: LIVE_HOURS, opts: ALL, daily: ["learn"] },
  { key: "08:00 the night's held messages go out (live hours)", hour: 8, hours: LIVE_HOURS, opts: { ...ALL, held: 12 }, daily: [] },
  { key: "09:00 morning brief and hiring digest (live hours)", hour: 9, hours: LIVE_HOURS, opts: ALL, daily: ["brief", "hireDigest"] },
  { key: "20:00 lead digest (live hours)", hour: 20, hours: LIVE_HOURS, opts: ALL, daily: ["leadDigest"] },
  // as shipped: hiring and the radar off (the numbers measured before 900/45 were taken this way)
  { key: "08:00 every daily job at once, shipped defaults (hiring off, radar off)", hour: 8, hours: { brief: 8, learn: 8, digest: 8 }, opts: { hiring: false, radar: false }, daily: ["brief", "learn", "leadDigest"] },
];

/** A draft card (Telegram drops the emoji in look()): every one ends with this line. */
const isCard = (t: string) => t.includes("Nothing is sent until you tap Send.");

interface Measured {
  ticks: Array<{ label: string; r: Count }>;
  facts: Record<string, any>;
}
const measured = new Map<string, Promise<Measured>>();
/** One scenario's minutes, measured once and shared by the tests below. */
function measure(sc: Scenario): Promise<Measured> {
  if (!measured.has(sc.key)) measured.set(sc.key, run(sc));
  return measured.get(sc.key)!;
}
async function run(sc: Scenario): Promise<Measured> {
  const T = at(sc.hour);
  fresh = false; // nothing has arrived before the seed
  arrivals = [];
  vi.useFakeTimers({ toFake: ["Date"] });
  Error.stackTraceLimit = 200;
  const h = await harness(sc.hours, sc.opts);
  const ticks: Measured["ticks"] = [];
  const L = (s: string) => `${sc.key}: ${s}`;
  // a new isolate, nothing due yet: it makes the tables and switches replies on
  ticks.push({ label: L("cold isolate, nothing due (T-10 min)"), r: await h.tick(T - 10 * MIN) });
  await seed(h.plain, T, sc.opts);
  fresh = true;
  h.failed.length = 0;
  ticks.push({ label: L(`busy minute${sc.daily.length ? " with the daily jobs" : ""} (T)`), r: await h.tick(T) });
  const one = (sql: string) => h.raw.prepare(sql).get() as any;
  const kvv = (k: string) => one(`SELECT v FROM kv WHERE k = '${k}'`)?.v ?? null;
  const today = dhakaDate(T);
  const facts: Record<string, any> = {
    dueRemindersLeft: one(`SELECT COUNT(*) AS n FROM reminders WHERE done = 0 AND due <= ${T}`).n,
    queuedUpdatesLeft: one("SELECT COUNT(*) AS n FROM updates WHERE state = 'queued'").n,
    queuedPostsLeft: one("SELECT COUNT(*) AS n FROM sched_posts WHERE state = 'queued'").n,
    backoff: ["ig", "fb", "wa"].map((p) => Number(kvv(`${p}_backoff_until`) ?? 0)),
    briefDate: kvv("brief_date"),
    learnDate: kvv("learn_date"),
    hireDigestDate: kvv("hire_digest_date"),
    leadDigestDate: kvv("ig_digest_date"),
    failedBusy: [...h.failed],
    appStage: one("SELECT stage, tries, note FROM hr_apps ORDER BY id LIMIT 1"),
    engFails: h.raw.prepare("SELECT engine, kind, err FROM eng_calls WHERE ok = 0").all(),
    learnJobRow: kvv("learn_job"),
    today,
  };
  if (process.env.CRONBUDGET_PROBE) writeFileSync(process.env.CRONBUDGET_PROBE, JSON.stringify(facts, null, 1));
  // the next minute: the same load again (new reminders, posts, comments, WhatsApp messages), no daily job due
  await seed(h.plain, T + MIN, { ...sc.opts, held: 0 });
  ticks.push({ label: L("busy minute again, no daily job (T+1 min)"), r: await h.tick(T + MIN) });
  facts.backoffNext = ["ig", "fb", "wa"].map((p) => Number(kvv(`${p}_backoff_until`) ?? 0));
  facts.publishedPosts = one("SELECT COUNT(*) AS n FROM sched_results WHERE ext_id IS NOT NULL").n;
  // a minute with nothing new anywhere: what was left waits for here (or the minutes after)
  fresh = false;
  ticks.push({ label: L("next minute, nothing new: the backlog drains (T+2 min)"), r: await h.tick(T + 2 * MIN) });
  facts.polledByDrain = ["ig", "fb", "wa"].map((p) => Number(kvv(`${p}_polled`)));
  for (let m = 3; m < 15; m++) await h.tick(T + m * MIN);
  ticks.push({ label: L("idle minute, backlog gone (T+15 min)"), r: await h.tick(T + 15 * MIN) });
  facts.failedLater = [...h.failed];
  // nothing dropped: every comment, DM and WhatsApp message reached an end state, and every draft got its card
  facts.eventsOpen = h.raw.prepare("SELECT channel, state, COUNT(*) AS n FROM ig_events WHERE state IN ('new','working','sending') GROUP BY channel, state").all();
  facts.eventsByChannel = h.raw.prepare("SELECT channel, COUNT(*) AS n FROM ig_events GROUP BY channel ORDER BY channel").all();
  facts.waHandled = one("SELECT COUNT(*) AS n FROM ig_events WHERE channel = 'whatsapp' AND state NOT IN ('new','working','sending')").n;
  facts.drafts = one("SELECT COUNT(*) AS n FROM ig_drafts").n;
  const heldCards = (h.raw.prepare("SELECT text FROM gov_outbox WHERE state = 'held'").all() as any[]).filter((r) => isCard(r.text)).length;
  facts.cards = h.sent.filter(isCard).length + heldCards;
  facts.heldLeft = one("SELECT COUNT(*) AS n FROM gov_outbox WHERE state = 'held' AND text LIKE 'Held overnight%'")?.n ?? 0;
  for (const t of ticks) emit(t.label, t.r);
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  return { ticks, facts };
}

describe.each(SCENARIOS)("cron budget on the free plan: $key", (sc) => {
  afterAll(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("the busy minute really did its work (a job that silently did nothing would look cheap)", async () => {
    const { facts } = await measure(sc);
    expect(facts.failedBusy).toEqual([]);
    expect(facts.dueRemindersLeft).toBe(0);
    expect(facts.queuedUpdatesLeft).toBe(0);
    expect(facts.queuedPostsLeft).toBe(0);
    for (const b of facts.backoff as number[]) expect(b).toBeLessThanOrEqual(at(sc.hour));
    if (sc.daily.includes("brief")) expect(facts.briefDate).toBe(facts.today);
    if (sc.daily.includes("learn")) {
      expect(facts.learnDate).toBe(facts.today);
      expect(JSON.parse(facts.learnJobRow as string)).toMatchObject({ run: facts.today, failures: 0 });
    }
    if (sc.daily.includes("hireDigest")) expect(facts.hireDigestDate).toBe(facts.today);
    if (sc.daily.includes("leadDigest")) expect(facts.leadDigestDate).toBe(facts.today);
    expect(facts.publishedPosts as number).toBeGreaterThan(0);
    // the application was really scored, not retried (with hiring off it waits, unscored, as it should)
    expect((facts.appStage as any).stage).toBe(sc.opts.hiring ? "scored" : "new");
    expect(facts.engFails).toEqual([]);
    expect(facts.backoffNext).toEqual([0, 0, 0]);
    expect(facts.failedLater).toEqual([]);
  }, 60_000); // seventeen cron minutes with deep stack traces: slow when the whole suite runs in parallel

  it("nothing is dropped: what a minute had no room for is done in the minutes after", async () => {
    const { facts } = await measure(sc);
    const T = at(sc.hour);
    // Instagram, Facebook and WhatsApp each ran to the end at least once by the drain minute
    for (const p of facts.polledByDrain as number[]) expect(p).toBeGreaterThanOrEqual(T + MIN);
    expect(facts.eventsOpen).toEqual([]);
    expect(facts.waHandled).toBe(6); // three WhatsApp messages in each busy minute
    expect((facts.eventsByChannel as any[]).map((r) => r.channel)).toEqual(["facebook", "instagram", "whatsapp"]);
    expect(facts.drafts).toBeGreaterThan(0);
    expect(facts.cards).toBe(facts.drafts); // every draft's card was sent (or held for 08:00 in the quiet hours)
    expect(facts.heldLeft).toBe(0); // the night's held messages all went out
  }, 60_000);

  it("a daily job's minute has no Instagram, Facebook or WhatsApp round (scheduled() asks pollMode first)", async () => {
    const { ticks } = await measure(sc);
    const busy = ticks[1].r; // T
    const polls = Object.entries(busy.byHost).filter(([k]) => /^socialJob > igTick @ graph\./.test(k));
    if (sc.daily.length || sc.opts.held) expect(polls).toEqual([]);
    else expect(polls.length).toBeGreaterThan(0);
    // the minute after has a round again (small: the round skipped T, so T+1 is never skipped too)
    expect(Object.keys(ticks[2].r.byHost).some((k) => /^socialJob > igTick @ graph\./.test(k))).toBe(true);
  }, 60_000);

  it(`every minute stays within ${BUDGET.d1} D1 queries and ${BUDGET.fetch} fetches`, async () => {
    const { ticks } = await measure(sc);
    for (const { label, r } of ticks) {
      expect.soft(r.total.d1, report(`${label}: over the D1 budget`, r)).toBeLessThanOrEqual(BUDGET.d1);
      expect.soft(r.total.fetch, report(`${label}: over the fetch budget`, r)).toBeLessThanOrEqual(BUDGET.fetch);
    }
  }, 60_000);
});
