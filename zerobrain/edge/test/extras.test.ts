import { describe, expect, it } from "vitest";
import {
  agendaText,
  alertStep,
  briefDue,
  briefText,
  cloudRoute,
  eventsBetween,
  fileOf,
  findTerms,
  isSpeech,
  fmtWhen,
  fromLocal,
  localDateKey,
  localMidnight,
  nextRepeat,
  parseCloudCommand,
  parseIcs,
  parseWhen,
  quietHour,
  snippet,
  toBase64,
  tzOffsetMinutes,
  wallToUtc,
  withTranscript,
} from "../src/extras";
import { extractOwner } from "../src/logic";

const OFF = 360; // Dhaka
// Tue 15 Dec 2026, 21:18 in Dhaka = 15:18 UTC
const NOW = Date.UTC(2026, 11, 15, 15, 18);
const local = (d: number, h: number, mi = 0) => fromLocal(2026, 11, d, h, mi, OFF);
const when = (s: string) => {
  const w = parseWhen(s, NOW, OFF);
  if ("error" in w) throw new Error(w.error);
  return w;
};

describe("time zone", () => {
  it("reads offsets in the usual forms", () => {
    expect(tzOffsetMinutes(undefined)).toBe(360);
    expect(tzOffsetMinutes("+06:00")).toBe(360);
    expect(tzOffsetMinutes("-05:30")).toBe(-330);
    expect(tzOffsetMinutes("6")).toBe(360);
    expect(tzOffsetMinutes("330")).toBe(330);
    expect(tzOffsetMinutes("junk")).toBe(360);
  });
  it("formats in the owner's clock", () => {
    expect(localDateKey(NOW, OFF)).toBe("2026-12-15");
    expect(fmtWhen(local(15, 22, 5), NOW, OFF)).toBe("today 22:05");
    expect(fmtWhen(local(16, 9), NOW, OFF)).toBe("tomorrow 09:00");
    expect(fmtWhen(local(18, 9), NOW, OFF)).toBe("Fri 18 Dec 09:00");
    expect(localMidnight(NOW, OFF)).toBe(local(15, 0));
  });
});

describe("/remind times", () => {
  it("relative", () => {
    expect(when("in 30m call Rahim")).toEqual({ due: NOW + 30 * 60_000, repeat: null, rest: "call Rahim" });
    expect(when("in 2 hours to send the quote").due).toBe(NOW + 2 * 3_600_000);
    expect(when("in 1h30m stretch").due).toBe(NOW + 90 * 60_000);
    expect(when("in 45 minutes meet Sam")).toMatchObject({ due: NOW + 45 * 60_000, rest: "meet Sam" });
    expect(when("in 3 days renew domain").due).toBe(NOW + 3 * 86_400_000);
  });
  it("clock times roll to tomorrow once passed", () => {
    expect(when("at 22:30 lock up").due).toBe(local(15, 22, 30));
    expect(when("at 17:30 send the quote").due).toBe(local(16, 17, 30));
    expect(when("17:30 send the quote").due).toBe(local(16, 17, 30));
    expect(when("at 9pm x").due).toBe(local(16, 21));
    expect(when("10:15pm x").due).toBe(local(15, 22, 15));
  });
  it("days", () => {
    expect(when("tomorrow 9:00 check the MRA leads")).toMatchObject({ due: local(16, 9), rest: "check the MRA leads" });
    expect(when("tomorrow at 7am gym").due).toBe(local(16, 7));
    expect(when("tomorrow pay rent").due).toBe(local(16, 9));
    expect(when("fri 10am pay the office rent").due).toBe(local(18, 10));
    expect(when("on monday 9:00 numbers").due).toBe(local(21, 9));
    expect(when("tue 22:00 today still").due).toBe(local(15, 22));
    expect(when("tue 9:00 next week").due).toBe(local(22, 9));
    expect(when("2026-12-31 18:00 party")).toMatchObject({ due: local(31, 18), rest: "party" });
  });
  it("repeating", () => {
    expect(when("every day 8:00 review the city packs")).toEqual({ due: local(16, 8), repeat: "day", rest: "review the city packs" });
    expect(when("every mon at 9 weekly numbers")).toMatchObject({ due: local(21, 9), repeat: "week" });
    expect(nextRepeat(local(16, 8), "day", NOW)).toBe(local(17, 8));
    expect(nextRepeat(local(1, 8), "day", NOW)).toBe(local(16, 8)); // missed days are skipped, not sent in a burst
    expect(nextRepeat(local(16, 8), null, NOW)).toBeNull();
  });
  it("refuses what it cannot read", () => {
    for (const bad of ["call Rahim", "5 things", "in 10s x", "at 25:00 x", "in 30m", "today 9:00 already passed", "2020-01-01 old", "every day x"]) {
      expect("error" in parseWhen(bad, NOW, OFF), bad).toBe(true);
    }
  });
});

describe("cloud commands", () => {
  it("parses", () => {
    expect(parseCloudCommand("/remind in 5m tea")).toEqual({ op: "remind", arg: "in 5m tea" });
    expect(parseCloudCommand("/reminders")).toEqual({ op: "reminders" });
    expect(parseCloudCommand("/unremind #12")).toEqual({ op: "unremind", id: 12 });
    expect(parseCloudCommand("/unremind x")).toEqual({ op: "unremind", id: null });
    expect(parseCloudCommand("/today")).toEqual({ op: "agenda", from: "today", days: 1 });
    expect(parseCloudCommand("/week@work_bot")).toEqual({ op: "agenda", from: "today", days: 7 });
    expect(parseCloudCommand("/brief OFF")).toEqual({ op: "brief", arg: "off" });
    expect(parseCloudCommand("/find Rahim quote")).toEqual({ op: "find", q: "Rahim quote" });
    expect(parseCloudCommand("/status")).toBeNull();
    expect(parseCloudCommand("/code fix it")).toBeNull();
    expect(parseCloudCommand("remind me")).toBeNull();
  });
  it("routes cloud work to the cloud, everything else stays laptop-first", () => {
    const inc = (u: any) => extractOwner({ update_id: 1, message: { from: { id: 42 }, chat: { id: 42, type: "private" }, ...u } }, 42)!;
    expect(cloudRoute(inc({ text: "/remind in 5m tea" }))?.kind).toBe("cloud");
    expect(cloudRoute(inc({ photo: [{ file_id: "p" }], caption: "what is this" }))).toEqual({ kind: "photo" });
    // "library ..." photos are for the laptop's picture library, not a question
    expect(cloudRoute(inc({ photo: [{ file_id: "p" }], caption: "library gulshan flat night" }))).toBeNull();
    expect(cloudRoute(inc({ photo: [{ file_id: "p" }], caption: "/library" }))).toBeNull();
    expect(cloudRoute(inc({ document: { file_id: "d", file_name: "a.pdf" } }))).toEqual({ kind: "doc" });
    expect(cloudRoute(inc({ voice: { file_id: "v" } }))).toBeNull();
    expect(cloudRoute(inc({ text: "/code fix" }))).toBeNull();
    expect(cloudRoute(inc({ text: "hello" }))).toBeNull();
    expect(cloudRoute(inc({ text: "/remind in 5m x", forward_origin: {} }))).toBeNull();
  });
});

describe("files", () => {
  const msg = (m: any) => ({ update_id: 3, message: { from: { id: 42 }, chat: { id: 42, type: "private" }, ...m } });
  it("picks the largest photo that fits", () => {
    const f = fileOf(msg({ photo: [{ file_id: "s", file_size: 1000 }, { file_id: "m", file_size: 90_000 }, { file_id: "xl", file_size: 50_000_000 }] }));
    expect(f).toEqual({ id: "m", name: "photo.jpg", mime: "image/jpeg", size: 90_000 });
  });
  it("documents and voice", () => {
    expect(fileOf(msg({ document: { file_id: "d", file_name: "quote.pdf", mime_type: "application/pdf", file_size: 5 } }))).toEqual({ id: "d", name: "quote.pdf", mime: "application/pdf", size: 5 });
    expect(fileOf(msg({ voice: { file_id: "v", duration: 3 } }))).toMatchObject({ id: "v", mime: "audio/ogg" });
    expect(fileOf(msg({ text: "hi" }))).toBeNull();
  });
  it("a transcript becomes an ordinary typed message", () => {
    const u = msg({ voice: { file_id: "v" }, caption: "for InsecTech" });
    const t = withTranscript(u, " remind me to call the buyer ");
    expect(t.message.text).toBe("🎤 remind me to call the buyer\nfor InsecTech");
    expect(t.message.voice).toBeUndefined();
    expect(extractOwner(t, 42)).toEqual({ text: "🎤 remind me to call the buyer\nfor InsecTech", forwarded: false, edited: false, media: null, callback: null });
    expect(u.message.voice).toBeDefined(); // the original is untouched
  });
  it("a recording sent as a file is speech, other files are not", () => {
    const wav = msg({ document: { file_id: "w", file_name: "jfk.wav", mime_type: "audio/x-wav" }, caption: "notes" });
    const byName = msg({ document: { file_id: "m", file_name: "call.m4a" } });
    const pdf = msg({ document: { file_id: "p", file_name: "deck.pdf", mime_type: "application/pdf" }, caption: "notes" });
    expect(isSpeech(extractOwner(wav, 42), wav)).toBe(true);
    expect(isSpeech(extractOwner(byName, 42), byName)).toBe(true);
    expect(isSpeech(extractOwner(pdf, 42), pdf)).toBe(false);
    expect(isSpeech(extractOwner(wav, 42))).toBe(false); // without the update a document stays a document
    expect(isSpeech(extractOwner(msg({ voice: { file_id: "v" } }), 42))).toBe(true);
    expect(isSpeech(extractOwner({ ...wav, message: { ...wav.message, forward_origin: {} } }, 42), wav)).toBe(false);
    const t = withTranscript(wav, "ask not");
    expect(t.message.document).toBeUndefined();
    expect(withTranscript(pdf, "x").message.document).toBeDefined();
  });
  it("base64 matches the standard encoding", () => {
    const bytes = new Uint8Array(70_000).map((_, i) => (i * 31) % 256);
    expect(toBase64(bytes)).toBe(Buffer.from(bytes).toString("base64"));
  });
});

const ICS = [
  "BEGIN:VCALENDAR",
  "BEGIN:VEVENT",
  "UID:a",
  "DTSTART:20261215T080000Z",
  "DTEND:20261215T090000Z",
  "SUMMARY:Call with InsecTech buyer",
  "LOCATION:Zoom",
  "END:VEVENT",
  "BEGIN:VEVENT",
  "UID:b",
  "DTSTART;TZID=Asia/Dhaka:20261201T100000",
  "DTEND;TZID=Asia/Dhaka:20261201T103000",
  "RRULE:FREQ=WEEKLY;BYDAY=TU,TH",
  "EXDATE;TZID=Asia/Dhaka:20261217T100000",
  "SUMMARY:MRA stand-up",
  "END:VEVENT",
  "BEGIN:VEVENT",
  "UID:c",
  "DTSTART;VALUE=DATE:20261216",
  "DTEND;VALUE=DATE:20261217",
  "SUMMARY:Victory Day",
  "END:VEVENT",
  "BEGIN:VEVENT",
  "UID:d",
  "DTSTART;TZID=Europe/London:20261218T090000",
  "DTEND;TZID=Europe/London:20261218T100000",
  "SUMMARY:London\\, call",
  "  with a folded line", // folding drops the first space only
  "END:VEVENT",
  "BEGIN:VEVENT",
  "UID:e",
  "STATUS:CANCELLED",
  "DTSTART:20261215T100000Z",
  "SUMMARY:Cancelled thing",
  "END:VEVENT",
  "BEGIN:VEVENT",
  "UID:b",
  "RECURRENCE-ID;TZID=Asia/Dhaka:20261222T100000",
  "DTSTART;TZID=Asia/Dhaka:20261222T120000",
  "DTEND;TZID=Asia/Dhaka:20261222T123000",
  "SUMMARY:MRA stand-up (moved)",
  "END:VEVENT",
  "BEGIN:VEVENT",
  "UID:f",
  "DTSTART:20261201T013000Z",
  "DURATION:PT1H",
  "RRULE:FREQ=DAILY;COUNT=3",
  "SUMMARY:Three days only",
  "END:VEVENT",
  "END:VCALENDAR",
].join("\r\n");

describe("calendar", () => {
  const ev = parseIcs(ICS, OFF);
  const day = (d: number) => eventsBetween(ev, local(d, 0), local(d + 1, 0), OFF).map((o) => o.summary);
  it("reads zones, folding, escapes and cancellations", () => {
    expect(ev.find((e) => e.uid === "d")!.summary).toBe("London, call with a folded line");
    expect(ev.find((e) => e.uid === "d")!.start).toBe(Date.UTC(2026, 11, 18, 9)); // London is UTC+0 in December
    expect(ev.some((e) => e.summary === "Cancelled thing")).toBe(false);
    expect(wallToUtc({ y: 2026, mo: 6, d: 1, h: 9, mi: 0, s: 0 }, "Europe/London", OFF)).toBe(Date.UTC(2026, 6, 1, 8)); // summer time
    expect(wallToUtc({ y: 2026, mo: 6, d: 1, h: 9, mi: 0, s: 0 }, "Bangladesh Standard Time", OFF)).toBe(Date.UTC(2026, 6, 1, 3)); // unknown zone: owner's clock
  });
  it("expands repeats with exceptions and moved instances", () => {
    expect(day(15)).toEqual(["MRA stand-up", "Call with InsecTech buyer"]);
    expect(day(16)).toEqual(["Victory Day"]);
    expect(day(17)).toEqual([]); // EXDATE
    expect(day(22)).toEqual(["MRA stand-up (moved)"]);
    expect(day(24)).toEqual(["MRA stand-up"]);
    expect(eventsBetween(ev, local(1, 0), local(10, 0), OFF).filter((o) => o.summary === "Three days only").map((o) => o.end - o.start)).toEqual([3_600_000, 3_600_000, 3_600_000]);
  });
  it("writes the agenda", () => {
    const occ = eventsBetween(ev, local(15, 0), local(16, 0), OFF);
    expect(agendaText(occ, local(15, 0), 1, OFF)).toBe("• 10:00–10:30 MRA stand-up\n• 14:00–15:00 Call with InsecTech buyer (Zoom)");
    const week = agendaText(eventsBetween(ev, local(15, 0), local(22, 0), OFF), local(15, 0), 7, OFF);
    expect(week).toContain("Wed 16 Dec\n• all day Victory Day");
    expect(week).not.toContain("Thu 17 Dec");
    expect(agendaText([], local(15, 0), 1, OFF)).toBe("Nothing on the calendar.");
  });
});

describe("brief and alerts", () => {
  it("sends the brief once, in the morning only", () => {
    expect(briefDue(local(16, 9, 1), OFF, 9, "2026-12-15", true)).toBe(true);
    expect(briefDue(local(16, 9, 1), OFF, 9, "2026-12-16", true)).toBe(false);
    expect(briefDue(local(16, 8, 59), OFF, 9, null, true)).toBe(false);
    expect(briefDue(local(16, 13), OFF, 9, null, true)).toBe(false);
    expect(briefDue(local(16, 9, 1), OFF, 9, null, false)).toBe(false);
    const t = briefText({ now: local(16, 9), off: OFF, agenda: "• all day Victory Day", reminders: [{ due: local(16, 17, 30), text: "send quote" }], laptopLine: "Laptop offline: cloud mode.", waiting: 2 });
    expect(t).toContain("Wed 16 Dec");
    expect(t).toContain("• 17:30 send quote");
    expect(t).toContain("2 message(s) waiting");
  });
  it("alerts once after 15 minutes, says when it is back, keeps quiet at night", () => {
    const base = { on: true, online: false, lastSeen: local(15, 12), alerted: false, off: OFF };
    expect(alertStep({ ...base, now: local(15, 12, 10) })).toEqual({ send: null, alerted: false });
    const down = alertStep({ ...base, now: local(15, 12, 16) });
    expect(down.alerted).toBe(true);
    expect(down.send).toContain("offline for 16 min");
    expect(alertStep({ ...base, alerted: true, now: local(15, 12, 30) })).toEqual({ send: null, alerted: true });
    expect(alertStep({ ...base, online: true, alerted: true, now: local(15, 13) }).send).toContain("back online");
    expect(alertStep({ ...base, now: local(15, 23, 30), lastSeen: local(15, 23) })).toEqual({ send: null, alerted: false });
    expect(alertStep({ ...base, on: false, now: local(15, 13) })).toEqual({ send: null, alerted: false });
    expect(alertStep({ ...base, lastSeen: null, now: local(15, 13) })).toEqual({ send: null, alerted: false });
    expect(quietHour(local(15, 7), OFF)).toBe(true);
    expect(quietHour(local(15, 8), OFF)).toBe(false);
  });
});

describe("/find", () => {
  it("cleans the search words", () => {
    expect(findTerms("Rahim's 50% quote_v2 a")).toEqual(["rahims", "50", "quote\\_v2"]);
    expect(findTerms("  ")).toEqual([]);
  });
  it("shows the part around the match", () => {
    const long = "x ".repeat(200) + "the InsecTech quote was 4,200 per tonne " + "y ".repeat(200);
    const s = snippet(long, ["quote"]);
    expect(s).toContain("quote was 4,200");
    expect(s.startsWith("…") && s.endsWith("…")).toBe(true);
  });
});

import { calendarArg, CALENDAR_SETUP, GOOGLE_ICAL_RE } from "../src/extras";
describe("linking the calendar from Telegram", () => {
  const link = "https://calendar.google.com/calendar/ical/abc%40gmail.com/private-0123456789abcdef/basic.ics";
  it("takes the bare link or /calendar <link>", () => {
    expect(GOOGLE_ICAL_RE.test(link)).toBe(true);
    expect(parseCloudCommand(link)).toEqual({ op: "calendarlink", arg: link });
    expect(parseCloudCommand(`/calendar ${link}`)).toEqual({ op: "calendarlink", arg: link });
    expect(calendarArg(link)).toEqual({ kind: "link", url: link });
    expect(calendarArg("off")).toEqual({ kind: "off" });
    expect(calendarArg("")).toEqual({ kind: "setup" });
    expect(calendarArg("http://x.ics")).toEqual({ kind: "bad" });
  });
  it("explains the steps without the computer", () => {
    expect(CALENDAR_SETUP).not.toMatch(/wrangler|computer/);
    expect(CALENDAR_SETUP).toMatch(/Send that link to me here/);
  });
});
