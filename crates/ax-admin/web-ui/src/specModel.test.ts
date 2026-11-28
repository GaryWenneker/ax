import assert from 'node:assert/strict';
import { test } from 'node:test';
import { diffCounts, lineDiff, planItem, revisionsFrom, selectionFrom, specRows, specState, specsFrom, toMs, type SpecRow, type SpecSummary } from './specModel.ts';

test('specs are read field by field, newest first, and get a state', () => {
  const specs = specsFrom({
    specs: [
      { id: 'old', title: 'Old', approvedVersion: 2, latestVersion: 2, updatedAt: 10, plans: [{ id: 'p1', latestVersion: 3 }, { title: 'no id' }] },
      { id: 'new', latestVersion: 3, approvedVersion: 1, updatedAt: 20 },
      { id: 'fresh', latestVersion: 1, approvedVersion: null, updatedAt: 5 },
      { title: 'no id' },
    ],
  });
  assert.ok(specs);
  assert.deepEqual(specs.map((s) => s.id), ['new', 'old', 'fresh']);
  assert.deepEqual(specs.map(specState), ['changed', 'approved', 'draft']);
  assert.equal(specs[1]?.plans.length, 1);
  assert.equal(specs[1]?.plans[0]?.title, 'p1');
  assert.equal(specs[0]?.title, 'new');
  assert.equal(specsFrom({}), null);
});

test('revisions are sorted oldest first and broken rows are dropped', () => {
  const revs = revisionsFrom({ revisions: [{ version: 2, body: 'b' }, { version: 1, body: 'a', basedOn: null }, { body: 'x' }] });
  assert.deepEqual(revs.map((r) => r.version), [1, 2]);
  assert.deepEqual(revisionsFrom(null), []);
});

test('timestamps in seconds become milliseconds', () => {
  assert.equal(toMs(1_700_000_000), 1_700_000_000_000);
  assert.equal(toMs(1_700_000_000_000), 1_700_000_000_000);
});

test('the line diff keeps common lines and marks the changes', () => {
  const diff = lineDiff('a\nb\nc', 'a\nc\nd');
  assert.deepEqual(diff, [
    { kind: 'same', text: 'a' },
    { kind: 'del', text: 'b' },
    { kind: 'same', text: 'c' },
    { kind: 'add', text: 'd' },
  ]);
  assert.deepEqual(diffCounts(diff), { added: 1, removed: 1 });
  assert.deepEqual(diffCounts(lineDiff('same', 'same')), { added: 0, removed: 0 });
});

// ---------- docs/specs/admin-nested-plans/SPEC.md ----------

function nested(): SpecSummary[] {
  const specs = specsFrom({
    specs: [
      {
        id: 'billing', title: 'Billing', path: 'docs/billing.md', approvedVersion: null, latestVersion: 1, updatedAt: 30,
        plans: [
          { id: 'ledger', title: 'Ledger', latestVersion: 2, latestStatus: 'draft' },
          { id: 'ledger-alt', title: 'Other ledger', latestVersion: 1, latestStatus: 'draft' },
        ],
      },
      { id: 'search', title: 'Search', approvedVersion: 1, latestVersion: 1, updatedAt: 20 },
      { id: 'billing/plan/ledger', title: 'Odd id', approvedVersion: null, latestVersion: 1, updatedAt: 10 },
    ],
  });
  assert.ok(specs);
  return specs;
}

const shape = (rows: SpecRow[]): string[] =>
  rows.map((row) => (row.kind === 'spec' ? `${row.spec.id}${row.expanded ? ' [open]' : ''}` : `  ${row.plan.id}`));
const ALL = { needle: '', state: 'all', collapsed: [], openPlanSpecId: null } as const;

test('N3, N6, N9: a page item names a spec, or a spec and one of its plans', () => {
  const specs = nested();
  assert.equal(planItem('billing', 'ledger-alt'), 'billing/plan/ledger-alt');

  const spec = selectionFrom('search', specs);
  assert.equal(spec.spec?.id, 'search');
  assert.equal(spec.plan, null);

  const plan = selectionFrom(planItem('billing', 'ledger-alt'), specs);
  assert.equal(plan.spec?.id, 'billing');
  assert.equal(plan.plan?.id, 'ledger-alt');
  assert.equal(plan.plan?.title, 'Other ledger');

  // A spec whose own id reads like a plan item is that spec.
  const odd = selectionFrom('billing/plan/ledger', specs);
  assert.equal(odd.spec?.id, 'billing/plan/ledger');
  assert.equal(odd.plan, null);

  for (const item of [null, '', 'missing', 'billing/plan/missing', 'billing/plan/', 'search/plan/ledger', 'billing/ledger', 'billing/plan/ledger-alt/more']) {
    assert.deepEqual(selectionFrom(item, specs), { spec: null, plan: null }, String(item));
  }
});

test('N1: plans are rows directly after their spec, in stored order', () => {
  const rows = specRows(nested(), ALL);
  assert.deepEqual(shape(rows), ['billing [open]', '  ledger', '  ledger-alt', 'search', 'billing/plan/ledger']);
  const second = rows[2];
  assert.ok(second && second.kind === 'plan');
  assert.equal(second.spec.id, 'billing');
});

test('N2: a collapsed spec keeps its row and hides its plans', () => {
  assert.deepEqual(shape(specRows(nested(), { ...ALL, collapsed: ['billing', 'search'] })), ['billing', 'search', 'billing/plan/ledger']);
});

test('N6: the spec whose plan is open is expanded even when it was collapsed', () => {
  const rows = specRows(nested(), { ...ALL, collapsed: ['billing'], openPlanSpecId: 'billing' });
  assert.deepEqual(shape(rows), ['billing [open]', '  ledger', '  ledger-alt', 'search', 'billing/plan/ledger']);
  // Another spec's open plan does not open this one.
  assert.deepEqual(shape(specRows(nested(), { ...ALL, collapsed: ['billing'], openPlanSpecId: 'search' })).slice(0, 2), ['billing', 'search']);
});

test('N7: the filter matches plans, and a spec found through its plans shows only those', () => {
  const specs = nested();
  assert.deepEqual(shape(specRows(specs, { ...ALL, needle: ' OTHER ' })), ['billing [open]', '  ledger-alt']);
  assert.deepEqual(shape(specRows(specs, { ...ALL, needle: 'ledger-alt' })), ['billing [open]', '  ledger-alt']);
  // Found through a plan only: shown open even when the person collapsed it.
  assert.deepEqual(shape(specRows(specs, { ...ALL, needle: 'other', collapsed: ['billing'] })), ['billing [open]', '  ledger-alt']);
  // The spec itself matches: all its plans, and the collapse choice holds.
  assert.deepEqual(shape(specRows(specs, { ...ALL, needle: 'docs/billing' })), ['billing [open]', '  ledger', '  ledger-alt']);
  assert.deepEqual(shape(specRows(specs, { ...ALL, needle: 'docs/billing', collapsed: ['billing'] })), ['billing']);
  assert.deepEqual(shape(specRows(specs, { ...ALL, needle: 'search' })), ['search']);
  assert.deepEqual(shape(specRows(specs, { ...ALL, needle: '  search  ' })), ['search']);
  assert.deepEqual(specRows(specs, { ...ALL, needle: 'nothing here' }), []);
  // Held open by the filter: its chevron has nothing to do. Open by choice: it has.
  const locked = (needle: string) => specRows(specs, { ...ALL, needle }).map((row) => (row.kind === 'spec' ? row.locked : null));
  assert.deepEqual(locked('other'), [true, null]);
  assert.deepEqual(locked('docs/billing'), [false, null, null]);
  assert.deepEqual(locked(''), [false, null, null, false, false]);
});

test('the state filter works on the spec and takes its plans along', () => {
  const specs = nested();
  assert.deepEqual(shape(specRows(specs, { ...ALL, state: 'approved' })), ['search']);
  assert.deepEqual(shape(specRows(specs, { ...ALL, state: 'draft' })), ['billing [open]', '  ledger', '  ledger-alt', 'billing/plan/ledger']);
  // A matching plan does not bring back a spec the state filter removed.
  assert.deepEqual(specRows(specs, { ...ALL, state: 'approved', needle: 'other' }), []);
});
