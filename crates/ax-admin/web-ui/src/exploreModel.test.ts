import assert from 'node:assert/strict';
import { test } from 'node:test';
import { exploreFrom, parseExploreText, plainQuestion, rememberQuestion, shortName, splitCacheFooter, suggestionsFrom } from './exploreModel.ts';

const TEXT = [
  '# Explore: how is config loaded',
  '',
  '## Summary',
  'Found 2 entry points.',
  '',
  '## Blast radius',
  '3 files, 7 symbols.',
  '',
  '## Entry 1: ax_core::config::load (Function) — crates/ax-core/src/config.rs:10-14 [score: 0.912]',
  'Signature: pub fn load(path: &Path) -> Config',
  '',
  '### Callers (2)',
  '- ax_cli::main @ crates/ax-cli/src/main.rs:5-40 (Function) [calls · extracted]',
  '- ax_mcp::serve @ crates/ax-mcp/src/server.rs:9-30 (Method)',
  '',
  '### Callees (0)',
  '(none)',
  '',
  '### Source',
  '10\tpub fn load(path: &Path) -> Config {',
  '11\t    let raw = read(path);',
  '12\t',
  '13\t    parse(&raw)',
  '...(truncated to 4 lines; call ax_node on this symbol for the full body, not Read)',
  '',
  '---',
  '',
  '## Entry 2: Config.parse (Method) — web/src/a:b.ts:3-4 [score: 0.5]',
  '',
  '### Callers (0)',
  '(none)',
  '',
  '### Callees (0)',
  '(none)',
  '',
  '### Source',
  '(source unavailable: web/src/a:b.ts)',
  '',
  '---',
  '',
].join('\n');

test('the explore text becomes entries with neighbours and numbered source', () => {
  const a = exploreFrom({ query: 'how is config loaded', summary: 'Found 2 entry points.', blastRadius: '3 files', entries: [] }, TEXT);
  assert.equal(a.truncated, false);
  assert.equal(a.entries.length, 2);
  const [first, second] = a.entries;
  assert.ok(first && second);
  assert.equal(first.name, 'ax_core::config::load');
  assert.equal(first.kind, 'Function');
  assert.equal(first.file, 'crates/ax-core/src/config.rs');
  assert.equal(first.startLine, 10);
  assert.equal(first.score, 0.912);
  assert.equal(first.signature, 'pub fn load(path: &Path) -> Config');
  assert.equal(first.callersTotal, 2);
  assert.deepEqual(first.callers.map((c) => [c.name, c.edge, c.confidence]), [['ax_cli::main', 'calls', 'extracted'], ['ax_mcp::serve', '', '']]);
  assert.deepEqual(first.source.map((l) => l.n), [10, 11, 12, 13]);
  assert.equal(first.source[2]?.text, '');
  assert.equal(first.sourceCut, true);
  assert.equal(first.partial, false);
  assert.equal(second.file, 'web/src/a:b.ts', 'a colon in the path stays in the path');
  assert.equal(second.source.length, 0);
  assert.match(second.sourceNote, /unavailable/);
  assert.equal(a.prose, '');
});

test('summary and blast radius come from the text when structured content is missing', () => {
  const a = exploreFrom(null, TEXT);
  assert.equal(a.query, 'how is config loaded');
  assert.equal(a.summary, 'Found 2 entry points.');
  assert.equal(a.blastRadius, '3 files, 7 symbols.');
});

test('a cut answer keeps its head, marks the last entry partial and fills in from the index', () => {
  const head = TEXT.slice(0, TEXT.indexOf('11\t'));
  const text = `${head}\n[ax context cache] tool=ax_explore id=cc_0123456789abcdef original_tokens=9000 shown_lines=20/80\nThis graph answer is cut.`;
  const a = exploreFrom({ contextCacheId: 'cc_0123456789abcdef', entries: [{ name: 'ax_core::config::load', file: 'x', startLine: 10, endLine: 14, score: 0.9 }, { name: 'Config.parse', file: 'web/src/a:b.ts', startLine: 3, endLine: 4, score: 0.5 }] }, text);
  assert.equal(a.truncated, true);
  assert.equal(a.cacheId, 'cc_0123456789abcdef');
  assert.equal(a.entries.length, 2);
  assert.equal(a.entries[0]?.partial, true);
  assert.deepEqual(a.entries[0]?.source.map((l) => l.n), [10]);
  assert.equal(a.entries[1]?.name, 'Config.parse');
  assert.equal(a.entries[1]?.source.length, 0);
});

test('a bare stub and a synthesised answer fall back to text and the index', () => {
  const stub = splitCacheFooter('[ax context cache] tool=ax_explore id=cc_abcdef0123456789\nsummary: x');
  assert.equal(stub.body, '');
  assert.equal(stub.cacheId, 'cc_abcdef0123456789');
  const a = exploreFrom({ entries: [{ name: 'run', file: 'a.rs', startLine: 1, endLine: 2, score: 1 }] }, 'Config is read by `load` at start.');
  assert.equal(a.prose, 'Config is read by `load` at start.');
  assert.equal(a.entries[0]?.name, 'run');
  assert.equal(parseExploreText('nothing here').length, 0);
});

test('full structured entries are read as well', () => {
  const a = exploreFrom({ entries: [{ node: { qualifiedName: 'a::b', kind: 'method', filePath: 'a.rs', startLine: 4, endLine: 6, signature: 'fn b()' }, score: 0.4, source: '4\tfn b() {\n5\t}', callers: [{ qualifiedName: 'a::c', filePath: 'a.rs', startLine: 9, kind: 'function', edgeKind: 'calls' }], callees: [] }] }, '');
  assert.equal(a.entries[0]?.signature, 'fn b()');
  assert.deepEqual(a.entries[0]?.source.map((l) => l.n), [4, 5]);
  assert.equal(a.entries[0]?.callers[0]?.edge, 'calls');
});

test('history, suggestions and names', () => {
  assert.deepEqual(rememberQuestion(['b', 'A'], ' a '), ['a', 'b']);
  assert.equal(rememberQuestion([], '  ').length, 0);
  assert.equal(rememberQuestion(Array.from({ length: 20 }, (_, i) => `q${i}`), 'new', 5).length, 5);
  const s = suggestionsFrom(['What is `x`?', 'How is the configuration loaded?'], ['what is `x`?'], 3);
  assert.deepEqual(s, ['How is the configuration loaded?', 'Where are errors handled?', 'What happens at startup?']);
  assert.equal(plainQuestion('Why does `a` use `b`?'), 'Why does a use b?');
  assert.equal(shortName('ax_core::config::load'), 'load');
  assert.equal(shortName('Config.parse'), 'parse');
  assert.equal(shortName('plain'), 'plain');
});
