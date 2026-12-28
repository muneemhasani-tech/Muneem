import { build } from "esbuild";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";
const here = dirname(fileURLToPath(import.meta.url));
const edge = join(here, "..", "..");
await build({ stdin: { contents: 'import { e2e } from "./e2e"; for (const l of await e2e()) console.log(l);', resolveDir: here, loader: "ts" }, bundle: true, platform: "node", format: "esm", outfile: "/tmp/zb-design-e2e.mjs", external: ["node:*"], logLevel: "error" });
process.env.ZB_EDGE = edge;
await import("/tmp/zb-design-e2e.mjs");
