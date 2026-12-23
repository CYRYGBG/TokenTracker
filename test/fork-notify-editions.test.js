// The Codex notify entry is shared ground. Each TokenTracker edition writes
// its own notify.cjs into ~/.codex/config.toml and saves whatever command was
// there before, so that the user's own notifier keeps running after every turn.
// Saving the *other edition's* notify.cjs as "the user's own command" makes the
// two editions chain into each other — personal runs compatibility runs
// personal runs … — a chain of detached processes that ends only at reboot.
//
// So a notify.cjs must never chain into a notify.cjs of TokenTracker itself,
// whichever edition installed it, and a setup must not record one as the user's
// original. What a notify.cjs starts is observed here through recorders: the
// other edition's notify.cjs is replaced by one before the real file runs, so
// a chain shows up as a log line and not as a second notify that chains back.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const cp = require("node:child_process");
const { promisify } = require("node:util");

const {
  buildCodexNotifyCmd,
  isManagedNotifyCmd,
  readCodexNotify,
  restoreCodexNotify,
} = require("../src/lib/codex-config");
const { isolatedEnv } = require("./helpers/scrubbed-env");
const { withMode } = require("./helpers/with-mode");

const execFile = promisify(cp.execFile);
const PROBE = path.join(__dirname, "helpers", "notify-editions-probe.js");

// label, value of TOKENTRACKER_PERSONAL, folder under the home directory
const EDITIONS = {
  personal: { mode: "1", root: ".tokentracker-personal" },
  compat: { mode: undefined, root: ".tokentracker" },
};
const EDITION_NAMES = Object.keys(EDITIONS);
const otherEdition = (name) => (name === "personal" ? "compat" : "personal");

const editionDir = (home, edition) => path.join(home, EDITIONS[edition].root);
const notifyPath = (home, edition) => path.join(editionDir(home, edition), "bin", "notify.cjs");
const notifyCmd = (home, edition) => buildCodexNotifyCmd(notifyPath(home, edition));
const originalPath = (home, edition) =>
  path.join(editionDir(home, edition), "tracker", "codex_notify_original.json");
const configPath = (home) => path.join(home, ".codex", "config.toml");

function recorderSource(log, who) {
  return [
    "// Appends one line and exits: a stand-in that cannot chain any further.",
    "require('node:fs').appendFileSync(",
    `  ${JSON.stringify(log)},`,
    `  JSON.stringify({ who: ${JSON.stringify(who)} }) + '\\n',`,
    ");",
    "",
  ].join("\n");
}

// A home directory with Codex configured the way a user leaves it before any
// TokenTracker setup: its own notifier, a recorder here.
async function makeHome(t) {
  const home = await fs.mkdtemp(path.join(os.tmpdir(), "tt-notify-editions-"));
  t.after(() => fs.rm(home, { recursive: true, force: true }));
  const tools = path.join(home, "tools");
  const log = path.join(home, "chain.jsonl");
  await fs.mkdir(path.join(home, ".codex"), { recursive: true });
  await fs.mkdir(tools, { recursive: true });
  await fs.writeFile(log, "", "utf8");
  const recorders = {
    // The user's own notifier.
    user: "user-notify.cjs",
    // Stands in for the other edition's notify.cjs.
    edition: "edition-notify.cjs",
    // Stands in for the copied runtime a notify.cjs starts its sync with.
    sync: "tracker.js",
  };
  for (const [who, file] of Object.entries(recorders)) {
    await fs.writeFile(path.join(tools, file), recorderSource(log, who), "utf8");
  }
  const userCmd = [process.execPath, path.join(tools, "user-notify.cjs"), "turn-ended"];
  await fs.writeFile(
    configPath(home),
    `notify = [${userCmd.map((part) => JSON.stringify(part)).join(", ")}]\n`,
    "utf8",
  );
  return { home, tools, log, userCmd };
}

function envFor(home, edition) {
  const env = isolatedEnv(home);
  if (EDITIONS[edition].mode) env.TOKENTRACKER_PERSONAL = EDITIONS[edition].mode;
  return env;
}

async function setupEdition(home, setup, edition) {
  const child = cp.spawnSync(
    process.execPath,
    [PROBE, home, setup, edition],
    { cwd: path.join(__dirname, ".."), env: envFor(home, edition), encoding: "utf8", timeout: 60_000 },
  );
  assert.equal(child.status, 0, child.stderr || child.stdout || `signal ${child.signal}`);
}

// Which file a saved or configured command leads to.
async function ownerOf(home, cmd) {
  if (!Array.isArray(cmd)) return null;
  const parts = cmd.filter((part) => typeof part === "string");
  if (parts.includes(path.join(home, "tools", "user-notify.cjs"))) return "user";
  for (const name of EDITION_NAMES) {
    const dir = editionDir(home, name).split(path.sep).join("/");
    if (parts.some((part) => part.split(path.sep).join("/").startsWith(`${dir}/`))) return name;
  }
  return "something else";
}

async function readOriginal(home, edition) {
  const saved = await fs.readFile(originalPath(home, edition), "utf8").then(JSON.parse, () => null);
  return ownerOf(home, Array.isArray(saved?.notify) ? saved.notify : null);
}

// Runs the real generated notify.cjs of `edition` once and counts what it
// started: the user's own notifier, and the other edition's notify.cjs.
async function whatTheNotifyStarts(home, edition, { savedOriginal } = {}) {
  // Both editions have a copied runtime, so the background sync a notify.cjs
  // spawns is a recorder too and never a real sync.
  for (const name of EDITION_NAMES) {
    const runtimeDir = path.join(editionDir(home, name), "tracker", "app", "bin");
    await fs.mkdir(runtimeDir, { recursive: true });
    await fs.copyFile(path.join(home, "tools", "tracker.js"), path.join(runtimeDir, "tracker.js"));
    await fs.rm(path.join(editionDir(home, name), "tracker", "sync.throttle"), { force: true });
  }
  // The other edition's notify.cjs gives way to a recorder while this one
  // runs, and is put back afterwards: the other edition is observed next.
  // It may never have been set up in this home.
  const standIn = notifyPath(home, otherEdition(edition));
  const realOther = await fs.readFile(standIn, "utf8").catch(() => null);
  await fs.mkdir(path.dirname(standIn), { recursive: true });
  await fs.copyFile(path.join(home, "tools", "edition-notify.cjs"), standIn);
  try {
    if (savedOriginal) {
      await fs.mkdir(path.dirname(originalPath(home, edition)), { recursive: true });
      await fs.writeFile(originalPath(home, edition), JSON.stringify({ notify: savedOriginal }), "utf8");
    }

    const log = path.join(home, "chain.jsonl");
    await fs.writeFile(log, "", "utf8");
    // notify.cjs exits as soon as it has started its detached children.
    await execFile(process.execPath, [notifyPath(home, edition), "--source=codex"], {
      env: envFor(home, edition),
      timeout: 30_000,
      windowsHide: true,
    });

    // The children write their line shortly after; wait until the log is quiet.
    let lines = [];
    let quiet = 0;
    for (let i = 0; i < 100 && quiet < 10; i += 1) {
      await new Promise((resolve) => setTimeout(resolve, 100));
      const text = await fs.readFile(log, "utf8");
      const next = text.split("\n").filter(Boolean).map((line) => JSON.parse(line).who);
      quiet = next.length === lines.length ? quiet + 1 : 0;
      lines = next;
    }
    return {
      user: lines.filter((who) => who === "user").length,
      otherEdition: lines.filter((who) => who === "edition").length,
    };
  } finally {
    if (realOther === null) await fs.rm(standIn, { force: true });
    else await fs.writeFile(standIn, realOther, "utf8");
  }
}

// Sets the editions up in the given order and reports the state they left.
async function stateAfter(t, steps) {
  const ctx = await makeHome(t);
  for (const [setup, edition] of steps) await setupEdition(ctx.home, setup, edition);
  const configured = await ownerOf(ctx.home, await readCodexNotify(configPath(ctx.home)));
  const savedOriginal = {};
  const starts = {};
  for (const name of EDITION_NAMES) {
    savedOriginal[name] = await readOriginal(ctx.home, name);
    starts[name] = await whatTheNotifyStarts(ctx.home, name);
  }
  return { configured, savedOriginal, starts };
}

// The edition set up last owns the Codex entry. The edition set up FIRST
// recorded the user's own notifier, and it stays recorded across later
// switches — a command of the other TokenTracker edition is never recorded.
// No edition ever chains into the other: only the edition whose file holds
// the user's notifier chains, and only into the user's own.
const FIRST_EDITION_SHAPE = {
  compat: {
    savedOriginal: { compat: "user", personal: null },
    starts: { compat: { user: 1, otherEdition: 0 }, personal: { user: 0, otherEdition: 0 } },
  },
  personal: {
    savedOriginal: { personal: "user", compat: null },
    starts: { personal: { user: 1, otherEdition: 0 }, compat: { user: 0, otherEdition: 0 } },
  },
};

const SEQUENCES = [
  // label, steps
  [
    "compatibility, then personal, then compatibility again, each set up by init",
    [["init", "compat"], ["init", "personal"], ["init", "compat"]],
    "compat",
  ],
  [
    "compatibility, then personal, each set up by init",
    [["init", "compat"], ["init", "personal"]],
    "personal",
  ],
  [
    "personal, then compatibility, then personal again, each set up by init",
    [["init", "personal"], ["init", "compat"], ["init", "personal"]],
    "personal",
  ],
  [
    "compatibility by init, then the personal and the compatibility startup repair",
    [["init", "compat"], ["repair", "personal"], ["repair", "compat"]],
    "compat",
  ],
  [
    "personal by init, then the compatibility and the personal startup repair",
    [["init", "personal"], ["repair", "compat"], ["repair", "personal"]],
    "personal",
  ],
];

for (const [label, steps, last] of SEQUENCES) {
  const first = steps[0][1];
  test(`fork-notify: two editions set up in turn (${label}) never chain into each other`, async (t) => {
    const state = await stateAfter(t, steps);
    assert.deepEqual(
      { configured: state.configured, savedOriginal: state.savedOriginal, starts: state.starts },
      { configured: last, ...FIRST_EDITION_SHAPE[first] },
    );
  });
}

for (const name of EDITION_NAMES) {
  test(`fork-notify: the ${name} notify.cjs does not chain into the other edition's notify.cjs, whatever its saved original says`, async (t) => {
    const { home } = await makeHome(t);
    await setupEdition(home, "init", name);

    const starts = await whatTheNotifyStarts(home, name, {
      savedOriginal: notifyCmd(home, otherEdition(name)),
    });

    assert.deepEqual(starts, { user: 0, otherEdition: 0 });
  });

  test(`fork-notify: the ${name} notify.cjs still chains into the user's own notifier`, async (t) => {
    const { home, userCmd } = await makeHome(t);
    await setupEdition(home, "init", name);

    assert.deepEqual(await whatTheNotifyStarts(home, name, { savedOriginal: userCmd }), {
      user: 1,
      otherEdition: 0,
    });
  });

  test(`fork-notify: uninstalling the ${name} edition leaves the other edition's notify entry in place`, async (t) => {
    const { home } = await makeHome(t);
    const other = otherEdition(name);
    const foreignEntry = `notify = [${notifyCmd(home, other).map((part) => JSON.stringify(part)).join(", ")}]\n`;
    await fs.writeFile(configPath(home), foreignEntry, "utf8");
    // This edition once replaced the user's own notifier and saved it.
    await fs.mkdir(path.dirname(originalPath(home, name)), { recursive: true });
    await fs.writeFile(originalPath(home, name), JSON.stringify({ notify: [process.execPath, "saved-user-notify.cjs"] }), "utf8");

    const result = await withMode(EDITIONS[name].mode, () =>
      restoreCodexNotify({
        codexConfigPath: configPath(home),
        notifyOriginalPath: originalPath(home, name),
        notifyCmd: notifyCmd(home, name),
      }));

    assert.deepEqual(
      { result, entry: await fs.readFile(configPath(home), "utf8") },
      { result: { restored: false, skippedReason: "current-not-managed" }, entry: foreignEntry },
    );
  });

  test(`fork-notify: in the ${name} edition a notify.cjs of that edition is TokenTracker's own, from any folder`, async () => {
    await withMode(EDITIONS[name].mode, () => {
      const elsewhere = [
        "/usr/bin/env",
        "node",
        path.join(editionDir("/home/example", name), "elsewhere", "notify.cjs"),
      ];
      assert.equal(isManagedNotifyCmd(elsewhere, notifyCmd("/home/example", name)), true);
      // Not this edition's: whether it is TokenTracker's at all is the
      // caller's question (see isManagedNotifyCmd's anyEdition option).
      assert.equal(
        isManagedNotifyCmd(notifyCmd("/home/example", otherEdition(name)), notifyCmd("/home/example", name)),
        false,
      );
      assert.equal(
        isManagedNotifyCmd(notifyCmd("/home/example", otherEdition(name)), notifyCmd("/home/example", name), {
          anyEdition: true,
        }),
        true,
      );
    });
  });
}
