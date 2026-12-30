// The six department R&D skills (skills/mra-rnd-*) are data the Rust daemon loads. Cargo is not run on this branch,
// so the schema is checked here too, against the same rules as src/skills/mod.rs and src/skills/schedule.rs, and the
// summary shape each SKILL.md asks Claude Code for is checked against the cloud's own parser (chief.ts).
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { DEPT_KEYS, METRICS, parseNote } from "../src/chief";

const SKILLS = join(__dirname, "..", "..", "skills");
const MOD_RS = readFileSync(join(__dirname, "..", "..", "src", "skills", "mod.rs"), "utf8");
const KINDS = ["native:posts", "native:visual", "claude", "laptop"];
const DAYS = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

describe("mra-rnd-* skills", () => {
  const seen = new Set<string>();
  for (const k of DEPT_KEYS) {
    const name = `mra-rnd-${k}`;
    it(`${name} matches the skill schema and is bundled`, () => {
      const raw = readFileSync(join(SKILLS, name, "skill.json"), "utf8");
      expect(Buffer.byteLength(raw)).toBeLessThan(16 * 1024);
      const m = JSON.parse(raw);
      expect(m.name).toBe(name);
      expect(name.length).toBeLessThanOrEqual(40);
      expect(/^[a-z0-9][a-z0-9-]*$/.test(name)).toBe(true);
      expect(KINDS).toContain(m.kind);
      expect(m.kind).toBe("claude");
      expect(typeof m.desc).toBe("string");
      expect(m.workspace_env).toBe("MRA_WORKSPACE");
      expect(Object.keys(m).every((x) => ["name", "version", "desc", "kind", "phrases", "schedule", "params", "directive", "workspace_env"].includes(x))).toBe(true);
      const s = m.schedule;
      expect(DAYS).toContain(s.days);
      expect(seen.has(s.days)).toBe(false);
      seen.add(s.days);
      expect(s.days).not.toBe("sat");
      expect(/^\d{2}:\d{2}$/.test(s.time) && /^\d{2}:\d{2}$/.test(s.not_before)).toBe(true);
      expect(s.tz_offset_minutes).toBe(360);
      expect(s.catchup_minutes >= 1 && s.catchup_minutes <= 45).toBe(true);
      // latest start 20:00, clear of the 20:45 busy window and the 21:00 teaching
      const [h, mi] = s.time.split(":").map(Number);
      expect(h * 60 + mi + s.catchup_minutes).toBeLessThanOrEqual(20 * 60);
      expect(MOD_RS).toContain(`("${name}/skill.json", include_str!("../../skills/${name}/skill.json"))`);
      expect(MOD_RS).toContain(`("${name}/SKILL.md", include_str!("../../skills/${name}/SKILL.md"))`);
    });
    it(`${name}'s SKILL.md asks for a summary the cloud accepts`, () => {
      const md = readFileSync(join(SKILLS, name, "SKILL.md"), "utf8");
      expect(Buffer.byteLength(md)).toBeLessThan(24 * 1024);
      const listed = md.match(/<one of: ([^>]+)>/)![1].split(",").map((x) => x.trim());
      for (const metric of listed) expect(METRICS[metric], `${name}: ${metric}`).toBeTruthy();
      expect(md).toContain(`"dept":"${k}"`);
      const sample = {
        dept: k,
        date: "2026-12-30",
        new: [{ text: "One official change on 2026-12-10", strength: "official" }],
        try: "One test",
        stop: null,
        evidence: "official",
        test: { metric: listed[0], baseline: null, bar: 1, direction: "up", days: 14 },
        sources: [{ title: "Official page", url: "https://example.org/x", date: "2026-12-01", strength: "official" }],
      };
      expect(typeof parseNote(sample)).toBe("object");
      expect(md).toMatch(/≤ 40 lines/);
      expect(md).toMatch(/≤ 6 lines/);
    });
  }
});
