// Prints, as JSON, where each part of the CLI keeps its files for the given
// home directory, under whatever TOKENTRACKER_PERSONAL this process was
// started with. test/fork-personal-paths.test.js runs it in a child process,
// once per mode, so that modules load with the value already set and nothing
// is cached from the other mode. The parent gives the child a small explicit
// environment: the uninstall command below reaches whatever the environment
// points at.
//
// usage: node personal-root-probes.js <home>
const fs = require("node:fs");
const path = require("node:path");

const home = process.argv[2];
if (!home) {
  console.error("usage: node personal-root-probes.js <home>");
  process.exit(2);
}
const lib = (name) => require(path.join(__dirname, "..", "..", "src", "lib", name));
const personal = process.env.TOKENTRACKER_PERSONAL === "1";
const out = { paths: {}, facts: {} };
const P = out.paths;
const F = out.facts;
const OFFICIAL = path.join(home, ".tokentracker");
const PERSONAL = path.join(home, ".tokentracker-personal");
const OWN = personal ? PERSONAL : OFFICIAL;
const OTHER = personal ? OFFICIAL : PERSONAL;
const seedOf = (root) => path.join(home, ".config", root === PERSONAL ? "tokentracker-personal" : "tokentracker", "machine-id");

// Path resolvers that take the home directory (or fall back to os.homedir(),
// which is the same directory because the parent sets HOME).
const limits = lib("limits-cache");
P["limits-cache: fallback directory"] = limits.resolveTrackerDir({ home });
P["limits-cache: provider cache file"] = limits.createLimitsCache({
  file: "probe-cache.json",
  key: "probe",
  windowKeys: [],
}).path({ home });
const usageLimits = lib("usage-limits");
P["usage-limits: zcode cache fallback"] = usageLimits.resolveZcodeLimitsCachePath({ home });
P["usage-limits: opencode-go cache fallback"] = usageLimits.resolveOpencodeGoLimitsCachePath({ home });
P["zcode-limits: cache fallback"] = lib("zcode-limits").zcodeLimitsCachePath({ home });
P["deepseek-limits: cache fallback"] = lib("deepseek-limits").resolveDeepseekLimitsCachePath({ home });
P["provider-api-key-store: key directory"] = lib("provider-api-key-store").resolveProviderKeyDir({ home });
P["cursor-login: session file"] = lib("cursor-login").cursorSessionPath({ home });
P["doubao-limits: cache file"] = lib("doubao-limits").doubaoLimitsCachePath({ home });
P["outcomes-engine: outcomes log"] = lib("outcomes-engine").resolveOutcomesPath();
P["outcomes-engine: auto outcomes log"] = lib("outcomes-engine").resolveAutoOutcomesPath();
P["git-outcomes: auto outcomes log"] = lib("git-outcomes").resolveAutoOutcomesPath(home);
P["pet-packages: pets directory"] = lib("pet-packages").resolvePetsDir();

// A provider's last-good quota cache, written through the shared factory the
// way every provider without a directory override writes it (no trackerDir).
limits
  .createLimitsCache({ file: "probe-write.json", key: "probe", windowKeys: ["primary_window"] })
  .write(
    {
      configured: true,
      primary_window: { used_percent: 1, reset_at: new Date(Date.now() + 3_600_000).toISOString() },
    },
    { home },
  );
F["quota cache written under the personal root"] = fs.existsSync(path.join(PERSONAL, "tracker", "probe-write.json"));
F["quota cache written under the official root"] = fs.existsSync(path.join(OFFICIAL, "tracker", "probe-write.json"));

// The Python MLX hook records into a ledger that the CLI's sync later reads
// from <trackerDir>/mlx-usage.jsonl; both must name the same root.
const mlx = lib("mlx-hook");
const ledger = String(mlx.HOOK_SOURCE).match(/os\.path\.expanduser\("~"\),\s*"([^"]+)",\s*"tracker"/);
P["mlx-hook: default ledger directory"] = ledger ? path.join(home, ledger[1], "tracker") : "(not found)";

// Claude backend attribution reads the backend the app last observed; each
// root carries a different answer so the test can tell which one was read.
for (const [root, origin] of [
  [OFFICIAL, "https://official.example"],
  [PERSONAL, "https://personal.example"],
]) {
  fs.mkdirSync(path.join(root, "tracker"), { recursive: true });
  fs.writeFileSync(
    path.join(root, "tracker", "claude-backend-current.json"),
    JSON.stringify({ backend_origin: origin }),
  );
}
F["claude-backend: observed backend origin"] = lib("claude-backend").readCustomBackend({ home, env: {} }).backend_origin;

// Only the notify command of this edition counts as managed, so uninstalling
// one edition never strips the other edition's hooks.
const { isManagedNotifyCmd } = lib("codex-config");
const notifyCommand = (root) => ["/usr/bin/env", "node", path.join(root, "bin", "notify.cjs")];
F["this edition's notify path is managed"] = isManagedNotifyCmd(notifyCommand(OWN));
F["the other edition's notify path is managed"] = isManagedNotifyCmd(notifyCommand(OTHER));

// The Claude categorizer mirrors its in-memory cache to disk on first compute.
(async () => {
  const projects = fs.mkdtempSync(path.join(home, "claude-projects-"));
  fs.writeFileSync(
    path.join(projects, "session.jsonl"),
    JSON.stringify({
      type: "assistant",
      timestamp: "2026-07-01T00:00:00.000Z",
      requestId: "r1",
      message: {
        id: "m1",
        usage: { input_tokens: 1, cache_creation_input_tokens: 0, cache_read_input_tokens: 0, output_tokens: 1 },
        content: [{ type: "tool_use", name: "Read", input: { file_path: "/tmp/x" } }],
      },
    }) + "\n",
  );
  await lib("claude-categorizer").computeClaudeCategoryBreakdown({ rootDir: projects });
  F["categorizer cache created under the personal root"] = fs.existsSync(path.join(PERSONAL, "cache", "claude-categorizer"));
  F["categorizer cache created under the official root"] = fs.existsSync(path.join(OFFICIAL, "cache", "claude-categorizer"));

  // uninstall --purge removes this edition's own data, leaves the other
  // edition's alone, and reports its own root and identity seed.
  const ownSeed = seedOf(OWN);
  fs.mkdirSync(path.dirname(ownSeed), { recursive: true });
  fs.writeFileSync(ownSeed, "seed");
  // Only this edition's seed exists, so a purge that looks at the other
  // edition's seed cannot report one as kept.
  // uninstall also removes the MLX hook from two fixed system locations and
  // from TOKENTRACKER_MLX_SITE_PACKAGES. This probe is about what --purge does
  // inside its own home, so as far as it is concerned no MLX hook is installed.
  Object.assign(mlx, { findInstalledMlxHooks: () => [] });
  const write = process.stdout.write.bind(process.stdout);
  let report = "";
  process.stdout.write = (chunk) => {
    report += chunk;
    return true;
  };
  try {
    await require(path.join(__dirname, "..", "..", "src", "commands", "uninstall")).cmdUninstall(["--purge"]);
  } finally {
    process.stdout.write = write;
  }
  const backendFile = (root) => path.join(root, "tracker", "claude-backend-current.json");
  const otherOrigin = personal ? "https://official.example" : "https://personal.example";
  F["purge removed this edition's data"] = !fs.existsSync(backendFile(OWN));
  F["purge left the other edition's data alone"] =
    fs.readFileSync(backendFile(OTHER), "utf8") === JSON.stringify({ backend_origin: otherOrigin });
  F["purge left this edition's identity seed in place"] = fs.readFileSync(ownSeed, "utf8") === "seed";
  F["purge names this edition's root as the one it removed"] = report.includes(`- Purged: ${OWN}\n`);
  F["purge names this edition's identity seed as the one it kept"] = report.includes(`- Kept: ${ownSeed} (`);

  write(JSON.stringify(out) + "\n");
})().catch((error) => {
  console.error(error && error.stack ? error.stack : error);
  process.exit(1);
});
