import { describe, expect, it } from "vitest";
import { readFileSync } from "node:fs";
import { cloudRoute, parseCloudCommand } from "../../src/extras";
import { costCommand, emiCommand, feeCommand, rateCommand, unitsCommand, yieldCommand } from "../../src/property";
import { investCommand } from "../../src/realtor";
import { rewriteTaps } from "../../src/buttons";
import { readingGrade } from "../messages";
import { d1 } from "../../test/d1";
import { AFTER_FILE, AREAS_HOME, JOBS } from "./map";
import { PARKED } from "../../src/tapmap";
import { areaOf, choices, commandFor, didYouMean, fileScreen, homeScreen, jobScreen, tap, understood, walk } from "./sim";

const bytes = (s: string) => new TextEncoder().encode(s).length;

describe("every ZeroBrain job is a few taps away, and no screen has more than 3 choices", () => {
  const paths = walk();
  const reached = new Map<string, number>();
  const jobOf = (d: string) => JOBS.find((j) => d === `j:${j.id}` || d.startsWith(`s:${j.id}:`) || (j.prompt && d === `p:${j.prompt}`) || (j.where === "laptop" && !j.steps?.length && d === j.command))?.id;
  for (const p of paths) {
    const last = p.path.at(-1);
    const id = last && jobOf(last);
    if (id && (p.screen.kind === "run" || p.screen.kind === "prompt" || p.screen.kind === "step")) {
      const opened = p.path.findIndex((d) => jobOf(d) === id);
      reached.set(id, Math.min(reached.get(id) ?? 99, opened + 1));
    }
  }

  it("each job sits in exactly one menu, and every menu holds 3 or fewer", () => {
    for (const j of JOBS) {
      const homes = AREAS_HOME.filter((a) => a.groups.some((g) => g.jobs.includes(j.id)));
      expect(homes.length, j.id).toBe(1);
    }
    for (const m of AREAS_HOME) expect(m.groups.flatMap((g) => g.jobs).length, m.id).toBeLessThanOrEqual(3);
  });

  it("every job opens within 4 taps of Home", () => {
    for (const j of JOBS) {
      if (PARKED.has(j.id)) { expect(reached.has(j.id), `${j.id} is switched off and must not be in the menus`).toBe(false); continue; }
      expect(reached.has(j.id), j.id).toBe(true);
      expect(reached.get(j.id)!, j.id).toBeLessThanOrEqual(4);
    }
  });

  it("no screen shows more than 3 choices (Back, Home, Settings, Next and Cancel are not choices)", () => {
    for (const p of paths) expect(choices(p.screen).length, `${p.path.join(" > ")}: ${choices(p.screen).map((b) => b.text).join(", ")}`).toBeLessThanOrEqual(3);
    expect(choices(fileScreen("photo")).length).toBeLessThanOrEqual(3);
    expect(choices(fileScreen("document")).length).toBeLessThanOrEqual(3);
  });

  it("every chip of a question that can't be typed is still reachable, through More…", () => {
    for (const j of JOBS) {
      (j.steps ?? []).forEach((s, si) => {
        if (s.other || !s.chips.length) return;
        const picks = Array(si).fill(0);
        const seen = new Set<string>();
        let screen = jobScreen(j.id, picks);
        for (let guard = 0; guard < 6; guard++) {
          choices(screen).forEach((b) => b.data.startsWith(`s:${j.id}:`) && seen.add(b.data));
          const more = screen.buttons.flat().find((b) => b.text === "More…");
          if (!more) break;
          screen = tap(more.data);
        }
        expect(seen.size, `${j.id} step ${si}`).toBe(s.chips.length);
      });
    }
  });

  it("every job ends in a command the bot already understands, in the right place", () => {
    for (const j of JOBS) {
      const picks = (j.steps ?? []).map(() => 0);
      const c = commandFor(j.id, picks);
      if (/<\w+>/.test(c)) continue; // typed value: checked with a sample below
      const u = understood(c);
      expect(u, `${j.id}: ${c}`).not.toBeNull();
      if (j.where === "laptop") expect(["laptop", "posts"], j.id).toContain(u);
    }
    expect(understood("/find Karim")).toBe("cloud");
    expect(understood("/plot mouza Badda dag 3381")).toBe("cloud");
    expect(understood("/remember Karim's flat is 3 bed")).toBe("laptop");
  });

  it("buttons are short, clear and fit Telegram's limits", () => {
    for (const p of paths) {
      for (const b of p.screen.buttons.flat()) {
        expect(bytes(b.data), b.data).toBeLessThanOrEqual(62); // "t:" goes in front
        expect(b.text.length, b.text).toBeLessThanOrEqual(26);
      }
      const ask = p.screen.text.split("\n\n").at(-1)!; // the question itself, not the answers picked so far
      if (!["run", "other", "prompt"].includes(p.screen.kind) && ask.split(/\s+/).length >= 4) expect(readingGrade(ask), ask).toBeLessThanOrEqual(8);
    }
  });

  it("every screen has a way back home, and no screen is a dead end", () => {
    for (const p of paths) {
      if (p.screen.kind === "home" || p.screen.buttons.length === 0) continue;
      expect(p.screen.buttons.flat().some((b) => b.data === "h"), p.path.join(" > ")).toBe(true);
    }
  });

  it("home has the 3 parts in plain words, and Settings in its bottom row", () => {
    const h = homeScreen();
    expect(choices(h).map((b) => b.text)).toEqual(["My day ›", "Property ›", "MRA ›"]);
    expect(h.buttons.at(-1)!.map((b) => b.text)).toEqual(["Settings ›"]);
    expect(choices(tap("a:settings")).map((b) => b.text)).toEqual(["Laptop ›", "Memory ›", "Learning ›"]);
    // no emoji on any button of the menu (30 Dec)
    for (const p of walk()) for (const b of p.screen.buttons.flat()) expect(/\p{Extended_Pictographic}/u.test(b.text), b.text).toBe(false);
  });
});

describe("questions are answered by chips, and the answers are real", () => {
  it("Registration cost: flat from a developer, 1 crore", async () => {
    const s1 = tap("j:cost");
    expect(s1.text).toBe("Registration cost\n\nWhat is being sold?");
    const s2 = tap(s1.buttons[0][0].data);
    expect(s2.text).toBe("Registration cost: Flat from a developer\n\nDeed value?");
    const done = tap(s2.buttons.flat().find((b) => b.text === "1 crore")!.data);
    expect(done.text).toBe("/cost 1cr flat developer");
    const r = await costCommand({ DB: d1(), now: () => Date.UTC(2026, 11, 23) } as any, "1cr flat developer");
    expect(r.text).toMatch(/৳/);
  });

  it("each money job gives a real answer from its first chips", () => {
    const run = (id: string) => commandFor(id, (JOBS.find((j) => j.id === id)!.steps ?? []).map(() => 2)).replace(/^\/\w+\s*/, "");
    expect(emiCommand(run("emi")).text).toMatch(/৳/);
    expect(yieldCommand(run("yield")).text).toMatch(/%/);
    expect(rateCommand(run("rate")).text).toMatch(/sqft/);
    expect(unitsCommand(run("units")).text).toMatch(/sqft/);
    expect(feeCommand(run("fee")).text).toMatch(/৳/);
    expect(investCommand(run("invest")).text.length).toBeGreaterThan(40);
  });

  it("Back goes one question back; Type or say it asks him to type", () => {
    const s2 = tap("s:emi:2");
    const back = s2.buttons.flat().find((b) => b.text === "‹ Back")!;
    expect(tap(back.data).text).toBe("Loan payment\n\nPrice?");
    const other = s2.buttons.flat().find((b) => b.text === "Type or say it")!;
    expect(tap(other.data).text).toMatch(/Type it below/);
  });

  it("a photo or file with no caption gets buttons, and each sets the caption the bot knows", () => {
    expect(fileScreen("photo").buttons.flat().map((b) => b.text)).toContain("More…");
    expect(tap("fm:photo").buttons.flat().map((b) => b.text)).toContain("Khatian");
    for (const [, caption] of AFTER_FILE.photo) if (caption.startsWith("/")) expect(parseCloudCommand(caption + " now")).not.toBeNull();
    expect(tap("f:photo:2").kind).toBe("run");
  });
});

describe("typing still works, and loose messages get 'Did you mean' buttons", () => {
  const DUMB: Array<[string, string]> = [
    ["remind me tmrw call karim", "remind_new"],
    ["whats on today", "today"],
    ["flat reg cost 1 crore?", "cost"],
    ["loan kisti 80 lakh", "emi"],
    ["5 katha in sqft", "units"],
    ["is this land ok? mouza badda dag 12", "landcheck"],
    ["khatian check", "landcheck"],
    ["laptop on?", "status"],
    ["insta dms", "ig"],
    ["find karim number", "find"],
    ["that's wrong", "bad"],
    ["near schools gulshan 2", "place"],
    ["rent or buy 1.4cr", "invest"],
    ["stop", "stop"],
    ["morning brief", "brief_now"],
  ];
  it("each loose message has the right job in its top 3", () => {
    for (const [t, want] of DUMB) expect(didYouMean(t), t).toContain(want);
    // hiring is switched off (30 Dec): its jobs are parked, so no hint offers them
    expect(didYouMean("any new applicants")).not.toContain("hire_digest");
  });
  it("typed commands and plain sentences go through exactly as before", () => {
    const upd = (text: string) => ({ message: { text, chat: { id: 1, type: "private" }, from: { id: 1 } } });
    for (const t of ["remind me in 2 hours to call Karim", "/cost 1cr flat developer", "what's on today", "write 3 posts"]) {
      const u = upd(t);
      rewriteTaps(u);
      expect(u.message.text, t).toBe(t); // a typed message is never rewritten into a button command
    }
    expect(cloudRoute({ text: "/today", forwarded: false, edited: false, media: null, callback: null })).not.toBeNull();
  });
});

describe("the preview", () => {
  it("is written", () => {
    expect(readFileSync(new URL("./preview.txt", import.meta.url), "utf8")).toMatch(/My day ›/);
    expect(areaOf("plot")).toBe("checkplot_m");
    expect(jobScreen("today").kind).toBe("run");
  });
});
