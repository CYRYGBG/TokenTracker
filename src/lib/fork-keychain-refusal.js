const fs = require("node:fs");
const os = require("node:os");
const path = require("node:path");
const { trackerRootDirName } = require("./tracker-paths");

// Some quota readings need a keychain item that belongs to another app (Doubao
// and Copilot keep their cookie and token keys there). macOS answers the
// `security` tool with a password dialog for those, and answers it again for
// every attempt until the user picks "Always allow". A quota refresh runs every
// few minutes, so a user who dismissed the dialog was asked again and again.
//
// After one read that came back without the item, automatic refreshes do not
// ask for it again. A refresh the user asked for (the sync button, refresh=1)
// allows one new attempt per item, and a read that succeeds clears the item.

const REFUSED_FILE = "keychain-refused.json";
const EXPLICIT_REFRESH_WINDOW_MS = 60_000;

// home directory and edition → items macOS did not hand out. Both matter: the
// file lives under the edition's own root, so the two editions never see each
// other's refusals even in one process.
const refused = new Map();
// Items already asked for during the current explicit refresh
const attemptedThisRefresh = new Set();
let explicitRefreshUntil = 0;

function refusedFilePath(home) {
  return path.join(home, trackerRootDirName(), "tracker", REFUSED_FILE);
}

function readRefusedFile(home) {
  try {
    const parsed = JSON.parse(fs.readFileSync(refusedFilePath(home), "utf8"));
    return Array.isArray(parsed?.services) ? parsed.services.filter((service) => typeof service === "string") : [];
  } catch (_error) {
    return [];
  }
}

function writeRefusedFile(home, services) {
  try {
    const file = refusedFilePath(home);
    fs.mkdirSync(path.dirname(file), { recursive: true, mode: 0o700 });
    fs.writeFileSync(file, `${JSON.stringify({ version: 1, services }, null, 2)}\n`, { mode: 0o600 });
  } catch (_error) {
    // The refusal is still remembered for this run; the dialog comes back after a restart.
  }
}

function refusalKey(home) {
  return `${home}\n${trackerRootDirName()}`;
}

function refusedServices(home) {
  const key = refusalKey(home);
  if (!refused.has(key)) refused.set(key, new Set(readRefusedFile(home)));
  return refused.get(key);
}

// True when an earlier read of this item came back without it and nothing has
// asked for a new attempt since.
function keychainReadRefused(service, { home = os.homedir(), nowMs = Date.now() } = {}) {
  if (!refusedServices(home).has(service)) return false;
  if (nowMs >= explicitRefreshUntil) return true;
  const attempt = `${refusalKey(home)}\n${service}`;
  if (attemptedThisRefresh.has(attempt)) return true;
  attemptedThisRefresh.add(attempt);
  return false;
}

// Records how a read of `service` ended. Writes nothing when the answer does
// not change what is remembered.
function noteKeychainRead(service, handedOut, { home = os.homedir() } = {}) {
  const services = refusedServices(home);
  const before = [...services].sort().join("\n");
  if (handedOut) services.delete(service);
  else services.add(service);
  if ([...services].sort().join("\n") === before) return;
  writeRefusedFile(home, [...services].sort());
}

// The user asked for a refresh: each refused item may be asked for once more.
function noteExplicitRefresh(nowMs = Date.now()) {
  explicitRefreshUntil = nowMs + EXPLICIT_REFRESH_WINDOW_MS;
  attemptedThisRefresh.clear();
}

module.exports = {
  REFUSED_FILE,
  keychainReadRefused,
  noteExplicitRefresh,
  noteKeychainRead,
};
