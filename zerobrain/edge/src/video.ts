// /edit: video editing on the Mac, learned from Claude's own Premiere edits (docs/inhouse/video-editing.md).
//
// Premiere and its MCP server live on the Mac, so the cloud only keeps a small job queue. Telegram's /edit
// adds a job; the Mac's video worker (desktop/premiere/worker.py) asks for the next job, runs it with no AI
// model, and reports back, and the reply goes to Telegram. The Windows laptop is not involved.
//
// The Mac authenticates with its own key (VIDEO_KEY), which can only take and finish video jobs.

import { safeEqual } from "./logic";

export type VideoDeps = { DB: D1Database; now: () => number };
export type Reply = { text: string };
export type VideoJob = { id: number; args: string[]; label: string };

export const VIDEO_HELP = `🎬 Video editing on the Mac (learned from Claude's edits, no AI tokens):
/edit status – each video lesson and its best score
/edit preview <recipe> <sequence> – plan only, nothing changes
/edit run <recipe> <sequence> – edit a copy of the sequence; the original is never touched
/edit practice [lesson] – practise lessons against Claude's finished edits
/edit import – find Claude's Premiere edits on the Mac
/edit doctor – check Premiere and its MCP server on the Mac
/edit queue – jobs waiting for the Mac`;

const MAC_SEEN = "video_mac_seen";
const STALE_MS = 2 * 60 * 60 * 1000; // a job running longer than this is marked failed
const OFFLINE_MS = 5 * 60 * 1000;

let ready = false;
export async function videoSchema(DB: D1Database) {
  if (ready) return;
  await DB.prepare(
    "CREATE TABLE IF NOT EXISTS video_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, args TEXT NOT NULL, label TEXT NOT NULL, status TEXT NOT NULL, created INTEGER NOT NULL, claimed INTEGER, finished INTEGER, result TEXT)",
  ).run();
  await DB.prepare("CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT)").run();
  ready = true;
}
export function resetVideoSchema() {
  ready = false;
}

const nameOk = (s: string) => /^[A-Za-z0-9_-]{1,64}$/.test(s);
const sequenceOk = (s: string) => s.length > 0 && [...s].length <= 120 && !s.startsWith("-") && !/[\u0000-\u001f\u007f]/.test(s);

/** /edit's words -> the Mac program's arguments, or why not. User text only ever becomes whole arguments. */
export function parseEdit(arg: string): { args: string[]; label: string } | { help: true } | { queue: true } | { error: string } {
  const t = arg.trim();
  const [sub0, ...restParts] = t.split(/\s+/);
  const sub = (sub0 || "").toLowerCase();
  const rest = t.slice(sub0?.length ?? 0).trim();
  switch (sub) {
    case "":
    case "help":
      return { help: true };
    case "queue":
    case "jobs":
      return { queue: true };
    case "status":
    case "lessons":
      return { args: ["--json", "status"], label: "lesson status" };
    case "doctor":
    case "check":
      return { args: ["--json", "doctor"], label: "Premiere check" };
    case "import":
      return { args: ["--json", "import-traces"], label: "finding Claude's edits" };
    case "practice":
    case "teach":
      if (!rest || rest === "all") return { args: ["--json", "practice", "all"], label: "practice, all lessons" };
      if (!nameOk(rest)) return { error: "A lesson looks like v02-pauses. /edit status lists them." };
      return { args: ["--json", "practice", rest], label: `practice, ${rest}` };
    case "run":
    case "preview": {
      const recipe = restParts[0] ?? "";
      const sequence = rest.slice(recipe.length).trim().replace(/^"|"$/g, "").trim();
      if (!nameOk(recipe)) return { error: `Usage: /edit ${sub} <recipe> <sequence name>. Recipe names use letters, digits, - and _.` };
      if (!sequenceOk(sequence)) return { error: `Usage: /edit ${sub} <recipe> <sequence name>, with the sequence as it is named in Premiere.` };
      const args = ["--json", "run", recipe, sequence, ...(sub === "preview" ? ["--plan"] : [])];
      return { args, label: `${sub === "preview" ? "preview" : "edit"} of ${sequence} with ${recipe}` };
    }
  }
  return { error: VIDEO_HELP };
}

async function macSeen(d: VideoDeps): Promise<number> {
  const r = await d.DB.prepare("SELECT v FROM kv WHERE k = ?").bind(MAC_SEEN).first<{ v: string }>();
  return r ? Number(r.v) || 0 : 0;
}

function macLine(seen: number, now: number): string {
  if (!seen) return "The Mac's video worker hasn't connected yet.";
  const mins = Math.round((now - seen) / 60000);
  return now - seen < OFFLINE_MS ? "The Mac is on and picks this up within a minute." : `The Mac was last seen ${mins} minutes ago; this runs when it's back.`;
}

export async function editCommand(d: VideoDeps, arg: string): Promise<Reply> {
  await videoSchema(d.DB);
  const p = parseEdit(arg);
  const now = d.now();
  if ("help" in p) return { text: `${VIDEO_HELP}\n\n${macLine(await macSeen(d), now)}` };
  if ("error" in p) return { text: p.error };
  if ("queue" in p) {
    const { results } = await d.DB.prepare("SELECT id, label, status FROM video_jobs WHERE status IN ('queued','running') ORDER BY id").all<{
      id: number;
      label: string;
      status: string;
    }>();
    const lines = results.map((j) => `#${j.id} ${j.label}: ${j.status === "running" ? "running on the Mac" : "waiting"}`);
    return { text: `${lines.length ? lines.join("\n") : "No video jobs waiting."}\n${macLine(await macSeen(d), now)}` };
  }
  const dup = await d.DB.prepare("SELECT id FROM video_jobs WHERE args = ? AND status IN ('queued','running')").bind(JSON.stringify(p.args)).first<{ id: number }>();
  if (dup) return { text: `That's already waiting as job #${dup.id}.` };
  const waiting = await d.DB.prepare("SELECT COUNT(*) AS n FROM video_jobs WHERE status IN ('queued','running')").first<{ n: number }>();
  if ((waiting?.n ?? 0) >= 20) return { text: "20 video jobs are already waiting for the Mac. /edit queue shows them." };
  const r = await d.DB.prepare("INSERT INTO video_jobs (args, label, status, created) VALUES (?, ?, 'queued', ?) RETURNING id")
    .bind(JSON.stringify(p.args), p.label, now)
    .first<{ id: number }>();
  return { text: `🎬 Job #${r?.id}: ${p.label}. ${macLine(await macSeen(d), now)}` };
}

export function videoKeyOk(req: Request, key: string | undefined): boolean {
  const h = req.headers.get("x-video-key") || "";
  return !!key && key.length >= 16 && safeEqual(h, key);
}

/** POST /video/next: the Mac takes the oldest waiting job (or none). */
export async function onVideoNext(d: VideoDeps): Promise<Response> {
  await videoSchema(d.DB);
  const now = d.now();
  await d.DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v").bind(MAC_SEEN, String(now)).run();
  await d.DB.prepare("UPDATE video_jobs SET status = 'failed', finished = ?, result = 'stopped: ran longer than 2 hours' WHERE status = 'running' AND claimed < ?")
    .bind(now, now - STALE_MS)
    .run();
  const job = await d.DB.prepare("SELECT id, args, label FROM video_jobs WHERE status = 'queued' ORDER BY id LIMIT 1").first<{ id: number; args: string; label: string }>();
  if (!job) return Response.json({ job: null });
  const took = await d.DB.prepare("UPDATE video_jobs SET status = 'running', claimed = ? WHERE id = ? AND status = 'queued'").bind(now, job.id).run();
  if (!took.meta.changes) return Response.json({ job: null });
  return Response.json({ job: { id: job.id, args: JSON.parse(job.args), label: job.label } satisfies VideoJob });
}

/** POST /video/done {id, ok, text}: the Mac's result; the text goes to Telegram. */
export async function onVideoDone(req: Request, d: VideoDeps, send: (text: string) => Promise<boolean>): Promise<Response> {
  await videoSchema(d.DB);
  let body: { id?: unknown; ok?: unknown; text?: unknown };
  try {
    body = await req.json();
  } catch {
    return Response.json({ ok: false, error: "bad json" }, { status: 400 });
  }
  const id = Number(body.id);
  const text = String(body.text ?? "").slice(0, 3500);
  if (!Number.isInteger(id) || !text) return Response.json({ ok: false, error: "id and text are needed" }, { status: 400 });
  const r = await d.DB.prepare("UPDATE video_jobs SET status = ?, finished = ?, result = ? WHERE id = ? AND status = 'running'")
    .bind(body.ok ? "done" : "failed", d.now(), text, id)
    .run();
  if (!r.meta.changes) return Response.json({ ok: false, error: "no such running job" }, { status: 404 });
  await send(`${body.ok ? "" : "❌ "}${text}`);
  return Response.json({ ok: true });
}
