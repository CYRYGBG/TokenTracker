// No line of CLI code may spell the official data root (~/.tokentracker)
// without also honouring TOKENTRACKER_PERSONAL. A path built from the bare
// name lands in the official app's folder for the personal edition too, which
// is how quota caches and the Claude categorizer cache kept reappearing under
// ~/.tokentracker after it was deleted. Upstream adds such paths regularly;
// this fails the suite when one arrives.
//
// New code resolves the root through trackerRootDirName() /
// trackerRootDir() in src/lib/tracker-paths.js. Comments may still mention the
// official folder by name, and a line may name both roots when it has to tell
// the editions apart.
const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const repo = path.join(__dirname, "..");
// The official root name, however the line around it is written: in quotes,
// in a template (`${home}/.tokentracker${sep}tracker` builds the same folder),
// or at the end of a builder. The name behind the boundary must not run on
// into a longer folder name (.tokentracker-personal) or an identifier.
const ROOT_NAME = /(?<![A-Za-z0-9_])\.tokentracker(?=["'`/\\]|\$\{|$)/g;
const MODE_FLAG = "TOKENTRACKER_PERSONAL";

// Replaces comments and regular-expression literals with spaces (newlines
// kept, so line numbers survive). String and template literals stay: the text
// inside them often is the path this guard is looking for. A `/` that cannot
// start a regex (a division) stays untouched.
function stripCommentsAndRegexes(source) {
  const KEYWORDS = new Set([
    "return", "typeof", "instanceof", "in", "of", "new", "delete", "void",
    "do", "else", "yield", "await", "throw", "case",
  ]);
  let lastSignificant = "";
  let lastWord = "";
  const out = [];
  // States a `${` inside a template returns to, innermost first.
  const templateStack = [];
  let braceDepth = 0;
  let mode = "code"; // code | line | block | single | double | template | regex | regexClass
  let i = 0;
  const keep = (ch) => {
    out.push(ch);
    if (!/\s/.test(ch)) {
      lastSignificant = ch;
      lastWord = /[A-Za-z0-9_$]/.test(ch) ? lastWord + ch : "";
    }
  };
  const blank = (ch) => out.push(ch === "\n" ? "\n" : " ");
  while (i < source.length) {
    const ch = source[i];
    const next = source[i + 1];
    if (mode === "code") {
      if (ch === "/" && next === "/") { mode = "line"; blank(ch); blank(next); i += 2; continue; }
      if (ch === "/" && next === "*") { mode = "block"; blank(ch); blank(next); i += 2; continue; }
      if (ch === "'") { mode = "single"; keep(ch); i += 1; continue; }
      if (ch === '"') { mode = "double"; keep(ch); i += 1; continue; }
      if (ch === "`") { mode = "template"; keep(ch); i += 1; continue; }
      if (ch === "/" && regexMayFollow()) { mode = "regex"; blank(ch); i += 1; continue; }
      if (ch === "{" && templateStack.length > 0) braceDepth += 1;
      if (ch === "}" && templateStack.length > 0 && braceDepth === 0) {
        mode = templateStack.pop();
        keep(ch); i += 1; continue;
      }
      if (ch === "}" && braceDepth > 0) braceDepth -= 1;
      keep(ch); i += 1; continue;
    }
    if (mode === "line") { if (ch === "\n") { mode = "code"; } blank(ch); i += 1; continue; }
    if (mode === "block") {
      if (ch === "*" && next === "/") { mode = "code"; blank(ch); blank(next); i += 2; continue; }
      blank(ch); i += 1; continue;
    }
    if (mode === "single" || mode === "double") {
      const quote = mode === "single" ? "'" : '"';
      if (ch === "\\") { keep(ch); keep(next); i += 2; continue; }
      if (ch === quote) { mode = "code"; keep(ch); i += 1; continue; }
      keep(ch); i += 1; continue;
    }
    if (mode === "template") {
      if (ch === "\\") { keep(ch); keep(next); i += 2; continue; }
      if (ch === "`") { mode = "code"; keep(ch); i += 1; continue; }
      if (ch === "$" && next === "{") {
        templateStack.push("template");
        braceDepth = 0;
        mode = "code";
        keep(ch); keep(next); i += 2; continue;
      }
      keep(ch); i += 1; continue;
    }
    if (mode === "regex") {
      if (ch === "\\") { blank(ch); blank(next); i += 2; continue; }
      if (ch === "[") { mode = "regexClass"; blank(ch); i += 1; continue; }
      if (ch === "/") {
        mode = "code";
        blank(ch); i += 1;
        while (i < source.length && /[a-z]/.test(source[i])) { blank(source[i]); i += 1; }
        continue;
      }
      if (ch === "\n") { mode = "code"; }
      blank(ch); i += 1; continue;
    }
    if (mode === "regexClass") {
      if (ch === "\\") { blank(ch); blank(next); i += 2; continue; }
      if (ch === "]") { mode = "regex"; blank(ch); i += 1; continue; }
      if (ch === "\n") { mode = "code"; }
      blank(ch); i += 1; continue;
    }
    keep(ch); i += 1;
  }

  function regexMayFollow() {
    if (lastSignificant === "") return true;
    if ("(,=:[!&|?{};+-*%~^<>".includes(lastSignificant)) return true;
    return KEYWORDS.has(lastWord);
  }
  return out.join("");
}

function* sources(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) yield* sources(full);
    else if (entry.isFile() && /\.(js|cjs|mjs)$/.test(entry.name)) yield full;
  }
}

// Numbers of the lines (1-based) whose code or literal text names the official
// root without naming the personal flag or the personal root on the same line.
function offenderLines(source) {
  const stripped = stripCommentsAndRegexes(source);
  const rawLines = source.split("\n");
  const found = [];
  stripped.split("\n").forEach((line, i) => {
    for (const _match of line.matchAll(ROOT_NAME)) {
      if (!rawLines[i].includes(MODE_FLAG) && !rawLines[i].includes(".tokentracker-personal")) {
        found.push(i + 1);
      }
      break;
    }
  });
  return found;
}

test("CLI code never names the official data root without honouring the personal-edition flag", () => {
  const offenders = [];
  for (const file of [...sources(path.join(repo, "src")), ...sources(path.join(repo, "bin"))]) {
    for (const line of offenderLines(fs.readFileSync(file, "utf8"))) {
      offenders.push(`${path.relative(repo, file)}:${line}`);
    }
  }
  assert.deepEqual(
    offenders,
    [],
    `these lines build or name a path under the official root for every edition; use trackerRootDirName()/trackerRootDir() from src/lib/tracker-paths.js, or read the flag (or name both roots) on the same line`,
  );
});

test("the guard reads code, not comments, and catches paths built in strings and templates", () => {
  // Lines that build or name the official root for every edition: offenders,
  // wherever they hide — after a block comment, inside a template, behind a
  // regex literal whose own slashes must not read as a comment.
  assert.deepEqual(offenderLines([
    `const p = path.join(home, ".tokentracker", "tracker");`,
    "const dir = `${home}/.tokentracker${path.sep}tracker`;",
    `/* legacy */ const p = path.join(home, ".tokentracker");`,
    `x.replace(/\\/\\//g, "/").concat("/.tokentracker");`,
    `const url = home + "/.tokentracker";`,
    "const nested = `a ${b ? `x/.tokentracker` : c}`;",
  ].join("\n")), [1, 2, 3, 4, 5, 6]);

  // Comments may mention the folder, regexes may match it, and a line that
  // names the flag or the personal root knows about the editions: allowed.
  assert.deepEqual(offenderLines([
    `// Data lives in ~/.tokentracker/tracker until deleted.`,
    "const isOurs = (p) => /\\.tokentracker(?![\\w-])/.test(p);",
    `const p = path.join(home, trackerRootDirName(), "tracker");`,
    `const other = home + "/.tokentracker-personal"; // the other edition`,
    `const mine = process.env.TOKENTRACKER_PERSONAL === "1" ? a : b;`,
    `const u = "https://example.com/.tokentracker.json"; // a URL, not a path segment`,
    "/*",
    "   Data lives in ~/.tokentracker/tracker.",
    "   whatever the * prose in here looks like",
    "*/",
    `x = 1; /* ".tokentracker" was the old name */`,
    "const dir = `${home}/.tokentracker-personal/tracker`;",
    "const nested = `a ${b ? `x/.tokentracker-personal` : c}`;",
  ].join("\n")), []);
});
