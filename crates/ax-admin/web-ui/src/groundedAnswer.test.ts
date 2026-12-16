import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkAnswer, factsOf } from './groundedAnswer.ts';

const EVIDENCE = 'Topic: geheugenopslag\n[1] 2026-12-11 turn: Store turns in the vault -> crates/ax-memory/src/turns.rs\n[2] 2026-12-10 commit: Vault: keep engrams (#42) abc1234\n';

test('empty evidence: nothing found, never a made-up answer', () => {
  const c = checkAnswer('Gisteren is er 10.5 uur gewerkt.', '(nothing found)', 'hoeveel tijd gisteren?', 'nl');
  assert.equal(c.empty, true);
  assert.equal(c.text, 'Ik vond niets over “hoeveel tijd gisteren?”.');
});

test('an invented item is dropped (Gary: welke bestanden zijn vandaag aangepast)', () => {
  const answer = 'Dit is gedaan:\n- Turns opgeslagen in de vault [1]\n- PHP code in src/legacy.php aangepast [2]\n- documentatie\n- Engrams bewaard (#42) [2]\n- Er is 10.5 uur gewerkt [1]';
  const c = checkAnswer(answer, EVIDENCE, 'welke bestanden zijn vandaag aangepast', 'nl');
  assert.equal(c.text, 'Dit is gedaan:\n- Turns opgeslagen in de vault [1]\n- Engrams bewaard (#42) [2]');
  assert.equal(c.dropped, 3);
  assert.equal(checkAnswer('- iets [9]', EVIDENCE, 'q', 'en').text, 'Nothing found for “q”.');
});

test('facts: paths, code names, hashes, numbers, dates', () => {
  assert.deepEqual(factsOf('Fixed crates/a/b.rs and record_payment in abc1234 on 2026-12-11, 3 files, parseHistory, ax::core.'),
    ['crates/a/b.rs', 'record_payment', 'abc1234', '2026-12-11', '3', 'parsehistory', 'ax::core']);
  assert.deepEqual(factsOf('Stored the turns in the vault'), []);
});
