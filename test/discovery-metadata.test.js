"use strict";

const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");
const read = (relativePath) => fs.readFileSync(path.join(ROOT, relativePath), "utf8");

// Canonical inventory: the CLI onboarding list every other public surface must
// stay in parity with. The expected count is derived from it once — do not
// scatter literal counts through the assertions below.
const SUPPORTED_PROVIDERS = (() => {
  const source = read("src/commands/init.js");
  const block = source.match(/const SUPPORTED_PROVIDERS = \[([\s\S]*?)\];/);
  assert.ok(block, "init defines SUPPORTED_PROVIDERS");
  return [...block[1].matchAll(/^\s*"([^"]+)",?$/gm)].map((match) => match[1]);
})();
const TOOL_COUNT = SUPPORTED_PROVIDERS.length;

const README_EXPECTATIONS = [
  [
    "README.md",
    () => new RegExp(`${TOOL_COUNT} AI coding tools`),
    () => new RegExp(`\\|\\s+\\*\\*AI tools supported\\*\\*\\s+\\|\\s+\\*\\*${TOOL_COUNT}\\*\\*`),
    /Rate-limit tracking.*✅ 19 providers/,
  ],
  [
    "README.zh-CN.md",
    () => new RegExp(`${TOOL_COUNT} 款 AI 编码工具`),
    () => new RegExp(`\\|\\s+\\*\\*支持的 AI 工具数\\*\\*\\s+\\|\\s+\\*\\*${TOOL_COUNT}\\*\\*`),
    /限额追踪.*✅ 19 家 provider/,
  ],
  [
    "README.ja.md",
    () => new RegExp(`${TOOL_COUNT} 種類の AI コーディングツール`),
    () => new RegExp(`\\|\\s+\\*\\*対応 AI ツール数\\*\\*\\s+\\|\\s+\\*\\*${TOOL_COUNT}\\*\\*`),
    /レート制限トラッキング.*✅ 19 プロバイダー/,
  ],
  [
    "README.ko.md",
    () => new RegExp(`${TOOL_COUNT}개의 AI 코딩 도구`),
    () => new RegExp(`\\|\\s+\\*\\*지원하는 AI 도구 수\\*\\*\\s+\\|\\s+\\*\\*${TOOL_COUNT}\\*\\*`),
    /레이트 제한 추적.*✅ 19개 프로바이더/,
  ],
  [
    "README.de.md",
    () => new RegExp(`${TOOL_COUNT} KI-Coding-Tools`),
    () => new RegExp(`\\|\\s+\\*\\*Unterstützte KI-Tools\\*\\*\\s+\\|\\s+\\*\\*${TOOL_COUNT}\\*\\*`),
    /Rate-Limit-Tracking.*✅ 19 Provider/,
  ],
];

test("public discovery surfaces describe every supported tool", () => {
  // Devin CLI is the 38th integration — a token-statistics source, not a
  // quota-only badge — so every public inventory must carry it explicitly.
  assert.ok(SUPPORTED_PROVIDERS.includes("Devin CLI"), "init advertises Devin CLI");

  for (const [file, countPattern, comparisonPattern, limitCountPattern] of README_EXPECTATIONS) {
    const source = read(file);
    assert.match(source, countPattern(), `${file} has the current provider count`);
    assert.match(source, comparisonPattern(), `${file} comparison table has the current provider count`);
    assert.match(source, /Droid/, `${file} lists Droid`);
    assert.match(source, /AnythingLLM Desktop/, `${file} lists AnythingLLM Desktop`);
    assert.match(source, /Qoder/, `${file} lists Qoder`);
    assert.match(source, /DeepSeek Harness/, `${file} lists DeepSeek Harness`);
    assert.match(source, /Prime Agent/, `${file} lists Prime Agent`);
    assert.match(source, /TRAE Work CN/, `${file} lists TRAE Work CN`);
    assert.match(source, /AStudio/, `${file} lists AStudio`);
    assert.doesNotMatch(source, /\bAcode\b/, `${file} does not expose the former product name`);
    assert.match(source, /TOKENTRACKER_ACODE_HOME/, `${file} documents the AStudio directory override`);
    assert.match(source, /LM Studio/, `${file} lists LM Studio`);
    assert.match(source, /Unsloth Studio/, `${file} lists Unsloth Studio`);
    assert.match(source, /Devin CLI/, `${file} lists Devin CLI`);
    assert.match(source, /Cline/, `${file} preserves the upstream Cline integration`);
    assert.match(source, /MiniMax Code/, `${file} lists MiniMax Code`);
    assert.match(source, /Command Code/, `${file} lists Command Code`);
    assert.match(source, /DeepAI Code/, `${file} lists DeepAI Code`);
    assert.match(source, /DuMate/, `${file} lists DuMate`);
    assert.match(source, /TOKENTRACKER_DUMATE_HOME/, `${file} documents the DuMate directory override`);
    assert.match(source, limitCountPattern, `${file} rate-limit row carries the current usage-limits provider count`);
  }

  const index = read("dashboard/index.html");
  // The fork removed the crawlable marketing inventory from the page the local
  // app serves (personal-v1.5.25): no tool list, no pet/widget/achievement
  // copy, no remote assets, no JSON-LD — the discovery copy lives only in
  // copy.csv for the official-site build.
  assert.doesNotMatch(index, /13 AI coding/);
  assert.doesNotMatch(index, new RegExp(`Supported AI coding tools \\(${TOOL_COUNT}\\)`));
  assert.doesNotMatch(index, /TRAE Work CN/);
  assert.doesNotMatch(index, /AStudio/);
  assert.doesNotMatch(index, /\bAcode\b/);
  assert.doesNotMatch(index, /Devin CLI/);
  assert.doesNotMatch(index, /Cline/);
  assert.doesNotMatch(index, /DuMate/);
  assert.doesNotMatch(index, /Desktop pet/);
  assert.doesNotMatch(index, /Four desktop widgets/);
  assert.doesNotMatch(index, /Achievements/);
  assert.doesNotMatch(index, /Service Status page/);
  assert.doesNotMatch(index, /<img\b/);
  assert.equal(
    (index.match(/<script\b/g) || []).length,
    2,
    "only the WebKit polyfill and the module entry script remain",
  );
  assert.match(read("dashboard/src/content/copy.csv"), /landing\.discovery\.tracked_usage,.*usage limits for 19 providers/i);

  const llms = read("dashboard/public/llms.txt");
  assert.match(llms, new RegExp(`Supported AI coding tools \\(${TOOL_COUNT}\\)`));
  assert.match(llms, /TRAE Work CN/);
  assert.match(llms, /AStudio/);
  assert.doesNotMatch(llms, /\bAcode\b/);
  assert.match(llms, /Devin CLI/);
  assert.match(llms, /Cline/);
  assert.match(llms, /DuMate/);
  assert.match(llms, /desktop pet/i);
  assert.match(llms, /four desktop widgets/i);
  assert.match(llms, /achievements/i);

  const englishReadme = read("README.md");
  assert.match(englishReadme, /TOKENTRACKER_LMSTUDIO_HOME/);
  assert.match(englishReadme, /TOKENTRACKER_UNSLOTH_DB/);
  assert.match(englishReadme, /TOKENTRACKER_DEVIN_DB/);
});

test("marketing logo wall includes the same supported product integrations", () => {
  const source = read("dashboard/src/ui/marketing/agent-logos.js");
  const providers = [...source.matchAll(/provider:\s*"([^"]+)"/g)].map((match) => match[1]);
  const ids = [...source.matchAll(/\bid:\s*(\d+)/g)].map((match) => Number(match[1]));
  assert.equal(providers.length, TOOL_COUNT);
  assert.equal(new Set(providers).size, TOOL_COUNT);
  assert.equal(ids.length, TOOL_COUNT);
  assert.equal(new Set(ids).size, TOOL_COUNT, "merged integrations keep unique carousel IDs");

  for (const provider of ["every-code", "acode", "reasonix", "kilocode", "roocode", "zed", "goose", "droid", "qoder", "anythingllm", "dsh", "prime-agent", "trae-cn", "dots", "lmstudio", "unsloth", "devin", "cline", "minimax-code", "command-code", "deepai", "dumate", "muse"]) {
    assert.ok(providers.includes(provider), `logo wall includes ${provider}`);
  }
});

test("CLI onboarding advertises the same supported integrations", () => {
  assert.equal(new Set(SUPPORTED_PROVIDERS).size, TOOL_COUNT);
  for (const provider of SUPPORTED_PROVIDERS) {
    assert.ok(provider && !/^\s|\s$/.test(provider), `provider name is trimmed: ${provider}`);
  }
  assert.ok(SUPPORTED_PROVIDERS.includes("Droid"));
  assert.ok(SUPPORTED_PROVIDERS.includes("AnythingLLM Desktop"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Qoder"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Reasonix"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Muse Code"));
  assert.ok(SUPPORTED_PROVIDERS.includes("DeepSeek Harness"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Prime Agent"));
  assert.ok(SUPPORTED_PROVIDERS.includes("TRAE Work CN"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Dots"));
  assert.ok(SUPPORTED_PROVIDERS.includes("AStudio"));
  assert.ok(SUPPORTED_PROVIDERS.includes("LM Studio"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Unsloth Studio"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Devin CLI"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Cline"));
  assert.ok(SUPPORTED_PROVIDERS.includes("MiniMax Code"));
  assert.ok(SUPPORTED_PROVIDERS.includes("Command Code"));
  assert.ok(SUPPORTED_PROVIDERS.includes("DeepAI Code"));
  assert.ok(SUPPORTED_PROVIDERS.includes("DuMate"));
});

test("npm metadata carries the current product hook", () => {
  const pkg = JSON.parse(read("package.json"));
  assert.match(pkg.description, /WebDAV/);
  assert.ok(!pkg.keywords.includes("desktop-widget"));
  assert.ok(pkg.keywords.includes("ai-coding-tools"));
});

test("dashboard JSON-LD scripts parse as valid JSON", () => {
  const index = read("dashboard/index.html");
  assert.equal(
    [...index.matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)].length,
    0,
    "the fork's served page carries no JSON-LD",
  );
  const share = read("dashboard/share.html");
  const blocks = [...share.matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)]
    .map((match) => match[1]);
  assert.ok(blocks.length > 0, "dashboard/share.html includes JSON-LD");

  const parsed = blocks.map((block, i) => {
    try {
      return JSON.parse(block);
    } catch (err) {
      assert.fail(`JSON-LD block ${i} failed to parse: ${err.message}`);
    }
  });

  // The structural FAQ/ItemList assertions guarded the seed block the fork
  // removed; what remains to pin is that any JSON-LD kept parses cleanly.
});
