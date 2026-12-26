// Bundles bench.ts with the Worker (esbuild, as wrangler does) and runs it in Node. Usage: node sandbox/speed/run.mjs [rounds] [--prof]
import { build } from "esbuild";
import { execFileSync } from "node:child_process";
const rounds = Number(process.argv[2] ?? 30);
await build({ entryPoints: [new URL("./entry.ts", import.meta.url).pathname], bundle: true, platform: "node", format: "esm", outfile: "/tmp/zb-bench.mjs", external: ["node:*", "cloudflare:*"], logLevel: "error", conditions: ["workerd", "worker", "browser"] });
const args = process.argv.includes("--prof") ? ["--cpu-prof", "--cpu-prof-dir=/tmp/zb-prof"] : [];
process.stdout.write(execFileSync(process.execPath, [...args, "--no-warnings", "/tmp/zb-bench.mjs", String(rounds)], { encoding: "utf8", maxBuffer: 1 << 26, env: { ...process.env, ZB_EDGE: new URL("../..", import.meta.url).pathname } }));
