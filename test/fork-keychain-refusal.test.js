// Some quota readings need a keychain item that belongs to another app (Doubao
// and Copilot keep their cookie and token keys there). macOS answers the
// `security` tool with a password dialog for those, and answers it again for
// every attempt until the user picks "Always allow". A quota refresh runs every
// few minutes, so a user who dismissed the dialog was asked again and again.
//
// After one read that came back without the item, automatic refreshes do not
// ask for it again. Only an explicit refresh (the sync button, refresh=1) or a
// successful read changes that.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const fssync = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const cp = require("node:child_process");
const { promisify } = require("node:util");

// ── Stand-ins for the keychain tool ──────────────────────────────────────────
// Installed before the limits module binds them. They record every run and
// answer like a dismissed dialog; anything that is not the keychain tool goes
// to the real function.
const realSpawnSync = cp.spawnSync;
const realExecFile = cp.execFile;
const securityRuns = [];
// Replies of the runs to come, oldest first; 44 ("not found") when empty.
// An entry { timeout: true } is a run killed at its deadline, the shape the
// real tool produces when macOS needs too long to answer.
let securityAnswers = [];
const isSecurityTool = (file) => /(^|[\\/])security$/.test(String(file));
function answer() {
  const reply = securityAnswers.length > 0 ? securityAnswers.shift() : 44;
  if (reply && reply.timeout) {
    return {
      timeout: true,
      error: Object.assign(new Error("read timed out"), { code: "ETIMEDOUT" }),
      signal: "SIGTERM",
      status: null,
      stdout: "",
      stderr: "",
    };
  }
  const status = reply;
  return status === 0 ? { status, stdout: "secret\n", stderr: "" } : { status, stdout: "", stderr: "" };
}
cp.spawnSync = function (file, args, options) {
  if (!isSecurityTool(file)) return realSpawnSync.call(this, file, args, options);
  securityRuns.push(String(args[2]));
  const reply = answer();
  if (reply.timeout) return { ...reply, pid: 0 };
  return { ...reply, signal: null, pid: 0 };
};
cp.execFile = function standInExecFile(file, args, options, callback) {
  if (!isSecurityTool(file)) return realExecFile.call(this, file, args, options, callback);
  securityRuns.push(String(args[2]));
  const done = typeof options === "function" ? options : callback;
  const reply = answer();
  process.nextTick(() =>
    done(
      reply.timeout
        ? Object.assign(reply.error, { killed: true, signal: "SIGTERM" })
        : reply.status === 0
          ? null
          : Object.assign(new Error("dismissed"), { code: reply.status }),
      reply.stdout,
      reply.stderr,
    ),
  );
  return new cp.ChildProcess();
};
// The limits module awaits the tool through promisify(), which the real
// execFile teaches to resolve { stdout, stderr }. The stand-in says the same.
cp.execFile[promisify.custom] = (...args) =>
  new Promise((resolve, reject) => {
    cp.execFile(...args, (error, stdout, stderr) =>
      error ? reject(Object.assign(error, { stdout, stderr })) : resolve({ stdout, stderr }),
    );
  });

const refusal = require("../src/lib/fork-keychain-refusal");
const { withMode } = require("./helpers/with-mode");
const { withHome } = require("./helpers/with-home");
const SERVICE = "Doubao Safe Storage";
// The readers that run the real keychain tool only exist on macOS; the
// unit-level tests below stand in for the tool, so they stay portable.
const MACOS_ONLY =
  !(process.platform === "darwin" && fssync.existsSync("/usr/bin/security")) &&
  "the macOS keychain tool only exists on macOS";

async function makeHome(t) {
  const home = await fs.mkdtemp(path.join(os.tmpdir(), "tt-keychain-refusal-"));
  t.after(() => fs.rm(home, { recursive: true, force: true }));
  return home;
}

// A restart: the module's memory is gone and only the file remains.
async function loadFresh() {
  delete require.cache[require.resolve("../src/lib/fork-keychain-refusal")];
  return require("../src/lib/fork-keychain-refusal");
}

async function refusedFile(home) {
  const text = await fs
    .readFile(path.join(home, ".tokentracker", "tracker", "keychain-refused.json"), "utf8")
    .catch((error) => (error.code === "ENOENT" ? null : Promise.reject(error)));
  return text === null ? null : JSON.parse(text).services;
}

test("fork-keychain-refusal: a read macOS did not answer is not asked for again", async (t) => {
  const home = await makeHome(t);
  assert.equal(refusal.keychainReadRefused(SERVICE, { home }), false, "nothing was refused yet");

  refusal.noteKeychainRead(SERVICE, false, { home });
  assert.equal(refusal.keychainReadRefused(SERVICE, { home }), true);
  assert.equal(refusal.keychainReadRefused("Another App Safe Storage", { home }), false, "other items are not affected");
  const otherHome = await makeHome(t);
  assert.equal(refusal.keychainReadRefused(SERVICE, { home: otherHome }), false, "other home folders are not affected");

  assert.deepEqual(await refusedFile(home), [SERVICE], "the refusal is written under this edition's data folder");
});

test("fork-keychain-refusal: one edition does not see the other's refusals in the same process", async (t) => {
  const home = await makeHome(t);
  await withMode(undefined, () => refusal.noteKeychainRead("Compatibility Item", false, { home }));
  await withMode("1", () => refusal.noteKeychainRead("Personal Item", false, { home }));

  await withMode(undefined, () => {
    assert.equal(refusal.keychainReadRefused("Compatibility Item", { home }), true);
    assert.equal(refusal.keychainReadRefused("Personal Item", { home }), false);
  });
  await withMode("1", () => {
    assert.equal(refusal.keychainReadRefused("Personal Item", { home }), true);
    assert.equal(refusal.keychainReadRefused("Compatibility Item", { home }), false);
  });
});

test("fork-keychain-refusal: the refusal outlives a restart and follows the edition", async (t) => {
  const home = await makeHome(t);
  refusal.noteKeychainRead(SERVICE, false, { home });
  const restarted = await loadFresh();
  assert.equal(restarted.keychainReadRefused(SERVICE, { home }), true);

  const personalHome = await makeHome(t);
  await withMode("1", () => refusal.noteKeychainRead(SERVICE, false, { home: personalHome }));
  const personalFile = path.join(personalHome, ".tokentracker-personal", "tracker", "keychain-refused.json");
  assert.deepEqual(JSON.parse(await fs.readFile(personalFile, "utf8")).services, [SERVICE]);
  await assert.rejects(fs.access(path.join(personalHome, ".tokentracker")), "the official folder is left alone");
});

test("fork-keychain-refusal: a read that succeeds forgets the refusal", async (t) => {
  const home = await makeHome(t);
  refusal.noteKeychainRead(SERVICE, false, { home });
  refusal.noteKeychainRead(SERVICE, true, { home });
  assert.equal(refusal.keychainReadRefused(SERVICE, { home }), false);
  assert.deepEqual(await refusedFile(home), []);
});

test("fork-keychain-refusal: a read that succeeds right away writes nothing", async (t) => {
  const home = await makeHome(t);
  refusal.noteKeychainRead(SERVICE, true, { home });
  assert.equal(await refusedFile(home), null, "no file is created while nothing was ever refused");
});

test("fork-keychain-refusal: a run killed at the deadline is not a refusal", { skip: MACOS_ONLY }, async (t) => {
  const home = await makeHome(t);
  // The readers resolve the data folder from the home directory.
  t.after(withHome(home));
  const limits = require("../src/lib/usage-limits");
  const item = { service: SERVICE, account: "Doubao" };

  // The keychain is locked and macOS needs longer than the reader's deadline:
  // the runs are killed. That is not macOS saying "no", so nothing is recorded
  // and the readers keep asking on the next refresh.
  securityAnswers = [{ timeout: true }, { timeout: true }, { timeout: true }];
  assert.equal(await limits.readMacosKeychainGenericPasswordAsync(item), null);
  assert.equal(limits.readMacosKeychainGenericPassword(item), null);
  assert.equal(limits.readAntigravityKeychainRaw(), null);
  assert.deepEqual(securityRuns, [SERVICE, SERVICE, "gemini"], "killed runs do not stop the readers from asking");
  assert.deepEqual(await refusedFile(home), null, "and nothing was recorded as refused");

  // A completed run without the item, by contrast, is one:
  securityAnswers = [44];
  securityRuns.length = 0;
  assert.equal(limits.readMacosKeychainGenericPassword(item), null);
  assert.deepEqual(securityRuns, [SERVICE]);
  assert.deepEqual(await refusedFile(home), [SERVICE], "only that run was recorded as refused");
  securityRuns.length = 0;
  assert.equal(limits.readMacosKeychainGenericPassword(item), null);
  assert.deepEqual(securityRuns, [], "and now the item stays quiet, as a dismissal does");
});

test("fork-keychain-refusal: an explicit refresh allows exactly one new attempt per item", async (t) => {
  const home = await makeHome(t);
  refusal.noteKeychainRead(SERVICE, false, { home });
  const start = 1_800_000_000_000;

  assert.equal(refusal.keychainReadRefused(SERVICE, { home, nowMs: start + 1000 }), true, "automatic refreshes stay quiet");
  refusal.noteExplicitRefresh(start + 2000);
  assert.equal(refusal.keychainReadRefused(SERVICE, { home, nowMs: start + 3000 }), false, "the refresh the user asked for asks");
  assert.equal(refusal.keychainReadRefused(SERVICE, { home, nowMs: start + 3500 }), true, "and only once per refresh");

  refusal.noteExplicitRefresh(start + 4000);
  assert.equal(
    refusal.keychainReadRefused(SERVICE, { home, nowMs: start + 4000 + 61_000 }),
    true,
    "an attempt nobody made does not stay open",
  );

  // Once the read goes through, the item is not refused any more.
  refusal.noteExplicitRefresh(start + 5000);
  refusal.noteKeychainRead(SERVICE, true, { home });
  assert.equal(refusal.keychainReadRefused(SERVICE, { home, nowMs: start + 600_000 }), false);
});

// The real readers, with the keychain tool replaced by the stand-ins above.

test(
  "the keychain readers ask once for an item macOS does not hand out, and again only after an explicit refresh",
  { skip: MACOS_ONLY },
  async (t) => {
    const home = await makeHome(t);
    // The readers resolve the data folder from the home directory.
    t.after(withHome(home));
    let limits = require("../src/lib/usage-limits");
    const item = { service: SERVICE, account: "Doubao" };
    const readAll = async () => {
      assert.equal(await limits.readMacosKeychainGenericPasswordAsync(item), null);
      assert.equal(limits.readMacosKeychainGenericPassword(item), null);
      assert.equal(limits.readAntigravityKeychainRaw(), null);
    };

    securityRuns.length = 0;
    await readAll();
    assert.deepEqual(securityRuns, [SERVICE, "gemini"], "each item is asked for once, whichever reader asks first");

    securityRuns.length = 0;
    await readAll();
    assert.deepEqual(securityRuns, [], "a dismissed dialog is not shown again");

    // A restart of the app does not bring the dialog back either.
    for (const file of Object.keys(require.cache)) {
      if (file.includes(`${path.sep}src${path.sep}lib${path.sep}`)) delete require.cache[file];
    }
    limits = require("../src/lib/usage-limits");
    await readAll();
    assert.deepEqual(securityRuns, [], "still quiet after a restart");

    // The sync button (refresh=1) lets each refused item be asked for once more.
    limits.resetUsageLimitsCache();
    await limits.getUsageLimits({
      home,
      trackerDir: path.join(home, ".tokentracker", "tracker"),
      env: {},
      hiddenProviders: [...limits.USAGE_LIMITS_PROVIDER_IDS],
      fetchImpl: async () => ({ ok: false, status: 404, json: async () => ({}) }),
      forceRefresh: true,
    });
    securityAnswers = [44, 44, 44, 44, 44, 44];
    await readAll();
    assert.deepEqual(securityRuns, [SERVICE, "gemini"], "one new attempt per item, however many readers ask");

    // The user asks again, and this time macOS hands the item out: it is not
    // refused any more, and later refreshes read it as usual.
    require("../src/lib/fork-keychain-refusal").noteExplicitRefresh();
    securityAnswers = [0];
    assert.equal(await limits.readMacosKeychainGenericPasswordAsync(item), "secret");
    securityRuns.length = 0;
    securityAnswers = [0];
    assert.equal(await limits.readMacosKeychainGenericPasswordAsync(item), "secret");
    assert.deepEqual(securityRuns, [SERVICE], "and it is read again on later refreshes");
  },
);

test(
  "a forced refresh that joins a fetch already running still opens the retry window",
  { skip: MACOS_ONLY },
  async (t) => {
    const home = await makeHome(t);
    t.after(withHome(home));
    // A restart of the app: an earlier test in this file may have opened the
    // explicit-refresh window, which runs on the real clock and would still
    // be open here. Fresh modules start with it closed.
    for (const file of Object.keys(require.cache)) {
      if (file.includes(`${path.sep}src${path.sep}lib${path.sep}`)) delete require.cache[file];
    }
    let limits = require("../src/lib/usage-limits");
    require("../src/lib/provider-status").resetProviderStatusCache();
    const item = { service: SERVICE, account: "Doubao" };
    const readAll = async () => {
      assert.equal(await limits.readMacosKeychainGenericPasswordAsync(item), null);
      assert.equal(limits.readMacosKeychainGenericPassword(item), null);
      assert.equal(limits.readAntigravityKeychainRaw(), null);
    };

    // Both items are refused: automatic refreshes must leave them alone.
    securityAnswers = [44, 44, 44, 44];
    securityRuns.length = 0;
    await readAll();
    securityRuns.length = 0;
    await readAll();
    assert.deepEqual(securityRuns, [], "both items are refused now");

    // An automatic refresh is on its way when the user presses the refresh
    // button. The button's request joins the running one — and must still
    // open the retry window, or it would silently do nothing. Claude runs
    // here as the provider whose network call holds the running fetch, fed
    // by file credentials (the way Claude Code stores them off macOS) so no
    // real keychain of the developer is touched.
    const claudeDir = path.join(home, ".claude");
    await fs.mkdir(claudeDir, { recursive: true });
    await fs.writeFile(
      path.join(claudeDir, ".credentials.json"),
      JSON.stringify({ claudeAiOauth: { accessToken: "test-token" } }),
      "utf8",
    );
    limits.resetUsageLimitsCache();
    let releaseStall;
    const stalled = new Promise((resolve) => {
      releaseStall = resolve;
    });
    let stalledNow;
    const heldUntilReported = new Promise((resolve) => {
      stalledNow = resolve;
    });
    const commonOptions = {
      home,
      platform: "linux",
      trackerDir: path.join(home, ".tokentracker", "tracker"),
      env: {},
      hiddenProviders: [...limits.USAGE_LIMITS_PROVIDER_IDS].filter((id) => id !== "claude"),
      fetchImpl: async () => {
        stalledNow();
        await stalled;
        return { ok: false, status: 404, json: async () => ({}), text: async () => "" };
      },
    };
    const automatic = limits.getUsageLimits(commonOptions);
    await heldUntilReported;

    const forced = limits.getUsageLimits({ ...commonOptions, forceRefresh: true });
    releaseStall();
    await automatic;
    await forced;

    // The refresh the user asked for may ask for each refused item once.
    securityAnswers = [44, 44, 44, 44];
    securityRuns.length = 0;
    await readAll();
    assert.deepEqual(
      securityRuns,
      [SERVICE, "gemini"],
      "the joined refresh opened the retry window: each refused item was asked for once",
    );
    securityRuns.length = 0;
    await readAll();
    assert.deepEqual(securityRuns, [], "and only once");
  },
);
