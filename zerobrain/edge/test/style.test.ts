import { describe, expect, it } from "vitest";
import { buttonLabel, look, lookMarkup, plainLook, stripLeadEmoji, STYLE_RULE } from "../src/style";
import { EDGE_SYSTEM } from "../src/logic";
import { MENU_KEYBOARD, MORE_KEYBOARD, PROMPTS, PROPERTY_KEYBOARD, rewriteTaps } from "../src/buttons";

describe("ZeroBrain's look in Telegram", () => {
  it("sets the point in bold with room under it, and gives list labels weight", () => {
    const t = "🏦 ৳66,060 a month for 20 years.\n• Down payment: ৳16 lakh\n• Total paid: ৳1.59 crore\n\n_Banks add fees._";
    expect(look(t)).toBe("<b>৳66,060 a month for 20 years.</b>\n\n• <b>Down payment:</b> ৳16 lakh\n• <b>Total paid:</b> ৳1.59 crore\n\n<i>Banks add fees.</i>");
    expect(plainLook(t)).toBe("৳66,060 a month for 20 years.\n\n• Down payment: ৳16 lakh\n• Total paid: ৳1.59 crore\n\nBanks add fees.");
  });
  it("turns model Markdown into Telegram HTML and escapes the rest", () => {
    expect(look("Fees\n\n- **Stamp duty:** 1.5% *(2026)*\n## Next\n`a<b` & c")).toBe("<b>Fees</b>\n\n• <b>Stamp duty:</b> 1.5% <i>(2026)</i>\n<b>Next</b>\n<code>a&lt;b</code> &amp; c");
    expect(look("<b>not a tag</b>")).toBe("&lt;b&gt;not a tag&lt;/b&gt;");
    expect(look("2*3 = 6, file_name_here, a lone * star")).toBe("2*3 = 6, file_name_here, a lone * star");
    expect(look("```\n**x** <y>\n```")).toBe("<pre>**x** &lt;y&gt;</pre>");
  });
  it("removes emoji that start a line, keeps ones inside a sentence, and drops rule lines", () => {
    expect(stripLeadEmoji("☁️ answer")).toBe("answer");
    expect(stripLeadEmoji("🧑‍💼 Hiring")).toBe("Hiring");
    expect(stripLeadEmoji("  🇧🇩 Dhaka")).toBe("  Dhaka");
    expect(look("one line with 👍 inside")).toBe("one line with 👍 inside");
    expect(look("Title\n———\n\n\n\nbody")).toBe("<b>Title</b>\n\nbody");
  });
  it("leaves a sentence with a colon alone and does not bold a long first line", () => {
    expect(look("• I met Rahim, and he said: wait")).toBe("• I met Rahim, and he said: wait");
    expect(look("• Rahim said this. Then: wait")).toBe("• Rahim said this. Then: wait");
    const long = "x".repeat(200);
    expect(look(`${long}\nmore`)).toBe(`${long}\nmore`);
    expect(look("• 1. not a label: fine")).toContain("• ");
  });
  it("writes buttons as words led by one symbol that means that thing", () => {
    expect(buttonLabel("🏠 Property tools")).toBe("🏠 Property tools");
    expect(buttonLabel("☀️ Morning brief")).toBe("☀️ Morning brief");
    expect(buttonLabel("🗑 #12")).toBe("Delete #12");
    expect(buttonLabel("🗑")).toBe("Delete");
    expect(buttonLabel("⏸ khatian")).toBe("Pause khatian");
    expect(buttonLabel("▶️ Learn now")).toBe("Learn now");
    expect(buttonLabel("🎉 Hired")).toBe("Hired");
    expect(buttonLabel("👍")).toBe("👍");
    expect(buttonLabel("✅ 👎")).toBe("✓ 👎");
    expect(buttonLabel("+1 hour")).toBe("+1 hour");
    const m = lookMarkup({ inline_keyboard: [[{ text: "🔄 Refresh", callback_data: "c:/x" }]] });
    expect(m.inline_keyboard[0][0]).toEqual({ text: "Refresh", callback_data: "c:/x" });
  });
  it("the bottom menu is plain words (30 Dec), older keyboards keep one allowed symbol, and old labels still work", () => {
    const bottom: string[] = (MENU_KEYBOARD as any).keyboard.flat().map((b: any) => b.text);
    expect(bottom).toEqual(["My day", "Property", "MRA"]);
    for (const l of bottom) expect(/^[\p{L} ]+$/u.test(l), l).toBe(true);
    const labels: string[] = [MORE_KEYBOARD, PROPERTY_KEYBOARD].flatMap((k: any) => k.inline_keyboard.flat()).map((b: any) => b.text);
    for (const l of labels) {
      expect(buttonLabel(l), l).toBe(l);
      expect(/^\S+ [\p{L}\p{N}]/u.test(l), l).toBe(true);
      expect(l.length, l).toBeLessThanOrEqual(22);
    }
    // one meaning per symbol within each keyboard (the older More keyboard shares 🧠 and 🧑‍💼 with the areas)
    for (const k of [(PROPERTY_KEYBOARD as any).inline_keyboard.flat(), (MORE_KEYBOARD as any).inline_keyboard.flat()]) {
      const ls = k.map((b: any) => b.text).filter((l: string) => !l.startsWith("📑"));
      expect(new Set(ls.map((l: string) => l.split(" ")[0])).size).toBe(ls.length);
    }
    for (const [old, cmd] of [["🧠 Learn", "/learn"], ["Status", "/status"], ["👍 Good", "/good"], ["💻 Laptop on?", "/status"], ["🛠 Do a task", "/prompt work"], ["🗓 Today", "/tap a:day"], ["📣 MRA", "/tap a:mra"]]) {
      const u: any = { message: { text: old } };
      expect(rewriteTaps(u)).toBe(true);
      expect(u.message.text).toBe(cmd);
    }
  });
  it("matches a reply to a prompt as Telegram shows it after styling", () => {
    const u: any = { message: { text: "5 katha", reply_to_message: { from: { is_bot: true }, text: plainLook(PROMPTS.units.text) } } };
    expect(rewriteTaps(u)).toBe(true);
    expect(u.message.text).toBe("/units 5 katha");
  });
  it("asks the cloud model to write in the same style", () => {
    expect(EDGE_SYSTEM).toContain(STYLE_RULE);
    expect(STYLE_RULE).toContain("No emoji");
  });
});
