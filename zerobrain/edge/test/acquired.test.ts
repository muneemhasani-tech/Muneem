import { describe, expect, it } from "vitest";
import { acquiredLines, acquiredTick, findMouza, normMouza, parseRows, refreshAcquired, type AcqDeps, type AcqRow } from "../src/acquired";
import { landcheckCommand } from "../src/landcheck";
import { readingGrade } from "../sandbox/messages";

const row = (mouza: string, mouzaEn: string, extra: Partial<AcqRow> = {}): AcqRow => ({ case: "৩৩/৫৮-৫৯", project: "গুলশান আদর্শ শহর", year: "১৯৫৯", acres: "৬৭৬.৪৩", mouza, mouzaEn, district: "ঢাকা", ...extra });
const ROWS = [row("ভোলা সামাইর", "Bhola Samair"), row("মহাখালী", "Mohakhali"), row("শহর ঢাকা", "Shahar Dhaka"), row("শহর খিলগাঁও", "Shahar Khilgaon"), row("তেজগাঁও শি/এ", "Tejgaon I/A")];

function fakeDeps(pages: AcqRow[][], opts: { failAt?: number } = {}) {
  const kv = new Map<string, string>();
  let t = 1_800_000_000_000;
  const calls: number[] = [];
  const d: AcqDeps = {
    kvGet: async (k) => kv.get(k) ?? null,
    kvSet: async (k, v) => void kv.set(k, v),
    now: () => t,
    getPdf: async () => new Uint8Array(10),
    readPages: async (_p, from) => {
      calls.push(from);
      if (opts.failAt === from) return "sorry, I can't";
      const chunk = pages.slice(from - 1, from + 1).flat();
      return from > pages.length ? '{"end": true}' : "```json\n" + JSON.stringify({ rows: chunk }) + "\n```";
    },
  };
  return { d, kv, calls, tick: (ms = 60_000) => (t += ms) };
}

describe("RAJUK acquired land list", () => {
  it("reads the model's JSON, with fences and stray text", () => {
    expect(parseRows('Here: {"rows":[{"case":"1","mouza":"মহাখালী","mouzaEn":"Mohakhali"}]}').rows[0].mouzaEn).toBe("Mohakhali");
    expect(parseRows('{"end": true}').end).toBe(true);
    expect(() => parseRows("no idea")).toThrow();
  });

  it("matches whole mouza names in Bangla or English, with common spelling swaps", () => {
    expect(findMouza(ROWS, "Mohakhali")).toHaveLength(1);
    expect(findMouza(ROWS, "mahakhali")).toHaveLength(1);
    expect(findMouza(ROWS, "মহাখালী")).toHaveLength(1);
    expect(findMouza(ROWS, "Khilgaon")).toHaveLength(1); // "Shahar" means town
    expect(findMouza(ROWS, "Bhola Samair")).toHaveLength(1);
    expect(findMouza(ROWS, "Badda")).toHaveLength(0);
    expect(findMouza(ROWS, "Dhaka")).toHaveLength(1); // only the exact town name, never a part of another
    expect(findMouza(ROWS, "Gulshan")).toHaveLength(0); // a project name is not a mouza
    expect(normMouza("শহর খিলগাঁও")).toBe("খিলগাঁও");
  });

  it("reads three pages a tick and swaps the list in only when the PDF is done", async () => {
    const pages = Array.from({ length: 8 }, (_, i) => Array.from({ length: 5 }, (_, j) => row(`মৌজা${i}${j}`, `Mouza${i}${j}`)));
    const f = fakeDeps(pages);
    expect(await acquiredTick(f.d)).toBeNull();
    expect(f.kv.get("rajuk_la")).toBeUndefined();
    let msg: string | null = null;
    for (let i = 0; i < 8 && !msg; i++) {
      f.tick();
      msg = await acquiredTick(f.d);
    }
    expect(f.calls).toEqual([1, 3, 5, 7, 9]);
    expect(msg).toMatch(/40 cases/);
    expect(JSON.parse(f.kv.get("rajuk_la")!).rows).toHaveLength(40);
    f.tick();
    expect(await acquiredTick(f.d)).toBeNull(); // a month before the next read
    expect(f.calls).toHaveLength(5);
  });

  it("keeps the old list when a read goes wrong, and tries again the next day", async () => {
    const pages = Array.from({ length: 8 }, (_, i) => Array.from({ length: 5 }, (_, j) => row(`ম${i}${j}`, `M${i}${j}`)));
    const f = fakeDeps(pages, { failAt: 3 });
    f.kv.set("rajuk_la", JSON.stringify({ rows: ROWS, readAt: 1, source: "x" }));
    await acquiredTick(f.d);
    f.tick();
    await acquiredTick(f.d);
    expect(JSON.parse(f.kv.get("rajuk_la")!).rows).toHaveLength(ROWS.length);
    f.tick();
    await acquiredTick(f.d);
    expect(f.calls).toEqual([1, 3]); // waits a day
    f.tick(86_400_000);
    await refreshAcquired(f.d);
    await acquiredTick(f.d);
    expect(f.calls).toEqual([1, 3, 1]);
  });

  it("one reader at a time while a read is running", async () => {
    const f = fakeDeps([[row("ক", "K")]]);
    f.kv.set("rajuk_la_lock", String(f.d.now() - 30_000));
    expect(await acquiredTick(f.d)).toBeNull();
    expect(f.calls).toHaveLength(0);
  });

  it("a land check warns plainly when the mouza is on the list", () => {
    const list = { rows: ROWS, readAt: Date.UTC(2026, 11, 23), source: "x" };
    const t = landcheckCommand("mouza Mohakhali dag 120", list).text;
    expect(t).toMatch(/Warning: RAJUK took over land in mouza Mohakhali/);
    expect(t).toMatch(/Case ৩৩\/৫৮-৫৯/);
    expect(t).toMatch(/before you pay anything/);
    expect(t.indexOf("Warning")).toBeLessThan(t.indexOf("1. Owner"));
    const clean = landcheckCommand("mouza Badda dag 12", list).text;
    expect(clean).toMatch(/Not on RAJUK's acquired land list: mouza Badda \(list read Dec 2026\)/);
    expect(landcheckCommand("mouza Badda dag 12", null).text).not.toMatch(/acquired land list:/);
    expect(acquiredLines(list, undefined)).toEqual([]);
    const plain = acquiredLines(list, "Mohakhali").filter((l) => !l.startsWith("•")).join(" ");
    expect(readingGrade(plain)).toBeLessThanOrEqual(8);
  });
});

describe("when the free reader is busy or slow", () => {
  it("tries again in half an hour and keeps the pages already read", async () => {
    const pages = Array.from({ length: 8 }, (_, i) => Array.from({ length: 5 }, (_, j) => row(`ব${i}${j}`, `B${i}${j}`)));
    const f = fakeDeps(pages);
    let busyOnce = true;
    const read = f.d.readPages;
    f.d.readPages = async (p, from, to, q) => {
      if (from === 3 && busyOnce) {
        busyOnce = false;
        f.calls.push(from);
        throw new Error("timed out after 150000 ms");
      }
      return read(p, from, to, q);
    };
    await acquiredTick(f.d); // pages 1-3
    f.tick();
    await acquiredTick(f.d); // busy
    expect(JSON.parse(f.kv.get("rajuk_la_partial")!).page).toBe(3);
    f.tick(10 * 60_000);
    await acquiredTick(f.d);
    expect(f.calls).toEqual([1, 3]); // waits
    f.tick(25 * 60_000);
    let msg: string | null = null;
    for (let i = 0; i < 6 && !msg; i++) {
      msg = await acquiredTick(f.d);
      f.tick();
    }
    expect(msg).toMatch(/40 cases/);
    expect(f.calls).toEqual([1, 3, 3, 5, 7, 9]);
  });
});
