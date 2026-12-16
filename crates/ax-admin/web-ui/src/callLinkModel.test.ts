import assert from 'node:assert/strict';
import { test } from 'node:test';
import { deriveFollowUp, derivePrompt, followUpsLabel, keptNote, noiseLabel, noiseTone, promptLine, shownPrompt, type LinkedCall } from './callLinkModel.ts';

const call = (over: Partial<LinkedCall>): LinkedCall => ({
  tool: 'ax_preflight', prompt: null, originCallId: null, originPrompt: null, followUps: [], noiseRatio: null, responseChars: 0, responseKeptChars: null, ...over,
});

test('a prompt is read from a command line and from JSON arguments', () => {
  assert.equal(derivePrompt('ax_preflight', 'preflight --prompt admin polish: the call log --session axs_1'), 'admin polish: the call log');
  assert.equal(derivePrompt('ax_preflight', 'preflight --prompt=fix it --json'), 'fix it');
  assert.equal(derivePrompt('ax_preflight', '{\n  "prompt": " fix the login "\n}'), 'fix the login');
  assert.equal(derivePrompt('ax_answer', 'answer --path /p why does it fail --json'), 'why does it fail');
  assert.equal(derivePrompt('ax_answer', '{"question": "why?"}'), 'why?');
  assert.equal(derivePrompt('ax_turn', '{"action": "begin", "prompt": "go"}'), 'go');
  assert.equal(derivePrompt('ax_turn', '{"action": "finish", "prompt": "go"}'), null);
  assert.equal(derivePrompt('ax_explore', '{"query": "x"}'), null);
  assert.equal(derivePrompt('ax_preflight', null), null);
  assert.equal(derivePrompt('ax_preflight', '{broken'), null);
});

test('a model-job call is a follow-up and carries no prompt of its own', () => {
  const cli = 'preflight --model-job pf_7a33fb711537 --skip';
  assert.equal(derivePrompt('ax_preflight', cli), null);
  assert.deepEqual(deriveFollowUp('ax_preflight', cli), { kind: 'model-job', id: 'pf_7a33fb711537' });
  assert.deepEqual(deriveFollowUp('ax_preflight', '{"modelJob": "pf_1", "prompt": "x"}'), { kind: 'model-job', id: 'pf_1' });
  assert.equal(derivePrompt('ax_preflight', '{"modelJob": "pf_1", "prompt": "x"}'), null);
  assert.deepEqual(deriveFollowUp('ax_expand', '{"id": "ctx_9"}'), { kind: 'expand', id: 'ctx_9' });
  assert.deepEqual(deriveFollowUp('ax_expand', 'expand ctx_9 --limit 20'), { kind: 'expand', id: 'ctx_9' });
  assert.equal(deriveFollowUp('ax_preflight', 'preflight --prompt hi'), null);
});

test('a follow-up shows the prompt of the call it continues', () => {
  assert.deepEqual(shownPrompt(call({ prompt: 'own' })), { text: 'own', fromOrigin: false });
  assert.deepEqual(shownPrompt(call({ requestPreview: 'preflight --prompt derived' })), { text: 'derived', fromOrigin: false });
  assert.deepEqual(shownPrompt(call({ originCallId: 47440, originPrompt: 'admin polish', requestPreview: 'preflight --model-job pf_1 --skip' })), { text: 'admin polish', fromOrigin: true });
  assert.equal(shownPrompt(call({})), null);
});

test('labels for a row and the detail', () => {
  assert.equal(promptLine('a\n  b   c'), 'a b c');
  assert.equal(promptLine('x'.repeat(10), 5), 'xxxx…');
  assert.equal(followUpsLabel([47441]), 'follow-up: #47441');
  assert.equal(followUpsLabel([1, 2]), 'follow-ups: #1, #2');
  assert.equal(followUpsLabel([]), null);
  assert.equal(noiseLabel(0.124), 'noise 12%');
  assert.equal(noiseLabel(null), null);
  assert.equal(noiseTone(0.05), 'ok');
  assert.equal(noiseTone(0.2), 'warn');
  assert.equal(noiseTone(0.5), 'danger');
  assert.equal(keptNote(4000, 7127), 'log keeps the first 4,000 of 7,127 chars the agent got');
  assert.equal(keptNote(300, 300), null);
  assert.equal(keptNote(null, 300), null);
});
