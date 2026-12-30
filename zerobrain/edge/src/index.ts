// zerobrain-edge: the always-on Telegram front door for zerobrain.
// - Telegram delivers every update here (webhook). This is the ONLY receiver of the bot token's updates.
// - The laptop's zerobrain polls POST /edge/getUpdates (Telegram's getUpdates shape) with the EDGE_KEY in the
//   x-edge-key header (never in the URL, so it cannot end up in request logs). Replies still go straight
//   from the laptop to Telegram.
// - The laptop's brain also posts /edge/heartbeat every 30 s; the answer carries the cloud's own replies so
//   the laptop's memory has the whole conversation.
// - When the laptop has not polled (or its brain has not beaten) for LAPTOP_TIMEOUT_S, the edge answers plain
//   questions itself (the free engines in engines.json, in the router's order) and holds commands, media and
//   buttons for the laptop. Bigger asks become cloud jobs, done step by step by the cron (work.ts).

import { checkAnswer, stripThought } from "./figures";
import { addBriefLine, cleanKey, cleanLine, takeBriefLines } from "./briefline";
import { rewritePlainWords } from "./plainwords";
import { look, lookMarkup, plainLook } from "./style";
import { investCommand, visitsCommand } from "./realtor";
import { isLandDocCaption, landDocKind, landDocQuestion, landcheckCommand, parseLandAsk } from "./landcheck";
import { plotCommand, plotReport, savePlotFacts, splitPlotData, type PlotDeps } from "./plotfile";
import { afterMarkup, fileButtons, fileCaption, relatedRows, tapScreen, type Pick, type TapResult, type Typed } from "./tapmenu";
import { ALBUM_MAX, DRAFT_TTL_MS, POST_WORDS_TTL_MS, TRIAL_CODES, allMask, mediaMessage, picked, platformsScreen, postWords, scheduleArg, whenScreen, wizScreen, wordsMask, wordsScreen, type Draft, type WizResult } from "./postwiz";
import { CAP_ORDER, captionMessages, parseCaptions, type CapPlatform } from "./voice";
import { DIDNT_CATCH, hearVoice, speechMode, type Heard } from "./speech";
import { mktgCommand, splitTrigger, type Tool } from "./mktg";
import { parseLearnCommand } from "./learn";
import { MAX_PDF_BYTES, acquiredLines, acquiredTick, loadAcquired, refreshAcquired, type AcqDeps } from "./acquired";
import { EVERY_USAGE, JOB_PREFIX, isJob, jobAsk, jobLabel, leadsText, parseEvery, tidyPlan, type LeadRow } from "./cloud247";
import { cloudPosts, isPostsAsk, mirrorReply, NOTES_SYSTEM, parseMirror, renderNotes, wantsNotes, wrongAsFix, type Mirror } from "./offline";
import {
  ALLOWED_UPDATES,
  FORWARD_KEYS,
  FORWARD_REFUSAL,
  MEDIA_KEYS,
  Fact,
  HELP_TEXT,
  Incoming,
  MEM,
  MemCmd,
  Turn,
  VENTURES,
  buildMessages,
  cleanText,
  detectVentures,
  edgeSystem,
  fullProfile,
  pickFacts,
  redactSecrets,
  slugify,
  validSlug,
  extractOwner,
  heldText,
  isHoldReply,
  laptopOnline,
  remaining,
  route,
  safeEqual,
  splitMessage,
  statusText,
} from "./logic";
import {
  ALERT_AFTER_MS,
  BRIEF_HOUR_DEFAULT,
  CALENDAR_SETUP,
  CLOUD_HELP,
  CloudCmd,
  DOC_DEFAULT_Q,
  FILE_SYSTEM,
  FIND_USAGE,
  FileRef,
  MAX_DOC_BYTES,
  MAX_PHOTO_BYTES,
  MAX_VOICE_BYTES,
  PHOTO_DEFAULT_Q,
  REMIND_USAGE,
  agendaText,
  alertStep,
  briefDue,
  briefText,
  clipDoc,
  cloudRoute,
  parseCloudCommand,
  eventsBetween,
  calendarArg,
  fileOf,
  findTerms,
  fmtDay,
  fmtWhen,
  isPlainTextFile,
  isSpeech,
  localDateKey,
  localMidnight,
  nextRepeat,
  onOff,
  parseIcs,
  parseWhen,
  snippet,
  toBase64,
  tzOffsetMinutes,
  withTranscript,
  localParts,
} from "./extras";
import { Case, LEARN_HELP, LearnCmd, Lesson, feedbackKeyboard, lessonsBlock, lessonsListText, parseCaseInput, pickLessons, reportText } from "./learn";
import {
  LearnDeps,
  activeCases,
  allLessons,
  insertCase,
  isLessonSlug,
  lastChangedRun,
  importLessons,
  lastReport,
  learnQueue,
  teachLast,
  learnOn,
  learnSchema,
  learnTick,
  lessonSlug,
  lessonTags,
  loadJob,
  recordAnswer,
  recordFeedback,
  retireForFact,
  retireLesson,
  setLearnOn,
  startJob,
  undoRun,
} from "./learnloop";
import {
  AGENDA_BUTTONS,
  ALERT_BUTTONS,
  BRIEF_BUTTONS,
  EVAL_BUTTONS,
  FEEDBACK_FIX_BUTTONS,
  MENU_KEYBOARD,
  MENU_VERSION,
  MENU_TEXT,
  Markup,
  PROMPTS,
  evalListButtons,
  firedReminderButtons,
  isPromptKind,
  learnButtons,
  lessonsButtons,
  promptMarkup,
  remindersButtons,
  rewriteTaps,
  toggleButtons,
  kb,
  cmdBtn,
  promptBtn,
  type Btn,
  type PromptKind,
} from "./buttons";
import { guardMessages } from "./privacy";
import { JOB_NAMES as JOB_LIST, jobOf as jobOfName, flushHeld, govHousekeeping, governedSend, isQuiet, isStopped, jobCommand, jobOn, jobsText, setStop, stopCommandOf, stopState, type GovDeps, type JobName, type MsgClass, type StopBy } from "./safety";
import { Answer, AskOpts, Kind, Msg, askEngines, enginesText, kindOf, leastJudged, ledgerHousekeeping, linkRef, setVerdict, setVerdictRow, weakKinds } from "./engines";
import { WorkDeps, startWork, stopWork, workListText, workSchema, workTick } from "./work";
import { PROPERTY_HELP, costCommand, docsCommand, emiCommand, feeCommand, listingCommand, rateCommand, unitsCommand, yieldCommand, type PropDeps } from "./property";
import { VIDEO_HELP, editCommand, onVideoDone, onVideoNext, videoKeyOk } from "./video";
import { FLOORPLAN_BUDGET_MS, FLOORPLAN_CALL_MS, SPATIAL_HELP, SpatialDeps, distanceCommand, floorPlanAnswer, isFloorPlanCaption, mapExport, onTour, pinCommand, pinsList, placeCommand, tourCommand } from "./spatial";
import { HIRE_HELP, HIRING_OFF, HireDeps, hireAllowedWhileOff, hireCommand, hireTick, morningDigest, onApply, rememberBase, retentionSweep } from "./hiring";
import { IgDeps, SOCIAL_TICK_CALLS, SOCIAL_TICK_CALLS_REDUCED, hasRule, igCommand, igTick, rewriteIgEdit, triggerWord } from "./instagram";
import { waReceive, waVerify } from "./whatsapp";
import { kvMedia } from "./kvmedia";
import { chiefCommand, onRadarGet, onRnd, radarTick, type ChiefDeps } from "./chief";
import { SOCIAL_HELP, SchedDeps, albumPart, queueCommand, scheduleCommand, scheduleStored, schedTick, storeDesign, serveMedia } from "./scheduler";

export interface Env {
  DB: D1Database;
  /** "off" turns the writing tools off (/hooks /script /score /cta /blogbrief /repurpose /review); default on */
  MKTG_TOOLS?: string;
  AI?: Ai;
  TELEGRAM_BOT_TOKEN: string;
  TELEGRAM_USER_ID: string;
  WEBHOOK_SECRET: string;
  EDGE_KEY: string;
  LLM_BASE_URL?: string;
  LLM_API_KEY?: string;
  LLM_MODEL?: string;
  /** Free second provider tried after LLM_MODEL fails (key turns it on; defaults: Z.ai, glm-4.7-flash). */
  BACKUP_LLM_BASE_URL?: string;
  BACKUP_LLM_API_KEY?: string;
  BACKUP_LLM_MODEL?: string;
  WORKERS_AI_MODEL?: string;
  /** Optional free engines (engines.json): set the key and the engine joins the router. */
  GROQ_API_KEY?: string;
  OPENROUTER_API_KEY?: string;
  /** Instagram replies and the post queue (instagram.ts, scheduler.ts): each part stays off until its secrets are set. */
  IG_ACCESS_TOKEN?: string;
  IG_USER_ID?: string;
  FB_PAGE_ID?: string;
  FB_PAGE_TOKEN?: string;
  THREADS_USER_ID?: string;
  THREADS_TOKEN?: string;
  LINKEDIN_TOKEN?: string;
  LINKEDIN_PERSON_URN?: string;
  LINKEDIN_VERSION?: string;
  /** WhatsApp Cloud API replies (whatsapp.ts): off until all four are set and he sends /ig wa on. */
  WA_TOKEN?: string;
  WA_PHONE_NUMBER_ID?: string;
  WA_APP_SECRET?: string;
  WA_VERIFY_TOKEN?: string;
  /** YouTube uploads (youtube.ts, docs/connect-youtube.md): the OAuth client and his refresh token. */
  YT_CLIENT_ID?: string;
  YT_CLIENT_SECRET?: string;
  YT_REFRESH_TOKEN?: string;
  YT_CATEGORY_ID?: string;
  /** TikTok (tiktok.ts): drafts to his TikTok inbox once all three secrets are set; TIKTOK_POST_MODE = "direct" and TIKTOK_PRIVACY switch to Direct Post. */
  TIKTOK_CLIENT_KEY?: string;
  TIKTOK_CLIENT_SECRET?: string;
  TIKTOK_REFRESH_TOKEN?: string;
  TIKTOK_POST_MODE?: string;
  /** "off": words typed or said while a video or photo waits go to the laptop as before (default on, 30 Dec 2026) */
  POST_WORDS?: string;
  TIKTOK_PRIVACY?: string;
  /** Optional secret that encrypts refreshed tokens in D1 (WEBHOOK_SECRET is used without it). */
  SOCIAL_KEY?: string;
  META_GRAPH_VERSION?: string;
  IG_DIGEST_HOUR?: string;
  IG_DISCLOSURE?: string;
  /** This Worker's public address, for media links (learned from Telegram's calls when unset). */
  PUBLIC_URL?: string;
  /** R2 bucket for photos and videos he schedules from Telegram. */
  MEDIA?: R2Bucket;
  /** Free stand-in for MEDIA when there is no R2 bucket (R2 needs a payment card): Workers KV, see kvmedia.ts. */
  MEDIA_KV?: KVNamespace;
  TELEGRAM_API_BASE?: string; // tests point this at a mock
  LAPTOP_TIMEOUT_S?: string;
  /** the Mac video worker's own key (desktop/premiere/worker.py); unset = /video/* is off */
  VIDEO_KEY?: string;
  SWEEP_AFTER_S?: string;
  HANDED_GRACE_S?: string;
  MEM_TURN_DAYS?: string;
  /** Owner's clock for reminders, the brief and the calendar: "+06:00" (default, Dhaka) or minutes. */
  TZ_OFFSET?: string;
  /** "pass": automatic jobs' messages skip the limiter (safety.ts); the stop and the job switches still hold */
  GOVERNOR?: string;
  /** engine ids allowed to see lead/seller/customer/buyer/applicant data (privacy.ts); empty by default */
  PRIVATE_ENGINES?: string;
  /** Local hour of the morning brief (default 9). */
  BRIEF_HOUR?: string;
  /** Secret: the private iCal address of the owner's calendar (read-only). */
  CALENDAR_ICS_URL?: string;
  WHISPER_MODEL?: string;
  /** "bn" or "en" fixes the voice-note language; unset (auto): Bangla or English only, see speech.ts */
  WHISPER_LANGUAGE?: string;
  /** The stronger "teacher" model for nightly learning (OpenAI-compatible). Defaults to the chat model. */
  TEACHER_BASE_URL?: string;
  TEACHER_MODEL?: string;
  /** Secret, only when the teacher is on another provider than the chat model. */
  TEACHER_API_KEY?: string;
  /** Local hour of the nightly learning run (default 3). */
  LEARN_HOUR?: string;
  /** Model calls the nightly run may use (default 120; the free Gemini tier allows about 500 a day). */
  LEARN_MAX_CALLS?: string;
}

const now = () => Date.now();
/** waitUntil keeps a Worker alive about 30 s after the response: the whole cloud answer must fit well inside. */
const ANSWER_BUDGET_MS = 25_000;
/** Time kept back for the Workers AI fallback when the primary model is slow. */
const FALLBACK_RESERVE_MS = 8_000;

// Secrets set from Windows PowerShell arrive with a trailing CR/LF; none of them may contain whitespace.
const SECRET_KEYS = ["TELEGRAM_BOT_TOKEN", "TELEGRAM_USER_ID", "WEBHOOK_SECRET", "EDGE_KEY", "LLM_API_KEY", "BACKUP_LLM_API_KEY", "CALENDAR_ICS_URL", "TEACHER_API_KEY", "GROQ_API_KEY", "OPENROUTER_API_KEY", "IG_ACCESS_TOKEN", "IG_USER_ID", "FB_PAGE_ID", "FB_PAGE_TOKEN", "THREADS_USER_ID", "THREADS_TOKEN", "LINKEDIN_TOKEN", "LINKEDIN_PERSON_URN", "SOCIAL_KEY", "WA_TOKEN", "WA_PHONE_NUMBER_ID", "WA_APP_SECRET", "WA_VERIFY_TOKEN", "YT_CLIENT_ID", "YT_CLIENT_SECRET", "YT_REFRESH_TOKEN", "TIKTOK_CLIENT_KEY", "TIKTOK_CLIENT_SECRET", "TIKTOK_REFRESH_TOKEN"] as const;
export function cleanEnv(env: Env): Env {
  const out: Env = { ...env };
  // no R2 bucket but a KV namespace: photos and videos he schedules are kept in KV instead (free, no card)
  if (!out.MEDIA && out.MEDIA_KV) out.MEDIA = kvMedia(out.MEDIA_KV) as unknown as R2Bucket;
  for (const k of SECRET_KEYS) {
    const v = out[k];
    if (typeof v === "string") (out as unknown as Record<string, string>)[k] = v.trim();
  }
  return out;
}
const timeoutMs = (env: Env) => Number(env.LAPTOP_TIMEOUT_S || 90) * 1000;
const json = (v: unknown, status = 200) => new Response(JSON.stringify(v), { status, headers: { "content-type": "application/json" } });
const unauthorized = () => json({ ok: false, error_code: 401, description: "Unauthorized" }, 401);

/** The laptop's key, from the x-edge-key header (or Authorization: Bearer). Never from the URL. */
function keyOk(req: Request, env: Env): boolean {
  const h = req.headers.get("x-edge-key") || (req.headers.get("authorization") || "").replace(/^Bearer\s+/i, "");
  return !!env.EDGE_KEY && safeEqual(h, env.EDGE_KEY);
}

async function kvGet(env: Env, k: string): Promise<string | null> {
  const r = await env.DB.prepare("SELECT v FROM kv WHERE k = ?").bind(k).first<{ v: string }>();
  return r?.v ?? null;
}
async function kvSet(env: Env, k: string, v: string) {
  await env.DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(k, v).run();
}
async function kvNum(env: Env, k: string): Promise<number | null> {
  const v = await kvGet(env, k);
  return v ? Number(v) : null;
}
const lastSeen = (env: Env) => kvNum(env, "laptop_seen");
/** undefined = this laptop has never sent a heartbeat (older zerobrain): judge it by polling alone. */
async function brainSeen(env: Env): Promise<number | null | undefined> {
  const v = await kvGet(env, "brain_seen");
  return v === null ? undefined : Number(v);
}
async function isOnline(env: Env): Promise<boolean> {
  return laptopOnline(await lastSeen(env), now(), timeoutMs(env), await brainSeen(env));
}
async function heldCount(env: Env): Promise<number> {
  const r = await env.DB.prepare("SELECT COUNT(*) AS n FROM updates WHERE state IN ('queued','held','handed')").first<{ n: number }>();
  return r?.n ?? 0;
}

function tgUrl(env: Env, method: string) {
  return `${env.TELEGRAM_API_BASE || "https://api.telegram.org"}/bot${env.TELEGRAM_BOT_TOKEN}/${method}`;
}
async function tgCall(env: Env, method: string, body: unknown): Promise<Response> {
  return fetch(tgUrl(env, method), { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(body) });
}

/** Long replies go out as several messages (Telegram's limit is 4096 characters); nothing is cut off. */
async function tgSend(env: Env, text: string, markup?: Markup): Promise<boolean> {
  const parts = splitMessage(text, 3600);
  for (const [i, part] of parts.entries()) {
    // buttons go under the last part
    const extra = markup && i === parts.length - 1 ? { reply_markup: lookMarkup(markup) } : {};
    const chat_id = Number(env.TELEGRAM_USER_ID);
    // ZeroBrain's look (style.ts); if Telegram refuses the HTML, the same words go out without marks
    let r = await tgCall(env, "sendMessage", { chat_id, text: look(part), parse_mode: "HTML", disable_web_page_preview: true, ...extra });
    if (r.status === 400) r = await tgCall(env, "sendMessage", { chat_id, text: plainLook(part), disable_web_page_preview: true, ...extra });
    if (!r.ok) {
      console.log("telegram send failed", r.status);
      return false;
    }
  }
  return true;
}

/** Stops the button's loading spinner in the owner's Telegram (best effort). */
async function tgAnswerCallback(env: Env, id: string, text: string) {
  try {
    await tgCall(env, "answerCallbackQuery", { callback_query_id: id, text: text.slice(0, 190) });
  } catch {
    /* the spinner times out by itself */
  }
}

const sleep = (ms: number) => new Promise((res) => setTimeout(res, ms));
function withTimeout<T>(p: Promise<T>, ms: number): Promise<T> {
  return Promise.race([p, new Promise<T>((_, rej) => setTimeout(() => rej(new Error(`timed out after ${ms} ms`)), ms))]);
}

/** The code checks on a cloud chat answer. The price check is MRA's (its notes, its associates): a message that names
 *  only other ventures gets the hidden-plan strip alone, as on the laptop. */
function cloudChecked(answer: string, q: string, turns: Turn[], system: string): string {
  const v = detectVentures(q);
  if (v.length && v.every((x) => x.key !== "mra")) return stripThought(answer);
  return checkAnswer(answer, q, turns.filter((t) => t.role !== "assistant").map((t) => t.text), system);
}

/** His local midnight: engine quotas count his day. */
const dayStart = (env: Env) => localMidnight(now(), tzOff(env));

/** The free engines in the router's order for this kind, inside the answer budget; a ledger row per call. */
function ask(env: Env, messages: Msg[], start: number, o: Omit<AskOpts, "start" | "now" | "dayStart">): Promise<Answer> {
  return askEngines(env, messages, { budgetMs: ANSWER_BUDGET_MS, ...o, start, now, dayStart: dayStart(env) });
}
async function askLLM(env: Env, messages: Msg[], start: number, kind: Kind = "chat"): Promise<string> {
  return (await ask(env, messages, start, { kind })).text;
}

// ---------- shared memory: one D1 memory read and written by the cloud and the laptop ----------

let schemaReady = false;
/** Idempotent, so a deploy never needs a separate migration step. */
async function ensureSchema(env: Env) {
  if (schemaReady) return;
  await env.DB.batch([
    env.DB.prepare("CREATE TABLE IF NOT EXISTS mem_facts (slug TEXT PRIMARY KEY, text TEXT NOT NULL, tags TEXT NOT NULL DEFAULT '', rev INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0, origin TEXT NOT NULL, at INTEGER NOT NULL)"),
    env.DB.prepare("CREATE INDEX IF NOT EXISTS mem_facts_rev ON mem_facts(rev)"),
    env.DB.prepare("CREATE TABLE IF NOT EXISTS mem_turns (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, source TEXT NOT NULL, role TEXT NOT NULL, text TEXT NOT NULL)"),
    env.DB.prepare("CREATE TABLE IF NOT EXISTS reminders (id INTEGER PRIMARY KEY AUTOINCREMENT, due INTEGER NOT NULL, text TEXT NOT NULL, repeat TEXT, created INTEGER NOT NULL, done INTEGER NOT NULL DEFAULT 0)"),
    env.DB.prepare("CREATE INDEX IF NOT EXISTS reminders_due ON reminders(done, due)"),
  ]);
  schemaReady = true;
}

const secretsOf = (env: Env) => [env.TELEGRAM_BOT_TOKEN, env.LLM_API_KEY, env.BACKUP_LLM_API_KEY ?? "", env.EDGE_KEY, env.WEBHOOK_SECRET, env.CALENDAR_ICS_URL ?? "", env.TEACHER_API_KEY ?? "", env.GROQ_API_KEY ?? "", env.OPENROUTER_API_KEY ?? "", env.IG_ACCESS_TOKEN ?? "", env.FB_PAGE_TOKEN ?? "", env.THREADS_TOKEN ?? "", env.LINKEDIN_TOKEN ?? "", env.WA_TOKEN ?? "", env.WA_APP_SECRET ?? "", env.WA_VERIFY_TOKEN ?? "", env.YT_CLIENT_SECRET ?? "", env.YT_REFRESH_TOKEN ?? "", env.TIKTOK_CLIENT_KEY ?? "", env.TIKTOK_CLIENT_SECRET ?? "", env.TIKTOK_REFRESH_TOKEN ?? ""];

async function nextRev(env: Env): Promise<number> {
  const r = await env.DB.prepare("INSERT INTO kv (k, v) VALUES ('mem_rev', '1') ON CONFLICT(k) DO UPDATE SET v = CAST(v AS INTEGER) + 1 RETURNING v").first<{ v: string }>();
  return Number(r?.v ?? 1);
}
async function currentRev(env: Env): Promise<number> {
  return (await kvNum(env, "mem_rev")) ?? 0;
}

/** Add, change or delete (tombstone) one fact. Returns an error text when it is refused. Unchanged facts do not bump
 *  the revision, so a laptop re-sending everything costs nothing. */
async function putFact(env: Env, f: { slug: unknown; text?: unknown; tags?: unknown; deleted?: unknown }, origin: string): Promise<string | null> {
  if (!validSlug(f.slug)) return "invalid name";
  const slug = f.slug;
  const old = await env.DB.prepare("SELECT text, tags, deleted FROM mem_facts WHERE slug = ?").bind(slug).first<{ text: string; tags: string; deleted: number }>();
  if (f.deleted) {
    if (!old || old.deleted) return null;
    await env.DB.prepare("UPDATE mem_facts SET deleted = 1, text = '', rev = ?, origin = ?, at = ? WHERE slug = ?").bind(await nextRev(env), origin, now(), slug).run();
    await factChanged(env, slug, old.text);
    return null;
  }
  const text = redactSecrets(cleanText(String(f.text ?? ""), MEM.maxFact + 1), secretsOf(env));
  if (!text) return "nothing to remember";
  if ([...text].length > MEM.maxFact) return `too long: facts are at most ${MEM.maxFact} chars`;
  const tags = (Array.isArray(f.tags) ? f.tags : String(f.tags ?? "").split(","))
    .map((t) => cleanText(String(t), 24).toLowerCase())
    .filter(Boolean)
    .slice(0, 8)
    .join(",");
  if (old && !old.deleted && old.text === text && old.tags === tags) return null;
  if (!old || old.deleted) {
    const n = await env.DB.prepare("SELECT COUNT(*) AS n FROM mem_facts WHERE deleted = 0").first<{ n: number }>();
    if ((n?.n ?? 0) >= MEM.maxFacts) return `memory is full (${MEM.maxFacts} facts)`;
  }
  await env.DB.prepare(
    "INSERT INTO mem_facts (slug, text, tags, rev, deleted, origin, at) VALUES (?, ?, ?, ?, 0, ?, ?) ON CONFLICT(slug) DO UPDATE SET text = excluded.text, tags = excluded.tags, rev = excluded.rev, deleted = 0, origin = excluded.origin, at = excluded.at",
  )
    .bind(slug, text, tags, await nextRev(env), origin, now())
    .run();
  if (old && !old.deleted && old.text !== text) await factChanged(env, slug, `${old.text} ${text}`);
  return null;
}

/** A remembered fact changed: lessons about the same thing are retired so an old value can't come back. */
async function factChanged(env: Env, slug: string, text: string) {
  if (isLessonSlug(slug)) return;
  try {
    await retireForFact(learnDeps(env), slug, text);
  } catch (e) {
    console.log("lesson check failed", String(e));
  }
}

async function addTurn(env: Env, source: string, role: string, text: string) {
  const t = redactSecrets(String(text ?? ""), secretsOf(env)).trim().slice(0, MEM.maxTurn);
  if (!t || (role !== "user" && role !== "assistant")) return;
  await env.DB.prepare("INSERT INTO mem_turns (at, source, role, text) VALUES (?, ?, ?, ?)").bind(now(), source, role, t).run();
}

/** What the cloud model sees of the shared memory: the facts that matter for this message and the last turns. */
async function memoryContext(env: Env, query: string): Promise<{ facts: Fact[]; turns: Turn[] }> {
  try {
    await ensureSchema(env);
    const facts = await env.DB.prepare("SELECT slug, text, tags, deleted FROM mem_facts WHERE deleted = 0 ORDER BY rev DESC LIMIT ?").bind(MEM.maxFacts).all<Fact>();
    const turns = await env.DB.prepare("SELECT role, text FROM mem_turns ORDER BY id DESC LIMIT 12").all<Turn>();
    return { facts: pickFacts(facts.results.filter((f) => !isLessonSlug(f.slug)), query), turns: turns.results.reverse() };
  } catch (e) {
    console.log("memory unavailable", String(e)); // chat still works without it
    return { facts: [], turns: [] };
  }
}

/** /remember, /forget, /memory, /ventures answered in the cloud (the laptop sees the same facts). */
async function memoryCommand(env: Env, cmd: MemCmd): Promise<string> {
  await ensureSchema(env);
  switch (cmd.op) {
    case "usage":
      return cmd.msg;
    case "remember": {
      const slug = slugify(cmd.name || cmd.text.split(/\s+/).slice(0, 6).join(" "));
      if (!slug) return "❌ could not derive a name; pass one";
      const err = await putFact(env, { slug, text: cmd.text, tags: cmd.tags }, "cloud");
      return err ? `❌ ${err}` : `🧠 remembered as '${slug}' (shared with the laptop)`;
    }
    case "forget": {
      const slug = cmd.name.trim();
      if (!validSlug(slug)) return "❌ invalid fact name";
      const had = await env.DB.prepare("SELECT 1 AS x FROM mem_facts WHERE slug = ? AND deleted = 0").bind(slug).first();
      if (!had) return `no fact named '${slug}' (see /memory)`;
      await putFact(env, { slug, deleted: true }, "cloud");
      return `🗑 forgot '${slug}'`;
    }
    case "list": {
      const rows = await env.DB.prepare("SELECT slug, text FROM mem_facts WHERE deleted = 0 ORDER BY slug LIMIT 25").all<{ slug: string; text: string }>();
      return rows.results.length ? rows.results.map((r) => `${r.slug}: ${r.text.slice(0, 80)}`).join("\n") : "no remembered facts yet. /remember [name:] <fact>";
    }
    case "tidy": {
      // the laptop is off: tidy the shared memory in D1; the copies are forgotten (synced) and kept in a journal
      const journal: Array<{ slug: string; text: string; tags: string; keep: string; at: number }> = JSON.parse((await kvGet(env, "tidy_journal")) ?? "[]");
      if (cmd.restore) {
        const j = journal.find((x) => x.slug === cmd.restore);
        if (!j) return `Nothing set aside as '${cmd.restore}'. /tidy shows what it merged.`;
        const err = await putFact(env, { slug: j.slug, text: j.text, tags: j.tags ? j.tags.split(",") : [] }, "cloud");
        if (err) return `❌ ${err}`;
        await kvSet(env, "tidy_journal", JSON.stringify(journal.filter((x) => x.slug !== j.slug)));
        return `🧠 Brought back '${j.slug}'.`;
      }
      const rows = await env.DB.prepare("SELECT slug, text, tags, rev FROM mem_facts WHERE deleted = 0 ORDER BY rev LIMIT 500").all<{ slug: string; text: string; tags: string; rev: number }>();
      const plan = tidyPlan(rows.results);
      if (!plan.length) return `🧹 Memory is tidy: ${rows.results.length} facts, no repeats.`;
      const bySlug = new Map(rows.results.map((r) => [r.slug, r]));
      for (const p of plan) {
        const f = bySlug.get(p.drop)!;
        journal.push({ slug: f.slug, text: f.text, tags: f.tags, keep: p.keep, at: now() });
        await putFact(env, { slug: p.drop, deleted: true }, "cloud");
      }
      await kvSet(env, "tidy_journal", JSON.stringify(journal.slice(-200)));
      return [`🧹 Merged ${plan.length} repeated fact${plan.length > 1 ? "s" : ""}:`, ...plan.slice(0, 15).map((p) => `• '${p.drop}' was a copy of '${p.keep}'`), "", "Bring one back with /tidy restore <name>."].join("\n");
    }
    case "ventures": {
      const lines = [fullProfile()];
      for (const v of VENTURES) {
        const n = await env.DB.prepare("SELECT COUNT(*) AS n FROM mem_facts WHERE deleted = 0 AND (',' || tags || ',') LIKE ?").bind(`%,${v.key},%`).first<{ n: number }>();
        lines.push(`${v.name}: ${n?.n ?? 0} note(s). Add one: /venture ${v.key} <note>`);
      }
      return lines.join("\n");
    }
  }
}

/** The laptop's sync: it pushes the facts and turns it changed, and pulls everything new from the cloud and from
 *  other devices. One request, key-protected. Cursors are server revisions, so there is no clock skew to worry about. */
async function onMemSync(req: Request, env: Env): Promise<Response> {
  await ensureSchema(env);
  const raw = await req.text();
  if (raw.length > 400_000) return json({ ok: false, description: "too large" }, 413);
  let p: any = {};
  try {
    p = JSON.parse(raw || "{}");
  } catch {
    return json({ ok: false, description: "bad json" }, 400);
  }
  const device = typeof p.device === "string" && /^[a-z0-9-]{1,20}$/.test(p.device) && p.device !== "cloud" ? p.device : "laptop";
  const rejected: Array<{ slug: string; why: string }> = [];
  for (const f of (Array.isArray(p.facts) ? p.facts : []).slice(0, MEM.pushFacts)) {
    const err = await putFact(env, f ?? {}, device);
    if (err) rejected.push({ slug: String(f?.slug ?? ""), why: err });
  }
  for (const t of (Array.isArray(p.turns) ? p.turns : []).slice(0, MEM.pushTurns)) await addTurn(env, device, String(t?.role), String(t?.text ?? ""));
  const sinceRev = Math.max(0, Number(p.rev) || 0);
  const factRows = await env.DB.prepare("SELECT slug, text, tags, deleted, rev FROM mem_facts WHERE rev > ? ORDER BY rev LIMIT ?").bind(sinceRev, MEM.pullMax).all<{ rev: number }>();
  const rev = factRows.results.length >= MEM.pullMax ? factRows.results[factRows.results.length - 1].rev : await currentRev(env);
  const sinceTurn = Math.max(0, Number(p.turn) || 0);
  const maxTurn = (await env.DB.prepare("SELECT COALESCE(MAX(id), 0) AS m FROM mem_turns").first<{ m: number }>())?.m ?? 0;
  let turnRows: Array<{ id: number; at: number; source: string; role: string; text: string }>;
  if (sinceTurn === 0) {
    // a fresh device gets the latest few turns, not a month of history
    turnRows = (await env.DB.prepare("SELECT id, at, source, role, text FROM mem_turns WHERE source != ? ORDER BY id DESC LIMIT ?").bind(device, MEM.firstPullTurns).all<any>()).results.reverse();
  } else {
    turnRows = (await env.DB.prepare("SELECT id, at, source, role, text FROM mem_turns WHERE id > ? AND source != ? ORDER BY id LIMIT ?").bind(sinceTurn, device, MEM.pullMax).all<any>()).results;
  }
  const full = turnRows.length >= MEM.pullMax;
  const turn = full ? turnRows[turnRows.length - 1].id : Math.max(sinceTurn, maxTurn);
  const more = factRows.results.length >= MEM.pullMax || full;
  return json({ ok: true, rev, turn, more, facts: factRows.results, turns: turnRows, rejected });
}

async function memoryHousekeeping(env: Env) {
  await ensureSchema(env);
  await env.DB.prepare("DELETE FROM mem_turns WHERE at < ?").bind(now() - Number(env.MEM_TURN_DAYS || MEM.turnDays) * 86400_000).run();
  await env.DB.prepare("DELETE FROM mem_turns WHERE id <= (SELECT COALESCE(MAX(id), 0) FROM mem_turns) - ?").bind(MEM.rowCap).run();
  await env.DB.prepare("DELETE FROM mem_facts WHERE deleted = 1 AND at < ?").bind(now() - 90 * 86400_000).run();
}

/** The cloud's own replies, kept for the laptop (delivered with its heartbeat) so its memory has no gaps. */
async function logCloudReply(env: Env, updateId: number, question: string, reply: string) {
  await env.DB.prepare("INSERT INTO edge_log (update_id, at, question, reply) VALUES (?, ?, ?, ?)").bind(updateId, now(), question.slice(0, 4000), reply.slice(0, 8000)).run();
}

/** A reply is kept until Telegram has it. If the send fails, the sweep's retry sends this same reply again
 *  instead of running the command a second time (a second reminder, a second job, a second answer row). */
const UNSENT = (updateId: number) => `unsent:${updateId}`;
async function sendSaved(env: Env, updateId: number, text: string, markup?: Markup): Promise<boolean> {
  await kvSet(env, UNSENT(updateId), JSON.stringify({ text, markup: markup ?? null }));
  const sent = await tgSend(env, text, markup);
  if (sent) await env.DB.prepare("DELETE FROM kv WHERE k = ?").bind(UNSENT(updateId)).run();
  return sent;
}
async function resendSaved(env: Env, updateId: number, question: string): Promise<boolean | null> {
  const saved = await kvGet(env, UNSENT(updateId));
  if (saved == null) return null;
  const u = JSON.parse(saved) as { text: string; markup: Markup | null };
  const sent = await tgSend(env, u.text, u.markup ?? undefined);
  if (sent) {
    await env.DB.prepare("DELETE FROM kv WHERE k = ?").bind(UNSENT(updateId)).run();
    await logCloudReply(env, updateId, question, u.text.slice(0, 1500));
  }
  return sent;
}

/** Claim one queued update for the edge (atomic), answer or hold it, and mark it done only once the reply
 *  went out. A failed send puts it back in the queue; a handler killed mid-way is re-queued by the sweep. */
async function edgeHandle(env: Env, updateId: number, body: any) {
  const start = now();
  const claimed = await env.DB.prepare("UPDATE updates SET state = 'edge_working', received_at = ? WHERE update_id = ? AND state IN ('queued','cloud') RETURNING update_id").bind(start, updateId).first();
  if (!claimed) return; // the laptop took it, or another sweep did
  const inc = extractOwner(body, Number(env.TELEGRAM_USER_ID));
  if (!inc) return env.DB.prepare("UPDATE updates SET state = 'ignored' WHERE update_id = ?").bind(updateId).run();
  let sent = false;
  try {
    sent = await answer(env, updateId, inc, start, body);
  } finally {
    // cloud-only work (reminders, photos, PDFs...) is retried by the cloud, never handed to the laptop
    const next = sent ? "edge_done" : cloudRoute(inc) ? "cloud" : "queued";
    await env.DB.prepare("UPDATE updates SET state = ? WHERE update_id = ? AND state = 'edge_working'").bind(next, updateId).run();
  }
}

/** true once a reply reached Telegram (a held message counts: its notice went out and it waits for the laptop). */
async function answer(env: Env, updateId: number, incIn: Incoming, start: number, body?: any): Promise<boolean> {
  // the laptop's /wrong is the cloud's /fix (this path runs only while the laptop is off)
  // a retry of a command that already ran: send the reply it made, never run it again
  const again = await resendSaved(env, updateId, incIn.text);
  if (again != null) return again;
  const fix = incIn.callback == null ? wrongAsFix(incIn.text) : null;
  const inc: Incoming = fix ? { ...incIn, text: fix } : incIn;
  const cr = cloudRoute(inc);
  if (cr) {
    const ok = async (question: string, text: string) => {
      const sent = await sendSaved(env, updateId, text);
      if (sent) await logCloudReply(env, updateId, question, text.slice(0, 1500));
      return sent;
    };
    const okm = async (question: string, out: Out) => {
      if (inc.callback) await tgAnswerCallback(env, inc.callback, "");
      const sent = await sendSaved(env, updateId, out.text, out.markup);
      // a changed menu reaches the phone by itself, once, after the next reply
      if (sent && !(cr.kind === "cloud" && cr.cmd.op === "menu") && (await kvGet(env, "menu_version")) !== MENU_VERSION) {
        if (await tgSend(env, MENU_TEXT.replace("Your buttons are under the chat.", "Your buttons are new. Here is what each one does."), MENU_KEYBOARD)) await kvSet(env, "menu_version", MENU_VERSION);
      }
      // applicants' details stay out of the log the laptop's memory reads
      const asked = cr.kind === "cloud" && cr.cmd.op === "calendarlink" ? "/calendar (link kept private)" : question;
      if (sent) await logCloudReply(env, updateId, asked, out.private ? "(hiring details, kept out of memory)" : out.text.slice(0, 1500));
      return sent;
    };
    // /schedule may carry the photo or video itself, so it gets the whole update
    if (cr.kind === "cloud" && cr.cmd.op === "schedule") return okm(inc.text, await scheduleCommand(schedDeps(env), cr.cmd.arg, body, inc.edited));
    if (cr.kind === "cloud" && cr.cmd.op === "tap") return tapAnswer(env, cr.cmd.arg, inc, body, updateId, start, okm);
    if (cr.kind === "cloud" && cr.cmd.op === "captions") return okm(inc.text || "/captions", await captionsCommand(env, cr.cmd.arg, start));
    if (cr.kind === "cloud" && cr.cmd.op === "mktg") return okm(inc.text || `/${cr.cmd.tool}`, await mktgRun(env, cr.cmd.tool, cr.cmd.arg, start));
    if (cr.kind === "video") {
      // a video he sends opens the posting buttons (postwiz.ts); nothing is posted until he approves each card
      const d: Draft = { kind: "video", message: mediaMessage(body?.message), text: inc.text.trim(), mask: 0, at: now() };
      await kvSet(env, "post_draft", JSON.stringify(d));
      const s = platformsScreen(d, 0) as Extract<WizResult, { kind: "screen" }>;
      return okm(`(sent a video) ${inc.text}`.trim(), { text: s.text, markup: s.markup });
    }
    if (cr.kind === "cloud") return okm(inc.text, await cloudCommand(env, cr.cmd, inc, updateId));
    if (cr.kind === "learn") return okm(inc.text, await learnCommand(env, cr.cmd, inc));
    if (cr.kind === "feedback") return onFeedbackTap(env, cr.up, cr.id, inc, body);
    if (cr.kind === "photo") {
      // the other photos of an album he is scheduling join that post ("wait": its first photo is not in yet)
      const part = await albumPart(schedDeps(env), body);
      if (part === "wait") return false;
      if (part) return okm("(sent a photo for a scheduled post)", part);
    }
    const f = fileOf(body);
    const album = cr.kind === "photo" && body?.message?.media_group_id ? String(body.message.media_group_id) : null;
    if (album && !inc.text.trim() && !inc.edited) {
      // an album: Telegram sends each photo as its own message. Each one is kept; only the first opens the buttons.
      const mid = String(Number(body.message.message_id ?? 0)).padStart(12, "0");
      await env.DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO NOTHING").bind(`album:${album}:${mid}`, JSON.stringify(mediaMessage(body.message))).run();
      const first = await env.DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO NOTHING RETURNING k").bind(`album:${album}`, String(now())).first();
      if (!first) return true; // the first photo of this album already showed the buttons
      await env.DB.prepare("DELETE FROM kv WHERE k LIKE 'album:%' AND k NOT LIKE ?").bind(`album:${album}%`).run(); // older albums
      const d: Draft = { kind: "photo", message: mediaMessage(body.message), text: "", mask: 0, at: now(), album };
      await kvSet(env, "post_draft", JSON.stringify(d));
      return okm("(sent an album of photos)", { text: `📷 An album. Tap Post it to put its photos in one post (a carousel, up to ${ALBUM_MAX} photos).`, markup: { inline_keyboard: [[{ text: "📣 Post it", callback_data: "t:w:p:0" }]] } });
    }
    if (!inc.text.trim() && f && !inc.edited) {
      await kvSet(env, "tap_file", JSON.stringify({ kind: cr.kind, f }));
      const s = fileButtons(cr.kind === "photo" ? "photo" : "document");
      let markup = s.kind === "screen" ? s.markup : undefined;
      if (cr.kind === "photo") {
        // a photo can also be posted: "Post it" opens the same buttons as a video
        const d: Draft = { kind: "photo", message: mediaMessage(body?.message), text: "", mask: 0, at: now() };
        await kvSet(env, "post_draft", JSON.stringify(d));
        markup = { inline_keyboard: [[{ text: "📣 Post it", callback_data: "t:w:p:0" }], ...(((markup as any)?.inline_keyboard as unknown[]) ?? [])] };
      }
      return okm(`(sent ${cr.kind === "photo" ? "a photo" : "a file"})`, { text: s.kind === "screen" ? s.text : "", markup });
    }
    const what = cr.kind === "photo" ? "a photo" : `a file (${f?.name ?? "document"})`;
    const text = await fileAnswer(env, cr.kind, f, inc.text, start);
    // the file's words stay in the cloud: the laptop only learns that a file was asked about
    return ok(`(sent ${what}) ${inc.text}`.trim(), text);
  }
  const r = route(inc);
  const hold = async () => {
    await env.DB.prepare("UPDATE updates SET state = 'held' WHERE update_id = ?").bind(updateId).run();
    const notice = heldText(await heldCount(env), inc);
    if (inc.callback) await tgAnswerCallback(env, inc.callback, "Queued for the laptop");
    await tgSend(env, notice);
    return false; // stays 'held' (the final update only touches 'edge_working'); the laptop gets the message itself
  };
  const reply = async (question: string, text: string) => {
    const ok = await sendSaved(env, updateId, text);
    if (ok) await logCloudReply(env, updateId, question, text);
    return ok;
  };
  // while the laptop is off: its read-only replies from the mirror, and today's posts written here
  if (r.kind === "hold" || r.kind === "chat") {
    const mirror = await loadMirror(env);
    const mr = r.kind === "hold" ? mirrorReply(mirror, inc.text, now()) : null;
    if (mr) return reply(inc.text, mr);
    if (mirror?.posts && !inc.edited && isPostsAsk(inc.text, mirror.posts.skill)) return postsReply(env, updateId, inc.text, mirror);
  }
  switch (r.kind) {
    case "ignore_forward":
      // the forwarded words are someone else's: not logged, not passed on
      return reply("(a forwarded message)", FORWARD_REFUSAL);
    case "status":
      return reply(inc.text, statusText(await lastSeen(env), now(), timeoutMs(env), await heldCount(env), await brainSeen(env)));
    case "help": {
      // /start and /help also switch the tap menu on
      const hire = (await jobOn(env.DB, "hiring").catch(() => false)) ? `\n\n${HIRE_HELP}` : ""; // hiring is off by default
      const text = `${HELP_TEXT}${CLOUD_HELP}\n\n${LEARN_HELP}${hire}${SOCIAL_HELP}\n\n${SPATIAL_HELP}\n\n${PROPERTY_HELP}\n\n${VIDEO_HELP}`;
      const ok = await tgSend(env, text, MENU_KEYBOARD);
      if (ok) await logCloudReply(env, updateId, inc.text, text);
      return ok;
    }
    case "hold": {
      // /stop while the laptop is off: cloud jobs end, and reminders, the brief and new jobs wait until /resume;
      // the laptop gets the same command when it is back (so it stops too, then resumes in order)
      const ctl = stopCommandOf(inc.text);
      if (ctl) {
        await env.DB.prepare("UPDATE updates SET state = 'held' WHERE update_id = ?").bind(updateId).run();
        // the webhook already set the flag (laptop on or off); applying it again changes nothing
        const st = await applyStop(env, ctl, stopAtOf(body) ?? now(), "telegram");
        if (st.stale) {
          // a newer Stop or Start already came in (from the laptop): say what holds now
          await tgSend(env, st.state.stopped ? "Everything is stopped now (a newer Stop came in). Tap Start again to carry on." : "Everything is running now (a newer Start came in). Tap Stop everything to stop.");
        } else if (ctl === "stop") {
          await tgSend(env, `Stopped.${st.ended.length ? ` I ended cloud job${st.ended.length > 1 ? "s" : ""} #${st.ended.join(", #")}.` : ""}\n\nNothing goes out now: no posts, no replies, no reminders, no brief, no cloud jobs, until you tap Start again. Your laptop stops too when it's back.`);
        } else {
          await tgSend(env, "Carrying on. Reminders that came due while I was stopped arrive now.");
        }
        return false;
      }
      return hold();
    }
    case "mem":
      return reply(inc.text, await memoryCommand(env, r.cmd));
    case "chat":
      try {
        // plans and long asks become a cloud job (a few minutes, checked by a second engine); quick asks stay quick
        const kind = kindOf(inc.text, false);
        if ((kind === "plan" || kind === "long") && !inc.edited) {
          const w = await startWork(workDeps(env), inc.text, kind, updateId);
          const sent = await sendSaved(env, updateId, w.text, w.markup);
          if (sent) await logCloudReply(env, updateId, inc.text, w.text);
          return sent;
        }
        const ctx = await memoryContext(env, inc.text);
        const used = await lessonsFor(env, inc.text);
        const learned = (await loadMirror(env))?.kb ?? [];
        const system = withLessons(edgeSystem(inc.text, ctx.facts, learned), used);
        const a = await ask(env, buildMessages(system, ctx.turns, inc.text), start, { kind });
        // a held reply is passed on as it is; any other answer gets the code checks (no unchecked prices, no hidden plan)
        const out = isHoldReply(a.text) ? a.text : cloudChecked(a.text, inc.text, ctx.turns, system);
        if (!out.trim()) return hold(); // nothing left once the hidden plan is out: the laptop gets it
        if (isHoldReply(out)) {
          console.log("model chose HOLD");
          return hold();
        }
        // 👍/👎 under every cloud answer: the main signal the nightly learning runs on
        let aid = 0;
        try {
          aid = await recordAnswer(learnDeps(env), inc.text, out, used);
          // the engine call that answered is judged by his 👍/👎 or /fix on this answer
          if (aid) await linkRef(env.DB, a.row, String(aid));
        } catch (e) {
          console.log("answer not recorded", String(e));
        }
        const text = `☁️ ${out}`;
        const fbk = aid ? feedbackKeyboard(aid) : undefined;
        const related = relatedRows(inc.text);
        const sent = await sendSaved(env, updateId, text, related.length ? afterMarkup(related, fbk) : fbk);
        if (sent) await logCloudReply(env, updateId, inc.edited ? `(edited) ${inc.text}` : inc.text, text);
        if (sent) {
          // both sides remember this exchange: the laptop pulls it with its next sync
          await addTurn(env, "cloud", "user", inc.text);
          await addTurn(env, "cloud", "assistant", out);
        }
        return sent;
      } catch (e) {
        console.log("no cloud answer:", String(e));
        return hold(); // nothing could answer in time: keep it for the laptop instead of losing it
      }
  }
}

// ---------- cloud-only features: reminders, calendar, brief, alerts, /find, voice, photos, documents ----------

const tzOff = (env: Env) => tzOffsetMinutes(env.TZ_OFFSET);
const flag = async (env: Env, k: string, dflt: boolean) => {
  const v = await kvGet(env, k);
  return v === null ? dflt : v === "1";
};

/** A file the owner sent, from Telegram (getFile then download). Refuses files over `max` bytes. */
async function tgFile(env: Env, f: FileRef, max: number): Promise<Uint8Array> {
  if (f.size && f.size > max) throw new Error(`the file is too big (${Math.round(f.size / 1e6)} MB; the limit is ${Math.round(max / 1e6)} MB)`);
  const meta: any = await (await tgCall(env, "getFile", { file_id: f.id })).json();
  const path = meta?.result?.file_path;
  if (typeof path !== "string" || path.includes("..")) throw new Error("Telegram did not give the file");
  const r = await fetch(`${env.TELEGRAM_API_BASE || "https://api.telegram.org"}/file/bot${env.TELEGRAM_BOT_TOKEN}/${path}`);
  if (!r.ok) throw new Error(`download failed (HTTP ${r.status})`);
  const bytes = new Uint8Array(await r.arrayBuffer());
  if (bytes.length > max) throw new Error("the file is too big");
  return bytes;
}

/** Voice note -> text with Workers AI Whisper: Bangla or English only (speech.ts). Both hearings share one 25 s
 *  budget, so a second hearing never runs the Worker past its time. */
async function transcribe(env: Env, bytes: Uint8Array): Promise<Heard> {
  const model = (env.WHISPER_MODEL || "@cf/openai/whisper-large-v3-turbo") as any;
  const until = Date.now() + 25_000;
  const left = () => until - Date.now();
  return hearVoice((input) => withTimeout(env.AI!.run(model, input as any) as Promise<unknown>, Math.min(20_000, Math.max(1_000, left()))), toBase64(bytes), speechMode(env.WHISPER_LANGUAGE), () => left() > 8_000);
}

/** Type out a voice note, then treat it exactly like a typed message (laptop first, the cloud when it is off).
 *  The owner sees what was heard, so a mishearing is caught before anything acts on it. */
async function enrichSpeech(env: Env, updateId: number, body: any) {
  let next = body;
  try {
    const f = fileOf(body);
    if (!f) throw new Error("no file");
    // a recording with the caption "notes" while the laptop is on: the laptop makes the meeting notes from the
    // recording itself (its own whisper), so it gets the file as it came, not a transcript
    if (wantsNotes(body) && (await isOnline(env))) throw new Error("notes: the laptop takes the recording");
    const heard = await transcribe(env, await tgFile(env, f, MAX_VOICE_BYTES));
    if (!heard.ok) {
      // another language, nonsense or nothing: never acted on, not passed on; he says it again or types it
      console.log("voice note not taken:", heard.why, heard.detail);
      if (await tgSend(env, DIDNT_CATCH)) await logCloudReply(env, updateId, "(a voice note)", DIDNT_CATCH);
      await env.DB.prepare("UPDATE updates SET state = 'edge_done' WHERE update_id = ? AND state = 'enriching'").bind(updateId).run();
      return;
    }
    const text = heard.text;
    // a recording with the caption "notes" while the laptop is off: meeting notes made here
    if (wantsNotes(body) && !(await isOnline(env))) {
      let notes: string | null = null;
      try {
        notes = renderNotes((await ask(env, [{ role: "system", content: NOTES_SYSTEM }, { role: "user", content: `Transcript:\n<<<\n${text.slice(0, 30_000)}\n>>>` }], now(), { kind: "write" })).text);
      } catch (e) {
        console.log("cloud notes failed", String(e));
      }
      if (notes && (await tgSend(env, notes))) {
        await logCloudReply(env, updateId, "(a recording with the caption notes)", notes);
        await env.DB.prepare("UPDATE updates SET state = 'edge_done' WHERE update_id = ? AND state = 'enriching'").bind(updateId).run();
        return;
      }
    }
    next = withTranscript(body, text);
    await tgSend(env, `🎤 I heard: "${text.slice(0, 600)}${text.length > 600 ? "…" : ""}"`);
  } catch (e) {
    console.log("transcription failed", String(e));
  }
  // "post it" said while a video or photo waits: the cloud's post buttons take it, laptop on or off
  const posting = next !== body && (await rewritePostWords(env, next));
  const done = await env.DB.prepare("UPDATE updates SET body = ?, state = ?, received_at = ? WHERE update_id = ? AND state = 'enriching' RETURNING update_id")
    .bind(JSON.stringify(next), posting ? "cloud" : "queued", now(), updateId)
    .first();
  if (done && (posting || !(await isOnline(env)))) await edgeHandle(env, updateId, next);
}

/** Workers AI document/image reader (PDF, Office, images...) -> plain text. */
async function toText(env: Env, name: string, mime: string, bytes: Uint8Array): Promise<string> {
  const ai: any = env.AI;
  if (!ai?.toMarkdown) throw new Error("document reading is not available here");
  const res: any = await withTimeout(ai.toMarkdown({ name, blob: new Blob([bytes], { type: mime }) }) as Promise<unknown>, 20_000);
  const one = Array.isArray(res) ? res[0] : res;
  if (!one || one.format === "error") throw new Error(one?.error || "could not read the file");
  return String(one.data ?? "");
}

/** An engine that can see looks at the picture itself; without one, Workers AI describes it in words first. */
async function askAboutPhoto(env: Env, question: string, bytes: Uint8Array, start: number): Promise<string> {
  const messages: Msg[] = [
    { role: "system", content: FILE_SYSTEM },
    { role: "user", content: [{ type: "text", text: question }, { type: "image_url", image_url: { url: `data:image/jpeg;base64,${toBase64(bytes)}` } }] },
  ];
  try {
    return (await ask(env, messages, start, { kind: "vision", budgetMs: ANSWER_BUDGET_MS - FALLBACK_RESERVE_MS })).text;
  } catch (e) {
    console.log("vision:", String(e).slice(0, 200));
  }
  const described = clipDoc(await toText(env, "photo.jpg", "image/jpeg", bytes)).text;
  return askLLM(env, [{ role: "system", content: FILE_SYSTEM }, { role: "user", content: `Description of the picture (made by a vision model):\n<<<\n${described}\n>>>\n\nQuestion: ${question}` }], start, kindOf(question, false));
}

/** Keep what the reader saw on a khatian or DAP report under mouza + dag; with both papers in, add the plot report. */
async function keepPlot(env: Env, caption: string, answer: string): Promise<string> {
  const { text, facts } = splitPlotData(answer, landDocKind(caption), now());
  if (!facts) return text;
  try {
    const typed = parseLandAsk(caption.replace(/^\s*\S+\s*/, ""));
    const file = await savePlotFacts(plotDeps(env), facts, typed);
    if (file?.khatian && file?.dap) return `${text}\n\n${plotReport(file, await loadAcquired((k) => kvGet(env, k)))}`;
    if (file) return `${text}\n\nI saved this for mouza ${file.mouza}, dag ${file.dag}. Send the ${file.khatian ? "DAP report" : "khatian"} too, and I'll check the two against each other.`;
  } catch (e) {
    console.log("plot file:", String(e).slice(0, 200));
  }
  return text;
}

const plotDeps = (env: Env): PlotDeps => ({ kvGet: (k) => kvGet(env, k), kvSet: (k, v) => kvSet(env, k, v), now });

/** Shows a screen in place of the message he tapped (true), so the chat stays short; false when there is none. */
async function editTapped(env: Env, inc: Incoming, body: any, updateId: number, text: string, markup: any): Promise<boolean> {
  const msg = body?.callback_query?.message;
  if (!inc.callback || !msg?.message_id) return false;
  await tgAnswerCallback(env, inc.callback, "");
  const base = { chat_id: msg.chat?.id, message_id: msg.message_id, reply_markup: lookMarkup(markup), disable_web_page_preview: true };
  let res = await tgCall(env, "editMessageText", { ...base, text: look(text), parse_mode: "HTML" });
  if (res.status === 400) res = await tgCall(env, "editMessageText", { ...base, text: plainLook(text) });
  if (!res.ok) return false;
  await logCloudReply(env, updateId, inc.text, text.slice(0, 1500));
  return true;
}

const POST_HOW = [
  "📣 To post, send me the video or the photo right here, with your text or idea as its caption (or none).",
  "",
  "Then tap:",
  "1. Where: Facebook, Instagram, Threads, YouTube, TikTok, or all of them",
  "2. Your text as it is, or captions I write for each platform in MRA's voice",
  "3. When",
  "",
  "Typing works too, for 30 minutes after you send it: \"post on all channels\", \"post it on YouTube\" or \"post it private\".",
  "",
  "Each post then waits for your ✅ Approve tap. Nothing goes out before that.",
].join("\n");

const CAP_NAMES: Record<CapPlatform, string> = { facebook: "Facebook", instagram: "Instagram", threads: "Threads", youtube: "YouTube", tiktok: "TikTok" };

/** Words that mean posting (postwiz.ts postWords), typed or said while a fresh video or photo draft waits (at most
 *  30 minutes old, not finished or cancelled), become "/tap w:say <his words>": the cloud's post buttons answer
 *  them instead of the laptop, which never has the video (30 Dec 2026). Anything else is left as it came.
 *  Switch: POST_WORDS = "off". Returns true when it rewrote the message. */
async function rewritePostWords(env: Env, u: any): Promise<boolean> {
  if (String(env.POST_WORDS ?? "").trim().toLowerCase() === "off") return false;
  const m = u?.message;
  if (!m || typeof m.text !== "string" || Number(m.from?.id) !== Number(env.TELEGRAM_USER_ID)) return false;
  // a reply counts when it answers his own message (the video) or the post buttons; other bot prompts are theirs
  const r = m.reply_to_message;
  if (r && !(Number(r.from?.id) === Number(env.TELEGRAM_USER_ID) || (r.from?.is_bot && JSON.stringify(r.reply_markup ?? {}).includes('"t:w:')))) return false;
  if (MEDIA_KEYS.some((k) => m[k] != null) || FORWARD_KEYS.some((k) => m[k] != null)) return false;
  if (!postWords(m.text)) return false;
  let d: Draft | null = null;
  try {
    d = JSON.parse((await kvGet(env, "post_draft")) || "null") as Draft | null;
  } catch {
    d = null;
  }
  if (!d || !(d.kind === "video" || d.kind === "photo") || now() - d.at > POST_WORDS_TTL_MS) return false;
  m.text = `/tap w:say ${m.text.trim()}`;
  return true;
}

/** A tap in the posting flow (postwiz.ts), or text he typed for it. The last tap makes the usual post cards:
 *  each still waits for its ✅ Approve tap, and test mode still keeps it private. */
async function wizAnswer(env: Env, data: string, inc: Incoming, body: any, updateId: number, start: number, okm: (q: string, out: Out) => Promise<boolean>): Promise<boolean> {
  const raw = await kvGet(env, "post_draft");
  const d = raw ? (JSON.parse(raw) as Draft | null) : null;
  if (!d || now() - d.at > DRAFT_TTL_MS) {
    if (inc.callback) await tgAnswerCallback(env, inc.callback, "");
    return okm(inc.text, { text: "Send the photo or video again, then tap where it should go." });
  }
  // words he typed or said about posting (rewritePostWords): tick what he named, then the usual next screen
  const said = data.match(/^say\s+([\s\S]+)$/);
  if (said) {
    const w = postWords(said[1]);
    if (w) {
      d.mask = wordsMask(d, w);
      if (w.private) d.private = true;
      if (w.trial && d.kind === "video") d.igTrial = w.trial;
      await kvSet(env, "post_draft", JSON.stringify(d));
      const s = wordsScreen(d, w) as Extract<WizResult, { kind: "screen" }>;
      return okm(said[1].slice(0, 300), { text: s.text, markup: s.markup });
    }
    const s = platformsScreen(d, d.mask) as Extract<WizResult, { kind: "screen" }>;
    return okm(said[1].slice(0, 300), { text: s.text, markup: s.markup });
  }
  const typed = data.match(/^(cap|idea)\s+([\s\S]+)$/);
  if (typed) {
    d.text = typed[2].trim().slice(0, 4000);
    await kvSet(env, "post_draft", JSON.stringify(d));
    const s = whenScreen(d, d.mask, typed[1] === "idea" ? "a" : "m") as Extract<WizResult, { kind: "screen" }>;
    return okm(typed[1] === "idea" ? "(typed an idea for the post)" : "(typed the post caption)", { text: s.text, markup: s.markup });
  }
  const tr = data.match(/^r:(\d+):([nma])$/);
  if (tr) d.igTrial = TRIAL_CODES[tr[2] as "n" | "m" | "a"];
  const mk = data.match(/^[pcngr]:(\d+)/);
  if (mk) {
    d.mask = Number(mk[1]) & allMask(d); // a caption typed next carries on with these platforms
    await kvSet(env, "post_draft", JSON.stringify(d));
  }
  const r = wizScreen(data, d);
  switch (r.kind) {
    case "cancel": {
      await kvSet(env, "post_draft", "null");
      const text = "Cancelled. Nothing was posted.";
      return (await editTapped(env, inc, body, updateId, text, undefined)) || okm(inc.text, { text });
    }
    case "screen":
      return (await editTapped(env, inc, body, updateId, r.text, r.markup)) || okm(inc.text, { text: r.text, markup: r.markup });
    case "prompt":
      if (inc.callback) await tgAnswerCallback(env, inc.callback, "");
      return okm(inc.text, { text: PROMPTS[r.which].text, markup: promptMarkup(r.which) });
    case "go":
      return wizPost(env, d, r, inc, start, okm);
  }
}

/** The laptop sends each design it made (a JPEG), one per call; the Worker keeps it for the post buttons. */
async function onPostMedia(req: Request, env: Env): Promise<Response> {
  try {
    const bytes = new Uint8Array(await req.arrayBuffer());
    return json({ ok: true, key: await storeDesign(env, bytes) });
  } catch (e) {
    return json({ ok: false, description: String((e as Error)?.message ?? e).slice(0, 200) }, 400);
  }
}

/** The laptop's designs are kept: open the same post buttons as a photo he sends (where, words, when). Every
 *  post card that comes out still waits for his ✅ Approve tap. */
async function onPostStart(req: Request, env: Env): Promise<Response> {
  const b = (await req.json().catch(() => null)) as { keys?: unknown; text?: unknown } | null;
  const keys = Array.isArray(b?.keys) ? b!.keys.filter((k): k is string => typeof k === "string" && /^[A-Za-z0-9_-]{32}$/.test(k)) : [];
  if (!keys.length || keys.length > 10) return json({ ok: false, description: "give 1 to 10 stored design keys" }, 400);
  const text = typeof b?.text === "string" ? b.text.slice(0, 4000) : "";
  const d: Draft = { kind: "photo", keys, message: {}, text, mask: 0, at: now() };
  await kvSet(env, "post_draft", JSON.stringify(d));
  const s = platformsScreen(d, 0) as Extract<WizResult, { kind: "screen" }>;
  const sent = await tgSend(env, s.text, s.markup);
  return json({ ok: sent });
}

async function wizPost(env: Env, d: Draft, r: Extract<WizResult, { kind: "go" }>, inc: Incoming, start: number, okm: (q: string, out: Out) => Promise<boolean>): Promise<boolean> {
  if (inc.callback) await tgAnswerCallback(env, inc.callback, r.mode === "a" ? "Writing the captions…" : "Making the post cards…");
  const ps = picked(r.mask);
  const deps: SchedDeps = { ...schedDeps(env), stored: new Map() };
  let upd: { message: Record<string, unknown> } = { message: d.message };
  let more: Array<{ message: Record<string, unknown> }> = [];
  if (d.album) {
    const parts = (await env.DB.prepare("SELECT v FROM kv WHERE k LIKE ? ORDER BY k").bind(`album:${d.album}:%`).all<{ v: string }>()).results.map((x) => JSON.parse(x.v) as Record<string, unknown>);
    if (parts.length) {
      upd = { message: parts[0] };
      more = parts.slice(1, ALBUM_MAX).map((m) => ({ message: m }));
    }
  }
  const outs: Out[] = [];
  const missing: string[] = [];
  let caps: Partial<Record<CapPlatform, string>> = {};
  // designs the laptop made are already stored; a photo or video he sent is copied from Telegram
  const priv = { private: !!d.private, igTrial: d.kind === "video" && r.mask & 2 ? (d.igTrial ?? null) : null };
  const queue = (arg: string) => (d.keys?.length ? scheduleStored(deps, arg, d.keys, priv) : scheduleCommand(deps, arg, upd, false, more, priv));
  if (r.mode === "m") {
    outs.push(await queue(scheduleArg(r.when, ps.map((x) => x.code), d.text)));
  } else {
    try {
      caps = parseCaptions(await askLLM(env, captionMessages(d.text, ps.map((x) => x.p)), start), ps.map((x) => x.p));
    } catch (e) {
      console.log("captions failed", String(e).slice(0, 160));
    }
    for (const x of ps) {
      const c = caps[x.p];
      if (!c) missing.push(x.label);
      else outs.push(await queue(scheduleArg(r.when, [x.code], c)));
    }
  }
  for (const o of outs) await tgSend(env, o.text, o.markup);
  const made = outs.filter((o) => !/^Not queued/.test(o.text)).length;
  if (made) await kvSet(env, "post_draft", "null");
  if (made && d.album) await env.DB.prepare("DELETE FROM kv WHERE k LIKE ?").bind(`album:${d.album}%`).run();
  const lines = [made ? `📣 ${made} post card${made > 1 ? "s" : ""} above (${r.whenLabel.toLowerCase()}). Read each one, then tap ✅ Approve. Nothing goes out before that.` : "No post was made. The message above says why."];
  if (missing.length) lines.push(`I couldn't write the caption for ${missing.join(", ")}. Send the video again and pick "Use my text" for ${missing.length > 1 ? "those" : "that one"}.`);
  // the captions ask people to comment a word: offer the checklist reply for it, once, if none is set up
  let markup: Out["markup"];
  const kw = made ? triggerWord([d.text, ...Object.values(caps)]) : null;
  if (kw && !(await hasRule(env.DB, kw).catch(() => true))) {
    lines.push(`Your captions ask people to comment ${kw}. Nothing answers ${kw} yet. One tap sets up the reply: "thanks, here is the checklist" with the link to MRA's checklist page, where the form collects the lead.`);
    markup = kb([[cmdBtn(`🔗 Reply to ${kw} with the checklist`, `/ig checklist ${kw}`)]]);
  }
  return okm(`(posting buttons: ${ps.map((x) => x.label).join(", ")}, ${r.mode === "a" ? "MRA captions" : "his text"}, ${r.whenLabel})`, { text: lines.join("\n\n"), markup });
}

/** /captions <script or idea>: one caption for each platform, in MRA's voice, each in its own message to copy. */
async function captionsCommand(env: Env, arg: string, start: number): Promise<Out> {
  const idea = arg.trim();
  if (!idea) return { text: PROMPTS.captions.text, markup: promptMarkup("captions") };
  let caps: Partial<Record<CapPlatform, string>> = {};
  try {
    caps = parseCaptions(await askLLM(env, captionMessages(idea, CAP_ORDER), start), CAP_ORDER);
  } catch (e) {
    console.log("captions failed", String(e).slice(0, 160));
  }
  const got = CAP_ORDER.filter((p) => caps[p]);
  if (!got.length) return { text: "I couldn't write the captions just now. Try again in a minute." };
  for (const p of got) await tgSend(env, `${CAP_NAMES[p]}:\n\n${caps[p]}`);
  return { text: `✍️ ${got.length} captions above, in MRA's voice. Check every line before you use one.\n\nTo post one: send the video, tap where it goes, then "✏️ Type new text" and paste the caption.` };
}

/** Buttons under a writing tool's answer: the next likely tool (the tools read the owner's text, so each opens its
 *  one-line prompt). */
const MKTG_NEXT: Record<Tool, Array<[string, PromptKind]>> = {
  hooks: [["Script", "script"], ["Call to action", "cta"]],
  script: [["Score it", "score"], ["Other versions", "repurpose"]],
  score: [["Check a caption", "review"], ["Hooks", "hooks"]],
  cta: [["Write captions", "captions"], ["Check a caption", "review"]],
  blogbrief: [["Hooks", "hooks"], ["Script", "script"]],
  repurpose: [["Write captions", "captions"], ["Blog plan", "blogbrief"]],
  review: [["Score it", "score"], ["Write captions", "captions"]],
};

/** /hooks /script /score /cta /blogbrief /repurpose /review (mktg.ts): free AI for content only, rulebook checks in
 *  code, at most 3 calls inside the one answer's time budget. Every message but the last goes out on its own. */
async function mktgRun(env: Env, tool: Tool, arg: string, start: number): Promise<Out> {
  const r = await mktgCommand({ on: (env.MKTG_TOOLS ?? "").trim().toLowerCase() !== "off", ask: (messages, o) => askLLM(env, messages, start, o.kind) }, tool, arg);
  for (const m of r.messages.slice(0, -1)) await tgSend(env, m);
  const rows: Btn[][] = [MKTG_NEXT[tool].map(([label, k]) => promptBtn(label, k))];
  // a call to action with a trigger word: one tap sets up its reply, if nothing answers the word yet
  const kw = tool === "cta" && r.calls ? splitTrigger(arg).word : null;
  if (kw && !(await hasRule(env.DB, kw).catch(() => true))) rows.unshift([cmdBtn(`🔗 Reply to ${kw} with the checklist`, `/ig checklist ${kw}`)]);
  return { text: r.messages.at(-1) ?? "", markup: r.calls ? kb(rows) : undefined };
}

/** A tap in the button menu (tapmenu.ts). Screens replace the message that was tapped, so the chat stays short;
 *  a finished job runs its command and adds next-step, Back and Home buttons under the answer. */
async function tapAnswer(env: Env, arg: string, inc: Incoming, body: any, updateId: number, start: number, okm: (q: string, out: Out) => Promise<boolean>): Promise<boolean> {
  const wait = JSON.parse((await kvGet(env, "tap_wait")) || "null") as { job: string; picks: Pick[] } | null;
  const held = JSON.parse((await kvGet(env, "tap_typed")) || "null") as { job: string; typed: Typed } | null;
  let data = arg.trim();
  if (data.startsWith("w:")) return wizAnswer(env, data.slice(2), inc, body, updateId, start, okm);
  let typed: Typed = held?.typed ?? {};
  const typedVal = data.match(/^typed\s+([\s\S]+)$/)?.[1];
  if (typedVal !== undefined) {
    if (!wait) return okm(inc.text, { text: "I lost track of that question. Tap the job again." });
    typed = held?.job === wait.job ? { ...held.typed } : {};
    typed[wait.picks.length] = typedVal.slice(0, 200);
    await kvSet(env, "tap_typed", JSON.stringify({ job: wait.job, typed }));
    data = `s:${wait.job}:${[...wait.picks, "t"].join(".")}`;
  } else if (/^j:/.test(data)) {
    await kvSet(env, "tap_typed", "null"); // a fresh start of a job forgets values typed for an earlier one
    typed = {};
  }
  const r: TapResult = tapScreen(data, typed);
  const msg = body?.callback_query?.message;
  const show = async (text: string, markup: any) => {
    if (inc.callback && msg?.message_id) {
      await tgAnswerCallback(env, inc.callback, "");
      const base = { chat_id: msg.chat?.id, message_id: msg.message_id, reply_markup: lookMarkup(markup), disable_web_page_preview: true };
      let res = await tgCall(env, "editMessageText", { ...base, text: look(text), parse_mode: "HTML" });
      if (res.status === 400) res = await tgCall(env, "editMessageText", { ...base, text: plainLook(text) });
      if (res.ok) {
        await logCloudReply(env, updateId, inc.text, text.slice(0, 1500));
        return true;
      }
    }
    return okm(inc.text, { text, markup });
  };
  switch (r.kind) {
    case "screen":
      return show(r.text, r.markup);
    case "prompt":
      return okm(inc.text, { text: PROMPTS[r.which].text, markup: promptMarkup(r.which) });
    case "other":
      await kvSet(env, "tap_wait", JSON.stringify({ job: r.job.id, picks: r.picks }));
      if (inc.callback) await tgAnswerCallback(env, inc.callback, "");
      return okm(inc.text, { text: r.text, markup: r.markup });
    case "file": {
      const saved = JSON.parse((await kvGet(env, "tap_file")) || "null") as { kind: "photo" | "doc"; f: any } | null;
      if (!saved) return okm(inc.text, { text: "Send the photo or file again, then tap what to do with it." });
      if (inc.callback) await tgAnswerCallback(env, inc.callback, "Reading it…");
      const text = await fileAnswer(env, saved.kind, saved.f, fileCaption(r.which, r.index), start);
      return okm(`(a ${saved.kind === "photo" ? "photo" : "file"}, tapped: ${fileCaption(r.which, r.index) || "answer it"})`, { text });
    }
    case "run": {
      await kvSet(env, "tap_wait", "null");
      const c = r.command;
      let out: Out;
      const isAgenda = parseCloudCommand(c)?.op === "agenda";
      if (/^\/status\b/i.test(c)) out = await cloudCommand(env, { op: "status" }, inc, updateId);
      else {
        const cc = parseCloudCommand(c);
        const lc = cc ? null : parseLearnCommand(c);
        if (cc && cc.op !== "tap") out = await cloudCommand(env, cc, { ...inc, text: c }, updateId);
        else if (lc) out = await learnCommand(env, lc, { ...inc, text: c });
        else out = { text: `Tap to send: ${c}` };
      }
      // the calendar's own day buttons repeat the menu's next steps, so a tapped calendar answer shows only those
      const own = isAgenda && r.after.length ? undefined : out.markup;
      return okm(c, { ...out, markup: afterMarkup(r.after, own) });
    }
  }
}

/** When the caption names a mouza ("khatian mouza Badda, dag 12"), the acquired-land warning goes first. */
async function landWarning(env: Env, caption: string): Promise<string> {
  const lines = acquiredLines(await loadAcquired((k) => kvGet(env, k)), parseLandAsk(caption).mouza);
  return lines[0]?.startsWith("⚠️") ? lines.join("\n") + "\n" : "";
}

/** RAJUK's acquired land list: the PDF comes from RAJUK's public storage, a free Gemini model reads a few pages
 *  at a time (Gemini's own API, which takes a PDF inline). */
function acqDeps(env: Env): AcqDeps {
  return {
    kvGet: (k) => kvGet(env, k),
    kvSet: (k, v) => kvSet(env, k, v),
    now,
    async getPdf(url) {
      if (!/^https:\/\//.test(url)) throw new Error("not an https address");
      const r = await withTimeout(fetch(url), 30_000);
      if (!r.ok) throw new Error(`the PDF answered ${r.status}`);
      const len = Number(r.headers.get("content-length") || 0);
      if (len > MAX_PDF_BYTES) throw new Error("the PDF is too large");
      return new Uint8Array(await r.arrayBuffer());
    },
    async readPages(pdf, _from, _to, prompt) {
      const key = (env.LLM_API_KEY || "").trim();
      if (!key) throw new Error("no Gemini key");
      const base = /^https:\/\/generativelanguage\.googleapis\.com/.test(env.LLM_BASE_URL || "") || !env.LLM_BASE_URL ? "https://generativelanguage.googleapis.com" : (env.LLM_BASE_URL || "").replace(/\/v1beta(\/openai)?\/?$/, "").replace(/\/+$/, "");
      // Upload the PDF once (Gemini's file store keeps it 48 h) so each call sends a short link, not megabytes.
      const pdfPart = (await geminiFile(env, base, key, pdf).catch((e) => (console.log("rajuk la upload:", String(e).slice(0, 160)), null))) ?? { inline_data: { mime_type: "application/pdf", data: toBase64(pdf) } };
      const models = [...new Set([(env as any).GEMINI_FLASH_MODEL, "gemini-3.8-flash", (env as any).GEMINI_FLASH_LITE_MODEL || env.LLM_MODEL, "gemini-3.5-flash-lite"].map((m) => String(m || "").trim()).filter(Boolean))];
      let last = 0;
      for (const model of models) {
        for (let attempt = 0; attempt < 2; attempt++) {
          const r = await withTimeout(
            fetch(`${base}/v1beta/models/${encodeURIComponent(model)}:generateContent`, {
              method: "POST",
              headers: { "content-type": "application/json", "x-goog-api-key": key },
              body: JSON.stringify({ contents: [{ role: "user", parts: [pdfPart, { text: prompt }] }], generationConfig: { temperature: 0, responseMimeType: "application/json" } }),
            }),
            150_000,
          ).catch((e) => {
            console.log(`rajuk la: ${model} ${String(e).slice(0, 80)}`);
            return null;
          });
          if (!r) {
            last = 504; // slow: count it like a busy answer and try the next model
            break;
          }
          if (r.ok) {
            const j: any = await r.json();
            return (j?.candidates?.[0]?.content?.parts ?? []).map((p: any) => p?.text ?? "").join("");
          }
          last = r.status;
          console.log(`rajuk la: ${model} answered ${r.status}`);
          if (r.status === 404 || r.status === 400) break; // this model can't: try the next one
          if (r.status !== 429 && r.status < 500) throw new Error(`the reader answered ${r.status}`);
          if (attempt === 0) await new Promise((res) => setTimeout(res, 8_000));
        }
      }
      throw new Error(`${last === 429 || last >= 500 ? "busy: " : ""}the reader answered ${last}`);
    },
  };
}

/** Gemini's file store: upload once, reuse the link for 40 hours (kv rajuk_la_file). */
async function geminiFile(env: Env, base: string, key: string, pdf: Uint8Array): Promise<{ file_data: { mime_type: string; file_uri: string } } | null> {
  const cached = JSON.parse((await kvGet(env, "rajuk_la_file")) || "null") as { uri: string; at: number; size: number } | null;
  if (cached && now() - cached.at < 40 * 3_600_000 && cached.size === pdf.byteLength) return { file_data: { mime_type: "application/pdf", file_uri: cached.uri } };
  const start = await withTimeout(
    fetch(`${base}/upload/v1beta/files`, {
      method: "POST",
      headers: {
        "x-goog-api-key": key,
        "X-Goog-Upload-Protocol": "resumable",
        "X-Goog-Upload-Command": "start",
        "X-Goog-Upload-Header-Content-Length": String(pdf.byteLength),
        "X-Goog-Upload-Header-Content-Type": "application/pdf",
        "content-type": "application/json",
      },
      body: JSON.stringify({ file: { display_name: "rajuk-acquired-land" } }),
    }),
    30_000,
  );
  const upUrl = start.headers.get("x-goog-upload-url");
  if (!start.ok || !upUrl || !/^https:\/\//.test(upUrl)) throw new Error(`upload start answered ${start.status}`);
  const done = await withTimeout(
    fetch(upUrl, { method: "POST", headers: { "X-Goog-Upload-Command": "upload, finalize", "X-Goog-Upload-Offset": "0", "content-length": String(pdf.byteLength) }, body: pdf }),
    60_000,
  );
  if (!done.ok) throw new Error(`upload answered ${done.status}`);
  const j: any = await done.json();
  const uri = j?.file?.uri;
  if (typeof uri !== "string" || !/^https:\/\//.test(uri)) throw new Error("upload gave no file link");
  await kvSet(env, "rajuk_la_file", JSON.stringify({ uri, at: now(), size: pdf.byteLength }));
  return { file_data: { mime_type: "application/pdf", file_uri: uri } };
}

async function acqJob(env: Env) {
  try {
    if (await isPaused(env)) return;
    const msg = await acquiredTick(acqDeps(env));
    if (msg) await govSend(env, "alert", "rajuk")(msg);
  } catch (e) {
    console.log("rajuk la failed", String(e).slice(0, 300));
  }
}

/** Answer the owner's question about a photo or document he sent. Errors become a plain sentence. */
async function fileAnswer(env: Env, kind: "photo" | "doc", f: FileRef | null, caption: string, start: number): Promise<string> {
  try {
    if (!f) throw new Error("no file in the message");
    if (kind === "photo") {
      const bytes = await tgFile(env, f, MAX_PHOTO_BYTES);
      if (isFloorPlanCaption(caption)) return await floorPlanAnswer(spatialDeps(env), toBase64(bytes));
      if (isLandDocCaption(caption)) return (await landWarning(env, caption)) + (await keepPlot(env, caption, await askAboutPhoto(env, landDocQuestion(caption), bytes, start)));
      return `🖼 ${await askAboutPhoto(env, caption.trim() || PHOTO_DEFAULT_Q, bytes, start)}`;
    }
    const bytes = await tgFile(env, f, MAX_DOC_BYTES);
    const raw = isPlainTextFile(f) ? new TextDecoder().decode(bytes) : await toText(env, f.name, f.mime, bytes);
    const doc = clipDoc(redactSecrets(raw, secretsOf(env)));
    if (!doc.text) throw new Error("the file has no readable text (a scanned PDF? send it as a photo instead)");
    const q = isLandDocCaption(caption) ? landDocQuestion(caption) : caption.trim() || DOC_DEFAULT_Q;
    // a document is text by now: its kind comes from the question and the file together (a long file is `long`)
    const prompt = `File: ${f.name}\n<<<\n${doc.text}\n>>>\n\nQuestion: ${q}`;
    const asked = await askLLM(env, [{ role: "system", content: FILE_SYSTEM }, { role: "user", content: prompt }], start, kindOf(prompt, false));
    const out = isLandDocCaption(caption) ? await keepPlot(env, caption, asked) : asked;
    const warn = isLandDocCaption(caption) ? await landWarning(env, caption) : "";
    return `${warn}📄 ${out}${doc.clipped ? "\n\n(It is a long file: I read the first part only.)" : ""}`;
  } catch (e) {
    return `I couldn't read that ${kind === "photo" ? "photo" : "file"}: ${String((e as Error)?.message ?? e).slice(0, 200)}.`;
  }
}

async function calendarUrl(env: Env): Promise<string | null> {
  return env.CALENDAR_ICS_URL || (await kvGet(env, "calendar_ics"));
}

async function calendarEvents(env: Env, override?: string) {
  const url = override ?? (await calendarUrl(env));
  if (!url || !/^https:\/\//i.test(url)) return null;
  const r = await fetch(url, { cf: { cacheTtl: 300 } } as any);
  if (!r.ok) throw new Error(`the calendar link answered HTTP ${r.status}`);
  const text = await r.text();
  return parseIcs(text.slice(0, 5_000_000), tzOff(env));
}

/** /calendar <secret iCal link>: test it, keep it in kv (never in the log), and delete his message holding it. */
async function linkCalendar(env: Env, arg: string, updateId: number): Promise<string> {
  const a = calendarArg(arg);
  if (a.kind === "setup") return (await calendarUrl(env)) ? "📅 Your calendar is linked. Tap My day, then Today or This week." : CALENDAR_SETUP;
  if (a.kind === "off") {
    await env.DB.prepare("DELETE FROM kv WHERE k = 'calendar_ics'").run();
    return env.CALENDAR_ICS_URL ? "I removed the link you sent, but a link set on the computer is still in use." : "📅 Your calendar is unlinked. I deleted the link.";
  }
  if (a.kind === "bad") return "That doesn't look like a calendar link. It should start with https:// and end with .ics.\n\n" + CALENDAR_SETUP;
  // take the link out of his chat and out of the stored message, whatever happens next
  try {
    const row = await env.DB.prepare("SELECT body FROM updates WHERE update_id = ?").bind(updateId).first<{ body: string }>();
    const m = JSON.parse(row?.body || "{}")?.message;
    if (m?.message_id) await tgCall(env, "deleteMessage", { chat_id: m.chat?.id, message_id: m.message_id });
    await env.DB.prepare("UPDATE updates SET body = '{}' WHERE update_id = ?").bind(updateId).run();
  } catch (e) {
    console.log("calendar scrub:", String(e).slice(0, 120));
  }
  try {
    const ev = await calendarEvents(env, a.url);
    const start = localMidnight(now(), tzOff(env));
    const week = ev ? eventsBetween(ev, start, start + 7 * 86_400_000, tzOff(env)).length : 0;
    await kvSet(env, "calendar_ics", a.url);
    return `📅 Your calendar is linked. You have ${week} event${week === 1 ? "" : "s"} in the next 7 days. Tap My day, then Today.\n\nI deleted your message with the link, so it stays private.`;
  } catch (e) {
    return `I couldn't open that link: ${String((e as Error)?.message ?? e).slice(0, 120)}. Copy the Secret address in iCal format again and send it. I deleted your message.`;
  }
}

async function agenda(env: Env, from: number, days: number): Promise<string | null> {
  const ev = await calendarEvents(env);
  if (!ev) return null;
  return agendaText(eventsBetween(ev, from, from + days * 86_400_000, tzOff(env)), from, days, tzOff(env));
}

async function remindersList(env: Env): Promise<string> {
  const rows = await env.DB.prepare("SELECT id, due, text, repeat FROM reminders WHERE done = 0 ORDER BY due LIMIT 30").all<{ id: number; due: number; text: string; repeat: string | null }>();
  if (!rows.results.length) return "No reminders yet. Tap New reminder to add one.";
  const off = tzOff(env);
  return ["⏰ Your reminders:", ...rows.results.map((r) => `#${r.id} ${fmtWhen(r.due, now(), off)} ${isJob(r.text) ? jobLabel(r.text) : r.text}${r.repeat ? ` (every ${r.repeat})` : ""}`), "", "Tap Remove under a reminder to delete it."].join("\n");
}

async function findText(env: Env, q: string): Promise<string> {
  const terms = findTerms(q);
  if (!terms.length) return FIND_USAGE;
  const where = (col: string) => terms.map(() => `LOWER(${col}) LIKE ? ESCAPE '\\'`).join(" AND ");
  const binds = terms.map((t) => `%${t}%`);
  const hits: Array<{ at: number; label: string; text: string }> = [];
  const facts = await env.DB.prepare(`SELECT slug, text, at FROM mem_facts WHERE deleted = 0 AND ${where("slug || ' ' || text")} ORDER BY at DESC LIMIT 5`).bind(...binds).all<{ slug: string; text: string; at: number }>();
  for (const f of facts.results) hits.push({ at: f.at, label: `🧠 ${f.slug}`, text: f.text });
  const turns = await env.DB.prepare(`SELECT role, text, at FROM mem_turns WHERE ${where("text")} ORDER BY id DESC LIMIT 6`).bind(...binds).all<{ role: string; text: string; at: number }>();
  for (const t of turns.results) hits.push({ at: t.at, label: t.role === "user" ? "💬 you" : "💬 me", text: t.text });
  const log = await env.DB.prepare(`SELECT question, reply, at FROM edge_log WHERE ${where("question || ' ' || reply")} ORDER BY id DESC LIMIT 4`).bind(...binds).all<{ question: string; reply: string; at: number }>();
  for (const l of log.results) hits.push({ at: l.at, label: "☁️ cloud chat", text: `${l.question} → ${l.reply}` });
  if (!hits.length) return `Nothing found for "${q.trim()}" in your notes or past chats.`;
  const seen = new Set<string>();
  const off = tzOff(env);
  const lines = hits
    .sort((a, b) => b.at - a.at)
    .filter((h) => !seen.has(h.text) && seen.add(h.text))
    .slice(0, 8)
    .map((h) => `${h.label}, ${fmtDay(h.at, off)}: ${snippet(h.text, terms)}`);
  return [`🔎 "${q.trim()}":`, ...lines].join("\n");
}

async function sendBrief(env: Env, send: (t: string, m?: Markup) => Promise<boolean> = (t, m) => tgSend(env, t, m)): Promise<boolean> {
  const off = tzOff(env);
  const t = now();
  const from = localMidnight(t, off);
  let cal: string | null;
  try {
    cal = await agenda(env, from, 1);
  } catch (e) {
    cal = `Could not read the calendar: ${String((e as Error)?.message ?? e).slice(0, 120)}`;
  }
  const rem = await env.DB.prepare("SELECT due, text FROM reminders WHERE done = 0 AND due >= ? AND due < ? ORDER BY due LIMIT 10").bind(from, from + 86_400_000).all<{ due: number; text: string }>();
  const status = statusText(await lastSeen(env), t, timeoutMs(env), 0, await brainSeen(env)).split("\n")[0];
  let text = briefText({ now: t, off, agenda: cal, reminders: rem.results, laptopLine: status.replace(/^\S+\s/, ""), waiting: await heldCount(env) });
  // the free-skill runs since the last brief, one line each
  try {
    const free = await takeBriefLines(env.DB);
    if (free.length) text += `\n\n${free.join("\n")}`;
  } catch (e) {
    console.log("brief lines skipped", String(e));
  }
  // what was learned overnight, once
  try {
    await learnSchema(env.DB);
    const rep = await lastReport(env.DB);
    if (rep && (await kvGet(env, "learn_reported")) !== rep.date) {
      text += `\n\n${reportText(rep)}`;
      await kvSet(env, "learn_reported", rep.date);
    }
  } catch (e) {
    console.log("learning report skipped", String(e));
  }
  return send(text, BRIEF_BUTTONS);
}

/** /remind, /reminders, /unremind, /today, /tomorrow, /week, /brief, /alerts, /find. */
async function cloudCommandText(env: Env, cmd: CloudCmd, inc: Incoming): Promise<string> {
  await ensureSchema(env);
  const off = tzOff(env);
  switch (cmd.op) {
    case "remind": {
      if (inc.edited) return "Edits don't change reminders. Use /reminders and /unremind, then /remind again.";
      if (!cmd.arg) return REMIND_USAGE;
      const w = parseWhen(cmd.arg, now(), off);
      if ("error" in w) return w.error;
      const text = redactSecrets(cleanText(w.rest, 500), secretsOf(env));
      const n = await env.DB.prepare("SELECT COUNT(*) AS n FROM reminders WHERE done = 0").first<{ n: number }>();
      if ((n?.n ?? 0) >= 100) return "You have 100 reminders waiting; remove some with /unremind first.";
      const row = await env.DB.prepare("INSERT INTO reminders (due, text, repeat, created) VALUES (?, ?, ?, ?) RETURNING id").bind(w.due, text, w.repeat, now()).first<{ id: number }>();
      return `⏰ Got it (#${row?.id}): ${fmtWhen(w.due, now(), off)}${w.repeat ? `, then every ${w.repeat}` : ""}, "${text}". It goes off even when the laptop is off.`;
    }
    case "every": {
      // a repeating cloud job: saved as a repeating reminder; when due, the cron starts a cloud job (cloud247.ts)
      if (inc.edited) return "Edits don't change jobs. Use /reminders and /unremind, then /every again.";
      if (!cmd.arg) return EVERY_USAGE;
      const w = parseEvery(cmd.arg, now(), off);
      if ("error" in w) return w.error;
      const ask = redactSecrets(cleanText(w.ask, 480), secretsOf(env));
      const n = await env.DB.prepare("SELECT COUNT(*) AS n FROM reminders WHERE done = 0").first<{ n: number }>();
      if ((n?.n ?? 0) >= 100) return "You have 100 reminders and jobs waiting; remove some with /unremind first.";
      const row = await env.DB.prepare("INSERT INTO reminders (due, text, repeat, created) VALUES (?, ?, ?, ?) RETURNING id").bind(w.due, JOB_PREFIX + ask, w.repeat, now()).first<{ id: number }>();
      return `🛠 Repeating job saved (#${row?.id}): first run ${fmtWhen(w.due, now(), off)}, then every ${w.repeat}, "${ask}". It runs in the cloud, so it works with the laptop off. Remove it with /unremind ${row?.id}.`;
    }
    case "reminders":
      return remindersList(env);
    case "unremind": {
      if (cmd.id === null) return "Which one? /reminders shows the numbers, then /unremind <number>.";
      const r = await env.DB.prepare("UPDATE reminders SET done = 1 WHERE id = ? AND done = 0 RETURNING text").bind(cmd.id).first<{ text: string }>();
      return r ? `🗑 Removed #${cmd.id}: "${isJob(r.text) ? jobAsk(r.text) : r.text}"` : `No reminder #${cmd.id} waiting (see /reminders).`;
    }
    case "agenda": {
      const start = localMidnight(now(), off) + (cmd.from === "tomorrow" ? 86_400_000 : 0);
      try {
        const a = await agenda(env, start, cmd.days);
        if (a === null) return CALENDAR_SETUP;
        const head = cmd.days > 1 ? "📅 The next 7 days" : `📅 ${cmd.from === "tomorrow" ? "Tomorrow" : "Today"}, ${fmtDay(start, off)}`;
        return `${head}\n${a}`;
      } catch (e) {
        return `Could not read your calendar: ${String((e as Error)?.message ?? e).slice(0, 160)}.`;
      }
    }
    case "brief": {
      if (cmd.arg === "now") {
        await sendBrief(env);
        return "That was today's brief. It also comes by itself every morning.";
      }
      const want = onOff(cmd.arg, true);
      const hour = Number(env.BRIEF_HOUR || BRIEF_HOUR_DEFAULT);
      if (want === "show") return `Morning brief is ${(await flag(env, "brief_on", true)) ? "on" : "off"}: calendar, reminders and laptop status at ${hour}:00 each day.`;
      await kvSet(env, "brief_on", want ? "1" : "0");
      return want ? `☀️ Morning brief on: every day at ${hour}:00.` : "Morning brief off. Morning brief now still shows it any time.";
    }
    case "alerts": {
      const want = onOff(cmd.arg, true);
      if (want === "show") return `Laptop alerts are ${(await flag(env, "alerts_on", true)) ? "on" : "off"}: a message after ${ALERT_AFTER_MS / 60000} min offline and when it is back (quiet 23:00 to 08:00).`;
      await kvSet(env, "alerts_on", want ? "1" : "0");
      return want ? "🔔 Laptop alerts on." : "🔕 Laptop alerts off.";
    }
    case "find":
      return findText(env, cmd.q);
    default:
      return "";
  }
}

/** A reply and the buttons under it. */
type Out = { text: string; markup?: Markup; private?: boolean };

async function pendingReminderIds(env: Env): Promise<number[]> {
  const rows = await env.DB.prepare("SELECT id FROM reminders WHERE done = 0 ORDER BY due LIMIT 12").all<{ id: number }>();
  return rows.results.map((r) => r.id);
}

/** Every cloud command, with buttons for the next likely step so he rarely has to type. */
async function cloudCommand(env: Env, cmd: CloudCmd, inc: Incoming, updateId = 0): Promise<Out> {
  await ensureSchema(env);
  switch (cmd.op) {
    case "work":
      return workCommand(env, cmd.arg, inc, updateId);
    case "engines":
      return { text: await enginesText(env, dayStart(env)), markup: kb([[cmdBtn("🔄 Refresh", "/engines"), cmdBtn("🛠 Jobs", "/work")]]) };
    case "cloudjobs":
      return { text: await jobsText(govDeps(env), govDeps(env).pass) };
    case "job":
      return { text: await jobCommand(govDeps(env), cmd.arg) };
    case "hire":
      // hiring is switched off (30 Dec): no roles, no applicants; deleting what is kept still works
      if (!(await jobOn(env.DB, "hiring").catch(() => false)) && !hireAllowedWhileOff(cmd.arg)) return { text: HIRING_OFF, markup: kb([[cmdBtn("Turn hiring on", "/job on hiring")]]) };
      return hireCommand(hireDeps(env), cmd.arg, inc);
    case "chief":
      return chiefCommand(chiefDeps(env), cmd.arg);
    case "ig":
      return igCommand(igDeps(env), cmd.arg, inc.edited);
    case "queue":
      return queueCommand(schedDeps(env), cmd.arg);
    case "captions":
      return captionsCommand(env, cmd.arg, now());
    case "mktg":
      return mktgRun(env, cmd.tool, cmd.arg, now());
    case "posthow":
      return { text: POST_HOW };
    case "place":
      return placeCommand(spatialDeps(env), cmd.arg);
    case "distance":
      return distanceCommand(spatialDeps(env), cmd.arg);
    case "pin":
      return pinCommand(spatialDeps(env), cmd.arg);
    case "pins":
      return pinsList(spatialDeps(env));
    case "map":
      return mapExport(spatialDeps(env));
    case "tour":
      return tourCommand(spatialDeps(env), cmd.arg);
    case "edit":
      return editCommand({ DB: env.DB, now }, cmd.arg);
    case "property": {
      // the Property menu: 3 choices (his rule, 28 Dec); PROPERTY_HELP still lists the typed commands
      const r = tapScreen("a:property") as Extract<TapResult, { kind: "screen" }>;
      return { text: `${PROPERTY_HELP}\n\n${r.text}`, markup: r.markup };
    }
    case "cost":
      return costCommand(propDeps(env), cmd.arg);
    case "emi":
      return emiCommand(cmd.arg);
    case "yield":
      return yieldCommand(cmd.arg);
    case "units":
      return unitsCommand(cmd.arg);
    case "rate":
      return rateCommand(cmd.arg);
    case "fee":
      return feeCommand(cmd.arg);
    case "docs":
      return docsCommand(cmd.arg);
    case "listing":
      return listingCommand(propDeps(env), cmd.arg);
    case "visits":
      return visitsCommand(spatialDeps(env), cmd.arg);
    case "invest":
      return investCommand(cmd.arg);
    case "landcheck":
      if (/^\s*(refresh|update)\s*$/i.test(cmd.arg)) {
        await refreshAcquired(acqDeps(env));
        return { text: "I'll read RAJUK's acquired land list again in the next few minutes, and tell you when it's done." };
      }
      return landcheckCommand(cmd.arg, await loadAcquired((k) => kvGet(env, k)));
    case "calendarlink": {
      // Unlink asks "sure?" first: without the link, Today and This week stop showing his meetings
      if (/^sure\??$/i.test(cmd.arg.trim())) return { text: "Unlink your calendar? Today and This week stop showing your meetings until you link it again.", markup: kb([[cmdBtn("Yes, unlink", "/calendar off"), cmdBtn("No, keep it", "/calendar")]]) };
      const text = await linkCalendar(env, cmd.arg, updateId);
      return { text, markup: text.startsWith("📅 Your calendar is linked. Tap") ? kb([[cmdBtn("Unlink calendar", "/calendar sure")]]) : undefined };
    }
    case "plot":
      return plotCommand(plotDeps(env), cmd.arg, await loadAcquired((k) => kvGet(env, k)), parseLandAsk);
    case "schedule":
      return scheduleCommand(schedDeps(env), cmd.arg, null, inc.edited);
    case "menu":
      await kvSet(env, "menu_version", MENU_VERSION);
      return { text: MENU_TEXT, markup: MENU_KEYBOARD };
    case "more": {
      const r = tapScreen("h") as Extract<TapResult, { kind: "screen" }>; // Home: 3 choices and Settings
      return { text: r.text, markup: r.markup };
    }
    case "status":
      return { text: statusText(await lastSeen(env), now(), timeoutMs(env), await heldCount(env), await brainSeen(env)), markup: ALERT_BUTTONS };
    case "prompt":
      if (!isPromptKind(cmd.which)) return { text: MENU_TEXT, markup: MENU_KEYBOARD };
      return { text: PROMPTS[cmd.which].text, markup: promptMarkup(cmd.which) };
    case "snooze":
      return snooze(env, cmd.id, cmd.arg);
  }
  const text = await cloudCommandText(env, cmd, inc);
  switch (cmd.op) {
    case "remind":
    case "reminders":
    case "unremind":
      return { text, markup: remindersButtons(await pendingReminderIds(env)) };
    case "agenda":
      return { text, markup: AGENDA_BUTTONS };
    case "brief":
      if (cmd.arg === "now") return { text };
      return { text, markup: toggleButtons("/brief", await flag(env, "brief_on", true)) };
    case "alerts":
      return { text, markup: toggleButtons("/alerts", await flag(env, "alerts_on", true)) };
    case "find":
      return { text, markup: kb([[promptBtn("🔎 Search again", "find")]]) };
  }
  return { text };
}

/** /snooze <n> 10m|1h|tomorrow: the reminder comes back later as a one-off (a repeating one keeps its schedule). */
async function snooze(env: Env, id: number | null, arg: string): Promise<Out> {
  if (id === null) return { text: "Which reminder? Tap a snooze button under it." };
  const r = await env.DB.prepare("SELECT text FROM reminders WHERE id = ?").bind(id).first<{ text: string }>();
  if (!r) return { text: `No reminder #${id} any more.` };
  const a = (arg || "10m").trim().toLowerCase();
  const spec = /^\d+(?:\.\d+)?\s*[a-z]+$/.test(a) ? `in ${a}` : a === "tomorrow" ? "tomorrow 9:00" : a;
  const w = parseWhen(`${spec} ${r.text}`, now(), tzOff(env));
  if ("error" in w) return { text: w.error };
  const row = await env.DB.prepare("INSERT INTO reminders (due, text, repeat, created) VALUES (?, ?, NULL, ?) RETURNING id").bind(w.due, r.text, now()).first<{ id: number }>();
  return { text: `😴 Snoozed: ${fmtWhen(w.due, now(), tzOff(env))}, "${r.text}".`, markup: row ? kb([[cmdBtn("❌ Cancel it", `/unremind ${row.id}`)]]) : undefined };
}

// ---------- learning: lessons, ratings, tests ----------

/** Lessons, the stronger "teacher" model and the test runs, wired to this Worker. */
function learnDeps(env: Env): LearnDeps {
  const off = tzOff(env);
  return {
    DB: env.DB,
    now,
    today: () => localDateKey(now(), off),
    hour: () => localParts(now(), off).h,
    learnHour: Number(env.LEARN_HOUR ?? 3),
    maxCalls: Number(env.LEARN_MAX_CALLS || 120),
    teacher: (messages, temperature) => askTeacher(env, messages, temperature),
    student: async (q, lessons, engine) => {
      const ctx = await memoryContext(env, q);
      const system = withLessons(edgeSystem(q, ctx.facts), lessons);
      const a = await ask(env, buildMessages(system, [], q), now(), { kind: kindOf(q, false), first: engine ?? null });
      const held = isHoldReply(a.text);
      // tested the way he is answered: with the same code checks
      return { text: held ? a.text : cloudChecked(a.text, q, [], system), held, row: a.row };
    },
    testEngine: (q) => leastJudged(env, env.DB, kindOf(q, false), now(), dayStart(env)),
    markTest: async (row, pass) => {
      await setVerdictRow(env.DB, row, pass ? 1 : 0, "test");
    },
    weakKinds: () => weakKinds(env.DB, now()),
    putLesson: (slug, topic, text) => putFact(env, { slug, text, tags: lessonTags(topic) }, "learner"),
    dropLesson: async (slug) => {
      await putFact(env, { slug, deleted: true }, "learner");
    },
  };
}

/** The teacher: TEACHER_* settings when set (a stronger model), otherwise the chat model, then Workers AI. */
async function askTeacher(env: Env, rawMessages: Array<{ role: string; content: string }>, temperature: number): Promise<string> {
  // the teacher calls the free engines directly, so it passes the same privacy filter as askEngines (privacy.ts)
  const messages = guardMessages(rawMessages).messages;
  const base = env.TEACHER_BASE_URL || env.LLM_BASE_URL;
  const key = env.TEACHER_API_KEY || env.LLM_API_KEY;
  const model = env.TEACHER_MODEL || env.LLM_MODEL;
  if (base && key && model) {
    try {
      const r = await fetch(`${base.replace(/\/$/, "")}/chat/completions`, {
        method: "POST",
        headers: { "content-type": "application/json", authorization: `Bearer ${key}` },
        body: JSON.stringify({ model, messages, temperature }),
        signal: AbortSignal.timeout(25_000),
      });
      if (r.ok) {
        const j: any = await r.json();
        const c = j?.choices?.[0]?.message?.content;
        if (typeof c === "string" && c.trim()) return c.trim();
      } else console.log("teacher HTTP", r.status, (await r.text()).slice(0, 200));
    } catch (e) {
      console.log("teacher error", String(e).slice(0, 200));
    }
  }
  if (env.AI) {
    const out: any = await withTimeout(env.AI.run((env.WORKERS_AI_MODEL || "@cf/zai-org/glm-4.7-flash") as any, { messages, temperature } as any) as Promise<unknown>, 25_000);
    const c = typeof out?.response === "string" ? out.response : out?.choices?.[0]?.message?.content;
    if (typeof c === "string" && c.trim()) return c.trim();
  }
  throw new Error("no teacher model answered");
}

function withLessons(system: string, lessons: Lesson[]): string {
  return lessons.length ? `${system}\n\n${lessonsBlock(lessons)}` : system;
}

/** The few lessons that match this message (never more than 4); none if anything goes wrong. */
async function lessonsFor(env: Env, q: string): Promise<Lesson[]> {
  try {
    await learnSchema(env.DB);
    return pickLessons(await allLessons(env.DB), q);
  } catch (e) {
    console.log("lessons unavailable", String(e));
    return [];
  }
}

async function learnStatus(env: Env, d: LearnDeps): Promise<Out> {
  const on = await learnOn(env.DB);
  const lessons = await allLessons(env.DB);
  const job = await loadJob(env.DB);
  const rep = await lastReport(env.DB);
  const ev = await kvGet(env, "eval_last");
  const lines = [`🧠 Learning is ${on ? "on" : "paused"}: every night at ${d.learnHour}:00 I review my answers and your 👍/👎, and keep only lessons that pass your tests.`, `Lessons in use: ${lessons.length}.`];
  if (job && job.phase !== "done") lines.push(`Working on it now (${job.kind === "eval" ? "running the tests" : job.phase}).`);
  if (rep) lines.push(`Last run (${rep.date}): ${reportText(rep)}`);
  const tl = await teachLast(env.DB);
  const waiting = (await env.DB.prepare("SELECT COUNT(*) AS n FROM lm_inbox WHERE status = 'wait'").first<{ n: number }>())?.n ?? 0;
  if (tl) lines.push(`🎓 Claude Code last taught on ${localDateKey(tl.at, tzOff(env))}: ${tl.queued} lesson${tl.queued === 1 ? "" : "s"} sent${tl.retired ? `, ${tl.retired} old one${tl.retired === 1 ? "" : "s"} taken back` : ""}${tl.tests ? `, ${tl.tests} new test${tl.tests === 1 ? "" : "s"}` : ""}.`);
  else lines.push("🎓 Claude Code on your laptop teaches every evening once teaching is switched on on the laptop.");
  if (waiting) lines.push(`${waiting} lesson${waiting === 1 ? " is" : "s are"} waiting to be tested.`);
  if (ev) {
    const e = JSON.parse(ev);
    lines.push(`Tests last time: ${e.p}/${e.n} passed.`);
  }
  return { text: lines.join("\n"), markup: learnButtons(on, !!(await lastChangedRun(env.DB))) };
}

/** /good, /bad, /fix, /learn ..., /eval ... */
async function learnCommand(env: Env, cmd: LearnCmd, inc: Incoming): Promise<Out> {
  await ensureSchema(env);
  const d = learnDeps(env);
  await learnSchema(env.DB);
  const retiredLine = (r: string[]) => (r.length ? `\n↩️ I took back a lesson that keeps getting 👎: ${r.map((t) => t.replace(/-/g, " ")).join(", ")}.` : "");
  switch (cmd.op) {
    case "good": {
      const r = await recordFeedback(d, 1, "", null);
      await judge(env, r.aid, 1, "thumb");
      return { text: r.saved ? "👍 Thanks, noted." : "There's no answer of mine to rate yet." };
    }
    case "bad": {
      const r = await recordFeedback(d, -1, cleanText(cmd.note, 1000), null);
      if (!r.saved) return { text: "There's no answer of mine to rate yet." };
      await judge(env, r.aid, 0, "thumb");
      return { text: `👎 Noted. I'll look at it tonight.${retiredLine(r.retired)}`, markup: cmd.note ? undefined : FEEDBACK_FIX_BUTTONS };
    }
    case "fix": {
      if (inc.edited) return { text: "Edits don't change ratings. Send /fix again." };
      if (!cmd.note) return { text: PROMPTS.fix.text, markup: promptMarkup("fix") };
      const r = await recordFeedback(d, -1, redactSecrets(cleanText(cmd.note, 1000), secretsOf(env)), null);
      if (!r.saved) return { text: "There's no answer of mine to correct yet." };
      await judge(env, r.aid, 0, "fix");
      return { text: `✍️ Got it. Tonight this becomes a lesson and a test, so I answer it right next time.${retiredLine(r.retired)}`, markup: kb([[cmdBtn("▶️ Learn it now", "/learn now")]]) };
    }
    case "learn":
      switch (cmd.sub) {
        case "status":
          return learnStatus(env, d);
        case "help":
          return { text: LEARN_HELP, markup: learnButtons(await learnOn(env.DB), !!(await lastChangedRun(env.DB))) };
        case "lessons": {
          const ls = await allLessons(env.DB);
          return { text: lessonsListText(ls), markup: lessonsButtons(ls.map((l) => l.topic)) };
        }
        case "teach": {
          await kvSet(env, "teach_request", String(now()));
          if (await isOnline(env)) return { text: "🎓 Asked Claude Code on your laptop to teach now. It reads everything since it last taught and sends its lessons; I test each one before using it. You'll get a short note when they're in." };
          return { text: "🎓 Your laptop is off, so Claude Code can't teach right now. Everything waits (up to a week) and it catches up as soon as the laptop is back. I still learn on my own every night meanwhile.", markup: kb([[cmdBtn("▶️ Learn now", "/learn now")]]) };
        }
        case "now": {
          const job = await startJob(d, "learn", `manual-${now()}`);
          return { text: job ? `🧠 Learning now from ${job.items.length} answer${job.items.length === 1 ? "" : "s"}. I'll message you when it's done (usually a few minutes).` : "I'm already learning. I'll message you when it's done." };
        }
        case "undo": {
          const run = await lastChangedRun(env.DB);
          if (!run) return { text: "Nothing to take back." };
          const n = await undoRun(d, run, "he asked");
          return { text: `↩️ Took back ${n} change${n === 1 ? "" : "s"}.`, markup: kb([[cmdBtn("📚 Lessons", "/learn lessons")]]) };
        }
        case "on":
        case "off":
          await setLearnOn(env.DB, cmd.sub === "on");
          return { text: cmd.sub === "on" ? "▶️ Learning is on again." : "⏸ Learning paused. Lessons I already have stay in use; Undo last change takes them back.", markup: learnButtons(cmd.sub === "on", !!(await lastChangedRun(env.DB))) };
        case "history": {
          const rows = await env.DB.prepare("SELECT at, action, topic, reason FROM lm_changes ORDER BY id DESC LIMIT 10").all<{ at: number; action: string; topic: string; reason: string }>();
          if (!rows.results.length) return { text: "No changes yet." };
          const off = tzOff(env);
          return { text: ["🧠 Recent changes:", ...rows.results.map((r) => `${fmtDay(r.at, off)} ${r.action} ${r.topic.replace(/-/g, " ")}: ${r.reason}`)].join("\n") };
        }
      }
      return { text: LEARN_HELP };
    case "learn-forget": {
      if (!cmd.topic) return { text: "Which one? /learn lessons shows them with a button each." };
      const ok = await retireLesson(d, lessonSlug(cmd.topic), "he asked", `owner-${now()}`);
      return { text: ok ? `🗑 Dropped the lesson on ${cmd.topic.replace(/-/g, " ")}.` : "No lesson by that name (see /learn lessons).", markup: kb([[cmdBtn("↩️ Undo", "/learn undo"), cmdBtn("📚 Lessons", "/learn lessons")]]) };
    }
    case "eval":
      if (cmd.sub === "run") {
        const job = await startJob(d, "eval", `eval-${now()}`);
        return { text: job ? "🧪 Running your tests now. I'll message you the score." : "A run is already going. I'll message you when it's done." };
      }
      if (cmd.sub === "list") {
        const cs = await activeCases(env.DB, 30);
        const text = cs.length ? ["🧪 Your tests:", ...cs.map((c) => `#${c.id}${c.pinned ? " 🔒" : ""} ${c.q.slice(0, 70)}${c.must.length ? ` (must: ${c.must.join(", ")})` : ""}`)].join("\n") : "No tests yet.";
        return { text, markup: evalListButtons(cs.filter((c) => !c.pinned).map((c) => c.id!)) };
      } else {
        const n = await env.DB.prepare("SELECT COUNT(*) AS n FROM lm_cases WHERE active = 1").first<{ n: number }>();
        const ev = await kvGet(env, "eval_last");
        const last = ev ? `Last run: ${JSON.parse(ev).p}/${JSON.parse(ev).n} passed.` : "Not run yet.";
        return { text: `🧪 ${n?.n ?? 0} test questions. A new lesson is kept only if these still pass; 🔒 safety ones can never be broken. ${last}`, markup: EVAL_BUTTONS };
      }
    case "eval-add": {
      if (!cmd.arg) return { text: PROMPTS.evaladd.text, markup: promptMarkup("evaladd") };
      const c = parseCaseInput(cmd.arg);
      if ("error" in c) return { text: c.error, markup: kb([[promptBtn("➕ Try again", "evaladd")]]) };
      const id = await insertCase(env.DB, { ...c, origin: "owner", pinned: false }, now());
      return { text: `🧪 Test #${id} added.`, markup: EVAL_BUTTONS };
    }
    case "eval-del": {
      if (cmd.id === null) return { text: "Which one?", markup: evalListButtons((await activeCases(env.DB, 30)).filter((c) => !c.pinned).map((c) => c.id!)) };
      const r = await env.DB.prepare("UPDATE lm_cases SET active = 0 WHERE id = ? AND pinned = 0 AND active = 1 RETURNING id").bind(cmd.id).first();
      return { text: r ? `🗑 Test #${cmd.id} removed.` : `No test #${cmd.id} to remove (🔒 safety tests stay).` };
    }
  }
}

/** A 👍/👎 under a cloud answer. */
async function onFeedbackTap(env: Env, up: boolean, id: number, inc: Incoming, body: any): Promise<boolean> {
  await ensureSchema(env);
  const r = await recordFeedback(learnDeps(env), up ? 1 : -1, "", id);
  if (r.saved) await judge(env, id, up ? 1 : 0, "thumb");
  if (inc.callback) await tgAnswerCallback(env, inc.callback, r.saved ? (up ? "👍 Thanks" : "👎 Noted") : "That answer is too old to rate");
  // the chosen button gets a tick; pressing the other one changes the rating
  const msg = body?.callback_query?.message;
  if (r.saved && msg?.message_id) {
    try {
      await tgCall(env, "editMessageReplyMarkup", {
        chat_id: msg.chat?.id,
        message_id: msg.message_id,
        reply_markup: { inline_keyboard: [[{ text: up ? "✓ 👍" : "👍", callback_data: `fb:+:${id}` }, { text: up ? "👎" : "✓ 👎", callback_data: `fb:-:${id}` }]] },
      });
    } catch {
      /* the tick is cosmetic */
    }
  }
  if (r.saved && !up) {
    const extra = r.retired.length ? `\n↩️ I took back a lesson that keeps getting 👎: ${r.retired.map((t) => t.replace(/-/g, " ")).join(", ")}.` : "";
    return tgSend(env, `What should I have said? Tap below and tell me, and I'll learn it tonight.${extra}`, FEEDBACK_FIX_BUTTONS);
  }
  return true;
}

/** His rating becomes the verdict of the engine call behind that answer (a test's or a checker's gives way). */
async function judge(env: Env, aid: number | null, verdict: 0 | 1, why: "thumb" | "fix") {
  if (!aid) return;
  try {
    await setVerdict(env.DB, String(aid), verdict, why);
  } catch (e) {
    console.log("verdict not saved", String(e).slice(0, 200));
  }
}

// ---------- cloud jobs ----------

/** A job's tick may take longer than a chat answer (the cron has minutes, not seconds), but each call stays bounded. */
const WORK_BUDGET_MS = 45_000;
const WORK_CALL_MS = 20_000;

function workDeps(env: Env): WorkDeps {
  return {
    DB: env.DB,
    now,
    ask: (messages, o) => askEngines(env, messages, { ...o, start: now(), budgetMs: WORK_BUDGET_MS, perCallMs: WORK_CALL_MS, now, dayStart: dayStart(env) }),
    context: async (q) => {
      const ctx = await memoryContext(env, q);
      return withLessons(edgeSystem(q, ctx.facts), await lessonsFor(env, q));
    },
    send: (text, markup) => tgSend(env, text, markup),
    read: {
      notes: (q) => findText(env, q),
      calendar: async (which) => {
        const from = localMidnight(now(), tzOff(env)) + (which === "tomorrow" ? 86_400_000 : 0);
        return (await agenda(env, from, which === "week" ? 7 : 1)) ?? "His calendar is not linked, so there is nothing to read.";
      },
      reminders: () => remindersList(env),
      leads: async () => {
        try {
          const rows = await env.DB.prepare("SELECT username, keyword, comment, channel, status, at FROM ig_leads WHERE at >= ? ORDER BY at DESC LIMIT 200").bind(now() - 7 * 86_400_000).all<LeadRow>();
          return leadsText(rows.results);
        } catch {
          return "No leads are stored yet.";
        }
      },
    },
    recordAnswer: (q, a) => recordAnswer(learnDeps(env), q, a, []),
    remember: async (j, reply) => {
      await logCloudReply(env, j.update_id, j.ask, reply.slice(0, 1500));
      await addTurn(env, "cloud", "user", j.ask);
      await addTurn(env, "cloud", "assistant", j.answer);
    },
    hold: async (updateId) => {
      // a typed /work means nothing to the laptop: only a plain message goes back to its queue
      const row = await env.DB.prepare("SELECT body FROM updates WHERE update_id = ?").bind(updateId).first<{ body: string }>();
      const inc = row ? extractOwner(JSON.parse(row.body), Number(env.TELEGRAM_USER_ID)) : null;
      if (!inc || inc.text.trim().startsWith("/")) return null;
      await env.DB.prepare("UPDATE updates SET state = 'held' WHERE update_id = ?").bind(updateId).run();
      return heldText(await heldCount(env));
    },
  };
}

/** /work <ask> starts a job, /work stop [n] stops, /work alone lists them. */
async function workCommand(env: Env, arg: string, inc: Incoming, updateId: number): Promise<Out> {
  const d = workDeps(env);
  if (!arg) return workListText(d);
  const stop = /^stop(?:\s+#?(\d+))?$/i.exec(arg);
  if (stop) {
    const r = await stopWork(d, stop[1] ? Number(stop[1]) : null);
    return { text: r.text, markup: kb([[cmdBtn("🛠 Jobs", "/work")]]) };
  }
  if (inc.edited) return { text: "Edits don't start jobs. Send /work again." };
  const text = redactSecrets(cleanText(arg, 8000), secretsOf(env));
  // he asked for a job, so a plain chat-like ask is treated as a plan (it gets a plan and a check)
  const k = kindOf(text, false);
  const w = await startWork(d, text, k === "chat" ? "plan" : k, updateId);
  return { text: w.text, markup: w.markup };
}

/** The laptop's newest mirror (src/brain/mirror.rs), or null. */
async function loadMirror(env: Env): Promise<Mirror | null> {
  try {
    const raw = await kvGet(env, "mirror");
    return raw ? parseMirror(JSON.parse(raw)) : null;
  } catch {
    return null;
  }
}

/** POST /edge/mirror: the laptop's read-only replies and posts kit, kept for while it is off. */
async function onMirror(req: Request, env: Env): Promise<Response> {
  let raw: unknown;
  try {
    raw = await req.json();
  } catch {
    return json({ ok: false, description: "bad json" }, 400);
  }
  const m = parseMirror(raw);
  if (!m) return json({ ok: false, description: "not a mirror" }, 400);
  const text = JSON.stringify(m);
  if (text.length > 900_000) return json({ ok: false, description: "too big" }, 413);
  await ensureSchema(env);
  await kvSet(env, "mirror", text);
  return json({ ok: true });
}

/** Today's posts while the laptop is off (src/offline.ts cloudPosts). */
async function postsReply(env: Env, updateId: number, question: string, m: Mirror): Promise<boolean> {
  const servedAt = Number((await kvGet(env, "posts_served")) ?? 0) || 0;
  const r = await cloudPosts(m.posts!, {
    now: now(),
    servedAt,
    write: async (messages) => {
      try {
        return (await ask(env, messages, now(), { kind: "write" })).text;
      } catch {
        return null;
      }
    },
  });
  if (r.served) await kvSet(env, "posts_served", String(r.served));
  let sent = false;
  for (const t of r.messages) sent = (await tgSend(env, t)) || sent;
  if (sent) await logCloudReply(env, updateId, question, r.messages.join("\n\n").slice(0, 8000));
  return sent;
}

/** The one global stop (safety.ts): set by /stop from Telegram or the laptop, cleared by /resume. */
async function isPaused(env: Env): Promise<boolean> {
  return isStopped(env.DB);
}

/** /stop or /resume, from Telegram or relayed by the laptop. A stop ends the running cloud jobs too. Sends nothing. */
async function applyStop(env: Env, which: "stop" | "resume", at: number, by: StopBy) {
  const r = await setStop(env.DB, which === "stop", at, by, now());
  const ended = which === "stop" && !r.stale ? (await stopWork(workDeps(env), null)).stopped : [];
  if (r.changed) console.log(which === "stop" ? "stopped by" : "resumed by", by);
  return { ...r, ended };
}

/** The sender for messages automatic jobs make (safety.ts): limits, quiet hours, the stop and the job switches. */
function govDeps(env: Env): GovDeps {
  return { DB: env.DB, now, off: tzOff(env), raw: (t, m) => tgSend(env, t, m as Markup | undefined), pass: (env.GOVERNOR || "").trim().toLowerCase() === "pass" };
}
const govSend = (env: Env, cls: MsgClass, job: JobName) => (t: string, m?: Markup) => governedSend(govDeps(env), cls, job, t, m);

/** Every minute: the running cloud job moves one step; old jobs and ledger rows go. */
async function workJob(env: Env) {
  try {
    await ensureSchema(env);
    if (!(await isPaused(env)) && (await jobOn(env.DB, "work"))) await workTick(workDeps(env));
  } catch (e) {
    console.log("work tick failed", String(e).slice(0, 300));
  }
  await workHousekeeping(env);
}
async function workHousekeeping(env: Env) {
  try {
    await workSchema(env.DB);
    await env.DB.prepare("DELETE FROM work_jobs WHERE state IN ('done','stopped','failed') AND at < ?").bind(now() - 30 * 86_400_000).run();
    await ledgerHousekeeping(env.DB, now());
  } catch (e) {
    console.log("work housekeeping failed", String(e).slice(0, 200));
  }
}

/** Every minute: moves the nightly learning (or a test run) forward a little. */
async function learnJob(env: Env) {
  try {
    await ensureSchema(env);
    if (await isPaused(env)) return;
    const msg = await learnTick(learnDeps(env));
    if (msg) await govSend(env, "digest", "learning")(msg, msg.startsWith("🧪") ? EVAL_BUTTONS : learnButtons(await learnOn(env.DB), !!(await lastChangedRun(env.DB))));
  } catch (e) {
    console.log("learning failed", String(e).slice(0, 300));
  }
}

/** Every minute: send reminders that are due (laptop on or off). Each is claimed before it is sent, so two
 *  overlapping sweeps never send it twice. */
async function fireReminders(env: Env) {
  await ensureSchema(env);
  if (await isPaused(env)) return; // they stay due and arrive after /resume
  const due = await env.DB.prepare("SELECT id, due, text, repeat FROM reminders WHERE done = 0 AND due <= ? ORDER BY due LIMIT 20").bind(now()).all<{ id: number; due: number; text: string; repeat: string | null }>();
  for (const r of due.results) {
    const next = nextRepeat(r.due, (r.repeat as any) ?? null, now());
    const claim = next
      ? await env.DB.prepare("UPDATE reminders SET due = ? WHERE id = ? AND due = ? AND done = 0 RETURNING id").bind(next, r.id, r.due).first()
      : await env.DB.prepare("UPDATE reminders SET done = 1 WHERE id = ? AND done = 0 RETURNING id").bind(r.id).first();
    if (!claim) continue;
    const late = now() - r.due > 10 * 60_000 ? ` (due ${fmtWhen(r.due, now(), tzOff(env))})` : "";
    if (isJob(r.text)) {
      // a repeating cloud job (/every): the cron does the work; the answer arrives when the job is done.
      // With cloud work jobs switched off (/job off work) this run is skipped; the next repeat is still kept.
      if (!(await jobOn(env.DB, "work"))) {
        console.log("repeating job skipped: work is off", r.id);
        continue;
      }
      const ask = jobAsk(r.text);
      const w = await startWork(workDeps(env), ask, kindOf(ask, false), 0);
      await tgSend(env, `🛠 Your repeating job #${r.id} started${late}: "${ask}"\n${w.text}`, w.markup);
      continue;
    }
    await tgSend(env, `⏰ Reminder: ${r.text}${late}`, firedReminderButtons(r.id));
  }
  await env.DB.prepare("DELETE FROM reminders WHERE done = 1 AND due < ?").bind(now() - 30 * 86_400_000).run();
}

async function morningBrief(env: Env) {
  const off = tzOff(env);
  const hour = Number(env.BRIEF_HOUR || BRIEF_HOUR_DEFAULT);
  if (!briefDue(now(), off, hour, await kvGet(env, "brief_date"), await flag(env, "brief_on", true))) return;
  if (await isPaused(env)) return;
  await kvSet(env, "brief_date", localDateKey(now(), off)); // claimed first: never twice in a day
  await sendBrief(env, govSend(env, "digest", "brief"));
}

async function laptopAlerts(env: Env) {
  if (await isPaused(env)) return;
  const alerted = (await kvGet(env, "down_alerted")) === "1";
  const step = alertStep({ on: await flag(env, "alerts_on", true), online: await isOnline(env), lastSeen: await lastSeen(env), alerted, now: now(), off: tzOff(env) });
  if (step.alerted !== alerted) await kvSet(env, "down_alerted", step.alerted ? "1" : "0");
  if (step.send) await govSend(env, "alert", "alerts")(step.send, ALERT_BUTTONS);
}

// ---------- hiring (hiring.ts) ----------

/** Places, maps, floor plans and 3D tours (spatial.ts). */
function spatialDeps(env: Env): SpatialDeps {
  return {
    DB: env.DB,
    now,
    base: async () => (await kvGet(env, "public_base")) ?? null,
    vision: async (system, question, b64) =>
      (
        await ask(
          env,
          [
            { role: "system", content: system },
            { role: "user", content: [{ type: "text", text: question }, { type: "image_url", image_url: { url: `data:image/jpeg;base64,${b64}` } }] },
          ],
          now(),
          { kind: "vision", budgetMs: FLOORPLAN_BUDGET_MS, perCallMs: FLOORPLAN_CALL_MS },
        )
      ).text,
  };
}

function propDeps(env: Env): PropDeps {
  return {
    DB: env.DB,
    now,
    write: async (system, prompt) => (await ask(env, [{ role: "system", content: system }, { role: "user", content: prompt }], now(), { kind: "write" })).text,
  };
}

function hireDeps(env: Env): HireDeps {
  return { env, now, off: tzOff(env), dayStart: () => dayStart(env), send: (t, m) => tgSend(env, t, m), salt: env.EDGE_KEY, digestHour: Number(env.BRIEF_HOUR || BRIEF_HOUR_DEFAULT) };
}

// ---------- department chiefs (chief.ts) ----------

function chiefDeps(env: Env): ChiefDeps {
  return { DB: env.DB, now, off: tzOff(env), paused: () => isPaused(env) };
}

/** Every minute: the weekly official-feeds check reads at most one feed (off until /chief radar on). */
async function chiefJob(env: Env) {
  try {
    await radarTick(chiefDeps(env));
  } catch (e) {
    console.log("chief radar failed", String(e).slice(0, 300));
  }
}

/** Every minute: score a couple of new applications, delete what is past its date, and the morning digest. */
async function hiringJob(env: Env) {
  try {
    if (await isPaused(env)) return;
    // switched off (the default since 30 Dec): nothing is scored or sent, but decided applications are still
    // deleted on their date, as the apply page promises
    if (!(await jobOn(env.DB, "hiring"))) return void (await retentionSweep(hireDeps(env)));
    const d: HireDeps = { ...hireDeps(env), send: govSend(env, "digest", "hiring") };
    await hireTick(d);
    await morningDigest(d);
  } catch (e) {
    console.log("hiring failed", String(e).slice(0, 300));
  }
}

// ---------- Instagram replies and the post queue (instagram.ts, scheduler.ts) ----------

function igDeps(env: Env): IgDeps {
  return {
    DB: env.DB,
    env,
    now,
    off: tzOff(env),
    send: (t, m) => tgSend(env, t, m),
    ask: (messages, o) => askEngines(env, messages, { ...o, start: now(), budgetMs: WORK_BUDGET_MS, perCallMs: WORK_CALL_MS, now, dayStart: dayStart(env) }),
    // a draft may only use what he wrote down: his matching notes and his lessons
    context: async (q) => {
      const ctx = await memoryContext(env, q);
      const facts = ctx.facts.map((f) => `- ${f.text}`).join("\n");
      const lessons = lessonsBlock(await lessonsFor(env, q));
      return [facts ? `The owner's notes:\n${facts}` : "The owner's notes: none match this message.", lessons].filter(Boolean).join("\n\n");
    },
  };
}

function schedDeps(env: Env): SchedDeps {
  return {
    DB: env.DB,
    env,
    now,
    off: tzOff(env),
    send: (t, m) => tgSend(env, t, m),
    tgFile: (f, max) => tgFile(env, f, max),
    origin: async () => env.PUBLIC_URL?.trim() || (await kvGet(env, "public_base")),
  };
}

/** The kv key of the last minute with no Instagram, Facebook and WhatsApp round (never two minutes in a row). */
const POLL_SKIP_KEY = "poll_skipped_min";

/** How many outgoing calls this minute's Instagram, Facebook and WhatsApp round may make (instagram.ts). Decided
 *  before any job starts, because the jobs run side by side and a daily job claims its day first thing. A daily job
 *  (the brief, the hiring digest, the lead digest, the start of the nightly learning, the 08:00 send of what the
 *  quiet hours held) never shares a minute with a full round: that minute has no round, and the new comments and
 *  messages are read the minute after. Never two minutes in a row: the second gets a small round. While the
 *  nightly learning runs (up to 8 AI calls a minute), the round is small too. Nothing is dropped either way. */
export async function pollMode(env: Env): Promise<number> {
  const t = now();
  const off = tzOff(env);
  const today = localDateKey(t, off);
  const h = localParts(t, off).h;
  const briefHour = Number(env.BRIEF_HOUR || BRIEF_HOUR_DEFAULT);
  const due =
    ((await jobOn(env.DB, "brief")) && briefDue(t, off, briefHour, await kvGet(env, "brief_date"), await flag(env, "brief_on", true))) ||
    ((await jobOn(env.DB, "hiring")) && briefDue(t, off, briefHour, await kvGet(env, "hire_digest_date"), true)) ||
    ((await jobOn(env.DB, "replies")) && h >= Number(env.IG_DIGEST_HOUR ?? 20) && (await kvGet(env, "ig_digest_date")) !== today) ||
    ((await jobOn(env.DB, "learning")) && h === Number(env.LEARN_HOUR ?? 3) && (await kvGet(env, "learn_date")) !== today && (await learnOn(env.DB))) ||
    (!isQuiet(t, off) && !!(await env.DB.prepare("SELECT 1 AS x FROM gov_outbox WHERE state = 'held' LIMIT 1").first().catch(() => null)));
  const minute = Math.floor(t / 60_000);
  const skippedLast = (await kvGet(env, POLL_SKIP_KEY)) === String(minute - 1);
  if (due && !skippedLast) {
    await kvSet(env, POLL_SKIP_KEY, String(minute));
    return 0;
  }
  if (due) return SOCIAL_TICK_CALLS_REDUCED;
  const learning = JSON.parse((await kvGet(env, "learn_job")) ?? "null") as { phase?: string } | null;
  return learning && learning.phase !== "done" ? SOCIAL_TICK_CALLS_REDUCED : SOCIAL_TICK_CALLS;
}

/** Every minute: answer Instagram comments and DMs, publish what is due. Each is off until its secrets are set. */
async function socialJob(env: Env, calls = SOCIAL_TICK_CALLS) {
  for (const [name, sw, job] of [
    ["instagram", "replies", () => igTick({ ...igDeps(env), send: govSend(env, "inbox", "replies") }, calls)],
    ["post queue", "posting", () => schedTick({ ...schedDeps(env), send: govSend(env, "inbox", "posting") })],
  ] as const) {
    try {
      if ((await isPaused(env)) || !(await jobOn(env.DB, sw))) continue;
      await job();
    } catch (e) {
      console.log(`${name} failed`, String(e).slice(0, 300));
    }
  }
}

/** Sends the bottom buttons once after the menu changed. The version is marked first, so two messages at once
 *  never send it twice; a failed send unmarks it for the next message. */
async function newMenuOnce(env: Env) {
  try {
    if ((await kvGet(env, "menu_version")) === MENU_VERSION) return;
    await kvSet(env, "menu_version", MENU_VERSION);
    if (!(await tgSend(env, MENU_TEXT.replace("Your buttons are under the chat.", "Your buttons are new. Here is what each one does."), MENU_KEYBOARD))) await kvSet(env, "menu_version", "");
  } catch (e) {
    console.log("menu:", String(e).slice(0, 120));
  }
}

/** When he typed it (Telegram's own time), so a late relay of an older /stop never undoes a newer /resume. A button
 *  press has no time of its own: null (the time it arrived is used). */
function stopAtOf(u: any): number | null {
  const d = Number(u?.message?.date ?? u?.edited_message?.date);
  return Number.isFinite(d) && d > 0 ? d * 1000 : null;
}

/** The laptop's side of the one stop (key: EDGE_KEY, like /edge/heartbeat). GET: the state. POST {"op":"stop"|"resume","at":ms}:
 *  applies it (newest wins). POST {"op":"job","name":"brief","on":false}: a job switch. Sends no message. */
async function onCtl(req: Request, env: Env): Promise<Response> {
  if (req.method === "POST") {
    let p: any = {};
    try {
      p = await req.json();
    } catch {
      return json({ ok: false, error_code: 400, description: "not JSON" }, 400);
    }
    if (p?.op === "stop" || p?.op === "resume") {
      const at = Number(p.at);
      const r = await applyStop(env, p.op, Number.isFinite(at) && at > 0 ? at : now(), "laptop");
      return json({ ok: true, ...r.state, changed: r.changed, stale: r.stale, ended: r.ended });
    }
    if (p?.op === "job") {
      const j = jobOfName(String(p.name ?? ""));
      if (!j || typeof p.on !== "boolean") return json({ ok: false, error_code: 400, description: "job needs a known name and on: true|false" }, 400);
      await jobCommand(govDeps(env), `${p.on ? "on" : "off"} ${j}`);
    } else return json({ ok: false, error_code: 400, description: "op must be stop, resume or job" }, 400);
  } else if (req.method !== "GET") return json({ ok: false, error_code: 405, description: "GET or POST" }, 405);
  const st = await stopState(env.DB);
  const off: string[] = [];
  for (const j of JOB_LIST) if (!(await jobOn(env.DB, j))) off.push(j);
  return json({ ok: true, ...st, jobs_off: off });
}

async function onWebhook(req: Request, env: Env, ctx: ExecutionContext): Promise<Response> {
  if (!safeEqual(req.headers.get("x-telegram-bot-api-secret-token") || "", env.WEBHOOK_SECRET)) return new Response("forbidden", { status: 403 });
  let u: any;
  try {
    u = await req.json();
  } catch {
    return new Response("bad json", { status: 400 });
  }
  if (typeof u?.update_id !== "number") return new Response("ok");
  // a menu tap or a reply to one of the bot's one-line prompts becomes the command it stands for
  // plain words ("remind me in 2 hours to ...", "what's on today") become the command they mean
  // words about posting while a video or photo waits for its buttons open those buttons (not the laptop)
  if (!rewriteTaps(u) && !(await rewritePostWords(env, u))) rewritePlainWords(u);
  // his reply to an Instagram draft's Edit prompt becomes /ig send <id> <his words>
  rewriteIgEdit(u);
  const inc = extractOwner(u, Number(env.TELEGRAM_USER_ID));
  // /stop and /resume act on the cloud at once, laptop on or off; the laptop still gets the message and answers it
  const ctl = inc && !inc.forwarded ? stopCommandOf(inc.text) : null;
  if (ctl) await applyStop(env, ctl, stopAtOf(u) ?? now(), "telegram");
  // voice notes are typed out first ('enriching' is invisible to the laptop); cloud-only commands, photos and
  // documents are answered here whether or not the laptop is on ('cloud' is invisible to the laptop too)
  const speech = isSpeech(inc, u) && !!env.AI;
  const cloud = !!inc && !speech && !!cloudRoute(inc);
  const state = !inc ? "ignored" : speech ? "enriching" : cloud ? "cloud" : "queued";
  const ins = await env.DB.prepare("INSERT OR IGNORE INTO updates (update_id, body, state, received_at) VALUES (?, ?, ?, ?)")
    .bind(u.update_id, JSON.stringify(u), state, now())
    .run();
  if (!ins.meta?.changes && (speech || cloud)) return new Response("ok"); // Telegram redelivered it
  if (speech) {
    ctx.waitUntil(enrichSpeech(env, u.update_id, u));
  } else if (cloud) {
    ctx.waitUntil(edgeHandle(env, u.update_id, u));
  } else if (inc && (inc.forwarded || !(await isOnline(env)))) {
    // Answer Telegram at once (it gives up after a while and redelivers); the reply is sent in the background.
    ctx.waitUntil(edgeHandle(env, u.update_id, u));
  }
  // a changed menu reaches the phone with his next message, also when the laptop answers it
  if (inc && !cloud && !inc.callback && ins.meta?.changes) ctx.waitUntil(newMenuOnce(env));
  return new Response("ok");
}

async function onGetUpdates(req: Request, env: Env, url: URL): Promise<Response> {
  let p: any = {};
  if (req.method === "POST") {
    try {
      p = await req.json();
    } catch {
      p = {};
    }
  }
  const offset = Number(p.offset ?? url.searchParams.get("offset") ?? 0);
  const waitS = Math.min(Number(p.timeout ?? url.searchParams.get("timeout") ?? 0), 25);
  // once per poll (not every loop turn): ~1 write per 25 s instead of one every 2.5 s
  await kvSet(env, "laptop_seen", String(now()));
  // Like Telegram: an offset confirms only what was handed out before. A row that went back to the queue
  // (failed cloud reply, cut-off handler) is returned even below the offset, so it is never acked unseen.
  if (offset > 0) await env.DB.prepare("UPDATE updates SET state = 'delivered' WHERE update_id < ? AND state = 'handed'").bind(offset).run();
  const deadline = now() + waitS * 1000;
  for (;;) {
    const rows = await env.DB.prepare(
      "SELECT update_id, body FROM updates WHERE state IN ('queued','held') OR (state = 'handed' AND update_id >= ?) ORDER BY update_id LIMIT 100",
    ).bind(offset).all<{ update_id: number; body: string }>();
    if (rows.results.length || now() >= deadline) {
      if (rows.results.length) {
        const ids = rows.results.map((r) => r.update_id);
        await env.DB.prepare(`UPDATE updates SET state = 'handed', received_at = ? WHERE state IN ('queued','held') AND update_id IN (${ids.map(() => "?").join(",")})`).bind(now(), ...ids).run();
      }
      return json({ ok: true, result: rows.results.map((r) => JSON.parse(r.body)) });
    }
    await sleep(2500);
  }
}

/** The brain's heartbeat (sent by zerobrain itself, not its poller). Answers with the cloud replies after `after`. */
/** Claude Code on the laptop asks what there is to teach (everything since it last taught, a week at most). */
async function onLearnQueue(env: Env, url: URL): Promise<Response> {
  await ensureSchema(env);
  const cf = Number(url.searchParams.get("catchup_from") || 0);
  const q = await learnQueue(learnDeps(env), { audit: url.searchParams.get("audit") === "1", catchupFrom: cf > 0 ? cf : undefined });
  return json({ ok: true, ...q });
}

/** A free-skill run's one line for the next morning brief (never a message of its own). */
async function onBriefLine(req: Request, env: Env): Promise<Response> {
  await ensureSchema(env);
  let body: any;
  try {
    body = JSON.parse((await req.text()).slice(0, 4000));
  } catch {
    return json({ ok: false, error_code: 400, description: "not JSON" }, 400);
  }
  const key = cleanKey(body?.key), line = cleanLine(body?.line);
  if (!key || !line) return json({ ok: false, error_code: 400, description: "key [a-z0-9:_-] and one plain line (no phone numbers or links)" }, 400);
  await addBriefLine(env.DB, key, line, now());
  return json({ ok: true });
}

/** Claude Code's lessons and tests. Each lesson is checked and waits to be tested; nothing goes live from here. */
async function onLearnImport(req: Request, env: Env): Promise<Response> {
  await ensureSchema(env);
  const raw = await req.text();
  if (raw.length > 256_000) return json({ ok: false, error_code: 413, description: "too large" }, 413);
  let body: any;
  try {
    body = JSON.parse(raw);
  } catch {
    return json({ ok: false, error_code: 400, description: "not JSON" }, 400);
  }
  const r = await importLessons(learnDeps(env), body);
  return json(r);
}

async function onHeartbeat(req: Request, env: Env): Promise<Response> {
  let p: any = {};
  try {
    p = await req.json();
  } catch {
    p = {};
  }
  await kvSet(env, "brain_seen", String(now()));
  const after = Number(p.after ?? 0) || 0;
  const rows = await env.DB.prepare("SELECT id, update_id, at, question, reply FROM edge_log WHERE id > ? ORDER BY id LIMIT 50").bind(after).all();
  // he pressed 🎓 Claude teach: the laptop hears it here, once
  const asked = Number((await kvGet(env, "teach_request")) ?? 0);
  const teach = asked > Number((await kvGet(env, "teach_ack")) ?? 0);
  if (teach) await kvSet(env, "teach_ack", String(asked));
  const st = await stopState(env.DB);
  return json({ ok: true, log: rows.results, teach, stopped: st.stopped, stop_at: st.at });
}

/** Make sure Telegram sends every update type the edge handles (edits and button presses too). Runs from the
 *  sweep, so the webhook secret never leaves the Worker; a no-op once the stored setting matches. */
async function ensureWebhookUpdates(env: Env) {
  const want = ALLOWED_UPDATES.join(",");
  if ((await kvGet(env, "webhook_updates")) === want) return;
  const info: any = await (await fetch(tgUrl(env, "getWebhookInfo"))).json();
  const url = info?.result?.url;
  if (typeof url !== "string" || !url.endsWith("/tg/webhook")) return; // not our webhook: leave it alone
  const have = (info.result.allowed_updates || ["message"]).join(",");
  if (have !== want) {
    const r: any = await (await tgCall(env, "setWebhook", { url, secret_token: env.WEBHOOK_SECRET, allowed_updates: ALLOWED_UPDATES })).json();
    if (!r?.ok) return console.log("setWebhook failed", JSON.stringify(r).slice(0, 200));
    console.log("webhook now delivers", want);
  }
  await kvSet(env, "webhook_updates", want);
}

/** Every minute: messages the laptop stopped collecting (it went off mid-way) are handled in the cloud. */
async function sweep(env: Env, stopped = false) {
  await kvSet(env, "sweep_at", String(now()));
  // housekeeping runs whether or not the laptop is online
  // a background answer that was cut off (Worker stopped) goes back to the queue (the laptop or the cloud takes it)
  const stale = await env.DB.prepare("SELECT update_id, body FROM updates WHERE state = 'edge_working' AND received_at < ? LIMIT 50").bind(now() - 120_000).all<{ update_id: number; body: string }>();
  for (const r of stale.results) {
    const body = JSON.parse(r.body);
    const inc = extractOwner(body, Number(env.TELEGRAM_USER_ID));
    await env.DB.prepare("UPDATE updates SET state = ? WHERE update_id = ? AND state = 'edge_working'").bind(inc && !isSpeech(inc, body) && cloudRoute(inc) ? "cloud" : "queued", r.update_id).run();
  }
  // a voice note whose transcription was cut off goes on as it came (the laptop or the cloud says it can't hear it)
  await env.DB.prepare("UPDATE updates SET state = 'queued' WHERE state = 'enriching' AND received_at < ?").bind(now() - 120_000).run();
  // cloud-only work that failed: retried for 10 minutes, then dropped
  await env.DB.prepare("UPDATE updates SET state = 'ignored' WHERE state = 'cloud' AND received_at < ?").bind(now() - 600_000).run();
  // up to 20 a minute (was 3): a burst of failed sends is cleared in minutes, well inside the 10-minute window
  const retry = await env.DB.prepare("SELECT update_id, body FROM updates WHERE state = 'cloud' AND received_at < ? ORDER BY update_id LIMIT 20").bind(now() - 60_000).all<{ update_id: number; body: string }>();
  for (const r of retry.results) await edgeHandle(env, r.update_id, JSON.parse(r.body));
  // a saved reply whose message is finished or dropped is never needed again
  await env.DB.prepare("DELETE FROM kv WHERE k LIKE 'unsent:%' AND CAST(substr(k, 8) AS INTEGER) NOT IN (SELECT update_id FROM updates WHERE state IN ('cloud','edge_working','queued','enriching'))").run();
  // automatic sends: none while stopped; each has its own switch (/job)
  for (const [name, job] of [["reminders", fireReminders], ["brief", morningBrief], ["alerts", laptopAlerts]] as const) {
    try {
      if (stopped || !(await jobOn(env.DB, name))) continue;
      await job(env);
    } catch (e) {
      console.log(`${name} failed`, String(e));
    }
  }
  await env.DB.prepare("DELETE FROM updates WHERE state IN ('delivered','edge_done','ignored') AND received_at < ?").bind(now() - 7 * 86400_000).run();
  await env.DB.prepare("DELETE FROM edge_log WHERE at < ?").bind(now() - 30 * 86400_000).run();
  try {
    if (!stopped) await flushHeld(govDeps(env)); // from 8 AM: what the quiet hours held
    await govHousekeeping(env.DB, now(), tzOff(env));
  } catch (e) {
    console.log("held messages failed", String(e).slice(0, 200));
  }
  try {
    await memoryHousekeeping(env);
  } catch (e) {
    console.log("memory housekeeping failed", String(e));
  }
  try {
    await ensureWebhookUpdates(env);
  } catch (e) {
    console.log("webhook check failed", String(e));
  }
  if (await isOnline(env)) return;
  // Handed out to a laptop that then went quiet without confirming: the cloud answers it instead. A brain that is
  // still beating is merely busy with it (e.g. a local model loading): it gets the 10-minute grace. A brain that
  // stopped beating gets none beyond the normal sweep delay.
  const brain = await brainSeen(env);
  const beating = brain !== undefined && brain !== null && now() - brain < timeoutMs(env);
  const graceS = brain === undefined || beating ? Number(env.HANDED_GRACE_S || 600) : Number(env.SWEEP_AFTER_S || 60);
  await env.DB.prepare("UPDATE updates SET state = 'queued' WHERE state = 'handed' AND received_at < ?").bind(now() - graceS * 1000).run();
  const cutoff = now() - Number(env.SWEEP_AFTER_S || 60) * 1000;
  const rows = await env.DB.prepare("SELECT update_id, body FROM updates WHERE state = 'queued' AND received_at < ? ORDER BY update_id LIMIT 5").bind(cutoff).all<{ update_id: number; body: string }>();
  for (const r of rows.results) await edgeHandle(env, r.update_id, JSON.parse(r.body));
}

export default {
  async fetch(req: Request, rawEnv: Env, ctx: ExecutionContext): Promise<Response> {
    const env = cleanEnv(rawEnv);
    const url = new URL(req.url);
    // the Worker learns its own address from Telegram's calls, so apply links can be shown in full
    if (url.pathname === "/tg/webhook" && safeEqual(req.headers.get("x-telegram-bot-api-secret-token") || "", env.WEBHOOK_SECRET)) ctx.waitUntil(rememberBase(env.DB, url.origin).catch(() => {}));
    if (url.pathname === "/tg/webhook" && req.method === "POST") return onWebhook(req, env, ctx);
    if (url.pathname === "/edge/getUpdates") return keyOk(req, env) ? onGetUpdates(req, env, url) : unauthorized();
    if (url.pathname === "/edge/mem/sync" && req.method === "POST") return keyOk(req, env) ? onMemSync(req, env) : unauthorized();
    if (url.pathname === "/edge/mirror" && req.method === "POST") return keyOk(req, env) ? onMirror(req, env) : unauthorized();
    if (url.pathname === "/edge/heartbeat" && req.method === "POST") return keyOk(req, env) ? onHeartbeat(req, env) : unauthorized();
    if (url.pathname === "/edge/ctl") return keyOk(req, env) ? onCtl(req, env) : unauthorized();
    if (url.pathname === "/edge/learn/queue" && req.method === "GET") return keyOk(req, env) ? onLearnQueue(env, url) : unauthorized();
    if (url.pathname === "/edge/learn/import" && req.method === "POST") return keyOk(req, env) ? onLearnImport(req, env) : unauthorized();
    if (url.pathname === "/edge/brief/line" && req.method === "POST") return keyOk(req, env) ? onBriefLine(req, env) : unauthorized();
    if (url.pathname === "/edge/post/media" && req.method === "POST") return keyOk(req, env) ? onPostMedia(req, env) : unauthorized();
    if (url.pathname === "/edge/post/start" && req.method === "POST") return keyOk(req, env) ? onPostStart(req, env) : unauthorized();
    if (url.pathname === "/edge/rnd" && req.method === "POST") return keyOk(req, env) ? onRnd(req, chiefDeps(env)) : unauthorized();
    if (url.pathname === "/edge/rnd/radar" && req.method === "GET") return keyOk(req, env) ? onRadarGet(chiefDeps(env), url) : unauthorized();
    if (url.pathname === "/health") {
      if (!keyOk(req, env)) return unauthorized();
      const seen = await lastSeen(env);
      const brain = await brainSeen(env);
      return json({
        ok: true,
        laptop_online: laptopOnline(seen, now(), timeoutMs(env), brain),
        laptop_seen_ms: seen,
        brain_seen_ms: brain ?? null,
        sweep_at_ms: await kvNum(env, "sweep_at"),
        waiting: await heldCount(env),
      });
    }
    // public apply pages for open roles: no key, but rate limited and size limited
    // while hiring is switched off (the default) the pages take no applications; deleting one still works
    if (url.pathname.startsWith("/apply/")) return onApply(req, { ...hireDeps(env), open: () => jobOn(env.DB, "hiring") }, url);
    if (url.pathname.startsWith("/tour/") && req.method === "GET") return onTour(env.DB, url);
    if (url.pathname === "/video/next" && req.method === "POST") {
      if (!videoKeyOk(req, env.VIDEO_KEY)) return unauthorized();
      return (await isStopped(env.DB)) ? json({ job: null }) : onVideoNext({ DB: env.DB, now }); // stopped: no new video job
    }
    if (url.pathname === "/video/done" && req.method === "POST")
      return videoKeyOk(req, env.VIDEO_KEY) ? onVideoDone(req, { DB: env.DB, now }, (t) => govSend(env, "inbox", "work")(t)) : unauthorized();
    // media links for scheduled posts (Meta fetches them at publish time)
    if (url.pathname.startsWith("/m/") && req.method === "GET") return serveMedia(env, url.pathname.slice(3));
    // WhatsApp Cloud API webhook: GET is Meta's one-time check, POST must carry Meta's signature (whatsapp.ts)
    if (url.pathname === "/wa/webhook" && req.method === "GET") return waVerify(url, env.WA_VERIFY_TOKEN);
    if (url.pathname === "/wa/webhook" && req.method === "POST") return waReceive(req, { ...igDeps(env), send: govSend(env, "inbox", "replies") });
    return new Response("not found", { status: 404 });
  },
  async scheduled(_e: ScheduledController, env: Env, ctx: ExecutionContext) {
    const e = cleanEnv(env);
    // the stop is checked FIRST: while stopped only his own messages are answered and housekeeping runs (nothing
    // that sends by itself). If the flag can't be read, nothing automatic runs either.
    let stopped = true;
    try {
      stopped = await isStopped(e.DB);
    } catch (err) {
      console.log("stop flag unreadable, running nothing automatic", String(err).slice(0, 200));
    }
    // the Instagram, Facebook and WhatsApp round's size, read before the daily jobs claim their day
    let calls = SOCIAL_TICK_CALLS_REDUCED;
    if (!stopped) {
      try {
        calls = await pollMode(e);
      } catch (err) {
        console.log("poll mode unreadable, a small round", String(err).slice(0, 200));
      }
    }
    ctx.waitUntil(sweep(e, stopped));
    if (stopped) {
      ctx.waitUntil(workHousekeeping(e));
      return;
    }
    const gate = (job: JobName, run: (env: Env) => Promise<void>) => ctx.waitUntil((async () => ((await jobOn(e.DB, job)) ? run(e) : undefined))().catch((err) => console.log(job, "failed", String(err).slice(0, 200))));
    gate("learning", learnJob);
    ctx.waitUntil(workJob(e));
    ctx.waitUntil(hiringJob(e)); // checks its own switch: off, it only deletes what is past its date
    ctx.waitUntil(socialJob(e, calls));
    gate("rajuk", acqJob);
    ctx.waitUntil(chiefJob(e)); // the chiefs' radar checks its own switch (off by default)
  },
} satisfies ExportedHandler<Env>;
