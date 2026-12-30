// Engine routing, the token ledger, verdicts, the cloud work queue and /engines (docs/AUTONOMY.md), against a real
// SQLite database standing in for D1 and stand-in models, so no account or network is needed.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { d1 } from "./d1";
import {
  ENGINES,
  ROUTER,
  askEngines,
  banglaShare,
  engineStats,
  enginesText,
  kindOf,
  leastJudged,
  linkRef,
  modelVar,
  orderFor,
  recordCall,
  routeOrder,
  sameModel,
  setVerdict,
  setVerdictRow,
  usableEngines,
  weakKinds,
  type Answer,
  type EngStat,
  type Engine,
  type Kind,
  type Msg,
} from "../src/engines";
import { jobClass, loadWork, parseCheck, parsePlan, startWork, stopWork, workListText, workTick, type WorkDeps } from "../src/work";
import { JOB_PREFIX, jobAsk, leadsText } from "../src/cloud247";
import { isRestricted } from "../src/privacy";
/** The free engines a cloud job may use (engines.ts). */
const FREE = new Set(["gemini-flash", "gemini-flash-lite", "glm-flash", "workers-ai-llama", "gemma"]);
import { parseCloudCommand } from "../src/extras";
import { FLOORPLAN_BUDGET_MS, FLOORPLAN_CALL_MS } from "../src/spatial";

const T0 = Date.UTC(2026, 11, 19, 6, 0);
const st = (o: Partial<EngStat> = {}): EngStat => ({ pass: 0, fail: 0, callsToday: 0, medianMs: null, quotaErrLastHour: false, ...o });
const ALL = ENGINES.filter((e) => e.where.includes("cloud"));
const ids = (xs: Array<{ id: string }>) => xs.map((x) => x.id);

describe("kinds of task (section 2)", () => {
  it("follows the rules in order, first match wins", () => {
    expect(kindOf("what is this?", true)).toBe("vision");
    expect(kindOf("আগামীকাল আমার মিটিং কখন?", false)).toBe("bangla");
    expect(kindOf("fix this bug in the login", false)).toBe("code");
    expect(kindOf("why does main.rs panic", false)).toBe("code");
    expect(kindOf("got error: connection refused", false)).toBe("code");
    expect(kindOf("```\nlet x = 1;\n```", false)).toBe("code");
    expect(kindOf("plan my site visits for next week", false)).toBe("plan");
    expect(kindOf("How should I price the Bashundhara flat?", false)).toBe("plan");
    expect(kindOf("break down the InsecTech launch", false)).toBe("plan");
    expect(kindOf("draft an email to Rahim about the deposit", false)).toBe("write");
    expect(kindOf("caption for the new listing", false)).toBe("write");
    expect(kindOf("what is a khatian?", false)).toBe("lookup");
    expect(kindOf("how much is stamp duty?", false)).toBe("lookup");
    expect(kindOf("hi, good morning", false)).toBe("chat");
  });
  it("matches whole words only", () => {
    expect(kindOf("what is the capital of Japan", false)).toBe("lookup"); // "api" inside "capital" is not code
    expect(kindOf("the description of the plot", false)).toBe("chat");
    expect(kindOf("planning is hard", false)).toBe("chat"); // "plan" is a word, not a prefix
  });
  it("is literal about rule order: code words come before write words", () => {
    // a reel script is writing; "python" and "javascript" are the code words
    expect(kindOf("write a script for my reel", false)).toBe("write");
    expect(kindOf("fix this python function", false)).toBe("code");
  });
  it("counts Bangla by share of letters", () => {
    expect(banglaShare("abc")).toBe(0);
    expect(banglaShare("দলিল")).toBe(1);
    expect(kindOf("Please check this dalil for me: দলিল", false)).toBe("chat"); // a few Bangla letters in English
    expect(kindOf("মিটিং কখন? meeting", false)).toBe("bangla");
    expect(kindOf("১২৩ 123 !!!", false)).toBe("bangla"); // Bangla digits are in the block, so they count
  });
  it("long text is long unless an earlier rule matched", () => {
    expect(kindOf("word ".repeat(1300), false)).toBe("long");
    expect(kindOf("plan ".repeat(1300), false)).toBe("long");
    expect(kindOf("sql ".repeat(1600), false)).toBe("code");
  });
});

describe("the router (section 4)", () => {
  it("orders learned kinds by score: strengths first through the prior, ties in engines.json order", () => {
    expect(routeOrder(ALL, "plan", {}, ROUTER)).toEqual(["gemini-flash", "glm-flash", "groq-gpt-oss", "gemini-flash-lite", "workers-ai-llama", "groq-qwen", "gemma", "openrouter-free"]);
    expect(routeOrder(ALL, "write", {}, ROUTER).slice(0, 3)).toEqual(["gemini-flash", "groq-qwen", "gemma"]);
  });
  it("a wrong answer lowers that engine for that kind; enough right answers lift an engine without the prior", () => {
    const glmWrong = routeOrder(ALL, "code", { "glm-flash": st({ fail: 6 }) }, ROUTER);
    expect(glmWrong.indexOf("glm-flash")).toBeGreaterThan(glmWrong.indexOf("gemini-flash-lite"));
    const liteGood = routeOrder(ALL, "plan", { "gemini-flash-lite": st({ pass: 30 }) }, ROUTER);
    expect(liteGood[0]).toBe("gemini-flash-lite");
  });
  it("keeps engines.json order for other kinds, with the same drops", () => {
    const stats = { "gemini-flash-lite": st({ fail: 40 }), gemma: st({ pass: 40 }) };
    expect(routeOrder(ALL, "chat", stats, ROUTER)).toEqual(ids(ALL));
    const dropped = routeOrder(ALL, "chat", { "gemini-flash-lite": st({ callsToday: 480 }), "glm-flash": st({ quotaErrLastHour: true }) }, ROUTER);
    expect(dropped).not.toContain("gemini-flash-lite");
    expect(dropped).not.toContain("glm-flash");
    expect(dropped[0]).toBe("gemini-flash");
  });
  it("drops an engine at 95% of its daily limit or with a quota error in the last hour", () => {
    const o = routeOrder(ALL, "plan", { "gemini-flash": st({ callsToday: 19 }), "glm-flash": st({ quotaErrLastHour: true }) }, ROUTER);
    expect(o).not.toContain("gemini-flash"); // 19 of 20
    expect(o).not.toContain("glm-flash");
    expect(o[0]).toBe("groq-gpt-oss");
    expect(routeOrder(ALL, "plan", { "gemini-flash": st({ callsToday: 18 }) }, ROUTER)).toContain("gemini-flash"); // 90%
  });
  it("quota used pulls an engine down before it is dropped", () => {
    const o = routeOrder(ALL, "plan", { "gemini-flash": st({ callsToday: 18 }) }, ROUTER); // 0.833 - 0.2 * 0.9 = 0.653
    expect(o.slice(0, 3)).toEqual(["glm-flash", "groq-gpt-oss", "gemini-flash"]);
  });
  it("a slow engine loses slow_penalty", () => {
    const o = routeOrder(ALL, "plan", { "gemini-flash": st({ medianMs: ROUTER.slow_ms + 1 }) }, ROUTER);
    expect(o.slice(0, 3)).toEqual(["glm-flash", "groq-gpt-oss", "gemini-flash"]);
    expect(routeOrder(ALL, "plan", { "gemini-flash": st({ medianMs: ROUTER.slow_ms }) }, ROUTER)[0]).toBe("gemini-flash");
  });
  it("vision needs an engine that can see", () => {
    expect(routeOrder(ALL, "vision", {}, ROUTER)).toEqual(["gemini-flash-lite", "gemini-flash", "gemma", "openrouter-free"]);
  });
  it("models compare by the name after the last slash", () => {
    expect(sameModel("@cf/zai-org/glm-4.7-flash", "glm-4.7-flash")).toBe(true);
    expect(sameModel("gemini-3.8-flash", "gemini-3.5-flash-lite")).toBe(false);
    expect(sameModel("openai/gpt-oss-120b", "GPT-OSS-120B")).toBe(true);
  });
});

describe("usable engines", () => {
  it("leaves out engines without a key or the AI binding", () => {
    expect(usableEngines({})).toEqual([]);
    expect(ids(usableEngines({ LLM_API_KEY: "k" }))).toEqual(["gemini-flash-lite", "gemini-flash", "gemma"]);
    expect(ids(usableEngines({ LLM_API_KEY: "k", AI: {}, GROQ_API_KEY: "g" }))).toEqual(["gemini-flash-lite", "gemini-flash", "workers-ai-llama", "groq-gpt-oss", "groq-qwen", "gemma"]);
    expect(ids(usableEngines({ LLM_API_KEY: "  " }))).toEqual([]);
  });
  it("takes model overrides from <ID>_MODEL and the Worker's older settings", () => {
    expect(modelVar("gemini-flash")).toBe("GEMINI_FLASH_MODEL");
    const e = usableEngines({ LLM_API_KEY: "k", AI: {}, LLM_MODEL: "gemini-9-lite", GEMINI_FLASH_MODEL: "gemini-9-flash", WORKERS_AI_MODEL: "@cf/x/y" });
    const m = Object.fromEntries(e.map((x) => [x.id, x.model]));
    expect(m).toMatchObject({ "gemini-flash-lite": "gemini-9-lite", "gemini-flash": "gemini-9-flash", "workers-ai-llama": "@cf/x/y", gemma: "gemma-4-31b-it" });
    expect(usableEngines({ LLM_API_KEY: "k", LLM_MODEL: "a", GEMINI_FLASH_LITE_MODEL: "b" })[0].model).toBe("b");
  });
  it("the address set beside a key counts for every engine on that key; plain http only to this machine", () => {
    const e = usableEngines({ LLM_API_KEY: "k", LLM_BASE_URL: "http://127.0.0.1:8799/llm/" });
    expect(new Set(e.map((x) => x.base_url))).toEqual(new Set(["http://127.0.0.1:8799/llm"]));
    expect(usableEngines({ LLM_API_KEY: "k", LLM_BASE_URL: "http://evil.example" })).toEqual([]);
    expect(usableEngines({ BACKUP_LLM_API_KEY: "z" })[0]).toMatchObject({ id: "glm-flash", base_url: "https://api.z.ai/api/paas/v4", model: "glm-4.7-flash" });
  });
});

// ---------- the ledger ----------

let DB: any;
let T: number;
const row = (o: Partial<Parameters<typeof recordCall>[1]> = {}) =>
  recordCall(DB, { at: T, engine: "gemini-flash", kind: "plan", in_tok: 10, out_tok: 5, est: 0, ms: 1000, ok: 1, err: "", ...o });
const verdictOf = async (id: number) => DB.prepare("SELECT verdict, why FROM eng_calls WHERE id = ?").bind(id).first();

beforeEach(() => {
  DB = d1();
  T = T0;
});
afterEach(() => {
  vi.unstubAllGlobals();
});

describe("the token ledger (section 3)", () => {
  it("a human verdict replaces a test's or a checker's, never the other way", async () => {
    const id = await row({ ref: "41" });
    await setVerdictRow(DB, id, 1, "verify");
    expect(await verdictOf(id)).toEqual({ verdict: 1, why: "verify" });
    await setVerdict(DB, "41", 0, "thumb");
    expect(await verdictOf(id)).toEqual({ verdict: 0, why: "thumb" });
    expect(await setVerdictRow(DB, id, 1, "verify")).toBe(0);
    expect(await setVerdict(DB, "41", 1, "test")).toBe(0);
    expect(await verdictOf(id)).toEqual({ verdict: 0, why: "thumb" });
    await setVerdict(DB, "41", 1, "thumb"); // pressing the other button changes it
    expect(await verdictOf(id)).toEqual({ verdict: 1, why: "thumb" });
    await setVerdict(DB, "41", 0, "fix");
    expect(await verdictOf(id)).toEqual({ verdict: 0, why: "fix" });
    const t = await row({ ref: "42" });
    await setVerdictRow(DB, t, 0, "test");
    await setVerdictRow(DB, t, 1, "verify"); // machine verdicts replace each other
    expect(await verdictOf(t)).toEqual({ verdict: 1, why: "verify" });
  });
  it("failed calls are never judged", async () => {
    const id = await row({ ok: 0, err: "quota", ref: "43" });
    expect(await setVerdict(DB, "43", 1, "thumb")).toBe(0);
    expect(await verdictOf(id)).toEqual({ verdict: null, why: null });
  });
  it("links a call to its answer", async () => {
    const id = await row();
    await linkRef(DB, id, "77");
    await setVerdict(DB, "77", 1, "thumb");
    expect(await verdictOf(id)).toEqual({ verdict: 1, why: "thumb" });
  });
  it("stats: judged rows in the window, calls today, quota errors in the last hour, median of the last 20 ok calls", async () => {
    const day = T0 - (T0 % 86_400_000);
    const j = async (engine: string, kind: string, v: 0 | 1, at = T) => setVerdictRow(DB, await row({ engine, kind, at }), v, "test");
    await j("gemini-flash", "plan", 1);
    await j("gemini-flash", "plan", 0);
    await j("gemini-flash", "plan", 1, T - 70 * 86_400_000); // outside the 60-day window
    await j("gemini-flash", "write", 1); // another kind
    await row({ engine: "glm-flash", ok: 0, err: "quota", at: T - 30 * 60_000 });
    await row({ engine: "gemma", ok: 0, err: "quota", at: T - 2 * 3_600_000 }); // more than an hour ago
    for (const ms of [100, 200, 300, 400]) await row({ engine: "gemma", ms, at: day - 1000 }); // yesterday
    const s = await engineStats(DB, "plan", T, 60, day);
    expect(s["gemini-flash"]).toEqual({ pass: 1, fail: 1, callsToday: 3, medianMs: 1000, quotaErrLastHour: false });
    expect(s["glm-flash"]).toMatchObject({ callsToday: 1, quotaErrLastHour: true, medianMs: null });
    expect(s.gemma).toMatchObject({ callsToday: 1, quotaErrLastHour: false, medianMs: 250 }); // the old quota error still counts as a call today
  });
  it("weak kinds and the least-judged engine", async () => {
    for (let i = 0; i < 4; i++) await setVerdictRow(DB, await row({ engine: "glm-flash", kind: "write" }), i ? 0 : 1, "test");
    for (let i = 0; i < 3; i++) await setVerdictRow(DB, await row({ engine: "glm-flash", kind: "plan" }), 1, "test");
    await setVerdictRow(DB, await row({ engine: "gemini-flash", kind: "write" }), 0, "test"); // only 1 judged row
    expect(await weakKinds(DB, T)).toEqual(["glm-flash gets write asks wrong most (3 of 4 judged wrong)"]);
    const env = { DB, LLM_API_KEY: "k", BACKUP_LLM_API_KEY: "z" };
    // write judged: gemini-flash-lite 0, gemini-flash 1, glm-flash 4: the first with the fewest wins
    expect(await leastJudged(env, DB, "write", T)).toBe("gemini-flash-lite");
  });
});

// ---------- asking the engines ----------

function stubFetch(byModel: Record<string, () => Response | Promise<Response>>) {
  const seen: string[] = [];
  vi.stubGlobal("fetch", async (_url: string, init: any) => {
    const model = JSON.parse(init.body).model;
    seen.push(model);
    const f = byModel[model];
    if (!f) throw new TypeError("fetch failed");
    return f();
  });
  return seen;
}
const okJson = (content: string, usage?: object) => new Response(JSON.stringify({ choices: [{ message: { content } }], ...(usage ? { usage } : {}) }), { status: 200 });
const rows = async () => (await DB.prepare("SELECT engine, kind, in_tok, out_tok, est, ok, err, ref FROM eng_calls ORDER BY id").all()).results;

describe("asking the engines in router order", () => {
  it("falls through on errors, writes a row per call, and the answering row carries the ref and real token counts", async () => {
    stubFetch({ "gemini-3.5-flash-lite": () => new Response("busy", { status: 503 }), "gemini-3.8-flash": () => new Response(JSON.stringify({ error: { message: "Quota exceeded for metric GenerateRequestsPerDayPerProjectPerModel-FreeTier" } }), { status: 429 }) });
    const ai = { run: vi.fn(async () => ({ response: "hello from workers ai", usage: { prompt_tokens: 11, completion_tokens: 3 } })) };
    const env = { DB, LLM_API_KEY: "k", BACKUP_LLM_API_KEY: "z", AI: ai };
    const a = await askEngines(env, [{ role: "user", content: "hi there" }], { kind: "chat", ref: "9" });
    expect(a.text).toBe("hello from workers ai");
    expect(a.engine.id).toBe("workers-ai-llama");
    expect(ai.run).toHaveBeenCalledWith("@cf/zai-org/glm-4.7-flash", expect.objectContaining({ messages: [{ role: "user", content: "hi there" }] }));
    expect(await rows()).toEqual([
      { engine: "gemini-flash-lite", kind: "chat", in_tok: 2, out_tok: 0, est: 1, ok: 0, err: "http5xx", ref: null },
      { engine: "gemini-flash", kind: "chat", in_tok: 2, out_tok: 0, est: 1, ok: 0, err: "quota", ref: null },
      { engine: "glm-flash", kind: "chat", in_tok: 2, out_tok: 0, est: 1, ok: 0, err: "network", ref: null },
      { engine: "workers-ai-llama", kind: "chat", in_tok: 11, out_tok: 3, est: 0, ok: 1, err: "", ref: "9" },
    ]);
    // the engine that hit its quota is left out for the next hour
    expect(ids(await orderFor(env, { kind: "chat" }))).toEqual(["gemini-flash-lite", "glm-flash", "workers-ai-llama", "gemma"]);
  });
  it("a floor plan gives the first picture engine well over the 9.6 s a real read took", async () => {
    // Live on 2026-12-22: gemini-flash-lite needed 9.6 s to read a floor plan; the old settings allowed about 10 s
    // minus overhead, and it was cut off. The new settings allow 15 s.
    const limits: number[] = [];
    const real = AbortSignal.timeout.bind(AbortSignal);
    vi.spyOn(AbortSignal, "timeout").mockImplementation((ms: number) => {
      limits.push(ms);
      return real(60_000);
    });
    let t = T0;
    stubFetch({
      "gemini-3.5-flash-lite": () => {
        t += 9_600;
        return okJson("Living/Dining 20 ft x 15 ft");
      },
    });
    const a = await askEngines({ DB, LLM_API_KEY: "k" }, [{ role: "user", content: [{ type: "text", text: "Read this floor plan." }] as any }], {
      kind: "vision",
      budgetMs: FLOORPLAN_BUDGET_MS,
      perCallMs: FLOORPLAN_CALL_MS,
      now: () => t,
      start: T0,
    });
    vi.restoreAllMocks();
    expect(a.engine.id).toBe("gemini-flash-lite");
    expect(limits[0]).toBeGreaterThanOrEqual(14_000); // the old ANSWER_BUDGET - FALLBACK_RESERVE gave 10 000
  });
  it("uses the provider's usage when given, else chars/4 marked as estimated", async () => {
    stubFetch({ "gemini-3.5-flash-lite": () => okJson("12345678", { prompt_tokens: 40, completion_tokens: 2 }) });
    await askEngines({ DB, LLM_API_KEY: "k" }, [{ role: "user", content: "abcd" }], { kind: "lookup" });
    stubFetch({ "gemini-3.5-flash-lite": () => okJson("12345678") });
    await askEngines({ DB, LLM_API_KEY: "k" }, [{ role: "user", content: "abcd" }], { kind: "lookup" });
    expect((await rows()).map((r: any) => [r.in_tok, r.out_tok, r.est])).toEqual([[40, 2, 0], [1, 2, 1]]);
  });
  it("an empty answer is an error; the last engine gets one retry on a passing error; none left throws", async () => {
    const seen = stubFetch({
      "gemini-3.5-flash-lite": () => okJson("   "),
      "gemini-3.8-flash": () => new Response("bad key", { status: 401 }),
      "gemma-4-31b-it": () => new Response("down", { status: 500 }),
    });
    await expect(askEngines({ DB, LLM_API_KEY: "k" }, [{ role: "user", content: "x" }], { kind: "chat" })).rejects.toThrow(/no engine answered/);
    expect(seen).toEqual(["gemini-3.5-flash-lite", "gemini-3.8-flash", "gemma-4-31b-it", "gemma-4-31b-it"]);
    expect((await rows()).map((r: any) => r.err)).toEqual(["empty", "http4xx", "http5xx", "http5xx"]);
  });
  it("routes a learned kind by score and honours first / after / skip", async () => {
    const env = { DB, LLM_API_KEY: "k", BACKUP_LLM_API_KEY: "z", AI: {} };
    expect(ids(await orderFor(env, { kind: "plan" }))).toEqual(["gemini-flash", "glm-flash", "gemini-flash-lite", "workers-ai-llama", "gemma"]);
    expect(ids(await orderFor(env, { kind: "plan", first: "gemma" }))[0]).toBe("gemma");
    expect(ids(await orderFor(env, { kind: "plan", after: "glm-flash" }))).toEqual(["gemini-flash-lite", "workers-ai-llama", "gemma", "gemini-flash"]);
    expect(ids(await orderFor(env, { kind: "verify", skip: (e: Engine) => sameModel(e.model, "glm-4.7-flash") }))).toEqual(["gemini-flash-lite", "gemini-flash", "gemma"]);
  });
  it("stops trying when the time budget is used up", async () => {
    let t = 0;
    stubFetch({ "gemini-3.5-flash-lite": () => ((t += 20_000), new Response("slow", { status: 503 })) });
    await expect(askEngines({ DB, LLM_API_KEY: "k" }, [{ role: "user", content: "x" }], { kind: "chat", now: () => T0 + t, start: T0 })).rejects.toThrow();
    // 5 s left: gemini-flash is skipped (time is kept back for a later engine), the last engine gets what is left
    expect((await rows()).map((r: any) => r.engine)).toEqual(["gemini-flash-lite", "gemma", "gemma"]);
  });
});

// ---------- the cloud work queue ----------

const WENV = { LLM_API_KEY: "k", BACKUP_LLM_API_KEY: "z", AI: {} };
type Reply = (p: { phase: "plan" | "step" | "check"; user: string; engine: Engine; kind: Kind }) => string | null;
interface Harness {
  d: WorkDeps;
  sent: Array<{ text: string; markup?: any }>;
  calls: Array<{ phase: string; engine: string; kind: Kind }>;
  reads: string[];
  held: number[];
  remembered: string[];
  onAsk?: () => Promise<void>;
}
function harness(reply: Reply): Harness {
  const h: Harness = { sent: [], calls: [], reads: [], held: [], remembered: [], d: null as any };
  h.d = {
    DB,
    now: () => T,
    // the real router order and ledger, with a stand-in model behind each engine
    ask: async (messages: Msg[], o) => {
      await h.onAsk?.();
      const sys = String(messages[0].content);
      const phase = sys.includes("You are planning a job") ? "plan" : sys.includes("You check an answer") ? "check" : "step";
      for (const e of await orderFor({ ...WENV, DB }, { ...o, now: () => T })) {
        const text = reply({ phase, user: String(messages[messages.length - 1].content), engine: e, kind: o.kind });
        const id = await recordCall(DB, { at: T, engine: e.id, kind: o.kind, in_tok: 1, out_tok: 1, est: 1, ms: 50, ok: text ? 1 : 0, err: text ? "" : "http5xx" });
        h.calls.push({ phase, engine: e.id, kind: o.kind });
        if (text) return { text, row: id, engine: e } as Answer;
      }
      throw new Error("no engine answered in time");
    },
    context: async () => "You are zerobrain.",
    send: async (text, markup) => (h.sent.push({ text, markup }), true),
    read: {
      notes: async (q) => (h.reads.push(`notes:${q}`), "Rahim's quote: 4,200 BDT per tonne"),
      calendar: async (w) => (h.reads.push(`calendar:${w}`), "10:00 site visit"),
      reminders: async () => (h.reads.push("reminders"), "#1 call the bank"),
    },
    recordAnswer: async () => 77,
    remember: async (_j, r) => void h.remembered.push(r),
    hold: async (uid) => (h.held.push(uid), "📥 Queued for the laptop (1 waiting)."),
  };
  return h;
}
const tick = async (h: Harness, n = 1) => {
  for (let i = 0; i < n; i++) {
    await workTick(h.d);
    T += 60_000;
  }
};
const callRows = async () => (await DB.prepare("SELECT id, engine, kind, verdict, why, ref FROM eng_calls WHERE ok = 1 ORDER BY id").all()).results as any[];

describe("cloud job planner", () => {
  it("plans visits, schedules and drafts in the cloud instead of holding them for the laptop", async () => {
    const { PLAN_SYSTEM } = await import("../src/work");
    expect(PLAN_SYSTEM).toContain("site-visit routes");
    expect(PLAN_SYSTEM).toContain("never hold those for the laptop");
    expect(PLAN_SYSTEM).toContain("HOLD_FOR_LAPTOP");
  });
});

describe("cloud jobs (section 6)", () => {
  it("runs plan, steps, check, one retry on the next engine, check, answer over several ticks", async () => {
    let checks = 0;
    const h = harness(({ phase, user, engine }) => {
      if (phase === "plan") return '{"steps":[{"do":"find the quote in his notes","read":"notes","arg":"rahim quote"},{"do":"write the reply"}]}';
      if (phase === "check") {
        checks++;
        if (checks === 1) return "FAIL: it leaves out the price.";
        if (engine.id === "gemini-flash-lite") return null; // down for the second check: the next different model checks
        return "PASS";
      }
      if (user.includes("A checker said: it leaves out the price.")) return "Draft B: 4,200 BDT per tonne.";
      return user.includes("final answer") ? "Draft A" : "Found: 4,200 BDT per tonne";
    });
    const w = await startWork(h.d, "plan a reply to Rahim about his quote", "plan", 501);
    expect(w.text).toContain("On it (job #1)");
    expect(w.markup).toEqual({ inline_keyboard: [[{ text: "⏹ Stop", callback_data: "c:/work stop 1" }]] });
    expect(parseCloudCommand("/work stop 1")).toEqual({ op: "work", arg: "stop 1" });

    await tick(h); // plan
    expect((await loadWork(DB, 1))!.steps).toEqual([{ do: "find the quote in his notes", read: "notes", arg: "rahim quote" }, { do: "write the reply" }]);
    await tick(h); // step 1, reading his notes
    expect(h.reads).toEqual(["notes:rahim quote"]);
    await tick(h); // step 2: the answer
    // gemini-flash already made 2 of its 20 calls today, so the quota weight puts glm-flash first for this step
    expect((await loadWork(DB, 1))!).toMatchObject({ phase: "verify", answer: "Draft A", engine: "glm-flash" });
    await tick(h); // check: FAIL
    expect((await loadWork(DB, 1))!).toMatchObject({ phase: "retry", note: "it leaves out the price." });
    await tick(h); // retry on the engine after glm-flash
    expect((await loadWork(DB, 1))!).toMatchObject({ phase: "verify", answer: "Draft B: 4,200 BDT per tonne.", engine: "gemini-flash", retried: 1 });
    await tick(h); // check again: gemini-flash-lite is down and gemini-flash wrote the answer, so glm-flash checks
    expect(h.calls.filter((c) => c.phase === "check").map((c) => c.engine)).toEqual(["gemini-flash-lite", "gemini-flash-lite", "glm-flash"]);
    expect(h.sent).toEqual([]);
    await tick(h); // the answer
    expect(h.sent).toHaveLength(1);
    expect(h.sent[0].text).toBe("☁️ Job #1 done:\nDraft B: 4,200 BDT per tonne.");
    expect(h.sent[0].markup.inline_keyboard[0].map((b: any) => b.callback_data)).toEqual(["fb:+:77", "fb:-:77"]);
    expect(h.remembered).toHaveLength(1);
    expect((await loadWork(DB, 1))!.state).toBe("done");

    // the checker's word is each answering row's verdict; the sent answer's row carries the answer id
    const r = await callRows();
    const first = r.find((x) => x.engine === "glm-flash" && x.kind === "plan" && x.verdict !== null);
    const retry = r.find((x) => x.engine === "gemini-flash" && x.verdict !== null);
    expect(first).toMatchObject({ verdict: 0, why: "verify" });
    expect(retry).toMatchObject({ verdict: 1, why: "verify", ref: "77" });
    // his 👎 replaces the checker's PASS
    await setVerdict(DB, "77", 0, "thumb");
    expect((await callRows()).find((x) => x.id === retry.id)).toMatchObject({ verdict: 0, why: "thumb" });
    await tick(h, 2);
    expect(h.sent).toHaveLength(1); // nothing more
  });

  it("a repeating leads job (/every) runs on the free engines, with phone numbers hidden (owner, 31 Dec)", async () => {
    const users: string[] = [];
    const classes: unknown[] = [];
    const h = harness(({ phase, user }) => {
      users.push(user);
      if (phase === "plan") return '{"steps":[{"do":"read last week\'s leads","read":"leads"},{"do":"write the summary"}]}';
      if (phase === "check") return "PASS";
      return user.includes("final answer") ? "2 price asks this week; reply to buyer_one first." : "Read: 1 lead";
    });
    const ask = h.d.ask;
    h.d.ask = (m, o) => (classes.push(o.dataClass), ask(m, o));
    h.d.read.leads = async () => (h.reads.push("leads"), leadsText([{ username: "buyer_one", keyword: "price", comment: "call me on 01700-000000 about the Uttara flat", channel: "instagram", status: "new", at: T } as any]));
    expect(jobClass({ ask: "summarise last week's new leads" })).toBe("general");
    expect(jobClass({ ask: "call back my buyers" })).toBe("buyer"); // buyers, sellers, customers, applicants: still private
    await startWork(h.d, jobAsk(JOB_PREFIX + "summarise last week's new leads"), "plan", 0);
    await tick(h, 6);
    expect(h.reads).toEqual(["leads"]);
    expect(h.sent.at(-1)!.text).toBe("☁️ Job #1 done:\n2 price asks this week; reply to buyer_one first.");
    expect(h.calls.every((c) => FREE.has(c.engine))).toBe(true);
    expect(classes.every((c) => !isRestricted(c as any))).toBe(true);
    const sawLeads = users.filter((u) => u.includes("buyer_one"));
    expect(sawLeads.length).toBeGreaterThan(0);
    for (const u of users) expect(u).not.toContain("01700-000000");
    expect(sawLeads.join("\n")).toContain("[number]");
  });

  it("a single step for an unusable plan; kinds outside plan/write/code/long are not checked", async () => {
    expect(parsePlan("Sure! Here is my plan: do it", "my ask")).toEqual([{ do: "my ask" }]);
    expect(parsePlan('{"steps":["a","b","c","d","e","f","g"]}', "x")).toHaveLength(5);
    expect(parseCheck("PASS")).toEqual({ pass: true });
    expect(parseCheck("**FAIL**: wrong date")).toEqual({ pass: false, why: "wrong date" });
    expect(parseCheck("Looks fine to me")).toBeNull();
    const h = harness(({ phase }) => (phase === "plan" ? "no json" : "The answer"));
    await startWork(h.d, "compare the two flats", "lookup", 0);
    await tick(h, 3);
    expect(h.calls.map((c) => c.phase)).toEqual(["plan", "step"]);
    expect(h.sent[0].text).toBe("☁️ Job #1 done:\nThe answer");
  });

  it("a failed check after the retry still sends the answer, with the doubt", async () => {
    const h = harness(({ phase }) => (phase === "plan" ? '{"steps":["write it"]}' : phase === "check" ? "FAIL: too vague" : "An answer"));
    await startWork(h.d, "write the listing post", "write", 0);
    await tick(h, 7);
    expect(h.sent.at(-1)!.text).toBe("☁️ Job #1 done:\nAn answer\n\n(A second check still had a doubt: too vague)");
  });

  it("⏹ Stop and /stop end a job; a stop pressed during a model call wins", async () => {
    const h = harness(({ phase }) => (phase === "plan" ? '{"steps":["a","b"]}' : "ok"));
    await startWork(h.d, "plan the week", "plan", 0);
    await tick(h); // plan
    expect((await stopWork(h.d, 1)).text).toContain("Stopped job #1");
    const before = h.calls.length;
    await tick(h, 3);
    expect(h.calls.length).toBe(before);
    expect(h.sent).toEqual([]);
    expect((await loadWork(DB, 1))!.state).toBe("stopped");
    expect((await stopWork(h.d, 1)).text).toBe("Job #1 is not running any more.");

    await startWork(h.d, "plan the month", "plan", 0);
    h.onAsk = async () => void (await stopWork(h.d, null)); // /stop arrives while the engine is thinking
    await tick(h);
    const j = (await loadWork(DB, 2))!;
    expect(j).toMatchObject({ state: "stopped", phase: "plan", steps: [] });
    expect((await stopWork(h.d, null)).text).toBe("No cloud job is running.");
  });

  it("one job runs at a time; a job stuck over 20 minutes fails with a plain message and the next one starts", async () => {
    const h = harness(() => null); // every engine fails
    await startWork(h.d, "plan A", "plan", 0);
    const second = await startWork(h.d, "plan B", "plan", 0);
    expect(second.text).toContain("It starts after the job ahead of it.");
    await tick(h);
    expect((await loadWork(DB, 1))!.state).toBe("running");
    expect((await loadWork(DB, 2))!.state).toBe("queued");
    expect((await workListText(h.d)).text).toContain("#1 planning: plan A");
    await tick(h, 2); // three ticks without any engine: job 1 gives up
    expect((await loadWork(DB, 1))!.state).toBe("failed");
    expect(h.sent.at(-1)!.text).toContain("I couldn't finish job #1: no engine answered");

    // job 2 starts, then hangs past 20 minutes (each tick fails, so give it a working engine that never finishes)
    const h2 = harness(({ phase }) => (phase === "plan" ? '{"steps":["a","b","c","d","e"]}' : "ok"));
    await tick(h2);
    expect((await loadWork(DB, 2))!.state).toBe("running");
    T += 21 * 60_000;
    await tick(h2);
    expect((await loadWork(DB, 2))!.state).toBe("failed");
    expect(h2.sent[0].text).toBe("⏹ I stopped job #2: it took over 20 minutes. Ask again in smaller pieces, or when the laptop is on.");
  });

  it("an ask that needs the laptop goes back to the laptop's queue", async () => {
    const h = harness(() => "HOLD_FOR_LAPTOP");
    await startWork(h.d, "plan the website hero update", "plan", 812);
    await tick(h);
    expect(h.held).toEqual([812]);
    expect(h.sent[0].text).toContain("Job #1 needs the laptop");
    expect((await loadWork(DB, 1))!.state).toBe("done");
  });

  it("steps read only his notes, calendar and reminders", async () => {
    const h = harness(({ phase }) =>
      phase === "plan" ? '{"steps":[{"do":"a","read":"calendar","arg":"tomorrow"},{"do":"b","read":"reminders"},{"do":"c","read":"shell","arg":"rm -rf"}]}' : "ok",
    );
    await startWork(h.d, "plan tomorrow", "plan", 0);
    await tick(h, 4);
    expect(h.reads).toEqual(["calendar:tomorrow", "reminders"]);
    expect((await loadWork(DB, 1))!.steps[2]).toEqual({ do: "c" });
  });
});

describe("/engines", () => {
  it("shows today's answers, failures, ratings and free limit per engine, in plain numbers, and hides engines without a key", async () => {
    const day = T0 - (T0 % 86_400_000);
    await row({ engine: "gemini-flash-lite", kind: "chat", in_tok: 1200, out_tok: 300 });
    await setVerdictRow(DB, await row({ engine: "gemini-flash-lite", kind: "chat", in_tok: 800, out_tok: 200, est: 1 }), 1, "test");
    await row({ engine: "gemini-flash-lite", kind: "chat", ok: 0, err: "timeout", in_tok: 0, out_tok: 0 });
    await setVerdictRow(DB, await row({ engine: "gemini-flash", kind: "plan" }), 0, "verify");
    await row({ engine: "gemini-flash", at: day - 5000 }); // yesterday: not counted
    const text = await enginesText({ DB, LLM_API_KEY: "k" }, day);
    expect(text).toBe(
      [
        "🤖 AI engines today:",
        "gemini-flash-lite: 3 tries, 1 failed, you rated 1 right 0 wrong (1% of today's free limit)",
        "gemini-flash: 1 try, 0 failed, you rated 0 right 1 wrong (5% of today's free limit)",
        "gemma: not used yet",
      ].join("\n"),
    );
    // an engine that can never run, and the names of keys, are not shown to him
    expect(text).not.toMatch(/glm|groq|openrouter|workers-ai|_KEY|key/i);
    expect(await enginesText({ DB }, day)).toBe("🤖 AI engines today: none can answer on the cloud right now. Answers wait for the laptop.");
    expect(parseCloudCommand("/engines")).toEqual({ op: "engines" });
  });
});

// ---------- the laptop mirror check ----------

/** Eight ledgers and the orders they must give; the Rust router asserts the same orders from this file.
 *  Regenerate with UPDATE_VECTORS=1 npx vitest run test/engines.test.ts after a deliberate router change. */
function vectors() {
  const cases: Array<{ name: string; kind: Kind; engines: string[]; stats: Record<string, EngStat> }> = [
    { name: "plan, empty ledger: strengths first, then engines.json order", kind: "plan", engines: ids(ALL), stats: {} },
    { name: "chat keeps engines.json order whatever the verdicts", kind: "chat", engines: ids(ALL), stats: { "gemini-flash-lite": st({ fail: 30 }), "groq-qwen": st({ pass: 30 }) } },
    { name: "code: wrong answers push glm-flash down", kind: "code", engines: ids(ALL), stats: { "glm-flash": st({ pass: 1, fail: 7 }), "groq-gpt-oss": st({ pass: 5, fail: 1 }) } },
    { name: "write: quota stop and a quota error in the last hour drop engines", kind: "write", engines: ids(ALL), stats: { "gemini-flash": st({ callsToday: 19 }), "groq-qwen": st({ quotaErrLastHour: true }) } },
    { name: "long: slow and busy engines lose points", kind: "long", engines: ids(ALL), stats: { "gemini-flash": st({ medianMs: 15000 }), "gemini-flash-lite": st({ callsToday: 300, pass: 2 }) } },
    { name: "plan: enough right answers beat the prior", kind: "plan", engines: ["gemini-flash-lite", "gemini-flash", "glm-flash", "workers-ai-llama"], stats: { "workers-ai-llama": st({ pass: 40, fail: 2 }), "gemini-flash": st({ pass: 3, fail: 3 }) } },
    { name: "vision: only engines that see, fixed order, quota drop", kind: "vision", engines: ids(ALL), stats: { "gemini-flash-lite": st({ callsToday: 475 }) } },
    { name: "bangla: fixed order with only two keys set", kind: "bangla", engines: ["gemini-flash-lite", "gemini-flash", "glm-flash", "gemma"], stats: { "glm-flash": st({ quotaErrLastHour: true }) } },
  ];
  return cases.map((c) => ({ ...c, expected: routeOrder(c.engines.map((id) => ALL.find((e) => e.id === id)!), c.kind, c.stats, ROUTER, T0) }));
}

describe("router vectors for the laptop", () => {
  it("edge/test/router-vectors.json matches this router", () => {
    const file = join(__dirname, "router-vectors.json");
    const v = { about: "routeOrder test vectors (docs/AUTONOMY.md section 4), generated by edge/test/engines.test.ts; src/engines.rs must give the same orders. Stats per engine: pass/fail are judged rows of this kind in the window, callsToday is every call today, medianMs is the median of the last 20 ok calls (null when none).", router: ROUTER, cases: vectors() };
    if (process.env.UPDATE_VECTORS) writeFileSync(file, JSON.stringify(v, null, 1) + "\n");
    expect(JSON.parse(readFileSync(file, "utf8"))).toEqual(JSON.parse(JSON.stringify(v)));
  });
});

describe("429s: a day's quota and a per-minute limit are not the same", () => {
  it("only a used-up daily quota drops an engine for an hour; a per-minute 429 pauses it for 2 minutes", async () => {
    const { errOf, RATE_PAUSE_MS } = await import("../src/engines");
    expect(errOf(429, '{"error":{"message":"Quota exceeded for metric GenerateRequestsPerDayPerProjectPerModel-FreeTier"}}')).toBe("quota");
    expect(errOf(429, '{"error":{"message":"Resource has been exhausted (e.g. check quota). requests per minute"}}')).toBe("rate");
    expect(errOf(429, "")).toBe("rate");
    expect(errOf(503)).toBe("http5xx");
    expect(RATE_PAUSE_MS).toBe(120_000);
    const engines = [{ id: "a", daily_requests: 100, strengths: [], vision: false }, { id: "b", daily_requests: 100, strengths: [], vision: false }];
    const base = { pass: 0, fail: 0, callsToday: 0, medianMs: null, quotaErrLastHour: false };
    expect(routeOrder(engines, "chat", { a: { ...base, rateErrRecent: true } }, ROUTER)).toEqual(["b"]);
    expect(routeOrder(engines, "chat", { a: { ...base, quotaErrLastHour: true } }, ROUTER)).toEqual(["b"]);
    expect(routeOrder(engines, "chat", { a: base }, ROUTER)).toEqual(["a", "b"]);
  });
});

describe("busy engines: Google's 503 'high demand' and hangs (measured 29 Dec)", () => {
  it("an engine whose last 2 calls were busy or hung is skipped for 15 minutes; one bad call is not enough", async () => {
    const { BUSY_PAUSE_MS } = await import("../src/engines");
    expect(BUSY_PAUSE_MS).toBe(15 * 60_000);
    const min = 60_000;
    // gemini-flash: a 503 then a hang, both recent -> paused
    await row({ engine: "gemini-flash", ok: 0, err: "http5xx", at: T - 5 * min });
    await row({ engine: "gemini-flash", ok: 0, err: "timeout", at: T - 2 * min });
    // gemini-flash-lite: one hang, then it answered -> not paused
    await row({ engine: "gemini-flash-lite", ok: 0, err: "timeout", at: T - 4 * min });
    await row({ engine: "gemini-flash-lite", ok: 1, err: "", at: T - 3 * min });
    // gemma: a single 503 -> not paused
    await row({ engine: "gemma", ok: 0, err: "http5xx", at: T - 1 * min });
    // glm-flash: two hangs, but long ago -> not paused any more
    await row({ engine: "glm-flash", ok: 0, err: "timeout", at: T - 40 * min });
    await row({ engine: "glm-flash", ok: 0, err: "timeout", at: T - 30 * min });
    // groq-qwen: two refusals of another kind (bad request) -> not this pause
    await row({ engine: "groq-qwen", ok: 0, err: "http4xx", at: T - 2 * min });
    await row({ engine: "groq-qwen", ok: 0, err: "http4xx", at: T - 1 * min });
    const s = await engineStats(DB, "plan", T, 60, T - (T % 86_400_000));
    expect(s["gemini-flash"].busyRecent).toBe(true);
    expect(s["gemini-flash-lite"].busyRecent).toBeUndefined();
    expect(s.gemma.busyRecent).toBeUndefined();
    expect(s["glm-flash"].busyRecent).toBeUndefined();
    expect(s["groq-qwen"].busyRecent).toBeUndefined();
    const engines = [{ id: "gemini-flash", daily_requests: 20, strengths: ["plan"], vision: false }, { id: "gemini-flash-lite", daily_requests: 500, strengths: [], vision: false }];
    expect(routeOrder(engines, "plan", s, ROUTER)).toEqual(["gemini-flash-lite"]);
    // 15 minutes after its last failure it is tried again
    const later = await engineStats(DB, "plan", T + 14 * min, 60, T - (T % 86_400_000));
    expect(later["gemini-flash"].busyRecent).toBeUndefined();
  });
  it("an ask skips the busy engine and answers from the next one without waiting on it", async () => {
    const env = { DB, LLM_API_KEY: "k" };
    const min = 60_000;
    await row({ engine: "gemini-flash", ok: 0, err: "http5xx", at: T - 3 * min });
    await row({ engine: "gemini-flash", ok: 0, err: "http5xx", at: T - 2 * min });
    const flash = ENGINES.find((e) => e.id === "gemini-flash")!.model;
    const lite = ENGINES.find((e) => e.id === "gemini-flash-lite")!.model;
    const seen = stubFetch({ [flash]: () => new Response("busy", { status: 503 }), [lite]: () => okJson("hello") });
    const a = await askEngines(env, [{ role: "user", content: "plan my week" }], { kind: "plan", now: () => T });
    expect(a.engine.id).toBe("gemini-flash-lite");
    expect(seen).not.toContain(flash);
  });
  it("when every engine is busy they are still tried rather than no answer at all", async () => {
    const env = { DB, LLM_API_KEY: "k" };
    for (const id of ["gemini-flash", "gemini-flash-lite", "gemma"]) {
      await row({ engine: id, ok: 0, err: "timeout", at: T - 3 * 60_000 });
      await row({ engine: id, ok: 0, err: "http5xx", at: T - 2 * 60_000 });
    }
    const order = await orderFor(env, { kind: "chat", now: () => T });
    expect(order.length).toBeGreaterThan(0);
  });
});


// ---------- the privacy filter at the one place every engine call passes (privacy.ts) ----------

describe("privacy filter in askEngines", () => {
  it("buyer, seller, lead, customer and applicant data is refused before any engine is called", async () => {
    const ai = { run: vi.fn(async () => ({ response: "x" })) };
    const seen = stubFetch({ "gemini-3.5-flash-lite": () => okJson("x") });
    const env = { DB, LLM_API_KEY: "k", BACKUP_LLM_API_KEY: "z", GROQ_API_KEY: "q", OPENROUTER_API_KEY: "o", AI: ai };
    for (const dataClass of ["buyer", "seller", "lead", "customer", "applicant"] as const)
      await expect(askEngines(env, [{ role: "user", content: "follow up" }], { kind: "write", dataClass })).rejects.toMatchObject({ code: "privacy_block" });
    expect(seen).toEqual([]);
    expect(ai.run).not.toHaveBeenCalled();
    expect(await rows()).toEqual([]);
  });
  it("only an engine he names in PRIVATE_ENGINES may see it", async () => {
    const seen = stubFetch({ "gemini-3.5-flash-lite": () => okJson("no"), "glm-4.7-flash": () => okJson("ok") });
    const a = await askEngines({ DB, LLM_API_KEY: "k", BACKUP_LLM_API_KEY: "z", PRIVATE_ENGINES: "glm-flash" }, [{ role: "user", content: "x" }], { kind: "chat", dataClass: "applicant" });
    expect(a.engine.id).toBe("glm-flash");
    expect(seen).toEqual(["glm-4.7-flash"]);
  });
  it("P15 the scrub still runs when flash-lite is busy and the ask falls back to the next engine", async () => {
    const bodies: string[] = [];
    vi.stubGlobal("fetch", async (_u: string, init: any) => {
      bodies.push(init.body);
      return JSON.parse(init.body).model === "gemini-3.5-flash-lite" ? new Response("busy", { status: 503 }) : okJson("done");
    });
    const a = await askEngines({ DB, LLM_API_KEY: "k", BACKUP_LLM_API_KEY: "z" }, [{ role: "user", content: "Md. Testname wants 1450 sqft at 1.2 crore, call 01700-000000 or x@example.com" }], { kind: "chat" });
    expect(a.engine.id).not.toBe("gemini-flash-lite");
    expect(bodies.length).toBeGreaterThanOrEqual(2);
    for (const b of bodies) {
      expect(b).not.toContain("01700");
      expect(b).not.toContain("example.com");
      expect(b).not.toContain("Testname");
      expect(b).toContain("1450 sqft at 1.2 crore");
      expect(b).toContain("[PHONE]");
    }
  });
});

describe("cloud jobs about other people", () => {
  it("Follow up quiet buyers is buyer data: no engine is asked, it goes back to the laptop and says why", async () => {
    const h = harness(() => '{"steps":[{"do":"write it"}]}');
    await startWork(h.d, "draft follow ups for buyers who went quiet", "plan", 901);
    await tick(h);
    expect(h.calls).toEqual([]);
    expect(h.held).toEqual([901]);
    expect(h.sent).toHaveLength(1);
    expect(h.sent[0].text).toContain("buyer details");
    expect(h.sent[0].text).toContain("needs the laptop's private engine");
    expect((await loadWork(DB, 1))!.state).toBe("done");
    await tick(h);
    expect(h.sent).toHaveLength(1); // said once
  });
});
