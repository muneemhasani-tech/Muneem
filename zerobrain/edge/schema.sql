-- state: queued (for the laptop) | held (edge acknowledged, still for the laptop) | handed (given to the laptop, not yet confirmed by its offset) | edge_working (cloud reply in progress) | edge_done (answered in the cloud) | delivered (laptop acked) | ignored
CREATE TABLE IF NOT EXISTS updates (
  update_id INTEGER PRIMARY KEY,
  body TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'queued',
  received_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS updates_state ON updates(state, update_id);
CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);
-- the cloud's own replies, handed to the laptop with its heartbeat so its memory has the whole conversation (kept 30 days)
CREATE TABLE IF NOT EXISTS edge_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  update_id INTEGER NOT NULL,
  at INTEGER NOT NULL,
  question TEXT NOT NULL,
  reply TEXT NOT NULL
);

-- Shared memory (also created on demand by the Worker, so a deploy needs no manual migration).
CREATE TABLE IF NOT EXISTS mem_facts (slug TEXT PRIMARY KEY, text TEXT NOT NULL, tags TEXT NOT NULL DEFAULT '', rev INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0, origin TEXT NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS mem_facts_rev ON mem_facts(rev);
CREATE TABLE IF NOT EXISTS mem_turns (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, source TEXT NOT NULL, role TEXT NOT NULL, text TEXT NOT NULL);

-- Daily learning (also created on demand by the Worker). Lessons themselves are memory facts named lesson-<topic>.
CREATE TABLE IF NOT EXISTS lm_answers (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, q TEXT NOT NULL, a TEXT NOT NULL, lessons TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS lm_feedback (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, answer_id INTEGER, q TEXT NOT NULL, a TEXT NOT NULL, signal INTEGER NOT NULL, note TEXT NOT NULL DEFAULT '', lessons TEXT NOT NULL DEFAULT '', reviewed INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS lm_cases (id INTEGER PRIMARY KEY AUTOINCREMENT, topic TEXT NOT NULL, q TEXT NOT NULL, kind TEXT NOT NULL, must TEXT NOT NULL, any_ TEXT NOT NULL, must_not TEXT NOT NULL, pinned INTEGER NOT NULL DEFAULT 0, origin TEXT NOT NULL, active INTEGER NOT NULL DEFAULT 1, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS lm_stats (slug TEXT PRIMARY KEY, up INTEGER NOT NULL DEFAULT 0, down INTEGER NOT NULL DEFAULT 0, used INTEGER NOT NULL DEFAULT 0, since INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS lm_changes (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, run TEXT NOT NULL, action TEXT NOT NULL, slug TEXT NOT NULL, topic TEXT NOT NULL, text TEXT NOT NULL DEFAULT '', old_text TEXT NOT NULL DEFAULT '', reason TEXT NOT NULL DEFAULT '');
CREATE INDEX IF NOT EXISTS lm_feedback_open ON lm_feedback(reviewed, at);

-- Engine routing (docs/AUTONOMY.md; also created on demand by the Worker): one row per engine call, and the cloud work queue.
CREATE TABLE IF NOT EXISTS eng_calls (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, engine TEXT NOT NULL, kind TEXT NOT NULL, in_tok INTEGER NOT NULL DEFAULT 0, out_tok INTEGER NOT NULL DEFAULT 0, est INTEGER NOT NULL DEFAULT 0, ms INTEGER NOT NULL DEFAULT 0, ok INTEGER NOT NULL, err TEXT NOT NULL DEFAULT '', verdict INTEGER, why TEXT, ref TEXT);
CREATE INDEX IF NOT EXISTS eng_calls_at ON eng_calls(at);
CREATE INDEX IF NOT EXISTS eng_calls_ref ON eng_calls(ref);
CREATE INDEX IF NOT EXISTS eng_calls_kind ON eng_calls(kind, at);
CREATE TABLE IF NOT EXISTS work_jobs (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, update_id INTEGER NOT NULL DEFAULT 0, ask TEXT NOT NULL, kind TEXT NOT NULL, state TEXT NOT NULL, phase TEXT NOT NULL DEFAULT 'plan', steps TEXT NOT NULL DEFAULT '[]', step_i INTEGER NOT NULL DEFAULT 0, results TEXT NOT NULL DEFAULT '[]', answer TEXT NOT NULL DEFAULT '', engine TEXT NOT NULL DEFAULT '', model TEXT NOT NULL DEFAULT '', row INTEGER NOT NULL DEFAULT 0, retried INTEGER NOT NULL DEFAULT 0, tries INTEGER NOT NULL DEFAULT 0, note TEXT NOT NULL DEFAULT '', started INTEGER NOT NULL DEFAULT 0);
CREATE INDEX IF NOT EXISTS work_jobs_state ON work_jobs(state, id);

-- Hiring (edge/src/hiring.ts; also created on demand by the Worker). Applicants' data is deleted 90 days after a
-- rejection; hr_events keeps only ids, stages and who decided when.
CREATE TABLE IF NOT EXISTS hr_roles (id INTEGER PRIMARY KEY AUTOINCREMENT, slug TEXT NOT NULL UNIQUE, title TEXT NOT NULL, card TEXT NOT NULL DEFAULT '{}', status TEXT NOT NULL DEFAULT 'draft', created INTEGER NOT NULL, closed_at INTEGER);
CREATE TABLE IF NOT EXISTS hr_apps (id INTEGER PRIMARY KEY AUTOINCREMENT, role_id INTEGER NOT NULL, ref TEXT NOT NULL UNIQUE, name TEXT NOT NULL, contact TEXT NOT NULL, answers TEXT NOT NULL, cv TEXT NOT NULL DEFAULT '', github TEXT NOT NULL DEFAULT '', consent_at INTEGER NOT NULL, stage TEXT NOT NULL DEFAULT 'new', band TEXT, total REAL, max INTEGER, reasons TEXT NOT NULL DEFAULT '[]', flags TEXT NOT NULL DEFAULT '[]', note TEXT NOT NULL DEFAULT '', tries INTEGER NOT NULL DEFAULT 0, claim_at INTEGER, digested INTEGER NOT NULL DEFAULT 0, created INTEGER NOT NULL, decided_at INTEGER, delete_after INTEGER);
CREATE INDEX IF NOT EXISTS hr_apps_stage ON hr_apps(stage, id);
CREATE INDEX IF NOT EXISTS hr_apps_role ON hr_apps(role_id, id);
CREATE TABLE IF NOT EXISTS hr_scores (id INTEGER PRIMARY KEY AUTOINCREMENT, app_id INTEGER NOT NULL, pass INTEGER NOT NULL, engine TEXT NOT NULL, point INTEGER NOT NULL, score INTEGER NOT NULL, quote TEXT NOT NULL DEFAULT '', reason TEXT NOT NULL DEFAULT '', ok INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS hr_scores_app ON hr_scores(app_id);
CREATE TABLE IF NOT EXISTS hr_events (id INTEGER PRIMARY KEY AUTOINCREMENT, app_id INTEGER, role_id INTEGER, at INTEGER NOT NULL, who TEXT NOT NULL, action TEXT NOT NULL, from_stage TEXT NOT NULL DEFAULT '', to_stage TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS hr_hits (ip TEXT NOT NULL, at INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS hr_hits_ip ON hr_hits(ip, at);

-- Instagram comment and DM replies (edge/src/instagram.ts; also created on demand by the Worker). ig_events.ext_id is
-- UNIQUE, so a comment is never answered twice. Polling cursors and the refreshed token (encrypted) live in kv.
CREATE TABLE IF NOT EXISTS ig_rules (id INTEGER PRIMARY KEY AUTOINCREMENT, keyword TEXT NOT NULL UNIQUE, reply TEXT NOT NULL, link TEXT, active INTEGER NOT NULL DEFAULT 1, hits INTEGER NOT NULL DEFAULT 0, at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS ig_events (id INTEGER PRIMARY KEY AUTOINCREMENT, ext_id TEXT NOT NULL UNIQUE, kind TEXT NOT NULL, media_id TEXT, user_id TEXT, username TEXT, text TEXT NOT NULL, at INTEGER NOT NULL, state TEXT NOT NULL DEFAULT 'new', rule_id INTEGER, tries INTEGER NOT NULL DEFAULT 0, err TEXT, seen INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS ig_events_state ON ig_events(state, at);
CREATE TABLE IF NOT EXISTS ig_leads (id INTEGER PRIMARY KEY AUTOINCREMENT, username TEXT, user_id TEXT, comment TEXT NOT NULL, keyword TEXT NOT NULL, media_id TEXT, source TEXT NOT NULL, phone TEXT, at INTEGER NOT NULL, status TEXT NOT NULL DEFAULT 'new');
CREATE TABLE IF NOT EXISTS ig_drafts (id INTEGER PRIMARY KEY AUTOINCREMENT, event_id INTEGER NOT NULL, draft TEXT NOT NULL, warn TEXT NOT NULL DEFAULT '', row INTEGER NOT NULL DEFAULT 0, state TEXT NOT NULL DEFAULT 'wait', at INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS ig_users (user_id TEXT PRIMARY KEY, username TEXT, opted_out INTEGER NOT NULL DEFAULT 0, disclosed INTEGER NOT NULL DEFAULT 0, last_in INTEGER);

-- The post queue (edge/src/scheduler.ts; also created on demand). One sched_results row per post and platform holds
-- that platform's saved step, so a cut-off tick never repeats one.
CREATE TABLE IF NOT EXISTS sched_posts (id INTEGER PRIMARY KEY AUTOINCREMENT, due_at INTEGER NOT NULL, platforms TEXT NOT NULL, caption TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'queued', media_group TEXT, created_at INTEGER NOT NULL, reported INTEGER NOT NULL DEFAULT 0, done_at INTEGER);
CREATE INDEX IF NOT EXISTS sched_due ON sched_posts(state, due_at);
CREATE TABLE IF NOT EXISTS sched_media (id INTEGER PRIMARY KEY AUTOINCREMENT, post_id INTEGER NOT NULL, url TEXT, r2_key TEXT, kind TEXT NOT NULL, mime TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS sched_results (post_id INTEGER NOT NULL, platform TEXT NOT NULL, step TEXT NOT NULL DEFAULT 'start', container_id TEXT, children TEXT, ext_id TEXT, permalink TEXT, attempts INTEGER NOT NULL DEFAULT 0, next_at INTEGER, err TEXT, done_at INTEGER, PRIMARY KEY (post_id, platform));
