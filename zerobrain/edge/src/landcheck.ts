// /landcheck: how to check a plot on the free government sites, laptop on or off. ZeroBrain gives the steps and
// links; it does not log in to or read these sites itself (see docs/inhouse/land-records.md for why).
// Plain text, no AI model.

import { acquiredLines, type AcqList } from "./acquired";
import { plotDataAsk } from "./plotfile";

type Reply = { text: string };

export interface LandAsk { dag?: string; khatian?: string; mouza?: string; project?: string }

/** "dag 3381 mouza Purbachal", "khatian 1245", "project Sunvalley" -> the parts given. */
export function parseLandAsk(arg: string): LandAsk {
  const t = arg.trim();
  const grab = (k: string) => t.match(new RegExp(`\\b${k}\\s*(?:no\\.?|number|#)?\\s*[:-]?\\s*([^,;\\n]+?)(?=\\s+(?:dag|khatian|mouza|project)\\b|[,;\\n]|$)`, "i"))?.[1]?.trim();
  return { dag: grab("dag"), khatian: grab("khatian"), mouza: grab("mouza"), project: grab("project") };
}

export const DLRMS = "https://dlrms.land.gov.bd";
export const LAND_MAP = "https://map.land.gov.bd";
export const DAP_MAP = "https://masterplan.rajuk.gov.bd";
export const RAJUK_LISTS = "https://rajuk.gov.bd/pages/static-pages/6922dbda933eb65569e0d00c";

export function landcheckCommand(arg: string, acquired: AcqList | null = null): Reply {
  const a = parseLandAsk(arg);
  if (a.project) {
    return {
      text: [
        `To see if a plot is inside the approved "${a.project}" project, check RAJUK's own list.`,
        "",
        `• Where: ${RAJUK_LISTS}`,
        "• Look for: the list of approved private housing projects, and the project's approved layout map",
        "• Also there: the list of land RAJUK has taken over (acquisition cases)",
        "",
        "The lists are scanned pages in Bangla. Send me the page that matters and I'll read it for you.",
      ].join("\n"),
    };
  }
  const plot = [a.mouza ? `mouza ${a.mouza}` : "", a.dag ? `dag ${a.dag}` : "", a.khatian ? `khatian ${a.khatian}` : ""].filter(Boolean).join(", ");
  const warn = acquiredLines(acquired, a.mouza);
  return {
    text: [
      plot ? `Here's how to check ${plot} for free.` : "Here's how to check a plot for free, in four steps.",
      "",
      ...warn,
      `1. Owner: on ${DLRMS}, pick the district, upazila and mouza. ${a.khatian ? `Type khatian ${a.khatian} in the search box.` : a.dag ? `Use the "অধিকতর অনুসন্ধান" button to search dag ${a.dag}.` : "Search by khatian, dag or owner name."}`,
      `2. Recent sales: on the same site, open the "নামজারি খতিয়ান" tab. It shows the owner after a sale or inheritance.`,
      `3. Where it is: open the mouza map on ${LAND_MAP}.`,
      `4. What can be built: on ${DAP_MAP}, tap Find Plot, pick the upazila, mouza and plot, then Download Report.`,
      "",
      `Then send me the khatian photo with the caption "khatian" and the deed details, like: khatian owner Abdul Karim, dag 3381, 8.25 decimal. For the DAP report, use the caption "dap". I'll read it and tell you what doesn't match.`,
      "",
      "A khatian copy with a QR code costs Tk 120 on the same site. The search is free.",
      "",
      "Or let your laptop do step 1: /landlook Narayanganj Araihazar RS mouza 9 khatian 5, or by dag: /landlook United City mutation mouza Boro Kathaldia dag 19064.",
    ].join("\n"),
  };
}

// ---------- reading a land record or a DAP report he sends ----------

/** A photo or file captioned "khatian ...", "porcha ...", "namjari ...", "dap ..." or "land ...". */
export function isLandDocCaption(caption: string): boolean {
  return /^\s*(khatian|porcha|namjari|mutation|dap|land\s*(check|record|paper)s?|খতিয়ান|পর্চা|নামজারি)(?=$|[\s,.:;])/iu.test(caption);
}

/** The question for the file reader: what to pull out, what to compare with the deed details he typed, and how to say it. */
export const landDocKind = (caption: string): "khatian" | "dap" => (/^\s*dap\b/i.test(caption) ? "dap" : "khatian");

export function landDocQuestion(caption: string): string {
  const deed = caption.replace(/^\s*\S+\s*/, "").trim();
  const isDap = /^\s*dap\b/i.test(caption);
  const fields = isDap
    ? "the plot (mouza and dag), the land use zone and sub-zone, what may be built there, the floor area ratio or height limit, the road width, and any warning such as flood flow zone, water body, wetland, farmland, park or restricted area"
    : "the khatian number, survey type (CS, SA, RS, BS or city survey), mouza and JL number, every owner with their share, each dag number with its area and land class, and any note about government (khas) land, acquisition or a court case";
  return [
    `This is a ${isDap ? "RAJUK DAP report" : "land record (khatian or mutation)"} from a public government site. Read it carefully, in Bangla or English.`,
    `Pull out ${fields}. Use only what the page shows; write "not shown" for anything missing, and never guess.`,
    deed ? `The buyer was told: ${deed}. Say plainly whether each of those details matches the page, and list every one that does not.` : "",
    "Answer for someone in 8th grade, in English: first one short sentence with the verdict (looks clean, or the problems in a few words). Then short lines that start with a label and a colon, like Owner: ... Then one line that starts with Next step: saying the single most useful thing to check next. Keep Bangla names as written.",
    plotDataAsk(isDap ? "dap" : "khatian", parseLandAsk(deed).dag),
  ].filter(Boolean).join("\n");
}
