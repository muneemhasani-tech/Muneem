import { bench } from "./bench";
const r = await bench(Number(process.argv[2] ?? 30));
console.table(r.rows);
console.log(JSON.stringify({ total_ms_one_of_each: +r.total_ms.toFixed(1), kv_rows: r.kv_rows }));
if (process.env.ZB_SQL) for (const [k, v] of Object.entries(r.sqlOf)) { console.log(`\n== ${k} (${v.length})`); const c = new Map<string, number>(); for (const q of v) { const t = q.replace(/\s+/g, " ").slice(0, 110); c.set(t, (c.get(t) ?? 0) + 1); } for (const [t, n] of [...c].sort((a, b) => b[1] - a[1])) console.log(`${n}x ${t}`); }
