import assert from 'node:assert/strict';
import { test } from 'node:test';
import { parseCheck, parseModels, parseProgress, parseStatus, percent, reachabilityLines, recommendedOf, running, stateLine, megabytes } from './semanticModel.ts';

const LIST = {
  models: [
    { id: 'multilingual-e5-small', name: 'Multilingual E5 small (int8)', sizeBytes: 135431000, languages: 'About 100 languages', license: 'MIT', recommended: true, installed: false, active: false },
    { id: 'paraphrase-multilingual-minilm-l12-v2', name: 'MiniLM', sizeBytes: 127505755, languages: 'About 50 languages', license: 'Apache-2.0', recommended: false, installed: true, active: false },
    { name: 'no id' },
    'x',
  ],
};

test('the catalogue is read, the recommended model is the default', () => {
  const models = parseModels(LIST);
  assert.ok(models);
  assert.equal(models.length, 2);
  assert.equal(recommendedOf(models)?.id, 'multilingual-e5-small');
  assert.equal(megabytes(models[0]?.sizeBytes ?? 0), '135 MB');
  assert.equal(models[1]?.installed, true);
  assert.equal(recommendedOf([]), null);
  assert.equal(parseModels({}), null);
  assert.equal(parseModels(null), null);
});

test('status and progress read into the state line', () => {
  const off = parseStatus({ state: 'off', model: null, embedderBuilt: true, installed: [], downloads: [] });
  assert.ok(off);
  assert.match(stateLine(off, null), /^Off/);
  const on = parseStatus({ state: 'on', model: 'multilingual-e5-small', modelName: 'Multilingual E5 small (int8)', installed: ['multilingual-e5-small'] });
  assert.ok(on);
  assert.equal(stateLine(on, null), 'On with Multilingual E5 small (int8)');
  const p = parseProgress({ progress: { model: 'multilingual-e5-small', phase: 'downloading', bytes: 50, total: 200, error: null } });
  assert.ok(p);
  assert.equal(percent(p), 25);
  assert.equal(running(p), true);
  assert.equal(stateLine(off, p), 'Downloading 25%');
  const failed = parseProgress({ progress: { model: 'm', phase: 'failed', bytes: 0, total: 0, error: 'blocked' } });
  assert.equal(failed?.error, 'blocked');
  assert.equal(running(failed), false);
  assert.equal(percent({ model: 'm', phase: 'done', bytes: 0, total: 0, error: null }), 100);
  assert.equal(parseProgress({ progress: null }), null);
  assert.equal(parseProgress({ progress: { phase: 'weird' } }), null);
  assert.equal(parseStatus({ state: 'boom' })?.state, 'off');
  assert.equal(parseStatus([]), null);
});

test('reachability names each source as reachable or blocked', () => {
  const check = parseCheck({ sources: [
    { source: 'github', reachable: false, error: 'dns error' },
    { source: 'huggingface', reachable: true },
  ] });
  assert.ok(check);
  assert.equal(check.reachable, true);
  assert.deepEqual(reachabilityLines(check), ['GitHub blocked: dns error', 'Hugging Face reachable']);
  assert.equal(parseCheck({}), null);
});
