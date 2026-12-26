import { describe, expect, it } from "vitest";
import { engineSchema, engineStats } from "../src/engines";
import { d1 } from "./d1";

// The speed read was rewritten to read each row once; it must give exactly the medians the old window query gave.
describe("engineStats speed medians", () => {
  it("match the old per-engine window query on a messy ledger", async () => {
    const DB = d1();
    await engineSchema(DB);
    let seed = 7;
    const rnd = () => ((seed = (seed * 1103515245 + 12345) % 2 ** 31) / 2 ** 31);
    const engines = ["a", "b", "c", "rare"];
    for (let i = 0; i < 400; i++) {
      const e = i % 97 === 0 ? "rare" : engines[Math.floor(rnd() * 3)];
      DB.raw.prepare("INSERT INTO eng_calls (at, engine, kind, in_tok, out_tok, est, ms, ok, err, ref) VALUES (?, ?, 'chat', 1, 1, 0, ?, ?, '', '')").run(1_000 + i, e, Math.floor(rnd() * 9000), rnd() < 0.8 ? 1 : 0);
    }
    const old = DB.raw.prepare("SELECT engine, ms FROM (SELECT engine, ms, ROW_NUMBER() OVER (PARTITION BY engine ORDER BY id DESC) AS rn FROM eng_calls WHERE ok = 1) WHERE rn <= 20").all() as { engine: string; ms: number }[];
    const want = new Map<string, number[]>();
    for (const r of old) want.set(r.engine, [...(want.get(r.engine) ?? []), r.ms]);
    const med = (xs: number[]) => { const s = [...xs].sort((x, y) => x - y); const m = Math.floor(s.length / 2); return s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2; };
    const got = await engineStats(DB, "chat", 5_000);
    for (const e of engines) expect(got[e]?.medianMs ?? null).toBe(want.has(e) ? med(want.get(e)!) : null);
  });
});
