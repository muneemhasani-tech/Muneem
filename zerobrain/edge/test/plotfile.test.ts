import { describe, expect, it } from "vitest";
import { normDag, plotCommand, plotKey, plotReport, savePlotFacts, splitPlotData, type PlotDeps } from "../src/plotfile";
import { landDocQuestion, parseLandAsk } from "../src/landcheck";
import { parseCloudCommand } from "../src/extras";
import { readingGrade } from "../sandbox/messages";

const memDeps = (): PlotDeps & { kv: Map<string, string> } => {
  const kv = new Map<string, string>();
  return { kv, kvGet: async (k) => kv.get(k) ?? null, kvSet: async (k, v) => void kv.set(k, v), now: () => 1 };
};
const khatianAnswer = (o: object) => `Looks clean.\nOwner: Abdul Karim\nNext step: check namjari.\nPLOT_DATA: ${JSON.stringify(o)}`;
const K = { mouza: "বাড্ডা", dag: "৩৩৮১", area_decimal: 8.25, land_class: "ভিটি", owners: ["আব্দুল করিম"], khatian: "1245" };
const D = { mouza: "Badda", dag: "3381", area_decimal: 8.3, zone: "Urban residential zone", allowed_use: "Houses up to 6 floors", far: "3.5", road_width: "6 m", warnings: [] };
const LIST = { rows: [{ case: "৫৫/৫৮-৫৯", project: "Badda road", year: "1959", acres: "10", mouza: "বাড্ডা", mouzaEn: "Badda", district: "ঢাকা" }], readAt: Date.UTC(2026, 11, 23), source: "x" };

describe("plot file: one plot on both sites", () => {
  it("joins on mouza and dag, in Bangla or English digits", () => {
    expect(normDag("৩৩৮১")).toBe("3381");
    expect(normDag("dag 12 / 3")).toBe("12/3");
    expect(plotKey("Badda", "৩৩৮১")).toBe(plotKey("badda", "3381"));
  });

  it("asks the reader for the facts and keeps them out of what he reads", () => {
    expect(landDocQuestion("khatian mouza Badda dag 3381")).toMatch(/PLOT_DATA:.*dag 3381 \(the one the buyer named\)/s);
    const { text, facts } = splitPlotData(khatianAnswer(K), "khatian", 5);
    expect(text).not.toMatch(/PLOT_DATA/);
    expect(text).toMatch(/^Looks clean\./);
    expect(facts).toMatchObject({ kind: "khatian", dag: "3381", area_decimal: 8.25, owners: ["আব্দুল করিম"] });
    expect(splitPlotData("Just an answer", "dap", 5).facts).toBeNull();
    expect(splitPlotData("Answer\nPLOT_DATA: {broken", "dap", 5)).toEqual({ text: "Answer", facts: null });
  });

  it("keeps both papers under one plot and writes a clean report when they agree", async () => {
    const d = memDeps();
    const typed = parseLandAsk("mouza Badda dag 3381");
    await savePlotFacts(d, splitPlotData(khatianAnswer(K), "khatian", 1).facts!, typed);
    const file = await savePlotFacts(d, splitPlotData(khatianAnswer(D), "dap", 2).facts!, typed);
    expect(file?.khatian && file?.dap).toBeTruthy();
    const t = plotReport(file!, null);
    expect(t).toMatch(/^Plot report: mouza Badda, dag 3381\n\nBoth papers agree/);
    expect(t).toMatch(/Same plot: yes/);
    expect(t).toMatch(/Size: about 8\.25 decimal on both papers/);
    expect(t).toMatch(/Owner: আব্দুল করিম \(khatian 1245\)/);
    expect(t).toMatch(/Building rules: FAR 3\.5, road 6 m/);
    expect(t).toMatch(/Next step: check the namjari/);
    expect(readingGrade(t.replace(/[\u0980-\u09ff]+/g, "x"))).toBeLessThanOrEqual(8);
  });

  it("puts the problems first: wrong dag, size gap, water land, a limiting zone, acquired mouza", () => {
    const file = {
      mouza: "Badda",
      dag: "3381",
      khatian: splitPlotData(khatianAnswer({ ...K, land_class: "পুকুর", area_decimal: 12 }), "khatian", 1).facts!,
      dap: splitPlotData(khatianAnswer({ ...D, dag: "3382", zone: "Flood flow zone", warnings: ["flood flow zone"] }), "dap", 2).facts!,
    };
    const t = plotReport(file, LIST);
    expect(t).toMatch(/^Plot report.*\n\n5 things to check: the two papers may not be the same plot; the size is different/);
    expect(t).toMatch(/water land/);
    expect(t).toMatch(/RAJUK's plan limits building here/);
    expect(t).toMatch(/RAJUK took over land in this mouza/);
    expect(t).toMatch(/Next step: ask the seller to clear these in writing/);
  });

  it("says what is missing, and /plot works as a command", async () => {
    const d = memDeps();
    await savePlotFacts(d, splitPlotData(khatianAnswer(K), "khatian", 1).facts!, { mouza: "Badda", dag: "3381" });
    const t = (await plotCommand(d, "mouza Badda dag 3381", null, parseLandAsk)).text;
    expect(t).toMatch(/one paper is still missing/);
    expect(t).toMatch(/caption "dap mouza Badda dag 3381"/);
    expect((await plotCommand(d, "mouza Gulshan dag 1", null, parseLandAsk)).text).toMatch(/I don't have any papers for this plot yet/);
    expect((await plotCommand(d, "", null, parseLandAsk)).text).toMatch(/\/plot mouza Badda dag 3381/);
    expect(parseCloudCommand("/plot mouza Badda dag 3381")).toEqual({ op: "plot", arg: "mouza Badda dag 3381" });
  });
});
