import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  NO_HIT_FILTER, facetsOf, filterHits, groupHits, hitFromLine, kindFrom, kindIcon, languageFromPath, matchParts, pushRecent, searchFrom, shortName, toggled,
} from './searchModel.ts';

const TEXT = [
  'Search: parse (3)',
  '- crates/core/src/lib.rs::parse_config — crates/core/src/lib.rs:10-42 (Function) [score 10.00]',
  '- web/src/api.ts::Parser.parse — web/src/api.ts:5-9 (Method) [score 4.50]',
  '- crates/core/src/kinds.rs::ParseMode::Strict — crates/core/src/kinds.rs:3-3 (EnumMember) [score 1.25]',
  'some footer line',
].join('\n');

test('the text answer is read line by line', () => {
  const { hits, structured } = searchFrom(undefined, TEXT);
  assert.equal(structured, false);
  assert.equal(hits.length, 3);
  assert.deepEqual(hits[0], {
    id: 'crates/core/src/lib.rs::parse_config', name: 'parse_config', qualifiedName: 'crates/core/src/lib.rs::parse_config',
    kind: 'function', language: 'rust', file: 'crates/core/src/lib.rs', startLine: 10, endLine: 42, score: 10, snippet: '',
  });
  assert.equal(hits[1]?.name, 'Parser.parse');
  assert.equal(hits[1]?.language, 'typescript');
  assert.equal(hits[2]?.kind, 'enum_member');
  assert.equal(hits[2]?.name, 'Strict');
  assert.deepEqual(searchFrom(null, 'Search: nothing\n(no matches)').hits, []);
});

test('structured results win over the text, with a snippet when there is one', () => {
  const answer = searchFrom({
    results: [
      { node: { id: 'n1', name: 'run', qualifiedName: 'a.rs::run', kind: 'function', language: 'rust', filePath: 'a.rs', startLine: 1, endLine: 4, signature: 'pub fn run()' }, score: 3 },
      { node: { id: 'n2', name: 'Go', qualifiedName: 'b.go::Go', kind: 'struct', language: 'go', filePath: 'b.go', startLine: 2, endLine: 9 }, score: 1, highlights: ['type <b>Go</b>'] },
      { node: { kind: 'function' } },
      'junk',
    ],
  }, TEXT);
  assert.equal(answer.structured, true);
  assert.equal(answer.hits.length, 2);
  assert.equal(answer.hits[0]?.snippet, 'pub fn run()');
  assert.equal(answer.hits[1]?.snippet, 'type <b>Go</b>');
  assert.equal(answer.hits[1]?.id, 'n2');
});

test('kinds, languages and names read the same from every source', () => {
  assert.equal(kindFrom('TypeAlias'), 'type_alias');
  assert.equal(kindFrom('enum_member'), 'enum_member');
  assert.equal(kindFrom(undefined), 'symbol');
  assert.equal(kindIcon('struct'), 'symbol-structure');
  assert.equal(kindIcon('weird'), 'symbol-misc');
  assert.equal(languageFromPath('x/y/Main.TSX'), 'tsx');
  assert.equal(languageFromPath('Makefile'), 'unknown');
  assert.equal(shortName('a/b.rs::Outer::inner'), 'inner');
  assert.equal(shortName('plain'), 'plain');
  assert.equal(hitFromLine('- broken line'), null);
});

test('facets, filters and groups', () => {
  const { hits } = searchFrom(undefined, TEXT);
  const facets = facetsOf(hits);
  assert.deepEqual(facets.languages, [{ value: 'rust', count: 2 }, { value: 'typescript', count: 1 }]);
  assert.equal(facets.kinds.length, 3);
  assert.equal(facets.files, 3);
  assert.equal(filterHits(hits, NO_HIT_FILTER).length, 3);
  assert.deepEqual(filterHits(hits, { kinds: ['method', 'function'], languages: ['rust'] }).map((h) => h.name), ['parse_config']);
  assert.deepEqual(toggled(['a'], 'b'), ['a', 'b']);
  assert.deepEqual(toggled(['a', 'b'], 'a'), ['b']);
  assert.deepEqual(groupHits(hits, 'none').map((g) => g.hits.length), [3]);
  assert.deepEqual(groupHits(hits, 'kind').map((g) => g.label), ['function', 'method', 'enum member']);
  assert.deepEqual(groupHits([], 'none'), []);
});

test('recent searches and match highlighting', () => {
  assert.deepEqual(pushRecent(['b', 'A'], 'a'), ['a', 'b']);
  assert.deepEqual(pushRecent(['x'], '   '), ['x']);
  assert.deepEqual(pushRecent(['1', '2', '3'], '4', 3), ['4', '1', '2']);
  assert.deepEqual(matchParts('parseParse', 'parse'), [{ text: 'parse', match: true }, { text: 'Parse', match: true }]);
  assert.deepEqual(matchParts('load_config', 'conf'), [{ text: 'load_', match: false }, { text: 'conf', match: true }, { text: 'ig', match: false }]);
  assert.deepEqual(matchParts('abc', ''), [{ text: 'abc', match: false }]);
});
