// SANDBOX ONLY: writes preview.txt (every menu, as it would look) and map.json (for the preview page).
// Run: npx tsx sandbox/buttons/preview.ts
import { writeFileSync } from "node:fs";
import { AREAS_HOME, JOBS } from "./map";
import { didYouMeanScreen, draw, fileScreen, homeScreen, tap, walk } from "./sim";

const out: string[] = ["ZeroBrain, all by tapping (sandbox preview). No screen has more than 3 choices.", ""];
out.push("== Home ==", draw(homeScreen()), "");
for (const a of AREAS_HOME) if (a.id !== "home") out.push(`== ${a.symbol} ${a.label} ==`, draw(tap(`a:${a.id}`)), "");
out.push("== A job with questions: Registration cost ==");
let s = tap("j:cost");
out.push(draw(s), "");
s = tap(s.buttons[0][0].data);
out.push(draw(s), "");
s = tap(s.buttons.flat().find((b) => b.text === "1 crore")!.data);
out.push(`Runs: ${s.text}`, draw({ ...s, text: "(the answer, then:)" }), "");
out.push("== After a photo with no caption ==", draw(fileScreen("photo")), "");
out.push("== A loose typed message: \"khatian check\" ==", draw(didYouMeanScreen("khatian check")), "");
const paths = walk();
out.push(`Screens reachable: ${paths.length}. Jobs: ${JOBS.length}.`);
writeFileSync(new URL("./preview.txt", import.meta.url), out.join("\n") + "\n");
writeFileSync(new URL("./map.json", import.meta.url), JSON.stringify({ areas: AREAS_HOME, jobs: JOBS }, null, 1));
console.log(out.join("\n"));
