import { beforeEach, describe, expect, it } from "vitest";
import { d1 } from "./d1";
import { VIDEO_HELP, editCommand, onVideoDone, onVideoNext, parseEdit, resetVideoSchema, videoKeyOk, type VideoDeps } from "../src/video";
import { parseCloudCommand } from "../src/extras";
import { MORE_KEYBOARD } from "../src/buttons";

let t = 1_800_000_000_000;
let deps: VideoDeps;
beforeEach(() => {
  resetVideoSchema();
  t = 1_800_000_000_000;
  deps = { DB: d1(), now: () => t };
});
const post = (body: unknown, key = "k".repeat(20)) =>
  new Request("https://edge.example/video/done", { method: "POST", headers: { "x-video-key": key }, body: JSON.stringify(body) });

describe("parseEdit", () => {
  it("turns words into whole arguments", () => {
    expect(parseEdit("run mra-reel Bashundhara talk 2")).toEqual({
      args: ["--json", "run", "mra-reel", "Bashundhara talk 2"],
      label: "edit of Bashundhara talk 2 with mra-reel",
    });
    expect(parseEdit('preview mra-reel "Gulshan; rm -rf /"')).toMatchObject({ args: ["--json", "run", "mra-reel", "Gulshan; rm -rf /", "--plan"] });
    expect(parseEdit("practice")).toMatchObject({ args: ["--json", "practice", "all"] });
    expect(parseEdit("practice v02-pauses")).toMatchObject({ args: ["--json", "practice", "v02-pauses"] });
    expect(parseEdit("status")).toMatchObject({ args: ["--json", "status"] });
    expect(parseEdit("")).toEqual({ help: true });
    expect(parseEdit("queue")).toEqual({ queue: true });
  });
  it("refuses odd input", () => {
    expect(parseEdit("run ../x seq")).toHaveProperty("error");
    expect(parseEdit("run mra-reel")).toHaveProperty("error");
    expect(parseEdit("run mra-reel --server evil")).toHaveProperty("error");
    expect(parseEdit("practice v02;rm")).toHaveProperty("error");
    expect((parseEdit("dance") as { error: string }).error).toBe(VIDEO_HELP);
  });
  it("is a cloud command with buttons", () => {
    expect(parseCloudCommand("/edit run r s")).toEqual({ op: "edit", arg: "run r s" });
    expect(parseCloudCommand("/video")).toEqual({ op: "edit", arg: "" });
    expect(JSON.stringify(MORE_KEYBOARD)).toContain('"c:/edit status"');
  });
});

describe("the Mac's job queue", () => {
  it("queues, hands out once, and reports to Telegram", async () => {
    const r = await editCommand(deps, "run mra-reel Talk 1");
    expect(r.text).toContain("Job #1: edit of Talk 1 with mra-reel");
    expect(r.text).toContain("hasn't connected yet");
    expect((await editCommand(deps, "run mra-reel Talk 1")).text).toContain("already waiting as job #1");
    const first = await (await onVideoNext(deps)).json();
    expect(first.job).toEqual({ id: 1, args: ["--json", "run", "mra-reel", "Talk 1"], label: "edit of Talk 1 with mra-reel" });
    expect((await (await onVideoNext(deps)).json()).job).toBeNull();
    expect((await editCommand(deps, "queue")).text).toContain("#1 edit of Talk 1 with mra-reel: running on the Mac");
    expect((await editCommand(deps, "")).text).toContain("The Mac is on");
    const sent: string[] = [];
    const res = await onVideoDone(post({ id: 1, ok: true, text: "🎬 Edited a copy of Talk 1" }), deps, async (x) => (sent.push(x), true));
    expect(res.status).toBe(200);
    expect(sent).toEqual(["🎬 Edited a copy of Talk 1"]);
    expect((await onVideoDone(post({ id: 1, ok: true, text: "again" }), deps, async () => true)).status).toBe(404);
    expect((await editCommand(deps, "queue")).text).toContain("No video jobs waiting");
  });
  it("marks failures and stale jobs", async () => {
    await editCommand(deps, "doctor");
    await onVideoNext(deps);
    const sent: string[] = [];
    await onVideoDone(post({ id: 1, ok: false, text: "Premiere is not open" }), deps, async (x) => (sent.push(x), true));
    expect(sent[0]).toBe("❌ Premiere is not open");
    await editCommand(deps, "practice");
    await onVideoNext(deps);
    t += 3 * 60 * 60 * 1000;
    await onVideoNext(deps);
    const row = await deps.DB.prepare("SELECT status, result FROM video_jobs WHERE id = 2").first();
    expect(row).toEqual({ status: "failed", result: "stopped: ran longer than 2 hours" });
    t += 10 * 60 * 1000;
    expect((await editCommand(deps, "status")).text).toContain("last seen 10 minutes ago");
  });
  it("caps the queue and checks the Mac's key", async () => {
    for (let i = 0; i < 20; i++) await editCommand(deps, `run r seq ${i}`);
    expect((await editCommand(deps, "run r seq 99")).text).toContain("20 video jobs are already waiting");
    expect(videoKeyOk(post({}), "k".repeat(20))).toBe(true);
    expect(videoKeyOk(post({}, "wrong"), "k".repeat(20))).toBe(false);
    expect(videoKeyOk(post({}), undefined)).toBe(false);
    expect(videoKeyOk(post({}, "short"), "short")).toBe(false);
    expect((await onVideoDone(new Request("https://x/video/done", { method: "POST", body: "nope" }), deps, async () => true)).status).toBe(400);
  });
});
