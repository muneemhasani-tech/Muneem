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
