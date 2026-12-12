import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  NO_HIT_FILTER, answerSymbols, citedNumbers, codeEvidence, finishedLines, coverageLine, facetsOf, filterHits, groupHits, hitFromLine, kindFrom, kindIcon, languageFromPath, looksNatural, matchParts, meaningFrom, mergeHits, modelShortName, pushRecent, searchFrom, shortName, termsFrom, toggled,
} from './searchModel.ts';
import { checkAnswer } from './groundedAnswer.ts';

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

const MEANING_TEXT = [
  TEXT,
  'By meaning (Multilingual E5 small (int8), 120 of 400 symbols indexed, indexing):',
  '- crates/auth/src/lib.rs::verify_password — crates/auth/src/lib.rs:7-30 (Function) [meaning 0.84]',
  '- crates/core/src/lib.rs::parse_config — crates/core/src/lib.rs:10-42 (Function) [meaning 0.80]',
].join('\n');

test('without an active model the search is exactly the name search', () => {
  const plain = searchFrom(undefined, TEXT);
  // No meaning block in a plain answer, so nothing is added or reordered.
  assert.equal(meaningFrom(undefined, TEXT), null);
  const merged = mergeHits(plain.hits, [], 'where is the config parsed', []);
  assert.deepEqual(merged, plain.hits);
  assert.ok(merged.every((h) => h.found === undefined));
  // Meaning lines never read as name hits.
  assert.deepEqual(searchFrom(undefined, MEANING_TEXT).hits.map((h) => h.id), plain.hits.map((h) => h.id));
});

test('the meaning block is read from structured data or from the text', () => {
  const fromText = meaningFrom(undefined, MEANING_TEXT);
  assert.ok(fromText);
  assert.equal(fromText.available, true);
  assert.equal(fromText.modelName, 'Multilingual E5 small (int8)');
  assert.deepEqual([fromText.indexed, fromText.total, fromText.indexing], [120, 400, true]);
  assert.deepEqual(fromText.hits.map((h) => [h.name, h.score]), [['verify_password', 0.84], ['parse_config', 0.8]]);
  assert.equal(coverageLine(fromText), '120 of 400 symbols indexed (30%)');
  const structured = meaningFrom({ meaning: { available: true, model: 'multilingual-e5-small', modelName: 'E5', indexed: 4, total: 4, indexing: false, results: [{ node: { id: 'n1', name: 'verify', qualifiedName: 'a.rs::verify', kind: 'function', filePath: 'a.rs', startLine: 1, endLine: 2 }, score: 0.9 }] } }, '');
  assert.equal(structured?.hits[0]?.id, 'n1');
  assert.equal(coverageLine(structured!), '');
  const off = meaningFrom(undefined, 'Search: x\n(no matches)\nBy meaning: off (no search-by-meaning model is on)');
  assert.deepEqual([off?.available, off?.reason], [false, 'no search-by-meaning model is on']);
  assert.equal(meaningFrom({ meaning: { available: false, reason: 'off' } }, '')?.available, false);
});

test('plain words are told from names', () => {
  assert.equal(looksNatural('where is the password checked'), true);
  assert.equal(looksNatural('waar wordt het wachtwoord gecontroleerd'), true);
  assert.equal(looksNatural('parse_config'), false);
  assert.equal(looksNatural('Ax::search'), false);
  assert.equal(looksNatural('config'), false);
  assert.equal(looksNatural('foo.bar baz'), false);
});

test('name and meaning hits merge, marked with how they were found', () => {
  const words = searchFrom(undefined, TEXT).hits;
  const meaning = meaningFrom(undefined, MEANING_TEXT)!.hits;
  // A name query keeps the name order; meaning-only hits follow.
  const byName = mergeHits(words, meaning, 'parse');
  assert.deepEqual(byName.map((h) => [h.name, h.found]), [
    ['parse_config', 'both'], ['Parser.parse', 'name'], ['Strict', 'name'], ['verify_password', 'meaning'],
  ]);
  // Plain words: fused, so the hit found both ways leads and the best meaning hit climbs.
  const natural = mergeHits(words, meaning, 'where is the config parsed');
  assert.equal(natural[0]?.name, 'parse_config');
  assert.equal(natural[1]?.name, 'verify_password');
  // Term hits come last and never twice.
  const term = { ...words[1]!, id: 't', qualifiedName: 'x.rs::check', name: 'check', file: 'x.rs' };
  const withTerms = mergeHits(words, [], 'q w', [words[0]!, term]);
  assert.deepEqual(withTerms.map((h) => h.found), ['name', 'name', 'name', 'term']);
});

test('the answer reads numbered symbols and cites them back', () => {
  const words = searchFrom(undefined, TEXT).hits;
  assert.deepEqual(answerSymbols(words, 2), [
    { kind: 'function', name: 'parse_config', file: 'crates/core/src/lib.rs:10', signature: '' },
    { kind: 'method', name: 'Parser.parse', file: 'web/src/api.ts:5', signature: '' },
  ]);
  assert.deepEqual(citedNumbers('- Parses it [2][1].\n- Again [2] and [0], [12]'), [2, 1, 12]);
  assert.deepEqual(termsFrom({ terms: ['password', 'ab', 'verify_password', 7] }), ['password', 'verify_password']);
  assert.deepEqual(termsFrom({}), []);
  assert.equal(modelShortName('Qwen2.5 1.5B Instruct (Q4_K_M)'), 'Qwen2.5 1.5B Instruct');
  assert.equal(modelShortName(null), 'the model');
});

test('the search answer names only the hits (rule model-answers-grounded)', () => {
  const symbols = [
    { kind: 'function', name: 'record_payment', file: 'src/ledger.rs:6', signature: 'pub fn record_payment(ledger: &mut Ledger, cents: Cents)' },
    { kind: 'method', name: 'charge', file: 'src/invoice.rs:11', signature: '' },
  ];
  const evidence = codeEvidence(symbols);
  // The same lines as ax-neural's code::evidence_context.
  assert.equal(evidence, '[1] function record_payment (src/ledger.rs:6): pub fn record_payment(ledger: &mut Ledger, cents: Cents)\n[2] method charge (src/invoice.rs:11)\n');
  const invented = '- `record_payment` in src/ledger.rs writes it [1]\n- `write_row` in src/db.rs stores it [2]\n- charge calls it [2]';
  const checked = checkAnswer(invented, evidence, 'where is a payment written', 'en');
  assert.equal(checked.text, '- `record_payment` in src/ledger.rs writes it [1]\n- charge calls it [2]');
  assert.equal(checked.dropped, 1);
  // No hits: nothing found.
  assert.equal(codeEvidence([]), '(nothing found)\n');
  assert.equal(checkAnswer('- `save` does it [1]', codeEvidence([]), 'waar wordt het opgeslagen', 'nl').text, 'Ik vond niets over “waar wordt het opgeslagen”.');
  // A half-written line is held back until it ends.
  assert.equal(finishedLines('- one [1]\n- `reco', false), '- one [1]');
  assert.equal(finishedLines('- one', false), '');
  assert.equal(finishedLines('- one', true), '- one');
});
