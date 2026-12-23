// Which edition is running, for the files that edition writes into other
// tools' configuration (hook scripts and plugins). Those tools start the files
// with their own environment, which does not carry TOKENTRACKER_PERSONAL, so
// the edition is written into the generated file when init runs. Like the root
// folder name (see tracker-paths.js) it is read every time it is asked.

// Environment for the tracker processes a generated file spawns. Compatibility
// mode states its edition explicitly too, so that a flag in the environment of
// the tool running the hook cannot switch the edition of the sync.
function editionEnv() {
  return { TOKENTRACKER_PERSONAL: process.env.TOKENTRACKER_PERSONAL === "1" ? "1" : "0" };
}

// Name of the npm package a generated file falls back to when the copied
// runtime is missing. Empty means no fallback: the personal edition is not on
// npm, and the public package keeps its data under the official app's folder.
function fallbackPackageName(packageName) {
  return process.env.TOKENTRACKER_PERSONAL === "1" ? "" : packageName || "tokentracker-cli";
}

module.exports = { editionEnv, fallbackPackageName };
