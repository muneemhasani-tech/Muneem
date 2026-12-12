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
