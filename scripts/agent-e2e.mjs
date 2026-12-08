import { spawn, spawnSync } from "node:child_process";
import { closeSync, openSync } from "node:fs";
import { mkdtemp, mkdir, readFile, rm, stat } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const agentDir = join(repoRoot, "agent");
const runnerPath = join(agentDir, "e2e", "runner.mjs");
const knownFailuresPath = join(agentDir, "e2e", "known-failures.json");
const outputDir = join(repoRoot, "target", "agent-e2e");
const resultsPath = join(outputDir, "results.json");
const mirageLogPath = join(outputDir, "mirage.log");
const mirageExe = resolve(
  process.env.MIRAGE_EXE || join(repoRoot, "target", "debug", "mirage.exe"),
);

async function requireFile(path, message) {
  try {
    const info = await stat(path);
    if (info.isFile()) return;
  } catch {
  }
  throw new Error(message);
}

async function waitForAgentPipe(child, pipePath) {
  const deadline = Date.now() + 60_000;
  while (Date.now() < deadline) {
    if (child.spawnError) throw child.spawnError;
    if (child.exitCode !== null) {
      throw new Error(
        `Mirage exited with code ${child.exitCode} before creating ${pipePath}; see ${mirageLogPath}`,
      );
    }
    try {
      await stat(pipePath);
      return;
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
    }
    await delay(250);
  }
  throw new Error(
    `Timed out after 60 seconds waiting for ${pipePath}; see ${mirageLogPath}`,
  );
}

function runProcess(command, args, options) {
  return new Promise((resolvePromise, rejectPromise) => {
    const child = spawn(command, args, options);
    let settled = false;
    child.once("error", (error) => {
      if (settled) return;
      settled = true;
      rejectPromise(error);
    });
    child.once("close", (code, signal) => {
      if (settled) return;
      settled = true;
      resolvePromise({ code, signal });
    });
  });
}

async function readKnownFailures() {
  const known = JSON.parse(await readFile(knownFailuresPath, "utf8"));
  if (!known || typeof known !== "object" || Array.isArray(known)) {
    throw new Error(`${knownFailuresPath} must contain a JSON object`);
  }
  for (const [name, reason] of Object.entries(known)) {
    if (!name.trim() || typeof reason !== "string" || !reason.trim()) {
      throw new Error(
        `${knownFailuresPath} entries must map case names to non-empty reasons`,
      );
    }
  }
  return known;
}

function classifyResults(cases, known, runnerExitCode) {
  const passed = cases.filter((testCase) => testCase.status === "pass");
  const failed = cases.filter((testCase) => testCase.status === "fail");
  const knownFailing = failed.filter((testCase) =>
    Object.hasOwn(known, testCase.name),
  );
  const unexpected = failed.filter(
    (testCase) => !Object.hasOwn(known, testCase.name),
  );

  for (const testCase of knownFailing) {
    console.warn(
      `[known failure] ${testCase.name}: ${known[testCase.name]}`,
    );
  }
  for (const testCase of unexpected) {
    console.error(
      `[unexpected failure] ${testCase.name}: ${testCase.message || "no failure detail"}`,
    );
  }
  for (const [name, reason] of Object.entries(known)) {
    if (cases.some((testCase) => testCase.name === name && testCase.status === "pass")) {
      console.warn(`[known failure passed] ${name}: ${reason}`);
    }
  }

  console.log(
    `Agent E2E: ${passed.length} passed / ${failed.length} failed / ${knownFailing.length} known-failing`,
  );

  if (unexpected.length > 0) return 1;
  if (runnerExitCode === 0 && failed.length > 0) {
    console.error("E2E runner exited 0 despite reporting failed cases.");
    return 1;
  }
  if (runnerExitCode !== 0 && failed.length === 0) {
    console.error(`E2E runner exited ${runnerExitCode} without reporting case failures.`);
    return 1;
  }
  return 0;
}

function killMirageTree(pid) {
  const result = spawnSync(
    "taskkill",
    ["/PID", String(pid), "/T", "/F"],
    { encoding: "utf8", windowsHide: true },
  );
  const output = [result.stdout, result.stderr].filter(Boolean).join("\n").trim();
  if (result.error) {
    console.error(`Could not run taskkill for Mirage PID ${pid}: ${result.error.message}`);
    return false;
  }
  if (result.status !== 0 && !/not found|no running instance/i.test(output)) {
    console.error(`taskkill failed for Mirage PID ${pid}: ${output}`);
    return false;
  }
  return true;
}

async function main() {
  let exitCode = 1;
  let dataDir;
  let mirage;
  let logFd;

  try {
    await requireFile(
      join(repoRoot, "dist", "index.html"),
      `Built UI not found at ${join(repoRoot, "dist", "index.html")}; run npm run build before building Mirage and running the E2E suite.`,
    );
    await requireFile(
      mirageExe,
      `Mirage executable not found at ${mirageExe}; run cargo build -p mirage or set MIRAGE_EXE to an existing executable.`,
    );
    await mkdir(outputDir, { recursive: true });
    await rm(resultsPath, { force: true });
    dataDir = await mkdtemp(join(tmpdir(), "mirage-agent-e2e-"));
    logFd = openSync(mirageLogPath, "w");

    mirage = spawn(mirageExe, [], {
      cwd: repoRoot,
      env: {
        ...process.env,
        MIRAGE_DATA: dataDir,
        MIRAGE_UI: "embedded",
        MIRAGE_AGENT_AUTO_APPROVE: "1",
      },
      stdio: ["ignore", logFd, logFd],
      // A hidden window stops WebView2 rendering, so input and screenshots never complete.
      windowsHide: false,
    });
    mirage.spawnError = null;
    mirage.once("error", (error) => {
      mirage.spawnError = error;
    });
    await waitForAgentPipe(mirage, join(dataDir, "agent-pipe"));

    const runnerEnv = {
      ...process.env,
      MIRAGE_DATA: dataDir,
      MIRAGE_AGENT: "e2e-agent",
      EGO_BROWSER_REAL_E2E_CLI: join(agentDir, "mirage-browser.exe"),
      EGO_BROWSER_REAL_E2E_FORCE: "1",
      EGO_BROWSER_REAL_E2E_RESULTS: resultsPath,
    };
    if (process.env.EGO_BROWSER_REAL_E2E_ONLY !== undefined) {
      runnerEnv.EGO_BROWSER_REAL_E2E_ONLY =
        process.env.EGO_BROWSER_REAL_E2E_ONLY;
    }

    const runner = await runProcess(
      process.execPath,
      [runnerPath],
      {
        cwd: agentDir,
        env: runnerEnv,
        stdio: "inherit",
        windowsHide: true,
      },
    );
    console.log(`E2E runner exit code: ${runner.code}`);
    if (runner.signal) {
      throw new Error(`E2E runner was terminated by ${runner.signal}`);
    }

    let results;
    try {
      results = JSON.parse(await readFile(resultsPath, "utf8"));
    } catch (error) {
      throw new Error(
        `E2E results were not written to ${resultsPath}: ${error.message}`,
      );
    }
    if (!Array.isArray(results?.cases)) {
      throw new Error(`${resultsPath} does not contain a cases array`);
    }
    const known = await readKnownFailures();
    exitCode = classifyResults(results.cases, known, runner.code);
  } catch (error) {
    console.error(error?.stack || error?.message || String(error));
    exitCode = 1;
  } finally {
    if (mirage?.pid && !killMirageTree(mirage.pid)) exitCode = 1;
    if (logFd !== undefined) {
      try {
        closeSync(logFd);
      } catch (error) {
        console.error(`Could not close Mirage log: ${error.message}`);
        exitCode = 1;
      }
    }
    if (dataDir && process.env.MIRAGE_E2E_KEEP === "1") {
      console.log(`Kept isolated Mirage data at ${dataDir}`);
    } else if (dataDir) {
      try {
        await rm(dataDir, {
          recursive: true,
          force: true,
          maxRetries: 8,
          retryDelay: 500,
        });
      } catch (error) {
        console.error(`Could not remove isolated data ${dataDir}: ${error.message}`);
        exitCode = 1;
      }
    }
  }
  process.exitCode = exitCode;
}

await main();
