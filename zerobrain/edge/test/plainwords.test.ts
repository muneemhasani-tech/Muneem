import { describe, expect, it } from "vitest";
import { plainCommand, rewritePlainWords } from "../src/plainwords";

describe("plain words become commands", () => {
  it("reads reminders with the time first or last", () => {
    expect(plainCommand("Remind me in 2 hours to call the Purbachal seller")).toBe("/remind in 2 hours to call the Purbachal seller");
    expect(plainCommand("remind me to call Karim at 5pm")).toBe("/remind at 5pm call Karim");
    expect(plainCommand("Remind me to send the deed tomorrow 9am.")).toBe("/remind tomorrow 9am send the deed");
    expect(plainCommand("remind me every day 8:00 to review the leads")).toBe("/remind every day 8:00 to review the leads");
    expect(plainCommand("set a reminder for tomorrow 10:30 to visit Banani")).toBe("/remind tomorrow 10:30 to visit Banani");
    expect(plainCommand("remind me what we said about Banani")).toBeNull();
  });
  it("knows the everyday asks, in English and Bangla", () => {
    expect(plainCommand("What's on today?")).toBe("/today");
    expect(plainCommand("my day")).toBe("/today");
    expect(plainCommand("what do I have tomorrow")).toBe("/tomorrow");
    expect(plainCommand("this week")).toBe("/week");
    expect(plainCommand("Is my laptop on?")).toBe("/status");
    expect(plainCommand("show my reminders")).toBe("/reminders");
    expect(plainCommand("আজকে কী আছে?")).toBe("/today");
    expect(plainCommand("menu")).toBe("/menu");
    expect(plainCommand("Good answer")).toBe("/good");
    expect(plainCommand("that's wrong")).toBe("/bad");
    expect(plainCommand("wrong, it's 2,160 sq ft")).toBe("/fix 2,160 sq ft");
    expect(plainCommand("search my notes for Karim")).toBe("/find Karim");
    expect(plainCommand("morning brief")).toBe("/brief now");
  });
  it("leaves real questions alone", () => {
    for (const q of ["What papers should I check before buying a flat?", "find me a flat in Gulshan", "Write a post about khas land", "/today", "today I met Karim in Gulshan about the plot"])
      expect(plainCommand(q)).toBeNull();
  });
  it("rewrites the update only into commands the bot knows, and never a reply", () => {
    const u: any = { message: { text: "remind me in 30 minutes to call Usha" } };
    expect(rewritePlainWords(u)).toBe(true);
    expect(u.message.text).toBe("/remind in 30 minutes to call Usha");
    const r: any = { message: { text: "my day", reply_to_message: { text: "x" } } };
    expect(rewritePlainWords(r)).toBe(false);
    const q: any = { message: { text: "Is the Purbachal plot good?" } };
    expect(rewritePlainWords(q)).toBe(false);
    expect(q.message.text).toBe("Is the Purbachal plot good?");
  });
  it("every phrase lands on a command the cloud accepts", () => {
    for (const t of ["what's on today", "what do I have tomorrow", "this week", "show my reminders", "is my laptop on", "menu", "help", "good answer", "that's wrong", "wrong, it's 2,160 sq ft", "search my notes for Karim", "morning brief", "what did you learn", "learn now", "turn off alerts", "remind me to call Karim at 5pm"]) {
      const u: any = { message: { text: t } };
      expect([t, rewritePlainWords(u)]).toEqual([t, true]);
    }
  });
});
