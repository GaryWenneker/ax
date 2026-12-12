import assert from 'node:assert/strict';
import { test } from 'node:test';
import { checkAnswer } from './groundedAnswer.ts';
import { chipText, classify, factsText, gatherFacts, INTENTS, isContentless, isHistoryQuestion, planCalls, withPrevious, symbolsIn, whatAxCanAnswer, type IntentId, type ToolResult } from './askAx.ts';

const NOW = Date.parse('2026-12-12T10:00:00');

const CASES: [IntentId, string, string][] = [
  ['activity', 'wat heb ik gisteren gedaan?', 'What did we work on last week?'],
  ['files', 'welke bestanden zijn vandaag aangepast', 'Which files changed this week?'],
  ['time', 'hoeveel tijd heb ik gisteren besteed?', 'How much time did I spend today?'],
  ['commit', 'wat zat er in commit 5cfaca1?', 'What did PR #42 change?'],
  ['session', 'welke sessies liepen er met codex?', 'Which sessions are open?'],
  ['memory', 'wat hebben we besloten over de opslag?', 'What did we decide about storage?'],
  ['notes', 'wat staat er in het projectgeheugen?', 'What do the project notes say about releases?'],
  ['code', 'wie roept record_payment aan?', 'Where is the ledger total computed and how does it work?'],
  ['rules', 'welke regels gelden voor de admin?', 'Which rules apply here?'],
  ['calls', 'welke tool calls zijn vandaag mislukt?', 'How many tokens did ax save this month?'],
  ['status', 'is de index bijgewerkt?', 'Which models are active?'],
  ['specs', 'welke specs zijn goedgekeurd?', 'Which plans are open?'],
];

for (const [intent, nl, en] of CASES) {
  test(`intent ${intent}: Dutch and English`, () => {
    assert.ok(classify(nl, NOW).includes(intent), `${nl} -> ${classify(nl, NOW)}`);
    assert.ok(classify(en, NOW).includes(intent), `${en} -> ${classify(en, NOW)}`);
    const calls = planCalls([intent], nl, NOW);
    assert.ok(calls.length > 0 && calls.every((c) => c.tool.startsWith('ax_')));
  });
}

test('several intents combine; a bare period is activity; nonsense gets no intent', () => {
  assert.deepEqual(classify('welke bestanden zijn gisteren aangepast en hoeveel tijd kostte dat?', NOW), ['files', 'time']);
  assert.deepEqual(classify('gisteren?', NOW), ['activity']);
  assert.deepEqual(classify('wat is de hoofdstad van Frankrijk?', NOW), []);
  assert.deepEqual(classify('defaced facade', NOW), []);
  const help = whatAxCanAnswer('nl');
  assert.equal(help.examples.length, INTENTS.length);
});

test('tools get the right arguments', () => {
  const [hist] = planCalls(['files'], 'welke bestanden zijn gisteren aangepast', NOW);
  assert.deepEqual(hist!.args, { limit: 200, format: 'json', since: '2026-12-11', until: '2026-12-11' });
  assert.deepEqual(planCalls(['commit'], 'wat zat er in commit 5cfaca1?', NOW)[0]!.args, { id: '5cfaca1', diffChars: 4000 });
  assert.equal(planCalls(['commit'], 'What did PR #42 change?', NOW)[0]!.args.query, '#42');
  const code = planCalls(['code'], 'wie roept record_payment aan?', NOW);
  assert.deepEqual(code.map((c) => [c.tool, c.args.symbol ?? c.args.query]), [['ax_callers', 'record_payment'], ['ax_explore', 'wie roept record_payment aan?']]);
  assert.equal(planCalls(['code'], 'what breaks if I change `Ledger::total`?', NOW)[0]!.tool, 'ax_impact');
  assert.deepEqual(symbolsIn('fix `Cents` in record_payment and parseHistory, ax::core'), ['Cents', 'record_payment', 'parseHistory', 'ax::core']);
  assert.equal(planCalls(['calls'], 'how many tokens saved', NOW).map((c) => c.tool).join(), 'ax_logs,ax_tool_economics');
});

const result = (label: string, intent: IntentId, text: string, structured: unknown = null): ToolResult => ({ call: { intent, tool: 'ax_x', args: {}, label, unit: 'items' }, text, structured, error: null });

// One per intent family: the model invents an item, the check drops it.
const FAMILIES: [string, ToolResult, string, string][] = [
  ['history', result('History', 'activity', '2026-12-11 chat "Fix the vault": Stored turns in the vault\n2026-12-11 commit abc1234 Vault: keep engrams'), '- Stored turns in the vault [1]', '- Rewrote payments.php [1]'],
  ['memory', result('Memories', 'memory', 'Decision: amounts are integer cents'), '- Amounts are integer cents [1]', '- Amounts are stored as float64 since 2024-03-01 [1]'],
  ['code', result('Callers', 'code', 'record_payment <- correct (src/ledger.rs:14)'), '- correct calls record_payment [1]', '- refund_payment calls record_payment [1]'],
  ['calls', result('Call log', 'calls', '12 calls today, 2 failed: ax_explore'), '- 2 calls failed [1]', '- 7 calls failed [1]'],
  ['status', result('Status', 'status', 'Index: 4210 symbols, fresh'), '- The index has 4210 symbols [1]', '- The index has 9000 symbols [1]'],
  ['rules', result('Rules', 'rules', 'admin-ui-blades (CRITICAL): edit in a blade'), '- admin-ui-blades says to edit in a blade [1]', '- no-emoji-rule forbids emoji [1]'],
];

for (const [family, res, good, invented] of FAMILIES) {
  test(`${family}: an invented item is dropped`, () => {
    const { facts, sources } = gatherFacts([res]);
    const checked = checkAnswer(`${good}\n${invented}`, factsText(facts), 'q', 'en');
    assert.equal(checked.text, good);
    assert.equal(checked.dropped, 1);
    assert.ok(chipText(sources[0]!).startsWith(`${res.call.label} · `));
  });
}

test('facts: numbered across sources, counted per source, no evidence -> nothing found', () => {
  const { facts, sources } = gatherFacts([
    result('History', 'activity', 'a one\n\nb two', { days: [1, 2, 3] }),
    result('History', 'files', 'b two\nc three'),
    { ...result('Rules', 'rules', ''), error: 'refused' },
  ]);
  assert.deepEqual(facts.map((f) => [f.n, f.text]), [[1, 'a one'], [2, 'b two'], [3, 'c three']]);
  assert.deepEqual(sources.map(chipText), ['History · 3 facts', 'Rules · not available']);
  assert.equal(checkAnswer('- something [1]', '', 'wat is X', 'nl').text, 'Ik vond niets over “wat is X”.');
});

test('History hands code, rules, calls, status, specs and notes questions to Ask ax', async () => {
  const { isAskAxQuestion } = await import('./askAx.ts');
  assert.equal(isAskAxQuestion('wie roept record_payment aan?', NOW), true);
  assert.equal(isAskAxQuestion('Which rules apply here?', NOW), true);
  assert.equal(isAskAxQuestion('wat heb ik gisteren gedaan?', NOW), false);
  assert.equal(isAskAxQuestion('ledger', NOW), false);
});

test('facts leave out headings, notices, JSON and source listings; rules read from their fields', async () => {
  const { factLines, structuredFacts } = await import('./askAx.ts');
  assert.deepEqual(factLines('# Explore: q\n## Summary\nFound 1 entry point\n### Callers (1)\n- src/ledger.rs::correct\n### Source\n6 pub fn record_payment(\n7 let x\n## Blast radius\n1 caller\n[ax] token budget: big\n{"a":1}'),
    ['Found 1 entry point', 'src/ledger.rs::correct', '1 caller']);
  assert.deepEqual(structuredFacts('ax_rules', { rules: [{ id: 'admin-blades', level: 'CRITICAL', description: 'Edit in a blade' }, { id: 'pr-lang', body: '# Pull request language\nmore' }] }),
    ['admin-blades (CRITICAL): Edit in a blade', 'pr-lang: Pull request language']);
  assert.equal(structuredFacts('ax_status', {}), null);
});

test('Code Search hands history questions to history, never to symbol matches', () => {
  // Gary, 2026-12-12: this got six unrelated symbols and "Ik vond niets".
  assert.equal(isHistoryQuestion('welke bestanden zijn als laatste aangepast?', NOW), true);
  assert.equal(isHistoryQuestion('wat gebeurde er vandaag?', NOW), true);
  assert.equal(isHistoryQuestion('wat heb ik gisteren gedaan?', NOW), true);
  assert.equal(isHistoryQuestion('Which files changed this week?', NOW), true);
  assert.equal(isHistoryQuestion('wie roept record_payment aan?', NOW), false);
  assert.equal(isHistoryQuestion('parse_config', NOW), false);
  assert.equal(isHistoryQuestion('where is the ledger total computed?', NOW), false);
});

test('"als laatste" and "recently" look back a week, not only today', () => {
  const [call] = planCalls(['files'], 'welke bestanden zijn als laatste aangepast?', NOW);
  assert.deepEqual(call?.args, { limit: 200, format: 'json', since: '2026-12-05', until: '2026-12-12' });
  const [today] = planCalls(['files'], 'welke bestanden zijn aangepast?', NOW);
  assert.deepEqual(today?.args, { limit: 200, format: 'json', since: '2026-12-12', until: '2026-12-12' });
});

test('a follow-up without a topic carries the previous question and its intent', () => {
  // Gary, 2026-12-12: "heel erg leuk, maar ik bedoel natuurlijk hoe laat." was searched word by word.
  assert.equal(isContentless('heel erg leuk, maar ik bedoel natuurlijk hoe laat.'), true);
  assert.equal(isContentless('geef mij informatie over de focus lap'), false);
  const asked = withPrevious('heel erg leuk, maar ik bedoel natuurlijk hoe laat.', 'hoe laat is deze laatste versie gebouwd');
  assert.ok(asked.startsWith('hoe laat is deze laatste versie gebouwd'));
  assert.deepEqual(classify(asked, NOW), ['status']);
  assert.equal(withPrevious('wat weet je over de focus lap?', 'hoe laat is deze laatste versie gebouwd'), 'wat weet je over de focus lap?');
});
