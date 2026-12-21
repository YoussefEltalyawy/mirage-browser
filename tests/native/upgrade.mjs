// Run after package-release.ps1. Build a version-0 client from a disposable
// copy of the same updater so the real signed release qualifies as newer.
// Only the client is debug. The staged executable comes from the signed ZIP.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createReadStream } from "node:fs";
import { copyFile, cp, mkdir, readFile, realpath, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { join, resolve } from "node:path";
import { isolated, launch, listen, until } from "./host.mjs";

const output = resolve("target/release-package");
const cargo = await readFile("app/Cargo.toml", "utf8");
const version = cargo.match(/^version = "([\d.]+)"/m)[1];
const archive = "Mirage-" + version + "-x64.zip";
const manifest = "mirage-update.json";
const signature = manifest + ".sig";
const assets = [archive, manifest, signature];

async function buildClient(root) {
  const workspace = join(root, "client");
  await mkdir(workspace);
  for (const file of ["Cargo.toml", "app", "dist"]) {
    await cp(file, join(workspace, file), { recursive: true });
  }
  const lock = await readFile("Cargo.lock", "utf8");
  const original = 'version = "' + version + '"';
  const previous = 'version = "0.0.0"';
  await writeFile(join(workspace, "app/Cargo.toml"), cargo.replace(original, previous));
  await writeFile(join(workspace, "Cargo.lock"), lock.replace(
    'name = "mirage"\n' + original, 'name = "mirage"\n' + previous));
  // app/build.rs embeds CARGO_MANIFEST_DIR at compile time. Never reuse a
  // build script compiled against a previous, deleted client workspace.
  const target = join(workspace, "target");
  execFileSync("cargo", ["build", "--locked", "-p", "mirage", "--target-dir", target], {
    cwd: workspace, stdio: "inherit",
  });
  return join(target, "debug/mirage.exe");
}

async function verify(tempDir) {
  // Get-Process reports the full executable path even if TEMP uses an 8.3 alias.
  const root = await realpath(tempDir);
  const install = join(root, "Programs/Mirage");
  const exe = join(install, "Mirage.exe");
  await mkdir(join(install, "agent"), { recursive: true });
  await writeFile(join(install, "agent/baseline.txt"), "previous agent");
  await copyFile(await buildClient(root), exe);

  let corrupt = true;
  const server = createServer((req, res) => {
    const name = req.url.slice(1);
    if (name === "latest") {
      return res.end(JSON.stringify({
        draft: false, prerelease: false,
        assets: assets.map(name => ({ name, browser_download_url: base + "/" + name })),
      }));
    }
    if (!assets.includes(name)) return res.writeHead(404).end();
    if (corrupt && name === manifest) res.write(" ");
    createReadStream(join(output, name)).pipe(res);
  });
  const base = await listen(server);
  try {
    const app = await launch(root, {
      exe,
      env: {
        MIRAGE_APP_UPDATE_URL: base + "/latest",
        MIRAGE_APP_UPDATE_KEY: "", // Always verify against the embedded production key.
      },
    });
    try {
      const ui = await app.window();
      async function update(op, status) {
        await ui.evaluate("qa.update = null");
        await ui.post({ kind: "appUpdate", op });
        return until(status, async () => {
          const state = await ui.evaluate("qa.update");
          if (!state) return false;
          if (state.status === status) return state;
          if (state.status === "error") throw new Error(state.error);
        }, 60000);
      }
      const rejected = await update("check", "error");
      assert.match(rejected.error, /signature is invalid/i);
      corrupt = false;
      const available = await update("check", "available");
      assert.equal(available.available, version);
      const staged = await update("download", "ready");
      assert.equal(staged.staged, version);
      await app.quit(ui);
    } finally {
      app.dispose();
    }
  } finally {
    server.close();
  }

  execFileSync("powershell.exe", [
    "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File",
    resolve("tests/native/apply.ps1"), "-Version", version,
  ], {
    stdio: "inherit", timeout: 150000,
    env: { ...process.env, LOCALAPPDATA: root, MIRAGE_DATA: join(root, "Mirage"), MIRAGE_UI: "embedded" },
  });
}

await isolated(verify);
