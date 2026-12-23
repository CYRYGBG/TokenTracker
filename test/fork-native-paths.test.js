// The native hosts (macOS Swift, Windows C#) keep their own files beside the
// CLI's, under the personal edition's folders: ~/.tokentracker-personal and
// %LOCALAPPDATA%\TokenTrackerPersonal. The official app's ~/.tokentracker and
// %LOCALAPPDATA%\TokenTracker belong to the official app alone, so reading a
// setting or a pet package from there lets one edition's choices leak into the
// other. Several native paths were left on the official names when the fork was
// made; this fails when a path under either official folder is introduced.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const repo = path.join(__dirname, "..");

// The data root in a string literal, without the "-personal" suffix. No `g`
// flag: these run through RegExp.prototype.test once per line, and a global
// regex would carry lastIndex across lines and skip matches.
const OFFICIAL_ROOT = /(?<=["/\\])\.tokentracker(?![A-Za-z0-9_-])/;
// A Windows path segment \TokenTracker (escaped or verbatim), never the
// personal folder's longer name.
const BACKSLASH_OFFICIAL = /\\TokenTracker(?![A-Za-z_-])/;
// The official app's per-user application-data folder as a bare quoted
// segment. On its own this also matches display strings, so it only counts
// inside a path-building call (insideCallBelow tests the parentheses).
const APP_DATA_SEGMENT = /(?<![\w.])"TokenTracker"(?![\w-])/;
const SWIFT_APPEND = /appendingPathComponent\(\s*"TokenTracker"\s*\)/;
const APP_SUPPORT = /Application Support[/\\]TokenTracker(?![A-Za-z_-])/;
// The APIs that build a folder path from quoted segments.
const PATH_API = /Path\.(Combine|Join|GetFullPath|GetRelativePath)\s*\(/;
const BUILD_OUTPUT = new Set(["EmbeddedServer", "obj", "bin", "publish"]);

function* sources(dir, extension) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      if (!BUILD_OUTPUT.has(entry.name)) yield* sources(full, extension);
    } else if (entry.isFile() && entry.name.endsWith(extension)) {
      yield full;
    }
  }
}

// True when `column` on line `index` lies inside the parentheses of a path
// call — so the quoted segment is an argument of that call, not an unrelated
// string that happens to sit below it. The innermost call still open at the
// literal must be the path one: `new Logger(Path.Combine(a, b), "X")` is not
// a path argument, `Path.Combine(Foo(x), "X")` is.
function insideCallBelow(lines, index, column) {
  const innermost = /Path\.(?:Combine|Join|GetFullPath|GetRelativePath)$/;
  const open = [];
  let text = "";
  for (let i = 0; i <= index; i += 1) {
    const line = i === index ? lines[i].slice(0, column) : lines[i];
    for (const ch of line) {
      // The name must be checked before the paren joins the text.
      const opensPathCall = ch === "(" && innermost.test(text);
      text += ch;
      if (ch === "(") open.push(opensPathCall);
      else if (ch === ")") open.pop();
    }
  }
  return open.length > 0 && open[open.length - 1] === true;
}

// The reason the line is an offender, or null when it is clean.
function offenderReason(lines, i) {
  const line = lines[i];
  if (OFFICIAL_ROOT.test(line)) return "names ~/.tokentracker";
  if (BACKSLASH_OFFICIAL.test(line)) return "names \\TokenTracker";
  if (SWIFT_APPEND.test(line)) return "appends the official app's folder";
  if (APP_SUPPORT.test(line)) return "names Application Support/TokenTracker";
  const segment = line.search(APP_DATA_SEGMENT);
  if (segment !== -1 && insideCallBelow(lines, i, segment)) {
    return "uses the official app's application-data folder";
  }
  return null;
}

const NATIVE = [
  [path.join(repo, "TokenTrackerWin"), ".cs"],
  [path.join(repo, "TokenTrackerBar", "TokenTrackerBar"), ".swift"],
  [path.join(repo, "TokenTrackerBar", "TokenTrackerWidget"), ".swift"],
  [path.join(repo, "TokenTrackerBar", "Shared"), ".swift"],
];

test("native hosts keep nothing of the personal edition under the official app's folders", () => {
  const offenders = [];
  for (const [dir, extension] of NATIVE) {
    for (const file of sources(dir, extension)) {
      const lines = fs.readFileSync(file, "utf8").split("\n");
      lines.forEach((line, i) => {
        const code = line.trim();
        if (code.startsWith("//") || code.startsWith("*") || code.startsWith("/*")) return;
        const reason = offenderReason(lines, i);
        if (reason) offenders.push(`${path.relative(repo, file)}:${i + 1}: ${reason} — ${code.slice(0, 120)}`);
      });
    }
  }
  assert.deepEqual(
    offenders,
    [],
    "these lines put a file of this app under the official app's folders; use ~/.tokentracker-personal (Constants.trackerDirectory) or %LOCALAPPDATA%\\TokenTrackerPersonal",
  );
});

test("the native scan catches every spelling of the official folders and spares look-alikes", () => {
  const offender = (lines) => lines.map((_, i) => offenderReason(lines, i)).filter(Boolean);
  const reasonOf = (lines) => offenderReason(lines, lines.length - 1);

  // Every spelling of the official folders is caught.
  assert.deepEqual(offender([
    "var dir = Path.Combine(",
    "    Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),",
    '    "TokenTracker",',
    '    "tracker");',
  ]), ["uses the official app's application-data folder"]);
  assert.deepEqual(offender([
    "var dir = Path.Combine(",
    "    Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),",
    "    \"TokenTracker\",",
    "    \"logs\",",
    '    "cache");',
  ]), ["uses the official app's application-data folder"], "a segment far down a long call is still inside it");
  assert.ok(reasonOf(['var p = root + "\\\\TokenTracker" + "\\\\tracker";']), "string-built backslash path");
  assert.ok(reasonOf(['var p = Path.Join(env.LocalApplicationData, "TokenTracker");']), "Path.Join");
  assert.ok(reasonOf(['var p = $@"{env:LOCALAPPDATA}\\TokenTracker\\logs";']), "verbatim interpolated path");
  assert.ok(reasonOf(['let url = base.appendingPathComponent("TokenTracker")']), "Swift appendingPathComponent");
  assert.ok(reasonOf(['let url = base + "/Library/Application Support/TokenTracker"']), "Swift Application Support path");
  assert.ok(reasonOf(['let legacy = home + "/.tokentracker/tracker"']), "Swift data root");

  // Look-alikes stay clean: the personal folder, display strings, a regex,
  // and a quoted string that merely sits below a path call.
  const clean = [
    'let dir = home + "/.tokentracker-personal/tracker";',
    'var p = Path.Combine(local, "TokenTrackerPersonal", "tracker");',
    'var title = "TokenTracker";',
    'Log.Information("TokenTracker started");',
    'let marker = "// @tokentracker-managed-omp-extension";',
    "var root = Path.Combine(",
    "    Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),",
    '    "TokenTrackerPersonal");',
    'var logger = new Logger("TokenTracker");',
  ];
  for (const line of clean) assert.equal(reasonOf([line]), null, line);
  assert.deepEqual(offender([
    "var root = Path.Combine(local,",
    '    "TokenTrackerPersonal");',
    'var logger = new Logger("TokenTracker");',
  ]), [], "a quoted string below a closed path call is not an argument of it");
});
