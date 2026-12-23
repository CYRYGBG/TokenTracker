// The environment a child process of a test may inherit: what the operating
// system needs to start it, nothing that names the developer's tools, accounts
// or data. A probe that runs real commands (uninstall, init, a hook) reaches
// whatever its environment names, so it must not inherit the developer's.
const path = require("node:path");

const SYSTEM_VARIABLES = [
  "PATH", "PATHEXT", "SystemRoot", "ComSpec", "windir", "TEMP", "TMP", "TMPDIR",
  "LANG", "LC_ALL", "LC_CTYPE", "USERNAME", "USERDOMAIN",
  // Set by whoever runs the suite to keep node processes away from the keychain.
  "NODE_OPTIONS", "TT_KEYCHAIN_LOG",
];

function systemEnv() {
  return Object.fromEntries(
    SYSTEM_VARIABLES
      .filter((name) => process.env[name] !== undefined)
      .map((name) => [name, process.env[name]]),
  );
}

// The environment of a process whose home directory is `home`: the system
// variables above, and every home or app-data variable pointing inside it.
// No tool home is named beyond these, so a tool's default location (~/.codex,
// ~/.claude, …) is the one inside `home`.
function isolatedEnv(home) {
  const env = systemEnv();
  Object.assign(env, {
    HOME: home,
    USERPROFILE: home,
    APPDATA: path.join(home, "AppData", "Roaming"),
    LOCALAPPDATA: path.join(home, "AppData", "Local"),
    XDG_CONFIG_HOME: path.join(home, ".config"),
    CODEX_HOME: path.join(home, ".codex"),
    CLAUDE_CONFIG_DIR: path.join(home, ".claude"),
    DSH_HOME: path.join(home, ".dsh"),
  });
  return env;
}

module.exports = { SYSTEM_VARIABLES, isolatedEnv, systemEnv };
