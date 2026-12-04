import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseNeural } from './neuralModel.ts';

const ANSWER = {
  enabled: true, mode: 'shadow', backend: 'hash', model: 'hash-v1', learningEnabled: false, rankingActive: true, predictionActive: false,
  configError: null,
  capabilities: {
    ranking: { status: 'active', kind: 'heuristic', detail: 'Ranks results by structure.' },
    neuralEmbeddingInference: { status: 'not_in_binary', kind: 'neural', detail: 'No model in this build.' },
    odd: 'x',
  },
};

test('E3: a neural status is read into facts and capabilities', () => {
  assert.deepEqual(parseNeural(ANSWER), {
    enabled: true,
    mode: 'shadow',
    model: 'hash-v1',
    ranking: true,
    prediction: false,
    learning: false,
    problem: null,
    capabilities: [
      { name: 'Neural embedding inference', status: 'not in binary', active: false, detail: 'No model in this build.' },
      { name: 'Ranking', status: 'active', active: true, detail: 'Ranks results by structure.' },
    ],
  });
});

test('E3: anything else is refused, and odd fields are read safely', () => {
  for (const raw of [null, undefined, 'text', [], {}, { mode: 'shadow' }]) assert.equal(parseNeural(raw), null);
  const loose = parseNeural({ enabled: 'yes', mode: 7, model: null, rankingActive: 1, predictionActive: 'true', learningEnabled: {}, configError: 'neural.mode is not valid', capabilities: [] });
  assert.deepEqual(loose, { enabled: false, mode: 'unknown', model: 'unknown', ranking: false, prediction: false, learning: false, problem: 'neural.mode is not valid', capabilities: [] });
  assert.equal(parseNeural({ enabled: false })?.enabled, false);
});
