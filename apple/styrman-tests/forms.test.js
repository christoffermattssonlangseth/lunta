// The Styrman forms Set Up with Styrman… writes (apple/Mac/StyrmanTemplate.swift), read out of the Swift file and
// checked the way Styrman's daemon checks a form (crates/styrd/src/forms_config.rs in the Styrman repo): strict TOML
// with no unknown keys, valid names, fields of a known kind with valid defaults, every {{placeholder}} a declared
// field. Also the first line's "# lunta-forms vN" against formsVersion, and Claude's settings file as JSON.
// Run: node --test apple/styrman-tests/
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');

const SWIFT = fs.readFileSync(path.join(__dirname, '..', 'Mac', 'StyrmanTemplate.swift'), 'utf8');

function forms() {
  const out = [];
  const re = /Form\(slug: "([^"]+)", toml: #"""\n([\s\S]*?)\n"""#\)/g;
  for (let m; (m = re.exec(SWIFT));) out.push({ slug: m[1], toml: m[2] + '\n' });
  return out;
}

function rawString(name) {
  const m = SWIFT.match(new RegExp(`static let ${name} = #"""\\n([\\s\\S]*?)\\n"""#`));
  assert.ok(m, `${name} not found in StyrmanTemplate.swift`);
  return m[1];
}

// A strict parser for the TOML the forms use: comments, key = value (basic strings, """multi-line""" strings,
// integers, floats, booleans, one-line arrays of those) and [[fields]] tables. Anything else is an error.
function parseToml(src) {
  const root = {};
  let table = root;
  let i = 0;
  const err = (msg) => { throw new Error(`${msg} at line ${src.slice(0, i).split('\n').length}`); };
  const ws = () => { while (src[i] === ' ' || src[i] === '\t') i++; };
  const comment = () => { ws(); if (src[i] === '#') while (i < src.length && src[i] !== '\n') i++; };
  const eol = () => { comment(); if (i < src.length && src[i] !== '\n') err('expected end of line'); i++; };
  const escapes = { n: '\n', t: '\t', '"': '"', '\\': '\\', r: '\r' };
  function str() {
    if (src.startsWith('"""', i)) {
      i += 3;
      if (src[i] === '\n') i++;
      const end = src.indexOf('"""', i);
      if (end < 0) err('unclosed """');
      const s = src.slice(i, end);
      if (s.includes('\\')) err('backslash in a multi-line string');
      i = end + 3;
      return s;
    }
    i++;
    let s = '';
    while (src[i] !== '"') {
      if (i >= src.length || src[i] === '\n') err('unclosed string');
      if (src[i] === '\\') { const e = escapes[src[i + 1]]; if (e === undefined) err('bad escape'); s += e; i += 2; } else s += src[i++];
    }
    i++;
    return s;
  }
  function value() {
    ws();
    if (src[i] === '"') return str();
    if (src[i] === '[') {
      i++;
      const arr = [];
      for (;;) {
        ws();
        if (src[i] === ']') { i++; return arr; }
        arr.push(value());
        ws();
        if (src[i] === ',') i++; else if (src[i] !== ']') err('expected , or ]');
      }
    }
    const m = /^(true|false|[+-]?\d+(\.\d+)?)/.exec(src.slice(i));
    if (!m) err('unknown value');
    i += m[0].length;
    return m[1] === 'true' ? true : m[1] === 'false' ? false : Number(m[1]);
  }
  while (i < src.length) {
    comment();
    if (src[i] === '\n') { i++; continue; }
    if (i >= src.length) break;
    if (src.startsWith('[[fields]]', i)) {
      i += '[[fields]]'.length;
      (root.fields ??= []).push((table = {}));
      eol();
      continue;
    }
    if (src[i] === '[') err('unexpected table');
    const k = /^[A-Za-z0-9_-]+/.exec(src.slice(i));
    if (!k) err('expected a key');
    i += k[0].length;
    ws();
    if (src[i] !== '=') err('expected =');
    i++;
    if (Object.hasOwn(table, k[0])) err(`duplicate key ${k[0]}`);
    table[k[0]] = value();
    eol();
  }
  return root;
}

const TOP = { title: 'string', description: 'string', agent: 'string', size: 'string', worktree: 'boolean',
  allow_edit: 'boolean', instructions: 'string', fields: 'object' };
const FIELD = { name: 'string', label: 'string', kind: 'string', required: 'boolean', default: null,
  roots: 'object', choices: 'object', min: 'number', max: 'number' };
const validName = (s) => /^[A-Za-z0-9_-]{1,40}$/.test(s);

function placeholders(text) {
  const names = [];
  let rest = text;
  for (let at; (at = rest.indexOf('{{')) >= 0;) {
    assert.ok(!rest.slice(0, at).includes('}}'), 'unmatched }}');
    const end = rest.indexOf('}}', at);
    assert.ok(end >= 0, 'unclosed placeholder');
    const name = rest.slice(at + 2, end).trim();
    assert.ok(validName(name), `invalid placeholder ${name}`);
    names.push(name);
    rest = rest.slice(end + 2);
  }
  assert.ok(!rest.includes('}}'), 'unmatched }}');
  return names;
}

test('the template has the six forms, each once', () => {
  assert.deepEqual(forms().map((f) => f.slug).sort(),
    ['check-references', 'find-missing', 'highlights-summary', 'journal-club', 'reading-list', 'review-draft']);
});

const version = Number(/static let formsVersion = (\d+)/.exec(SWIFT)[1]);

for (const { slug, toml } of forms()) {
  test(`form ${slug} is a valid Styrman form`, () => {
    assert.ok(validName(slug));
    assert.ok(Buffer.byteLength(toml) <= 32 * 1024);
    assert.match(toml.split('\n')[0], new RegExp(`^# lunta-forms v${version}( |$)`), 'first line names formsVersion');
    const f = parseToml(toml);
    for (const [k, v] of Object.entries(f)) {
      assert.ok(k in TOP, `unknown key ${k}`);
      assert.equal(typeof v, TOP[k], `${k} type`);
    }
    assert.ok(f.title.trim() && f.title.length <= 100);
    assert.ok((f.description ?? '').length <= 500);
    assert.equal(f.agent, 'claude');
    assert.ok(['small', 'medium', 'large', 'auto'].includes(f.size));
    assert.equal(f.worktree, false);
    assert.equal(f.allow_edit, true);
    assert.ok(f.instructions.trim() && f.instructions.length <= 32000);
    assert.ok(!/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/.test(f.instructions), 'control characters');
    const fields = f.fields ?? [];
    assert.ok(fields.length <= 24);
    const names = new Set();
    for (const x of fields) {
      for (const [k, v] of Object.entries(x)) {
        assert.ok(k in FIELD, `unknown field key ${k}`);
        if (FIELD[k]) assert.equal(typeof v, FIELD[k], `${x.name}.${k} type`);
      }
      assert.ok(validName(x.name), `field name ${x.name}`);
      assert.ok(!names.has(x.name), `duplicate field ${x.name}`);
      names.add(x.name);
      assert.ok(x.label?.trim() && x.label.length <= 100, `${x.name} label`);
      assert.ok(['text', 'number', 'choice', 'boolean', 'folder'].includes(x.kind), `${x.name} kind`);
      assert.ok(x.kind === 'choice' || !x.choices, 'choices only on a choice');
      assert.ok(x.kind === 'number' || (x.min === undefined && x.max === undefined), 'min/max only on a number');
      assert.ok(x.kind === 'folder' || !x.roots, 'roots only on a folder');
      if (x.kind === 'choice') {
        assert.ok(x.choices.length && x.choices.every((c) => typeof c === 'string' && c.trim()));
        assert.equal(new Set(x.choices).size, x.choices.length);
      }
      if (x.min !== undefined && x.max !== undefined) assert.ok(x.min <= x.max);
      if (x.default !== undefined) {
        assert.equal(x.required, false, `${x.name}: a default only makes sense on an optional field`);
        if (x.kind === 'number') {
          assert.equal(typeof x.default, 'number');
          assert.ok((x.min ?? -Infinity) <= x.default && x.default <= (x.max ?? Infinity), `${x.name} default in range`);
        }
        if (x.kind === 'choice') assert.ok(x.choices.includes(x.default));
        if (x.kind === 'text') assert.ok(String(x.default).trim());
      }
    }
    const used = placeholders(f.instructions);
    for (const n of used) assert.ok(names.has(n), `{{${n}}} has no field`);
    for (const n of names) assert.ok(used.includes(n), `field ${n} isn't used in the instructions`);
  });
}

test('the parser rejects what Styrman would', () => {
  assert.throws(() => parseToml('title = "a"\ntitle = "b"\n'));
  assert.throws(() => parseToml('[runners]\n'));
  assert.throws(() => parseToml('title = "a\n'));
});

test("Claude's settings allow Lunta's tools, writing only in drafts/, and deny running commands", () => {
  const s = JSON.parse(rawString('claudeSettings'));
  assert.deepEqual(s.enabledMcpjsonServers, ['lunta']);
  assert.ok(s.permissions.allow.includes('mcp__lunta__*'));
  for (const t of ['Bash', 'NotebookEdit', 'WebFetch']) assert.ok(s.permissions.deny.includes(t), t);
  // files only in drafts/ without asking (anything else asks on the phone); no blanket Edit or Write
  const edits = s.permissions.allow.filter((r) => /^(Edit|Write)\b/.test(r));
  assert.deepEqual(edits, ['Edit(/drafts/**)']);
});

test('the agent guide names only tools lunta-mcp has', () => {
  const mcp = fs.readFileSync(path.join(__dirname, '..', '..', 'core', 'src', 'bin', 'lunta-mcp.rs'), 'utf8');
  const tools = new Set([...mcp.matchAll(/^\s*t\("([a-z_]+)",/gm)].map((m) => m[1]));
  assert.ok(tools.size > 10);
  const text = rawString('agentGuide') + forms().map((f) => f.toml).join('\n');
  const named = new Set([...text.matchAll(/\b([a-z]+(?:_[a-z]+)+)\b/g)].map((m) => m[1]));
  const notTools = new Set(['open_in_app', 'highlight_id', 'keep_existing', 'fetch_pdf', 'allow_edit', 'how_many', 'paper_id', 'max_chars']);
  for (const n of named) if (!notTools.has(n)) assert.ok(tools.has(n), `${n} isn't a lunta-mcp tool`);
});
