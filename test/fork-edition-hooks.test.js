// Hook scripts and plugins are files that init writes into other tools'
// configuration, and those tools start them with their own environment. That
// environment does not carry the personal-edition flag, so a hook installed by
// the personal edition ran its background sync as the compatibility edition
// and wrote into the official app's ~/.tokentracker. The edition is now written
// into each generated file. The personal edition is not on npm either, so
// nothing it installs may fall back to running the public package.
//
// Each generated file is executed here against a stand-in runtime that records
// its arguments and the edition it was started as. The process that runs the
// hook is given the *other* edition's flag, to show that the value written into
// the file is the one that counts.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const fssync = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const cp = require("node:child_process");
const { pathToFileURL } = require("node:url");

const { buildNotifyHandler, runFirstSyncAndRead } = require("../src/commands/init");
const { ensureOpenclawHookFiles, OPENCLAW_HOOK_NAME } = require("../src/lib/openclaw-hook");
const {
  ensureOpenclawSessionPluginFiles,
  OPENCLAW_SESSION_PLUGIN_ID,
} = require("../src/lib/openclaw-session-plugin");
const { editionEnv, fallbackPackageName } = require("../src/lib/fork-edition");
const { buildOmpNotifyExtensionSource } = require("../src/lib/omp-hook");
const { buildHookSource } = require("../src/lib/mlx-hook");
const { withMode } = require("./helpers/with-mode");

// The stand-in npx is a shebang script, which Windows does not execute.
const POSIX_ONLY =
  process.platform === "win32" && "the stand-in npx is a shebang script, which Windows does not execute";

const EDITIONS = [
  // label, flag while init runs, flag the background sync must see, may run the public package
  ["the personal edition", "1", "1", false],
  ["compatibility mode", undefined, "0", true],
];

// Stands in for the copied runtime (and for npx): records its arguments and
// the edition it was started as. The record only appears once complete.
function recorderSource(markerPath) {
  return [
    "const fs = require('node:fs');",
    `const marker = ${JSON.stringify(markerPath)};`,
    "const record = { argv: process.argv.slice(2), edition: process.env.TOKENTRACKER_PERSONAL ?? null };",
    "fs.writeFileSync(marker + '.tmp', JSON.stringify(record));",
    "fs.renameSync(marker + '.tmp', marker);",
    "",
  ].join("\n");
}

async function makeTrackerDir(t) {
  const tmp = await fs.mkdtemp(path.join(os.tmpdir(), "tt-fork-edition-"));
  t.after(() => fs.rm(tmp, { recursive: true, force: true }));
  const trackerDir = path.join(tmp, "tracker");
  await fs.mkdir(trackerDir, { recursive: true });
  return { tmp, trackerDir, marker: path.join(tmp, "sync-record.json") };
}

async function installRuntime(trackerDir, marker) {
  const binDir = path.join(trackerDir, "app", "bin");
  await fs.mkdir(binDir, { recursive: true });
  await fs.writeFile(path.join(binDir, "tracker.js"), recorderSource(marker), "utf8");
}

// The environment of the tool that runs the hook. Compatibility-mode hooks are
// started with the personal flag set and personal ones without any flag.
function runnerEnv(mode) {
  const env = { ...process.env };
  delete env.TOKENTRACKER_PERSONAL;
  if (mode !== "1") env.TOKENTRACKER_PERSONAL = "1";
  return env;
}

async function standInNpx(tmp, marker) {
  const binDir = path.join(tmp, "path");
  await fs.mkdir(binDir, { recursive: true });
  await fs.writeFile(path.join(binDir, "npx"), `#!/usr/bin/env node\n${recorderSource(marker)}`, { mode: 0o755 });
  return `${binDir}${path.delimiter}${path.dirname(process.execPath)}${path.delimiter}${process.env.PATH}`;
}

function runScript(file, args, env) {
  return new Promise((resolve, reject) => {
    cp.execFile(
      process.execPath,
      [file, ...args],
      // notify.cjs exits right after its detached spawn.
      { env, timeout: 30_000, windowsHide: true },
      (err) => (err ? reject(err) : resolve()),
    );
  });
}

async function readRecord(marker) {
  const start = Date.now();
  while (Date.now() - start < 5000) {
    try {
      return JSON.parse(await fs.readFile(marker, "utf8"));
    } catch (err) {
      if (err.code !== "ENOENT") throw err;
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  assert.fail(`the background sync never ran: no record at ${marker}`);
}

// npx can take seconds to start on a loaded or Windows machine, so a short
// wait would pass while the public package is on its way.
async function assertNothingRan(marker) {
  await new Promise((resolve) => setTimeout(resolve, 4000));
  assert.equal(fssync.existsSync(marker), false, "the public package must not be run");
}

test("fork-edition: the edition written into installed hooks follows the flag while init runs", async () => {
  await withMode(undefined, () => assert.deepEqual(editionEnv(), { TOKENTRACKER_PERSONAL: "0" }));
  await withMode("1", () => assert.deepEqual(editionEnv(), { TOKENTRACKER_PERSONAL: "1" }));
});

test("fork-edition: only the personal edition gives up the public package", async () => {
  await withMode(undefined, () => {
    assert.equal(fallbackPackageName("tokentracker"), "tokentracker");
    assert.equal(fallbackPackageName(undefined), "tokentracker-cli");
  });
  await withMode("1", () => {
    assert.equal(fallbackPackageName("tokentracker"), "");
    assert.equal(fallbackPackageName(undefined), "");
  });
});

// The edition's root folder, as the generated files must spell it.
const ROOT_OF = { "1": ".tokentracker-personal", undefined: ".tokentracker" };

// What a generated file may name as the public package to fall back to. The
// behavioural tests below execute the fallback on POSIX; this reads the text,
// so Windows, where those are skipped, is covered as well.
const PUBLIC_FALLBACK_OF = { "1": "", undefined: "tokentracker" };

for (const [label, mode] of EDITIONS) {
  const root = ROOT_OF[mode];
  const fallback = PUBLIC_FALLBACK_OF[mode];

  test(`a notify handler written by ${label} carries the edition's public-package fallback, or none`, async () => {
    for (const packageName of ["tokentracker", "tokentracker-cli"]) {
      let source;
      await withMode(mode, () => {
        source = buildNotifyHandler({ trackerDir: "/tmp/tracker", packageName });
      });
      const expected = fallback === "" ? "" : packageName;
      assert.ok(source.includes(`const fallbackPkg = ${JSON.stringify(expected)};`), source);
      // The fallback is only reached for an edition that has one.
      assert.ok(source.includes("} else if (fallbackPkg) {"), source);
      assert.ok(
        source.includes(`const editionEnv = {"TOKENTRACKER_PERSONAL":${JSON.stringify(mode === "1" ? "1" : "0")}};`),
        source,
      );
    }
  });

  test(`the OpenClaw files written by ${label} carry the edition's public-package fallback, or none`, async (t) => {
    const { tmp, trackerDir } = await makeTrackerDir(t);
    let hookDir;
    let pluginDir;
    await withMode(mode, () => {
      hookDir = path.join(trackerDir, "hook");
      pluginDir = path.join(trackerDir, "plugin");
    });
    const options = {
      trackerDir,
      packageName: "tokentracker-cli",
      openclawHome: path.join(tmp, ".openclaw"),
    };
    await withMode(mode, () => ensureOpenclawHookFiles({ ...options, hookDir }));
    await withMode(mode, () => ensureOpenclawSessionPluginFiles({ ...options, pluginDir }));
    const handler = await fs.readFile(path.join(hookDir, OPENCLAW_HOOK_NAME, "handler.js"), "utf8");
    const plugin = await fs.readFile(path.join(pluginDir, OPENCLAW_SESSION_PLUGIN_ID, "index.js"), "utf8");
    const fallbackLiteral = fallback === "" ? "" : "tokentracker-cli";
    for (const [name, source] of [["handler.js", handler], ["index.js", plugin]]) {
      assert.ok(source.includes(`const fallbackPkg = ${JSON.stringify(fallbackLiteral)};`), `${name}: ${source}`);
      // The command that would run the public package is built in one place,
      // and only an edition with a fallback ever reaches it.
      const fallbackCommands = source.match(/npx', '--yes', fallbackPkg/g) || [];
      assert.equal(fallbackCommands.length, 1, `${name}: ${source}`);
      assert.ok(source.includes("if (!cmd) return;"), `${name}: ${source}`);
    }
  });

  test(`the oh-my-pi extension written by ${label} names this edition's notify.cjs, as a path that exists`, async () => {
    let source;
    await withMode(mode, () => {
      source = buildOmpNotifyExtensionSource({ notifyPath: `/home/example/${root}/bin/notify.cjs` });
    });
    // The fallback it looks for when the installed copy has moved.
    assert.ok(source.includes(`path.join(os.homedir(), "${root}", "bin", "notify.cjs")`), source);
    // The warning names a path the user can paste into a terminal: one dot.
    assert.ok(source.includes(`expected ~/${root}/bin/notify.cjs`), source);
    assert.doesNotMatch(source, /\.\.(tokentracker)|~\/\//, source);
  });

  test(`the MLX hook written by ${label} keeps its ledger under this edition's root`, async () => {
    let source;
    await withMode(mode, () => {
      source = buildHookSource();
    });
    assert.ok(
      source.includes(`os.path.expanduser("~"), "${root}", "tracker", "mlx-usage.jsonl"`),
      source,
    );
    // No other place in the file names a data folder.
    const named = [...new Set([...source.matchAll(/"\.(?:tokentracker|tokentracker-personal)"/g)].map((m) => m[0]))];
    assert.deepEqual(named, [`"${root}"`]);
  });
}

for (const [label, mode, edition, usesFallback] of EDITIONS) {
  test(`a notify handler written by ${label} runs its background sync as that edition`, async (t) => {
    const { trackerDir, marker } = await makeTrackerDir(t);
    await installRuntime(trackerDir, marker);
    const notifyPath = path.join(trackerDir, "notify.cjs");
    const write = () =>
      fs.writeFile(notifyPath, buildNotifyHandler({ trackerDir, packageName: "tokentracker" }), "utf8");
    await withMode(mode, write);

    await runScript(notifyPath, ["--source=codex", "turn-ended"], runnerEnv(mode));

    assert.deepEqual(await readRecord(marker), {
      argv: ["sync", "--auto", "--from-notify", "--source", "codex"],
      edition,
    });
  });

  test(
    `a notify handler written by ${label} ${usesFallback ? "falls back to the public package" : "never runs the public package"} once the copied runtime is gone`,
    { skip: POSIX_ONLY },
    async (t) => {
      const { tmp, trackerDir, marker } = await makeTrackerDir(t);
      const searchPath = await standInNpx(tmp, marker);
      const notifyPath = path.join(trackerDir, "notify.cjs");
      const write = () =>
        fs.writeFile(notifyPath, buildNotifyHandler({ trackerDir, packageName: "tokentracker" }), "utf8");
      await withMode(mode, write);

      const env = runnerEnv(mode);
      env.PATH = searchPath;
      await runScript(notifyPath, ["--source=codex"], env);

      if (!usesFallback) return assertNothingRan(marker);
      assert.deepEqual(await readRecord(marker), {
        argv: ["--yes", "tokentracker", "sync", "--auto", "--from-notify", "--source", "codex"],
        edition,
      });
    },
  );

  test(`the OpenClaw hook written by ${label} runs its background sync as that edition`, async (t) => {
    const { trackerDir, marker } = await makeTrackerDir(t);
    await installRuntime(trackerDir, marker);
    const hookDir = path.join(trackerDir, "openclaw-hook");
    const write = () =>
      ensureOpenclawHookFiles({
        hookDir,
        trackerDir,
        packageName: "tokentracker-cli",
        openclawHome: path.join(trackerDir, "..", ".openclaw"),
      });
    await withMode(mode, write);

    // OpenClaw loads the handler inside its own process.
    const handler = require(path.join(hookDir, OPENCLAW_HOOK_NAME, "handler.js"));
    const event = {
      type: "command",
      action: "new",
      sessionKey: "agent:main:main",
      context: { previousSessionEntry: { sessionId: "session-1" } },
    };
    await withMode(mode === "1" ? undefined : "1", () => handler(event));

    assert.deepEqual(await readRecord(marker), { argv: ["sync", "--auto", "--from-openclaw"], edition });
  });

  test(`the OpenClaw session plugin written by ${label} runs its background sync as that edition`, async (t) => {
    const { trackerDir, marker } = await makeTrackerDir(t);
    await installRuntime(trackerDir, marker);
    const pluginDir = path.join(trackerDir, "openclaw-plugins");
    const write = () =>
      ensureOpenclawSessionPluginFiles({
        pluginDir,
        trackerDir,
        packageName: "tokentracker-cli",
        openclawHome: path.join(trackerDir, "..", ".openclaw"),
      });
    await withMode(mode, write);

    const handlers = {};
    const plugin = await import(pathToFileURL(path.join(pluginDir, OPENCLAW_SESSION_PLUGIN_ID, "index.js")).href);
    plugin.default({ on: (event, handler) => (handlers[event] = handler) });
    await withMode(mode === "1" ? undefined : "1", () => handlers.gateway_start());

    assert.deepEqual(await readRecord(marker), { argv: ["sync", "--auto", "--from-openclaw"], edition });
  });

  test(
    `the first sync that init runs in ${label} ${usesFallback ? "falls back to the public package" : "never runs the public package"} when no runtime was copied`,
    { skip: POSIX_ONLY },
    async (t) => {
      const { tmp, trackerDir, marker } = await makeTrackerDir(t);
      const searchPath = await standInNpx(tmp, marker);
      const savedPath = process.env.PATH;
      t.after(() => {
        process.env.PATH = savedPath;
      });

      await withMode(mode, () => {
        process.env.PATH = searchPath;
        return runFirstSyncAndRead({
          trackerBinPath: path.join(trackerDir, "app", "bin", "tracker.js"),
          trackerDir,
          packageName: "tokentracker",
        });
      });

      if (!usesFallback) return assertNothingRan(marker);
      // The first sync inherits the environment of init itself, where the
      // personal edition is selected by bin/personal.js; no flag at all is
      // compatibility mode.
      const record = await readRecord(marker);
      assert.deepEqual(
        { ...record, edition: record.edition === "1" },
        { argv: ["--yes", "tokentracker", "sync", "--auto"], edition: edition === "1" },
      );
    },
  );
}
