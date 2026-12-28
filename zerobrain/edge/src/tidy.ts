// Clean-up of old rows (logs, finished jobs, old messages) needs to run about once an hour, not every minute.
// Each clean-up query reads the whole table on D1, and the free plan counts every row read (5 million a day), so
// running them 1,440 times a day cost about a fifth of that allowance for nothing. One small claim per job decides.

export const HOUR = 3_600_000;

/** True for one caller once every `everyMs` (the claim is atomic, so two overlapping cron runs can't both win). */
export async function dueOnce(DB: D1Database, key: string, everyMs: number, nowMs: number): Promise<boolean> {
  const r = await DB.prepare("INSERT INTO kv (k, v) VALUES (?, ?) ON CONFLICT(k) DO UPDATE SET v = excluded.v WHERE CAST(kv.v AS INTEGER) <= ? RETURNING v")
    .bind(key, String(nowMs), nowMs - everyMs)
    .first<{ v: string }>();
  return !!r;
}
