// Check a self-contained Windows payload against the checkout that built it.
// Rust rewrite v1.6.0+: ships EmbeddedServer/tokentracker-server.exe +
// EmbeddedServer/dashboard/dist/ ONLY, with zero Node.js runtime or JS sources.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const crypto = require("node:crypto");
const { execFileSync } = require("node:child_process");

const root = path.resolve(__dirname, "..");
const publish = path.resolve(process.argv[2] || "TokenTrackerWin/publish");
const reportPath = process.argv[3];
const embedded = path.join(publish, "EmbeddedServer");
const required = [
  "TokenTrackerPersonal.exe",
  "TokenTrackerPersonal.dll",
  "EmbeddedServer/tokentracker-server.exe",
  ...["index.html", "pricing.html", "terms.html", "privacy.html"]
    .map((name) => `EmbeddedServer/dashboard/dist/${name}`),
];
for (const name of required) {
  assert.ok(fs.statSync(path.join(publish, name)).isFile(), `Missing ${name}`);
}

for (const forbidden of [
  "EmbeddedServer/node.exe",
  "EmbeddedServer/tokentracker",
  "EmbeddedServer/tokentracker/node_modules",
]) {
  assert.ok(!fs.existsSync(path.join(publish, forbidden)), `Forbidden Node runtime artifact present: ${forbidden}`);
}

const assetsDir = path.join(embedded, "dashboard", "dist", "assets");
for (const pattern of [/^main-.*\.js$/, /^main-.*\.css$/]) {
  const matches = fs.readdirSync(assetsDir).filter((assetName) => pattern.test(assetName));
  assert.equal(
    matches.length,
    1,
    `Expected exactly one ${pattern} in dashboard/dist/assets, found: ${matches.join(", ")}`,
  );
}

function files(directory) {
  return fs.readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    assert.ok(!entry.isSymbolicLink(), `Unexpected package link: ${entry.name}`);
    const filename = path.join(directory, entry.name);
    return entry.isDirectory() ? files(filename) : [filename];
  });
}

let matched = 0;
const srcRust = path.join(root, "rust-core/target/x86_64-pc-windows-gnu/release/tokentracker-server.exe");
const dstRust = path.join(embedded, "tokentracker-server.exe");
assert.deepEqual(fs.readFileSync(dstRust), fs.readFileSync(srcRust), "Embedded tokentracker-server.exe differs");
matched++;

const srcDist = path.join(root, "dashboard/dist");
const dstDist = path.join(embedded, "dashboard/dist");
const expectedDist = files(srcDist);
const actualDist = files(dstDist);
assert.deepEqual(
  actualDist.map((file) => path.relative(dstDist, file)).sort(),
  expectedDist.map((file) => path.relative(srcDist, file)).sort(),
  "File inventory differs: dashboard/dist",
);
for (const file of expectedDist) {
  assert.deepEqual(
    fs.readFileSync(path.join(dstDist, path.relative(srcDist, file))),
    fs.readFileSync(file),
    `Embedded input differs: ${path.relative(root, file)}`,
  );
  matched++;
}

const packageFiles = files(publish);
for (const file of packageFiles) {
  assert.ok(
    !/^(?:\.env(?:\..*)?|project\.json|credentials\.json|.*private.*\.pem)$/i.test(path.basename(file)),
    `Private configuration in package: ${path.relative(publish, file)}`,
  );
}
const report = {
  sourceSha: execFileSync("git", ["rev-parse", "HEAD"], { cwd: root, encoding: "utf8" }).trim(),
  version: JSON.parse(fs.readFileSync(path.join(root, "package.json"), "utf8")).version,
  matchedInputs: matched,
  files: packageFiles.map((file) => {
    const bytes = fs.readFileSync(file);
    return {
      path: path.relative(publish, file).replaceAll("\\", "/"),
      bytes: bytes.length,
      sha256: crypto.createHash("sha256").update(bytes).digest("hex"),
    };
  }),
};
if (reportPath) fs.writeFileSync(reportPath, JSON.stringify(report, null, 2) + "\n");
console.log(JSON.stringify({
  sourceSha: report.sourceSha,
  version: report.version,
  matchedInputs: matched,
  packageFiles: packageFiles.length,
}));
