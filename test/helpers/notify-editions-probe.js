// Usage: node notify-editions-probe.js <home> <setup> <edition>
//
// Sets up the Codex notify integration of one TokenTracker edition inside
// <home>, the way the real entry points do:
//   init    the user runs init (src/commands/init.js)
//   repair  the compatibility server's start-up repair (src/commands/serve.js)
// <edition> is "personal" or "compat" and must match TOKENTRACKER_PERSONAL.
// Prints one JSON line: the edition's folders and what became of the Codex
// entry. Everything the setup reads or writes is derived from the home
// directory, which the caller sets to a temporary one.
const path = require("node:path");
const fs = require("node:fs/promises");

const {
  applyIntegrationSetup,
  buildNotifyHandler,
  repairCodexNotifyIntegration,
} = require("../../src/commands/init");
const { resolveTrackerPaths } = require("../../src/lib/tracker-paths");

async function main() {
  const [home, setup, edition] = process.argv.slice(2);
  if ((process.env.TOKENTRACKER_PERSONAL === "1") !== (edition === "personal")) {
    throw new Error(`edition "${edition}" does not match TOKENTRACKER_PERSONAL`);
  }
  const { trackerDir, binDir } = await resolveTrackerPaths({ home });
  let result;
  if (setup === "init") {
    // What init does for Codex: write notify.cjs, then set up every tool.
    const notifyPath = path.join(binDir, "notify.cjs");
    await fs.mkdir(binDir, { recursive: true });
    await fs.writeFile(
      notifyPath,
      buildNotifyHandler({ trackerDir, packageName: "tokentracker" }),
      "utf8",
    );
    await fs.chmod(notifyPath, 0o755);
    result = await applyIntegrationSetup({
      home,
      trackerDir,
      notifyPath,
      notifyOriginalPath: path.join(trackerDir, "codex_notify_original.json"),
    });
  } else if (setup === "repair") {
    result = await repairCodexNotifyIntegration({ home });
  } else {
    throw new Error(`unknown setup "${setup}"`);
  }
  const codex = Array.isArray(result)
    ? result.find((row) => row.label === "Codex CLI")
    : result;
  process.stdout.write(`\n${JSON.stringify({ trackerDir, binDir, codex })}\n`);
}

main().then(
  () => process.exit(0),
  (error) => {
    console.error(error);
    process.exit(1);
  },
);
