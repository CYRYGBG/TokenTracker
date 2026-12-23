const os = require("node:os");
const path = require("node:path");

// Name of the folder each edition keeps everything of its own in, directly
// under the home directory: compatibility mode first, the personal edition
// second. The personal edition never reads or writes the official app's
// folder. Read every time it is asked, not when the module loads:
// bin/personal.js sets the flag before it requires the CLI, and tests switch
// modes in a running process. This is the one place that spells either name;
// every other module asks for it here.
const TRACKER_ROOT_DIR_NAMES = Object.freeze(
  // TOKENTRACKER_PERSONAL decides the edition: "1" picks the second name.
  [".tokentracker", ".tokentracker-personal"],
);

function trackerRootDirName() {
  return TRACKER_ROOT_DIR_NAMES[process.env.TOKENTRACKER_PERSONAL === "1" ? 1 : 0];
}

// True when `slashPath` — backslashes already turned into slashes — lies under
// the data root of an edition. With `rootName` only files of that edition
// count. This tells a file of TokenTracker's from a file of someone else's;
// which edition a file of TokenTracker's belongs to is a separate question
// (trackerRootDirName()).
function underTrackerRoot(slashPath, rootName = null) {
  const names = rootName === null ? TRACKER_ROOT_DIR_NAMES : [rootName];
  return names.some((name) => slashPath.includes(`/${name}/`));
}

function trackerRootDir(home = os.homedir()) {
  return path.join(home, trackerRootDirName());
}

async function resolveTrackerPaths({ home = os.homedir() } = {}) {
  const rootDir = trackerRootDir(home);
  return {
    rootDir,
    trackerDir: path.join(rootDir, "tracker"),
    binDir: path.join(rootDir, "bin"),
    cacheDir: path.join(rootDir, "cache"),
  };
}

module.exports = {
  resolveTrackerPaths,
  trackerRootDirName,
  trackerRootDir,
  underTrackerRoot,
  TRACKER_ROOT_DIR_NAMES,
};
