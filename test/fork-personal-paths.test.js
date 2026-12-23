// The personal edition keeps everything of its own under
// ~/.tokentracker-personal and never reads or writes the official app's
// ~/.tokentracker. Compatibility mode (TOKENTRACKER_PERSONAL unset) must keep
// resolving to ~/.tokentracker exactly as before.
//
// The probes run in a child process so that modules load with the mode
// already set: bin/personal.js sets the variable before it requires the CLI,
// and several modules compute paths while they load.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const os = require("node:os");
const path = require("node:path");
const { spawnSync } = require("node:child_process");

const repo = path.join(__dirname, "..");
const { trackerRootDirName, trackerRootDir, resolveTrackerPaths } = require("../src/lib/tracker-paths");
const { withMode } = require("./helpers/with-mode");
const { isolatedEnv } = require("./helpers/scrubbed-env");

test("tracker-paths: the root folder name follows TOKENTRACKER_PERSONAL each time it is asked", async () => {
  await withMode(undefined, () => {
    assert.equal(trackerRootDirName(), ".tokentracker");
    process.env.TOKENTRACKER_PERSONAL = "0";
    assert.equal(trackerRootDirName(), ".tokentracker", "only the value 1 selects the personal edition");
    process.env.TOKENTRACKER_PERSONAL = "1";
    assert.equal(trackerRootDirName(), ".tokentracker-personal");
    process.env.TOKENTRACKER_PERSONAL = undefined;
    delete process.env.TOKENTRACKER_PERSONAL;
    assert.equal(trackerRootDirName(), ".tokentracker", "the name is read at call time, not when the module loads");
  });
  await withMode("1", () => assert.equal(trackerRootDir("/users/example"), path.join("/users/example", ".tokentracker-personal")));
});

test("tracker-paths: trackerRootDir and resolveTrackerPaths describe the same tree in both modes", async () => {
  for (const [mode, name] of [
    [undefined, ".tokentracker"],
    ["1", ".tokentracker-personal"],
  ]) {
    await withMode(mode, async () => {
      const paths = await resolveTrackerPaths({ home: "/users/example" });
      assert.equal(paths.rootDir, trackerRootDir("/users/example"));
      assert.equal(paths.rootDir, path.join("/users/example", name));
      assert.equal(paths.trackerDir, path.join(paths.rootDir, "tracker"));
      assert.equal(paths.binDir, path.join(paths.rootDir, "bin"));
      assert.equal(paths.cacheDir, path.join(paths.rootDir, "cache"));
    });
  }
});

// The probe runs the real uninstall command, which reaches whatever its
// environment names (tool homes, WSL, the OpenClaw CLI, extra Python
// environments), so it gets the scrubbed environment of a process whose home
// is the temporary one — nothing of the developer's machine is passed on.
function probe(home, personal) {
  const env = isolatedEnv(home);
  // Uninstalling in the temporary home must not look for WSL nor call the
  // OpenClaw CLI; both can stall for tens of seconds or reach real installs.
  Object.assign(env, {
    TOKENTRACKER_WSL_MODE: "native-only",
    TOKENTRACKER_SKIP_OPENCLAW_CLI: "1",
  });
  if (personal) env.TOKENTRACKER_PERSONAL = "1";
  const child = spawnSync(process.execPath, [path.join(__dirname, "helpers", "personal-root-probes.js"), home], {
    cwd: repo,
    env,
    encoding: "utf8",
    timeout: 240_000,
  });
  assert.equal(child.status, 0, child.stderr || child.stdout || `signal ${child.signal}`);
  return JSON.parse(child.stdout);
}

const EXPECTED_FACTS = {
  personal: {
    "quota cache written under the personal root": true,
    "quota cache written under the official root": false,
    "claude-backend: observed backend origin": "https://personal.example",
    "this edition's notify path is managed": true,
    "the other edition's notify path is managed": false,
    "categorizer cache created under the personal root": true,
    "categorizer cache created under the official root": false,
    "purge removed this edition's data": true,
    "purge left the other edition's data alone": true,
    "purge left this edition's identity seed in place": true,
    "purge names this edition's root as the one it removed": true,
    "purge names this edition's identity seed as the one it kept": true,
  },
  compatibility: {
    "quota cache written under the personal root": false,
    "quota cache written under the official root": true,
    "claude-backend: observed backend origin": "https://official.example",
    "this edition's notify path is managed": true,
    "the other edition's notify path is managed": false,
    "categorizer cache created under the personal root": false,
    "categorizer cache created under the official root": true,
    "purge removed this edition's data": true,
    "purge left the other edition's data alone": true,
    "purge left this edition's identity seed in place": true,
    "purge names this edition's root as the one it removed": true,
    "purge names this edition's identity seed as the one it kept": true,
  },
};

for (const [label, personal, rootName] of [
  ["the personal edition", true, ".tokentracker-personal"],
  ["compatibility mode", false, ".tokentracker"],
]) {
  test(`in ${label} every module keeps its files under ~/${rootName} and leaves the other root alone`, async (t) => {
    const home = await fs.mkdtemp(path.join(os.tmpdir(), "tt-personal-paths-"));
    t.after(() => fs.rm(home, { recursive: true, force: true }));
    const result = probe(home, personal);

    const own = path.join(home, rootName) + path.sep;
    const other = path.join(home, personal ? ".tokentracker" : ".tokentracker-personal") + path.sep;
    const misplaced = Object.entries(result.paths).filter(
      ([, value]) => !(typeof value === "string" && value.startsWith(own) && !value.startsWith(other)),
    );
    assert.deepEqual(misplaced, [], "every file of this edition belongs under its own root");

    assert.deepEqual(result.facts, EXPECTED_FACTS[personal ? "personal" : "compatibility"]);
  });
}
