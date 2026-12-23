// One file per plot, joining the two government sites on the key they share: mouza + dag.
// DLRMS (the khatian) says who owns the dag, how big it is and what kind of land it is. RAJUK (the DAP report)
// says what the same dag may be used for. ZeroBrain reads each paper he sends, keeps the facts under mouza + dag,
// and once both are in, writes one plain report that checks them against each other and against RAJUK's
// acquired land list. No site is queried: both papers come from him (see docs/inhouse/land-records.md).

import { acquiredLines, normMouza, type AcqList } from "./acquired";

type Reply = { text: string };

export interface PlotFacts {
  kind: "khatian" | "dap";
  mouza: string | null;
  jl: string | null;
  dag: string | null;
  area_decimal: number | null;
  land_class: string | null;
  owners: string[];
  khatian: string | null;
  zone: string | null;
  allowed_use: string | null;
  far: string | null;
  road_width: string | null;
  warnings: string[];
  at: number;
}

export interface PlotFile { mouza: string; dag: string; khatian?: PlotFacts; dap?: PlotFacts }

export interface PlotDeps {
  kvGet(k: string): Promise<string | null>;
  kvSet(k: string, v: string): Promise<void>;
  now(): number;
}

const BN = "০১২৩৪৫৬৭৮৯";
const ascii = (s: string) => [...s].map((c) => (BN.includes(c) ? String(BN.indexOf(c)) : c)).join("");

/** "৩৩৮১", "3381", "dag 3381/1" -> "3381/1"; null when there is no number. */
export function normDag(s: string | null | undefined): string | null {
  const m = ascii(String(s ?? "")).match(/\d+(?:\s*\/\s*\d+)?/);
  return m ? m[0].replace(/\s+/g, "") : null;
}

export const plotKey = (mouza: string, dag: string) => `plot:${normMouza(mouza)}|${normDag(dag)}`;

/** The tail the reader is asked to add to its answer, so the facts can be kept as well as shown. */
export function plotDataAsk(kind: "khatian" | "dap", dagNamed?: string): string {
  const which = dagNamed ? `dag ${dagNamed} (the one the buyer named)` : "the first dag on the page";
  return [
    `After your answer, add one last line that starts with PLOT_DATA: and then one line of JSON about ${which}, with these keys:`,
    'mouza, jl, dag, area_decimal (a number in decimal; 1 acre = 100 decimal), land_class (as written), owners (list of names),',
    "khatian, zone, allowed_use, far, road_width, warnings (list). Use null or [] for anything the page does not show.",
    kind === "dap" ? "For a DAP report, owners and land_class are usually not shown." : "For a khatian, zone, allowed_use, far and road_width are usually not shown.",
  ].join(" ");
}

/** Split the reader's answer into what he reads and the facts to keep. Bad or missing JSON keeps the answer whole. */
export function splitPlotData(answer: string, kind: "khatian" | "dap", at: number): { text: string; facts: PlotFacts | null } {
  const i = answer.lastIndexOf("PLOT_DATA:");
  if (i < 0) return { text: answer.trim(), facts: null };
  const text = answer.slice(0, i).replace(/```(json)?\s*$/i, "").trim();
  const raw = answer.slice(i + "PLOT_DATA:".length).replace(/```/g, "");
  const a = raw.indexOf("{");
  const b = raw.lastIndexOf("}");
  if (a < 0 || b <= a) return { text, facts: null };
  try {
    const j = JSON.parse(raw.slice(a, b + 1));
    const str = (v: unknown) => (typeof v === "string" && v.trim() && !/^not shown$/i.test(v.trim()) ? v.trim().slice(0, 120) : typeof v === "number" ? String(v) : null);
    const list = (v: unknown) => (Array.isArray(v) ? v.map(str).filter((x): x is string => !!x).slice(0, 12) : []);
    const num = Number(ascii(String(j.area_decimal ?? "")).replace(/[^\d.]/g, ""));
    return {
      text,
      facts: {
        kind,
        mouza: str(j.mouza),
        jl: str(j.jl),
        dag: normDag(str(j.dag)),
        area_decimal: Number.isFinite(num) && num > 0 ? num : null,
        land_class: str(j.land_class),
        owners: list(j.owners),
        khatian: str(j.khatian),
        zone: str(j.zone),
        allowed_use: str(j.allowed_use),
        far: str(j.far),
        road_width: str(j.road_width),
        warnings: list(j.warnings),
        at,
      },
    };
  } catch {
    return { text, facts: null };
  }
}

/** Keep the facts under mouza + dag. The mouza and dag he typed win over what the reader saw (they name the plot he
 *  means); without either, nothing is kept. Returns the plot's file after the save. */
export async function savePlotFacts(d: PlotDeps, facts: PlotFacts, typed: { mouza?: string; dag?: string }): Promise<PlotFile | null> {
  const mouza = typed.mouza || facts.mouza;
  const dag = normDag(typed.dag) || facts.dag;
  if (!mouza || !dag) return null;
  const key = plotKey(mouza, dag);
  const old = (JSON.parse((await d.kvGet(key)) || "null") as PlotFile | null) ?? { mouza, dag };
  const file: PlotFile = { ...old, mouza: old.mouza || mouza, dag, [facts.kind]: facts };
  await d.kvSet(key, JSON.stringify(file));
  return file;
}

export async function loadPlot(d: Pick<PlotDeps, "kvGet">, mouza: string, dag: string): Promise<PlotFile | null> {
  try {
    return JSON.parse((await d.kvGet(plotKey(mouza, dag))) || "null");
  } catch {
    return null;
  }
}

// ---------- the report ----------

const WATER = /পুকুর|ডোবা|জলাশয়|জলা|খাল|বিল|নদী|দিঘি|হাওর|pond|ditch|water|canal|river|lake|beel/iu;
const FARM = /নাল|ধানী|ধানি|কৃষি|চাষ|বোরো|আমন|crop|farm|agri|paddy/iu;
const HOME = /ভিটি|ভিটা|বাড়ি|বাস্তু|বসত|homestead|residential/iu;
const DAP_RED = /flood\s*flow|water\s*body|wet\s*land|retention|agricultur|farm|park|open\s*space|restricted|জলাশয়|বন্যা|কৃষি/iu;
const DAP_HOUSES = /residential|housing|mixed|আবাসিক/iu;

function sameMouza(a: string | null, b: string | null): boolean | null {
  if (!a || !b) return null;
  const x = normMouza(a);
  const y = normMouza(b);
  const bn = (t: string) => /[\u0980-\u09ff]/.test(t);
  if (bn(x) !== bn(y)) return null; // a Bangla khatian and an English DAP report: the dag decides
  return x === y || x.replace(/\s/g, "") === y.replace(/\s/g, "");
}

/** Problems first, as short plain sentences. Each item is [problem?, line]. */
export function plotReport(file: PlotFile, acquired: AcqList | null): string {
  const k = file.khatian;
  const p = file.dap;
  const lines: string[] = [];
  const problems: string[] = [];

  // 1. same plot on both papers
  if (k && p) {
    const m = sameMouza(k.mouza, p.mouza);
    const dagOk = k.dag && p.dag ? k.dag === p.dag : null;
    if (m === false || dagOk === false) {
      problems.push("the two papers may not be the same plot");
      lines.push(`Same plot: no. The khatian says mouza ${k.mouza ?? "not shown"}, dag ${k.dag ?? "not shown"}. The DAP report says mouza ${p.mouza ?? "not shown"}, dag ${p.dag ?? "not shown"}.`);
    } else lines.push(`Same plot: yes, both papers say mouza ${file.mouza}, dag ${file.dag}.`);
  }

  // 2. size
  if (k?.area_decimal && p?.area_decimal) {
    const diff = Math.abs(k.area_decimal - p.area_decimal) / Math.max(k.area_decimal, p.area_decimal);
    if (diff > 0.1) {
      problems.push("the size is different on the two papers");
      lines.push(`Size: the khatian says ${k.area_decimal} decimal, the DAP report says ${p.area_decimal} decimal. Ask a surveyor to measure it.`);
    } else lines.push(`Size: about ${k.area_decimal} decimal on both papers.`);
  } else if (k?.area_decimal) lines.push(`Size: ${k.area_decimal} decimal (khatian).`);

  // 3. owner
  if (k) lines.push(`Owner: ${k.owners.length ? k.owners.join(", ") : "not shown"}${k.khatian ? ` (khatian ${k.khatian})` : ""}.`);

  // 4. what kind of land, against what RAJUK allows
  const cls = k?.land_class ?? "";
  const dapText = [p?.zone, p?.allowed_use, ...(p?.warnings ?? [])].filter(Boolean).join(" ");
  if (cls && WATER.test(cls)) {
    problems.push("the khatian calls it water land");
    lines.push(`Land type: the khatian says "${cls}". Water land usually cannot be filled or built on.`);
  } else if (cls && FARM.test(cls) && (!p || DAP_HOUSES.test(dapText))) {
    lines.push(`Land type: the khatian says "${cls}" (farmland). To build a house you may first need a land type change at the AC Land office.`);
  } else if (cls) lines.push(`Land type: "${cls}"${HOME.test(cls) ? " (house land)" : ""}.`);

  if (p) {
    if (DAP_RED.test(dapText)) problems.push("RAJUK's plan limits building here");
    lines.push(`RAJUK plan: ${p.zone ?? "zone not shown"}${p.allowed_use ? `. Allowed: ${p.allowed_use}` : ""}.`);
    if (p.warnings.length) lines.push(`RAJUK warnings: ${p.warnings.join(", ")}.`);
    if (p.far || p.road_width) lines.push(`Building rules: ${[p.far ? `FAR ${p.far}` : "", p.road_width ? `road ${p.road_width}` : ""].filter(Boolean).join(", ")}.`);
  }

  // 5. RAJUK's acquired land list
  const acq = acquiredLines(acquired, file.mouza);
  if (acq[0]?.startsWith("⚠️")) problems.push("RAJUK took over land in this mouza");

  const missing = !k ? "khatian" : !p ? "DAP report" : null;
  const verdict = !k && !p
    ? "I don't have any papers for this plot yet."
    : problems.length
    ? `${problems.length} thing${problems.length > 1 ? "s" : ""} to check: ${problems.join("; ")}.`
    : missing
      ? "Nothing wrong so far, but one paper is still missing."
      : "Both papers agree, and nothing on them stops a purchase.";
  const next = missing
    ? missing === "khatian"
      ? `Next step: send the khatian photo with the caption "khatian mouza ${file.mouza} dag ${file.dag}".`
      : `Next step: get the DAP report (Find Plot, then Download Report) and send it with the caption "dap mouza ${file.mouza} dag ${file.dag}".`
    : problems.length
      ? "Next step: ask the seller to clear these in writing before you pay anything."
      : "Next step: check the namjari (mutation) is in the seller's name, then have a lawyer check the deed chain.";

  return [`Plot report: mouza ${file.mouza}, dag ${file.dag}`, "", verdict, "", ...acq, ...lines, "", next].join("\n");
}

/** /plot mouza X dag Y */
export async function plotCommand(d: Pick<PlotDeps, "kvGet">, arg: string, acquired: AcqList | null, parse: (a: string) => { mouza?: string; dag?: string }): Promise<Reply> {
  const a = parse(arg);
  if (!a.mouza || !a.dag) {
    return {
      text: [
        "Send the mouza and the dag, like: /plot mouza Badda dag 3381",
        "",
        "I keep what I read from the khatian (DLRMS) and the DAP report (RAJUK) for each plot. With both, I check them against each other.",
      ].join("\n"),
    };
  }
  const file = (await loadPlot(d, a.mouza, a.dag)) ?? { mouza: a.mouza, dag: normDag(a.dag) ?? a.dag };
  return { text: plotReport(file, acquired) };
}
