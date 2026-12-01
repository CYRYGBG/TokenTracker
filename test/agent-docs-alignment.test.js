const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const test = require('node:test');

// AGENTS.md is the single source of project norms. Every other agent
// instruction file is an entry point that points at it without restating it,
// so Codex, ZCode, DeepSeek Harness and Claude Code all work from one text.

const root = path.resolve(__dirname, '..');
const read = (file) =>
  fs.readFileSync(path.join(root, file), 'utf8').replace(/\r\n/g, '\n');

const agents = read('AGENTS.md');
const claude = read('CLAUDE.md');

const REGISTRY_HEADING = '## 多 coding agent 规范入口';

// Instruction files a coding agent may read from the repo root. Each one that
// exists must be listed in the registry section of AGENTS.md.
const KNOWN_AGENT_FILES = [
  'CLAUDE.md',
  'GEMINI.md',
  '.cursorrules',
  '.windsurfrules',
  '.github/copilot-instructions.md',
];

// Sentences whose loss would silently widen what an agent may do.
const HARD_BOUNDARIES = [
  '未经用户明确授权禁止',
  'git fetch upstream',
  '不重写、不 force push',
  'drainQueueToCloud()',
  '绝不采集/同步提示词、消息、对话正文、代码、凭证',
  '绝不用 `total_tokens`',
  'claudeMessageDedupKey()',
  'docs/fork/REQUIREMENTS.md',
  'docs/fork/UPSTREAM.md',
  'docs/fork/STATUS.md',
];

const headingsOf = (text) =>
  new Set(
    text
      .split('\n')
      .filter((line) => /^#{1,6} /.test(line))
      .map((line) => line.replace(/^#{1,6} /, '')),
  );

function registrySection() {
  const start = agents.indexOf(`\n${REGISTRY_HEADING}`);
  assert.notEqual(start, -1, `AGENTS.md must have a "${REGISTRY_HEADING}" section`);
  const end = agents.indexOf('\n## ', start + 1);
  return agents.slice(start, end === -1 ? undefined : end);
}

function registryTable() {
  // Only the table rows count as registration: the prose below the table may
  // mention a file name merely as an example.
  return registrySection()
    .split('\n')
    .filter((line) => line.startsWith('|'))
    .join('\n');
}

test('CLAUDE.md is an entry file that imports AGENTS.md exactly once', () => {
  // Claude Code reads AGENTS.md only when no CLAUDE.md exists, so the import is
  // what gets the norms into a Claude Code session at all.
  const imports = claude.split('\n').filter((line) => line.trim() === '@AGENTS.md');
  assert.equal(imports.length, 1, 'CLAUDE.md needs exactly one whole-line "@AGENTS.md" import');
  assert.equal(
    claude.match(/@AGENTS\.md/g)?.length,
    1,
    'CLAUDE.md must mention "@AGENTS.md" only in the import line itself',
  );
  assert.match(claude, /\[[^\]]*\]\(\.\/AGENTS\.md\)/, 'CLAUDE.md must link ./AGENTS.md');
});

test('AGENTS.md links back to CLAUDE.md from its agent-file registry', () => {
  // Link text may or may not be code-formatted; only the target is fixed.
  assert.match(registryTable(), /\[[^\]]*\]\(\.\/CLAUDE\.md\)/);
});

test('neither file declares the other unused', () => {
  const declaresUnused = /(?:CLAUDE\.md|AGENTS\.md)[^\n。]*(?:已停用|不再使用|不再维护|不再是)/;
  assert.doesNotMatch(agents, declaresUnused);
  assert.doesNotMatch(claude, declaresUnused);
});

test('every agent instruction file in the repo has a row in the AGENTS.md registry', () => {
  const table = registryTable();
  for (const file of KNOWN_AGENT_FILES) {
    if (!fs.existsSync(path.join(root, file))) continue;
    assert.ok(
      table.includes(`](./${file})`),
      `${file} exists but no row under "${REGISTRY_HEADING}" links to it`,
    );
  }
});

test('CLAUDE.md does not restate norms owned by AGENTS.md', () => {
  const agentsHeadings = headingsOf(agents);
  for (const heading of headingsOf(claude)) {
    assert.ok(!agentsHeadings.has(heading), `CLAUDE.md duplicates the AGENTS.md heading "${heading}"`);
  }
  for (const sentence of HARD_BOUNDARIES) {
    assert.ok(!claude.includes(sentence), `CLAUDE.md copies the AGENTS.md rule "${sentence}"`);
  }
});

test('AGENTS.md still carries the hard boundaries', () => {
  for (const sentence of HARD_BOUNDARIES) {
    assert.ok(agents.includes(sentence), `AGENTS.md lost the rule "${sentence}"`);
  }
});

test('every section cited as "§N" resolves to a numbered section of AGENTS.md', () => {
  const numbered = new Set(
    [...agents.matchAll(/^## (\d+)\. /gm)].map((match) => match[1]),
  );
  for (const [file, text] of [
    ['AGENTS.md', agents],
    ['CLAUDE.md', claude],
  ]) {
    for (const [, number] of text.matchAll(/§(\d+)/g)) {
      assert.ok(numbered.has(number), `${file} cites §${number}, which has no "## ${number}." section`);
    }
  }
});

test('AGENTS.md stays within the instruction budgets of the agents that read it', () => {
  // Codex stops loading at 32 KiB by default (project_doc_max_bytes, shared
  // with the global ~/.codex/AGENTS.md). DeepSeek Harness budgets 65,536 bytes
  // for AGENTS.md + CLAUDE.md together and omits files past it.
  const bytes = Buffer.byteLength(agents);
  assert.ok(bytes < 24 * 1024, `AGENTS.md is ${bytes} bytes; archive old authorization records into docs/fork/STATUS.md`);
});
