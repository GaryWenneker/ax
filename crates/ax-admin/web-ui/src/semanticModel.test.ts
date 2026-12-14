import assert from 'node:assert/strict';
import { test } from 'node:test';
import { answerLine, CAPABILITY_LABEL, DEFAULT_AGENT_NOTE, factsLine, ofKind, parseCatalog, parseCheck, parseModels, parseProgress, parseStatus, percent, reachabilityLines, reachabilityParts, recommendedOf, running, stateLine, megabytes } from './semanticModel.ts';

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
  assert.deepEqual(reachabilityLines(check), ['GitHub blocked: dns error', 'Hugging Face reachable · used as fallback']);
  assert.equal(check.source, 'huggingface');
  assert.equal(parseCheck({}), null);
});

test('a blocked Hugging Face is no problem when GitHub answers', () => {
  // The server asks Hugging Face only when GitHub does not answer.
  const check = parseCheck({ source: 'github', sources: [
    { source: 'github', role: 'primary', needed: true, reachable: true },
    { source: 'huggingface', role: 'fallback', needed: false, reachable: null },
  ] });
  assert.ok(check);
  assert.equal(check.source, 'github');
  assert.deepEqual(reachabilityParts(check), [
    { text: 'GitHub reachable · the source', tone: 'ok' },
    { text: 'Hugging Face: fallback, not needed', tone: 'muted' },
  ]);
  // An older server probes both: a blocked Hugging Face still reads as not needed.
  const old = parseCheck({ sources: [{ source: 'github', reachable: true }, { source: 'huggingface', reachable: false, error: 'dns error' }] });
  assert.deepEqual(reachabilityParts(old!).map((l) => l.tone), ['ok', 'muted']);
  // Both blocked: both are a problem.
  const down = parseCheck({ sources: [{ source: 'github', reachable: false, error: 'x' }, { source: 'huggingface', reachable: false, error: 'y' }] });
  assert.deepEqual(reachabilityParts(down!).map((l) => l.tone), ['bad', 'bad']);
});

test('embedding and answer models are told apart, with what each can do', () => {
  const raw = {
    models: [
      { id: 'multilingual-e5-small', name: 'E5', kind: 'embedding', capabilities: ['search'], sizeBytes: 135_000_000, languages: 'About 100 languages', license: 'MIT', recommended: true },
      { id: 'qwen2.5-1.5b-instruct', name: 'Qwen 1.5B', kind: 'generative', capabilities: ['answers'], speed: 'Fast', sizeBytes: 1_117_000_000, languages: 'Dutch, English', license: 'Apache-2.0', recommended: true, installed: true, active: true },
      { id: 'qwen2.5-0.5b-instruct', name: 'Qwen 0.5B', kind: 'generative', speed: 'Fastest', sizeBytes: 491_000_000, license: 'Apache-2.0' },
      { id: 'old', name: 'No kind' },
    ],
    answerBuilt: true, answerModel: 'qwen2.5-1.5b-instruct', agentNote: 'Never replaces your agent.',
  };
  const c = parseCatalog(raw);
  assert.ok(c);
  assert.equal(c.answerBuilt, true);
  assert.equal(c.answerModel, 'qwen2.5-1.5b-instruct');
  assert.equal(c.agentNote, 'Never replaces your agent.');
  assert.deepEqual(ofKind(c.models, 'generative').map((m) => m.id), ['qwen2.5-1.5b-instruct', 'qwen2.5-0.5b-instruct']);
  assert.deepEqual(ofKind(c.models, 'embedding').map((m) => m.id), ['multilingual-e5-small', 'old']);
  assert.deepEqual(c.models[2]?.capabilities, ['answers']);
  assert.deepEqual(c.models[3]?.capabilities, ['search']);
  assert.equal(CAPABILITY_LABEL.answers, 'Writes answers');
  assert.equal(CAPABILITY_LABEL.search, 'Search by meaning');
  assert.equal(factsLine(c.models[1]!), '1117 MB · Dutch, English · Fast · Apache-2.0');
  assert.equal(factsLine(c.models[2]!), '491 MB · Fastest · Apache-2.0');
  assert.equal(recommendedOf(c.models, 'generative')?.id, 'qwen2.5-1.5b-instruct');
  assert.equal(recommendedOf(c.models, 'embedding')?.id, 'multilingual-e5-small');
  assert.equal(parseCatalog({ models: [] })?.agentNote, DEFAULT_AGENT_NOTE);
  assert.equal(parseCatalog({ models: [] })?.answerBuilt, false);
  assert.equal(parseCatalog({}), null);
});

test('the answer state line', () => {
  const s = parseStatus({ state: 'off', answer: { state: 'on', model: 'q', modelName: 'Qwen', loaded: false, built: true } });
  assert.equal(s?.answer?.state, 'on');
  assert.equal(answerLine(s?.answer ?? null, null), 'Answers on with Qwen (loads on first use)');
  assert.equal(answerLine({ state: 'on', model: 'q', modelName: null, loaded: true, built: true }, null), 'Answers on with q');
  assert.match(answerLine(null, null), /^Off/);
  assert.equal(answerLine(null, { models: [], answerBuilt: false, answerModel: null, agentNote: '' }), 'This ax is built without answer models.');
  assert.equal(parseStatus({ state: 'on' })?.answer, null);
});

test('the preflight setting is read and the wait kept within 0–7000 ms', async () => {
  const { parsePreflight, clampBudget, PREFLIGHT_DEFAULT, PREFLIGHT_MODES } = await import('./semanticModel.ts');
  assert.deepEqual(parsePreflight({ mode: 'all', budgetMs: 500 }), { mode: 'all', budgetMs: 500 });
  assert.deepEqual(parsePreflight({ mode: 'off' }), { mode: 'off', budgetMs: 250 });
  assert.equal(parsePreflight({ mode: 'weird', budgetMs: 99999 })?.mode, 'all');
  assert.equal(parsePreflight({ mode: 'mcp', budgetMs: 99999 })?.budgetMs, 7000);
  assert.equal(parsePreflight({ mode: 'mcp', budgetMs: -5 })?.budgetMs, 0);
  assert.equal(parsePreflight({}), null);
  assert.equal(parsePreflight(null), null);
  assert.equal(clampBudget('300'), 300);
  assert.equal(clampBudget(''), 250);
  assert.equal(clampBudget('abc'), 250);
  assert.equal(clampBudget(12.6), 13);
  assert.deepEqual(PREFLIGHT_DEFAULT, { mode: 'all', budgetMs: 250 });
  assert.deepEqual(PREFLIGHT_MODES.map((m) => m.value), ['off', 'mcp', 'all']);
});

test('one active model per group: listed first, Activate switches it at once', async () => {
  const { activated, modelState, ofKind } = await import('./semanticModel.ts');
  const base = { capabilities: [], speed: '', sizeBytes: 1, languages: '', license: '', recommended: false };
  const models = [
    { ...base, id: 'e1', name: 'E1', kind: 'embedding' as const, installed: true, active: false },
    { ...base, id: 'e2', name: 'E2', kind: 'embedding' as const, installed: false, active: false },
    { ...base, id: 'e3', name: 'E3', kind: 'embedding' as const, installed: true, active: true },
    { ...base, id: 'g1', name: 'G1', kind: 'generative' as const, installed: true, active: true },
    { ...base, id: 'g2', name: 'G2', kind: 'generative' as const, installed: true, active: false },
  ];
  assert.deepEqual(ofKind(models, 'embedding').map((m) => m.id), ['e3', 'e1', 'e2']);
  assert.deepEqual(models.map(modelState), ['installed', 'available', 'active', 'active', 'installed']);
  assert.equal(modelState({ installed: false, active: true }), 'available', 'a removed model is not active');
  const next = activated(models, 'g2');
  assert.deepEqual(next.filter((m) => m.active).map((m) => m.id), ['e3', 'g2'], 'the other group keeps its model');
  assert.deepEqual(ofKind(next, 'generative').map((m) => m.id), ['g2', 'g1']);
  assert.deepEqual(activated(models, 'e2').filter((m) => m.kind === 'embedding' && m.active), [], 'not installed: nothing active');
  assert.deepEqual(activated(models, 'nope'), models);
});
