// The Summary card's instructions are the same words in the Apple apps (apple/Shared/SummaryWriter.swift)
// and in the other apps (core/src/llm/prompt.rs, SUMMARY_INSTRUCTIONS), and the same prompt version
// (part of the key a summary is kept under). Reads the two files; needs no compiler.
// Run: node --test apple/summary-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const ROOT = path.join(__dirname, '..', '..');
const swift = fs.readFileSync(path.join(ROOT, 'apple', 'Shared', 'SummaryWriter.swift'), 'utf8');
const rust = fs.readFileSync(path.join(ROOT, 'core', 'src', 'llm', 'prompt.rs'), 'utf8');

function swiftInstructions() {
  const m = swift.match(/static let instructions = """\n([\s\S]*?)\n\s*"""/);
  assert.ok(m, 'SummaryWriter.instructions not found');
  // a line ending in a backslash goes on without a line break; the indentation is the closing """'s
  return m[1].split('\n').map((l) => l.replace(/^ {8}/, '')).join('\n').replace(/\\\n/g, '');
}

function rustConst(name) {
  const m = rust.match(new RegExp(`pub const ${name}: &str = "((?:[^"\\\\]|\\\\[\\s\\S])*)";`));
  assert.ok(m, `${name} not found in prompt.rs`);
  // a backslash at the end of a line skips the line break and the next line's leading spaces
  return m[1].replace(/\\\n\s*/g, '').replace(/\\"/g, '"');
}

test('summary: the Apple apps and the other apps give the model the same instructions', () => {
  assert.equal(swiftInstructions(), rustConst('SUMMARY_INSTRUCTIONS'));
  assert.ok(swiftInstructions().endsWith(rustConst('SUMMARY_CAREFUL')));
});

test('summary: the same prompt version in the key', () => {
  const s = swift.match(/static let version = (\d+)/);
  const r = rust.match(/pub const SUMMARY_VERSION: u32 = (\d+);/);
  assert.ok(s && r);
  assert.equal(s[1], r[1]);
  assert.match(swift, /"summary-v\\\(version\)\\n" \+ source\(full\)/);
  assert.match(rust, /format!\("summary-v\{SUMMARY_VERSION\}\\n\{\}", summary_source\(source\)\)/);
});
