// /landcheck: how to check a plot on the free government sites, laptop on or off. ZeroBrain gives the steps and
// links; it does not log in to or read these sites itself (see docs/inhouse/land-records.md for why).
// Plain text, no AI model.

type Reply = { text: string };

export interface LandAsk { dag?: string; khatian?: string; mouza?: string; project?: string; developer?: string }

/** "dag 3381 mouza Purbachal", "khatian 1245", "project Sunvalley", "developer Assure" -> the parts given. */
export function parseLandAsk(arg: string): LandAsk {
  const t = arg.trim();
  const grab = (k: string) => t.match(new RegExp(`\\b${k}\\s*(?:no\\.?|number|#)?\\s*[:-]?\\s*([^,;\\n]+?)(?=\\s+(?:dag|khatian|mouza|project|developer)\\b|[,;\\n]|$)`, "i"))?.[1]?.trim();
  return { dag: grab("dag"), khatian: grab("khatian"), mouza: grab("mouza"), project: grab("project"), developer: grab("developer") };
}

export const DLRMS = "https://dlrms.land.gov.bd";
export const LAND_MAP = "https://map.land.gov.bd";
export const DAP_MAP = "https://masterplan.rajuk.gov.bd";
export const RAJUK_LISTS = "https://rajuk.gov.bd/pages/static-pages/6922dbda933eb65569e0d00c";

export function landcheckCommand(arg: string): Reply {
  const a = parseLandAsk(arg);
  if (a.project || a.developer) {
    const what = a.project ? `the project "${a.project}"` : `the developer "${a.developer}"`;
    return {
      text: [
        `To check ${what}, look it up in RAJUK's own lists.`,
        "",
        `• Where: ${RAJUK_LISTS}`,
        `• Lists there: registered developers (updated 16 Jun 2026), approved private housing projects, and land RAJUK has taken over`,
        "• Not on the list: ask the seller for the RAJUK approval letter and its number",
        "",
        "The lists are scanned pages in Bangla. Send me the page that matters and I'll read it for you.",
      ].join("\n"),
    };
  }
  const plot = [a.mouza ? `mouza ${a.mouza}` : "", a.dag ? `dag ${a.dag}` : "", a.khatian ? `khatian ${a.khatian}` : ""].filter(Boolean).join(", ");
  return {
    text: [
      plot ? `Here's how to check ${plot} for free.` : "Here's how to check a plot for free, in four steps.",
      "",
      `1. Owner: on ${DLRMS}, pick the district, upazila and mouza. ${a.khatian ? `Type khatian ${a.khatian} in the search box.` : a.dag ? `Use the "অধিকতর অনুসন্ধান" button to search dag ${a.dag}.` : "Search by khatian, dag or owner name."}`,
      `2. Recent sales: on the same site, open the "নামজারি খতিয়ান" tab. It shows the owner after a sale or inheritance.`,
      `3. Where it is: open the mouza map on ${LAND_MAP}.`,
      `4. What can be built: on ${DAP_MAP}, tap Find Plot, pick the upazila, mouza and plot, then Download Report.`,
      "",
      "Send me what you find, a photo of the khatian or the DAP report, with the deed details. I'll check that the owner, dag and area match.",
      "",
      "A khatian copy with a QR code costs Tk 120 on the same site. The search is free.",
    ].join("\n"),
  };
}
