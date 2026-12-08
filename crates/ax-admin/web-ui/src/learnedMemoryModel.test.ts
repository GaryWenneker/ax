import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  COMPONENT_STATE_LABEL, LEARNED_TOOL, LEARNED_VIEWS, NEEDS_ADMIN, PLAN_ARGS,
  cancelArgs, cancelState, componentsOf, conflictsOf, datasetDetailOf, datasetShowArgs, datasetsOf, deferredRowsOf,
  duration, evaluationsOf, feasibilityLabel, knowledgePageOf, learnedViewOf, listArgs, onOffLabel, overviewOf,
  planOf, planState, recordDetailOf, resolveArgs, resolveState, startArgs, startState, trainingOf, when, writeState,
} from './learnedMemoryModel.ts';

test('there is one view per Learned memory page, each with a title and a line about it', () => {
  assert.equal(LEARNED_TOOL, 'ax_learned_memory');
  assert.deepEqual(LEARNED_VIEWS.map((v) => v.id), ['overview', 'knowledge', 'conflicts', 'datasets', 'training', 'evaluations']);
  for (const view of LEARNED_VIEWS) assert.ok(view.label && view.about, view.id);
  assert.equal(learnedViewOf('training')?.label, 'Training');
  assert.equal(learnedViewOf('models_and_approval'), undefined, 'a deferred section has no view');
});

// The R03 discovery shape: deferredSections[{id, title, step, state, reason, operations, message}].
const DISCOVERY = {
  config: { learnedMemory: false, training: false, trainingOffReason: 'training is off: no trainer', intelligence: true, offlineSync: false },
  capabilities: [
    { id: 'ax_learned_memory', state: 'disabled', reason: 'learned memory is off: enable memoryProviders' },
    { id: 'ax_intelligence', state: 'disabled', reason: 'AX Intelligence is off' },
    { id: 'ax_offline', state: 'available' },
    { id: 'ax_replication', state: 'unsupported', reason: 'not in this build' },
    { id: 'ax_orchestration', state: 'available' },
  ],
  deferredSections: [
    { id: 'models_and_approval', title: 'Models and approval', step: 'P09', state: 'deferred', reason: 'feasibility not measured', operations: ['models_list'], message: 'm' },
    { id: 'scheduling', title: 'Scheduling', step: 'P11', state: 'deferred', reason: 'feasibility not measured', operations: [], message: 'm' },
    { id: 'broken', state: 'deferred' },
  ],
};

// The R02 settings shape: status.modules.learnedMemory and .orchestration.
const SETTINGS = {
  status: {
    modules: {
      orchestration: { builtIn: true, enabled: false, reason: 'orchestration.enabled is false' },
      learnedMemory: {
        enabled: false,
        reason: 'learned memory is off on this machine',
        training: { enabled: false, reason: 'learned memory is off' },
        providers: { enabled: true, kinds: ['recall'], order: ['recall'], timeoutMs: 250 },
        warnings: ['a warning'],
      },
    },
  },
};

test('overview states come from the server only', () => {
  const unknown = overviewOf(null, null, null, null);
  assert.equal(unknown.learned.enabled, null, 'nothing answered: unknown, never on or off');
  assert.equal(unknown.training.enabled, null);
  assert.equal(onOffLabel(unknown.learned.enabled), 'Unknown');
  assert.equal(unknown.counts, null, 'no store, no counts');
  assert.equal(unknown.providers, null, 'a reader without ax_settings gets no provider row');

  const status = {
    enabled: true, warnings: [], limits: { max_records: 10000, max_database_bytes: 268435456, invalidated_retention_days: 30, batch_size: 500 },
    summary: { records_by_status: { active: 3, stale: 1 }, training_eligible: 2, open_conflicts: 1, near_duplicates: 0, last_run: { run_id: 'run_1', state: 'succeeded', dry_run: false, started_at_ms: 0, finished_at_ms: 60000 } },
    hidden_records: 4,
  };
  const hardware = { learned_memory_enabled: true, training_enabled: false, training_off_reason: 'no trainer is configured', hardware: { os: 'linux', arch: 'x86_64', cpu_cores: 8, nvidia_gpus: [] }, support: [{ method: 'lora', state: 'unsupported', reasons: [] }], base_models: [], warnings: [] };
  const on = overviewOf(status, hardware, null, null);
  assert.equal(on.learned.enabled, true);
  assert.deepEqual(on.training, { enabled: false, reason: 'no trainer is configured' });
  assert.deepEqual(on.counts, [{ status: 'active', count: 3 }, { status: 'stale', count: 1 }]);
  assert.equal(on.trainingEligible, 2);
  assert.equal(on.openConflicts, 1);
  assert.equal(on.hidden, 4);
  assert.deepEqual(on.lastRun.map((f) => f.label), ['Run', 'State', 'Dry run', 'Started', 'Finished']);
  assert.ok(on.limits.some((f) => f.label === 'Largest store' && f.value === '256.0 MiB'));
  assert.ok(on.hardware.some((f) => f.value === 'lora unsupported'));

  // The settings module (the gate code) wins over the other answers.
  const admin = overviewOf(status, hardware, DISCOVERY, SETTINGS);
  assert.deepEqual(admin.learned, { enabled: false, reason: 'learned memory is off on this machine' });
  assert.deepEqual(admin.providers, { enabled: true, kinds: ['recall'], order: ['recall'], timeoutMs: 250 });
  assert.deepEqual(admin.warnings, ['a warning']);

  // Discovery alone: its config and the capability's reason.
  const reader = overviewOf(null, null, DISCOVERY, null);
  assert.equal(reader.learned.enabled, false);
  assert.equal(reader.learned.reason, 'learned memory is off: enable memoryProviders');
  assert.equal(reader.training.reason, 'training is off: no trainer');
});

test('deferred rows come from deferredSections', () => {
  const rows = deferredRowsOf(DISCOVERY);
  assert.deepEqual(rows.map((r) => r.id), ['models_and_approval', 'scheduling'], 'a row without a title is dropped');
  assert.deepEqual(rows[0], { id: 'models_and_approval', title: 'Models and approval', step: 'P09', reason: 'feasibility not measured', operations: ['models_list'] });
  assert.deepEqual(deferredRowsOf({}), [], 'an older server without the field: no rows, no hand-written list');
  assert.deepEqual(deferredRowsOf({ deferredSections: [{ id: 'x', title: 'X', state: 'available' }] }), [], 'only deferred rows');
  for (const row of rows) assert.equal(learnedViewOf(row.id), undefined, `${row.id} is no page`);
});

test('components panel marks deferred and off parts', () => {
  const parts = componentsOf(DISCOVERY, SETTINGS);
  const state = Object.fromEntries(parts.map((p) => [p.id, p.state]));
  assert.deepEqual(state, {
    providers: 'on',
    learned: 'off',
    training: 'off',
    routing: 'on',
    orchestration: 'off',
    intelligence: 'off',
    offline: 'off',
    replication: 'unavailable',
    models_and_approval: 'deferred',
    scheduling: 'deferred',
  });
  const deferred = parts.filter((p) => p.deferred);
  assert.deepEqual(deferred.map((p) => p.label), ['Models and approval', 'Scheduling']);
  assert.ok(deferred.every((p) => p.detail?.startsWith('P')), 'a deferred part names its step');
  assert.equal(parts.find((p) => p.id === 'learned')?.detail, 'learned memory is off on this machine');
  assert.equal(parts.find((p) => p.id === 'providers')?.detail, 'also routes recall');
  for (const p of parts) assert.ok(COMPONENT_STATE_LABEL[p.state], `${p.id} has a text label, not colour alone`);

  const bare = componentsOf(null, null);
  assert.ok(bare.every((p) => p.state === 'unknown'), 'no answer: every part unknown, none on');
  assert.equal(bare.some((p) => p.deferred), false);

  const notBuilt = componentsOf(null, { status: { modules: { orchestration: { builtIn: false, enabled: false, reason: 'not built in' } } } });
  assert.equal(notBuilt.find((p) => p.id === 'orchestration')?.state, 'unavailable');
});

test('records are labelled derived with lineage', () => {
  assert.deepEqual(listArgs({ status: '', type: '', after: null }), { action: 'list', limit: 50 });
  assert.deepEqual(listArgs({ status: 'active', type: 'lesson', after: 'knw_1', limit: 10 }), { action: 'list', status: 'active', type: 'lesson', after: 'knw_1', limit: 10 });

  const page = knowledgePageOf({
    records: [
      { knowledge_id: 'knw_1', knowledge_type: 'lesson', statement: 'Use x.', source_ids: ['memory:m1', 'memory:m2'], verification_status: 'verified', training_eligible: true, status: 'active', created_at: '2026-01-02T03:04:05.000Z' },
      { knowledge_id: 'knw_2', knowledge_type: 'decision', statement: null, source_ids: ['memory:m3'], verification_status: 'unverified', training_eligible: false, status: 'invalidated', status_reason: 'source_deleted' },
      { statement: 'no id' },
    ],
    next: 'knw_2', hidden: 3, limit: 50,
  });
  assert.equal(page.records.length, 2);
  assert.equal(page.next, 'knw_2');
  assert.equal(page.hidden, 3);
  const [first, second] = page.records;
  assert.equal(first?.label.kind, 'derived');
  assert.equal(first?.label.text, 'Derived (advisory)');
  assert.match(first?.label.about ?? '', /2 source records\. Advisory, not verified evidence/);
  assert.equal(first?.sourceCheck, 'verified', 'the source check is shown as such, the record stays derived');
  assert.equal(first?.createdAt, '2026-01-02 03:04 UTC');
  assert.equal(second?.statement, null, 'an invalidated record keeps no text');
  assert.equal(second?.statusReason, 'source_deleted');
  assert.equal(knowledgePageOf({ records: [], next: null }).next, null, 'the last page');

  const detail = recordDetailOf({
    record: { knowledge_id: 'knw_1', source_ids: ['memory:m1'], status: 'active' },
    lineage: [{ knowledge_id: 'knw_1', source: { kind: 'memory', id: 'm1' }, source_revision: 'blake3:ab', observed_at_ms: 0 }],
    conflicts: [{ conflict_id: 'cf_1', knowledge_a: 'knw_1', knowledge_b: 'knw_9', reason: 'contradicts', state: 'open', created_at_ms: 0, resolved_at_ms: null, resolution: null }],
    near_duplicates: [{ knowledge_a: 'knw_0', knowledge_b: 'knw_1', similarity: 0.97, created_at_ms: 0 }],
  });
  assert.equal(detail?.record.label.kind, 'derived');
  assert.deepEqual(detail?.lineage, [{ source: 'memory:m1', revision: 'blake3:ab', observedAt: '1970-01-01 00:00 UTC' }]);
  assert.equal(detail?.conflicts[0]?.b, 'knw_9');
  assert.deepEqual(detail?.nearDuplicates, [{ other: 'knw_0', similarity: 0.97 }]);
  assert.equal(recordDetailOf({}), null);
});

test('dataset answers are labelled generated with evidence', () => {
  const list = datasetsOf({ datasets: [{ dataset_version: 'ds_1', state: 'built', item_count: 12, created_at_ms: 0, revoked_reason: null, manifest_present: true }], hidden: 1 });
  assert.equal(list.datasets[0]?.version, 'ds_1');
  assert.equal(list.hidden, 1);
  assert.deepEqual(datasetShowArgs('ds_1'), { action: 'dataset_show', version: 'ds_1', items: 20 });

  const detail = datasetDetailOf({
    dataset_version: 'ds_1',
    state: { state: 'built', item_count: 12 },
    manifest: { item_count: 12, created_at_ms: 0, max_classification: 'internal', project_wide: true, may_transfer: false, generator_revisions: ['g1'], nondeterminism: [] },
    manifest_error: null,
    build_summary: { quality: { accepted: 10, rejected: 2 }, items: 12 },
    items: [{ reflection_id: 'rfl_1', partition: 'train', category: 'recall', answer_kind: 'answer', question: 'Q?', answer: 'A.', evidence_ids: ['knw_1', 'knw_2'] }],
    items_withheld: 3, items_note: null,
  });
  assert.equal(detail?.state, 'built');
  const item = detail?.items[0];
  assert.equal(item?.label.kind, 'generated');
  assert.equal(item?.label.text, 'Generated');
  assert.match(item?.label.about ?? '', /2 evidence records\. Not verified evidence/);
  assert.deepEqual(item?.evidence, ['knw_1', 'knw_2'], 'evidence ids, each linked to its record');
  assert.equal(detail?.withheld, 3);
  assert.ok(detail?.quality.some((f) => f.label === 'quality.accepted' && f.value === '10'));
  assert.ok(detail?.manifest.some((f) => f.label === 'May transfer' && f.value === 'no'));
  assert.equal(datasetDetailOf({}), null);
});

test('write actions disabled without admin', () => {
  const open = conflictsOf({ conflicts: [{ conflict_id: 'cf_1', knowledge_a: 'a', knowledge_b: 'b', reason: 'r', state: 'open' }] })[0];
  assert.ok(open);
  const job = trainingOf({ jobs: [{ job_id: 'job_1', state: 'running' }] }).jobs[0];
  assert.ok(job);
  const gate = { enabled: true, reason: null };
  const plan = planOf({ job_id: 'job_1', refused: null, request: { dataset: { dataset_version: 'ds_1' }, base_model: { id: 'org/m' } } });
  const states = [
    writeState('Anything', false),
    resolveState(open, false, 'kept a'),
    planState(gate, false),
    startState(gate, false, plan),
    cancelState(job, false),
  ];
  for (const s of states) {
    assert.ok(s, 'offered');
    assert.equal(s.disabled, true, s.label);
    assert.equal(s.reason, NEEDS_ADMIN, s.label);
    assert.ok(s.label.trim(), 'every control has an accessible name');
  }
  // With the grant the same controls are enabled.
  assert.equal(resolveState(open, true, 'kept a').disabled, false);
  assert.equal(resolveState(open, true, '  ').reason, 'Write how it was resolved first.');
  assert.equal(cancelState(job, true)?.disabled, false);
  assert.equal(cancelState(job, true)?.label, 'Cancel job job_1');
  assert.deepEqual(resolveArgs('cf_1', ' kept a '), { action: 'resolve', conflictId: 'cf_1', resolution: 'kept a' });
  assert.deepEqual(cancelArgs('job_1'), { action: 'train_cancel', job: 'job_1' });
  const done = trainingOf({ jobs: [{ job_id: 'job_2', state: 'succeeded' }] }).jobs[0];
  assert.ok(done);
  assert.equal(cancelState(done, true), null, 'nothing to cancel on a finished job');
});

test('start disabled with the gate reason', () => {
  const status = trainingOf({ training_enabled: false, training_off_reason: 'no trainer is configured', jobs: [], events: [], events_omitted: 0 });
  assert.deepEqual(status.gate, { enabled: false, reason: 'no trainer is configured' });
  const plan = planOf({ job_id: 'job_1', refused: null, request: { dataset: { dataset_version: 'ds_1' }, base_model: { id: 'org/m' }, method: 'lora' }, warnings: [] });
  assert.ok(plan);

  const closed = startState(status.gate, true, plan);
  assert.equal(closed.disabled, true);
  assert.equal(closed.reason, 'no trainer is configured', 'the gate gives the reason');
  assert.equal(planState(status.gate, true).reason, 'no trainer is configured');
  assert.equal(startState({ enabled: null, reason: null }, true, plan).disabled, true, 'an unknown gate is not open');

  const open = { enabled: true, reason: null };
  assert.equal(startState(open, true, null).reason, 'Plan the job first (dry run).');
  const refused = planOf({ job_id: 'job_1', refused: 'the dataset is revoked' });
  assert.equal(startState(open, true, refused).reason, 'The plan was refused: the dataset is revoked');
  const ready = startState(open, true, plan);
  assert.deepEqual(ready, { label: 'Start training', disabled: false, reason: null });
  assert.equal(planState(open, true).disabled, false);
  assert.deepEqual({ ...PLAN_ARGS }, { action: 'train', dryRun: true });
  assert.deepEqual(startArgs(plan), { action: 'train', version: 'ds_1', model: 'org/m' }, 'start runs what the plan showed');
});

test('training jobs show progress, time and failures, never trainer text', () => {
  const status = trainingOf({
    training_enabled: true,
    jobs: [{ job_id: 'job_1', state: 'failed', attempt: 2, dataset_version: 'ds_1', base_model_id: 'org/m', method: 'lora', progress_step: 50, progress_total: 200, cpu_seconds: 3725, wall_seconds: 42.5, last_checkpoint: 'ckpt-40', last_checkpoint_step: 40, failure_reason: 'wall_time', error: 'TRAINER SAID SOMETHING', metrics: { loss: 0.123456 } }],
    events: [{ seq: 1, job_id: 'job_1', attempt: 2, kind: 'state', from_state: 'running', to_state: 'failed', detail: { text: 'TRAINER' }, at_ms: 0 }],
    events_omitted: 5,
  });
  const job = status.jobs[0];
  assert.ok(job);
  assert.equal(job.percent, 25);
  assert.equal(job.progress, '50 of 200');
  assert.equal(job.cpu, '1h 2m');
  assert.equal(job.wall, '42.5s');
  assert.equal(job.checkpoint, 'ckpt-40 (step 40)');
  assert.equal(job.failure, 'wall_time');
  assert.deepEqual(job.metrics, [{ label: 'loss', value: '0.1235' }]);
  assert.ok(!JSON.stringify(status).includes('TRAINER'), 'trainer text never reaches the page');
  assert.deepEqual(status.events[0], { seq: 1, kind: 'state', change: 'running → failed', attempt: 2, at: '1970-01-01 00:00 UTC' });
  assert.equal(status.omitted, 5);
  assert.equal(duration(125), '2m 5s');
  assert.equal(duration(undefined), null);
  assert.equal(when('nonsense'), null);
});

test('evaluations are read only and show not_measured as stored', () => {
  const stored = evaluationsOf({
    record: { state: 'not_measured', reason: 'OD-26: no learned model', decided_by: 'OD-26', evaluated_at: '2026-12-01T10:00:00Z', baseline: { system: 'recall', measured: true, eval_id: 'eval_1', item_count: 40, mrr: 0.51234 }, learned: { system: 'learned', measured: false, reason: 'not measured under OD-26' } },
    evaluations: ['eval_1'],
  });
  assert.equal(stored.state, 'not_measured');
  assert.equal(feasibilityLabel(stored.state), 'Not measured');
  assert.equal(stored.decidedBy, 'OD-26');
  assert.ok(stored.baseline.some((f) => f.label === 'MRR' && f.value === '0.5123'));
  assert.ok(stored.learned.some((f) => f.label === 'Measured' && f.value === 'no'));
  assert.deepEqual(stored.ids, ['eval_1']);

  const none = evaluationsOf({ record: null, evaluations: [], note: 'no evaluation yet' });
  assert.equal(none.state, null, 'no record: no state is made up');
  assert.equal(feasibilityLabel(none.state), 'No record');
  assert.equal(none.note, 'no evaluation yet');
});
