// A D1 stand-in over node:sqlite (the same one learnloop.test.ts uses), for tests that need real SQL.
import { DatabaseSync } from "node:sqlite";

const val = (v: unknown) => (v === undefined ? null : typeof v === "boolean" ? (v ? 1 : 0) : v);
class Stmt {
  constructor(
    private db: DatabaseSync,
    private sql: string,
    private args: unknown[] = [],
  ) {}
  bind(...a: unknown[]) {
    return new Stmt(this.db, this.sql, a.map(val));
  }
  async first<T>() {
    return (this.db.prepare(this.sql).get(...(this.args as any[])) as T) ?? null;
  }
  async all<T>() {
    return { results: this.db.prepare(this.sql).all(...(this.args as any[])) as T[] };
  }
  async run() {
    const r = this.db.prepare(this.sql).run(...(this.args as any[]));
    return { meta: { changes: Number(r.changes) } };
  }
}
export function d1(): any {
  const db = new DatabaseSync(":memory:");
  db.exec("CREATE TABLE kv (k TEXT PRIMARY KEY, v TEXT NOT NULL)");
  db.exec("CREATE TABLE mem_facts (slug TEXT PRIMARY KEY, text TEXT NOT NULL, tags TEXT NOT NULL DEFAULT '', rev INTEGER NOT NULL, deleted INTEGER NOT NULL DEFAULT 0, origin TEXT NOT NULL, at INTEGER NOT NULL)");
  db.exec("CREATE TABLE mem_turns (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, source TEXT NOT NULL, role TEXT NOT NULL, text TEXT NOT NULL)");
  return {
    raw: db,
    prepare: (sql: string) => new Stmt(db, sql),
    batch: async (stmts: Stmt[]) => Promise.all(stmts.map((s) => s.run())),
  };
}
