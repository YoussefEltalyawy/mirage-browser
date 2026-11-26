#!/usr/bin/env node
// Vendors the ego-browser Node SDK from the ego-lite checkout into agent/sdk/.
// Usage: node agent/vendor-sdk.mjs [path-to-ego-lite-repo]
import { execFileSync } from "node:child_process";
import {
  copyFileSync,
  cpSync,
  existsSync,
  mkdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const repo = resolve(process.argv[2] || "G:\\dev\\ego-lite");
const pkgDir = join(repo, "package", "ego-browser");
const outDir = join(here, "sdk");

// Run npm through node directly: .cmd shims do not spawn without a shell and
// PATH may carry mingw-style entries that CreateProcess cannot resolve.
const npmCli = join(dirname(process.execPath), "node_modules", "npm", "bin", "npm-cli.js");
const npm = (args, cwd) =>
  execFileSync(process.execPath, [npmCli, ...args], { cwd, stdio: "inherit" });

if (!existsSync(join(pkgDir, "package.json"))) {
  console.error(`ego-browser package not found at ${pkgDir}`);
  process.exit(1);
}

console.log(`building SDK in ${pkgDir}`);
// --ignore-scripts: the package's prepare hook is bash-only (lefthook) and
// fails under cmd.exe on Windows; the build does not need it.
npm(["ci", "--ignore-scripts"], pkgDir);
npm(["run", "build"], pkgDir);

const distOut = join(pkgDir, "dist", "out");
if (!existsSync(join(distOut, "index.js"))) {
  console.error(`build output missing: ${join(distOut, "index.js")}`);
  process.exit(1);
}

rmSync(outDir, { recursive: true, force: true });
mkdirSync(outDir, { recursive: true });
cpSync(distOut, outDir, { recursive: true });

// Local patch: let the host pin the page-ledger instance id (process.ppid
// changes per CLI invocation under the mirage-browser launcher).
{
  const sdkIndex = join(outDir, "index.js");
  const src = readFileSync(sdkIndex, "utf8");
  const patched = src.replace(
    "function runtimeInstanceId(parentPid = process.ppid) {",
    "function runtimeInstanceId(parentPid = process.env.MIRAGE_EGO_INSTANCE_ID || process.ppid) {",
  );
  if (patched === src) {
    console.error("vendor-sdk: runtimeInstanceId patch did not apply (upstream changed?)");
    process.exit(1);
  }
  writeFileSync(sdkIndex, patched);
}

// The bundle and the learnings tools are ES modules; without a package.json
// the installed layout (no repo package.json above it) would load them as CJS.
writeFileSync(join(outDir, "package.json"), '{ "type": "module" }\n');

const license = join(repo, "LICENSE");
if (existsSync(license)) copyFileSync(license, join(outDir, "LICENSE"));

let commit = "unknown";
try {
  commit = execFileSync("git", ["rev-parse", "HEAD"], {
    cwd: repo,
    encoding: "utf8",
  }).trim();
} catch {}
writeFileSync(
  join(outDir, "SOURCE.txt"),
  [
    "Vendored from https://github.com/citrolabs/ego-lite",
    `commit: ${commit}`,
    "package: package/ego-browser",
    "built with: npm ci && npm run build (see agent/vendor-sdk.mjs)",
    "",
  ].join("\n"),
);
console.log(`vendored SDK -> ${outDir}`);
