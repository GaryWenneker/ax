import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  groupCount, originLabel, toggleGroup,
  FORCE_HINT, REPAIR_SCOPE, instructionsUnsupported, parseInstructions, repairHasWork, repairLines, repairPlan, repairResultLines, surfaceFate, surfaceLabel, transportLabel,
  draftChanges, filterRows, groupRows, parsePlan, parseStatus, planLines, profileKeys, requestFor, stateLabel, statusSummary,
} from './seedingModel.ts';

const answer = {
  scope: 'project',
  profile: 'custom',
  components: [
    { key: 'skill:startup', kind: 'skill', id: 'startup', description: 'Start of a turn', category: 'core', requires: [], recommended: true, state: 'enabled', modified: false, missing: false, conflict: false, new: false, requiredBy: [] },
    { key: 'rule:utf8-no-bom', kind: 'rule', id: 'utf8-no-bom', description: 'Write UTF-8', category: 'files', requires: [], recommended: true, state: 'disabled', modified: true, missing: false, conflict: false, new: false, requiredBy: [] },
    { key: 'rule:kubernetes-safety', kind: 'rule', id: 'kubernetes-safety', description: 'Cluster changes', category: 'ops', requires: ['skill:startup'], recommended: false, state: 'available', modified: false, missing: false, conflict: false, new: true, requiredBy: [] },
    { key: 'agent:x', kind: 'agent', id: 'x' },
  ],
};

test('a list answer reads into sorted rows and skips what is not a rule or skill', () => {
  const status = parseStatus(answer);
  assert.ok(status);
  assert.deepEqual(status.rows.map((r) => r.key), ['rule:utf8-no-bom', 'rule:kubernetes-safety', 'skill:startup']);
  assert.equal(status.rows.find((r) => r.id === 'kubernetes-safety')?.isNew, true);
  assert.equal(parseStatus({ nope: true }), null);
  assert.equal(statusSummary(status), 'Profile custom: 0 of 2 rules and 1 of 1 skills enabled.');
});

test('profiles, drafts and requests', () => {
  const rows = parseStatus(answer)!.rows;
  assert.deepEqual([...profileKeys(rows, 'recommended')].sort(), ['rule:utf8-no-bom', 'skill:startup']);
  assert.equal(profileKeys(rows, 'clean').size, 0);
  assert.deepEqual(requestFor(rows, new Set()), { profile: 'clean', withDeps: true });
  assert.deepEqual(requestFor(rows, new Set(rows.map((r) => r.key))), { profile: 'full', withDeps: true });
  assert.deepEqual(requestFor(rows, new Set(['skill:startup'])), { select: ['skill:startup'], withDeps: true });
  assert.deepEqual(draftChanges(rows, new Set(['rule:kubernetes-safety'])), { on: ['rule:kubernetes-safety'], off: ['skill:startup'] });
});

test('filter and groups', () => {
  const rows = parseStatus(answer)!.rows;
  assert.deepEqual(filterRows(rows, 'cluster').map((r) => r.id), ['kubernetes-safety']);
  assert.deepEqual(filterRows(rows, '', 'skill').map((r) => r.id), ['startup']);
  assert.deepEqual(groupRows(rows).map((g) => g.label), ['Rules · files', 'Rules · ops', 'Skills · core']);
});

test('a plan is put in words, blocked first', () => {
  const rows = parseStatus(answer)!.rows;
  const parsed = parsePlan({
    plan: { profile: 'custom', activate: ['rule:kubernetes-safety', 'skill:x'], deactivate: ['rule:utf8-no-bom'], addedDependencies: ['skill:x'], cascaded: [], blocked: [], enabledAfter: [] },
    applied: false,
  });
  assert.ok(parsed);
  assert.deepEqual(planLines(parsed.plan, rows), [
    'Switch on kubernetes-safety.',
    'Also switch on skill:x, which your choice needs.',
    'Switch off utf8-no-bom.',
    'Your changes to utf8-no-bom are kept in .ax/policy-inactive/ and come back when you switch it on again.',
  ]);
  const blocked = parsePlan({ plan: { blocked: [{ key: 'rule:kubernetes-safety', reason: 'needs skill:startup' }] } })!;
  assert.deepEqual(planLines(blocked.plan, rows), ['kubernetes-safety cannot change: needs skill:startup.']);
  assert.equal(parsePlan({}), null);
});

test('state labels', () => {
  const rows = parseStatus(answer)!.rows;
  assert.equal(stateLabel(rows.find((r) => r.id === 'utf8-no-bom')!), 'off, your changes kept');
  assert.equal(stateLabel(rows.find((r) => r.id === 'startup')!), 'on');
  assert.equal(stateLabel(rows.find((r) => r.id === 'kubernetes-safety')!), 'not selected');
});

test('group counts, group toggle and origin labels', () => {
  const rows = parseStatus({ components: [
    { key: 'rule:a', kind: 'rule', id: 'a', category: 'x', origin: 'template', version: '3', state: 'enabled' },
    { key: 'rule:b', kind: 'rule', id: 'b', category: 'x', origin: 'architecture-seed', state: 'available' },
  ] })!.rows;
  const draft = new Set(['rule:a']);
  assert.equal(groupCount(rows, draft), '1 of 2 on');
  assert.deepEqual([...toggleGroup(rows, draft)].sort(), ['rule:a', 'rule:b']);
  assert.deepEqual([...toggleGroup(rows, new Set(['rule:a', 'rule:b']))], []);
  assert.equal(originLabel(rows[0]!), 'ax template · v3');
  assert.equal(originLabel(rows[1]!), 'architecture seed');
});

// Agent instruction files (P13 decision 2): the `ax_seeding` answer of `instructions` and `repair`.

const INSTRUCTIONS = {
  text: '5 instruction surfaces, 4 need attention; repair fixes what it may.',
  action: 'instructions',
  ok: false,
  failCount: 4,
  surfaces: [
    { label: 'Claude Code', path: 'CLAUDE.md', ok: true, issues: [], optional: false, outside: false },
    { label: 'Cursor', path: '.cursor/rules/ax.mdc', ok: false, issues: ['missing'], optional: false, outside: false },
    { label: 'Codex', path: 'AGENTS.md', ok: false, issues: ['missing ax_preflight'], optional: false, outside: false },
    { label: 'Copilot', path: '.github/copilot-instructions.md', ok: false, issues: ['bootstrap content drifts from embedded template', 'missing memory procedure'], optional: false, outside: false },
    { label: 'Windsurf', path: null, ok: false, issues: ['missing'], optional: false, outside: true },
    { nope: true },
  ],
  integrations: { mode: 'mcp' },
  transports: {
    mcp: { state: 'available', tool: 'ax_seeding', action: 'instructions' },
    cli: { state: 'available', command: 'ax policy sync' },
    rest: { state: 'prohibited', reason: 'this project forbids REST', route: '/v1/projects/{project}/tools/ax_seeding' },
  },
};

test('instruction status per surface and transport', () => {
  const answer = parseInstructions(INSTRUCTIONS);
  assert.ok(answer);
  assert.equal(answer.action, 'instructions');
  assert.equal(answer.ok, false);
  assert.equal(answer.failCount, 4);
  assert.deepEqual(answer.surfaces.map((s) => s.label), ['Claude Code', 'Cursor', 'Codex', 'Copilot', 'Windsurf']);
  assert.deepEqual(answer.surfaces.map(surfaceFate), ['current', 'create', 'kept-edited', 'update', 'outside']);
  assert.deepEqual(answer.surfaces.map(surfaceLabel), ['current', 'missing', 'edited, needs attention', 'out of date', 'outside the project']);
  assert.equal(answer.surfaces[4]?.path, null);
  // Every transport is reported, in a fixed order, with how it is reached.
  assert.deepEqual(answer.transports.map((t) => [t.label, t.state, t.via]), [
    ['MCP', 'available', ''],
    ['CLI', 'available', 'ax policy sync'],
    ['REST', 'prohibited', '/v1/projects/{project}/tools/ax_seeding'],
  ]);
  assert.deepEqual(answer.transports.map(transportLabel), ['Available', 'Available', 'Prohibited: this project forbids REST']);
  // A transport the server does not report is unknown, not available.
  const older = parseInstructions({ ...INSTRUCTIONS, transports: null });
  assert.deepEqual(older?.transports.map((t) => t.state), ['unknown', 'unknown', 'unknown']);
  const short = parseInstructions({ ...INSTRUCTIONS, transports: { mcp: 'disabled' } });
  assert.deepEqual(short?.transports.map((t) => t.state), ['disabled', 'unknown', 'unknown']);
  // Only an instructions or repair answer is read.
  for (const raw of [null, {}, { surfaces: [] }, { action: 'list', surfaces: [] }, { action: 'instructions', surfaces: {} }]) {
    assert.equal(parseInstructions(raw), null);
  }
  assert.equal(parseInstructions({ action: 'instructions', surfaces: [{ label: 'A', ok: false }, { label: 'B', ok: false, optional: true }] })?.failCount, 1);
  // An older Ax without the action leaves the section out; any other refusal is shown.
  assert.equal(instructionsUnsupported("unknown action 'instructions': use list, plan, apply, export, import, remove_internal or integrations"), true);
  assert.equal(instructionsUnsupported('forbidden: the admin grant is needed'), false);
  assert.equal(instructionsUnsupported(null), false);
  // Repair is said to cover the IDE bootstrap only; policy sync --fix also refreshes .agents.
  assert.match(REPAIR_SCOPE, /IDE bootstrap only/);
  assert.match(REPAIR_SCOPE, /ax policy sync --fix/);
  assert.match(REPAIR_SCOPE, /\.agents templates/);
});

test('repair plan lists blocked edited blocks', () => {
  const answer = parseInstructions(INSTRUCTIONS);
  assert.ok(answer);
  const plan = repairPlan(answer);
  assert.deepEqual(plan.create, ['.cursor/rules/ax.mdc']);
  assert.deepEqual(plan.update, ['.github/copilot-instructions.md']);
  assert.deepEqual(plan.notForced, [
    { label: 'AGENTS.md', why: 'you edited it: missing ax_preflight' },
    { label: 'Windsurf', why: 'it lies outside the project' },
  ]);
  assert.equal(repairHasWork(plan), true);
  assert.deepEqual(repairLines(plan), [
    'Create .cursor/rules/ax.mdc.',
    'Update the ax block in .github/copilot-instructions.md.',
    'Not forced, left as they are: AGENTS.md (you edited it: missing ax_preflight), Windsurf (it lies outside the project).',
    FORCE_HINT,
  ]);
  // Only edited blocks: nothing to write, the confirm still names them.
  const edited = parseInstructions({ ...INSTRUCTIONS, surfaces: [INSTRUCTIONS.surfaces[2]] });
  assert.ok(edited);
  const onlyEdited = repairPlan(edited);
  assert.equal(repairHasWork(onlyEdited), false);
  assert.deepEqual(repairLines(onlyEdited).slice(0, 2), ['Nothing to create or update.', 'Not forced, left as they are: AGENTS.md (you edited it: missing ax_preflight).']);
  // All current: nothing to do and nothing kept.
  const current = repairPlan(parseInstructions({ ...INSTRUCTIONS, surfaces: [INSTRUCTIONS.surfaces[0]] })!);
  assert.deepEqual(repairLines(current), ['Nothing to create or update.']);
  // The repair answer reports what it wrote and what it kept, never forced.
  const repaired = parseInstructions({
    ...INSTRUCTIONS,
    action: 'repair',
    surfaces: [INSTRUCTIONS.surfaces[0], INSTRUCTIONS.surfaces[2]],
    fixed: ['.cursor/rules/ax.mdc', '.github/copilot-instructions.md'],
    kept: ['AGENTS.md (the ax block was edited; use --force to replace it)'],
    forced: false,
  });
  assert.ok(repaired);
  assert.equal(repaired.action, 'repair');
  assert.equal(repaired.forced, false);
  assert.deepEqual(repairResultLines(repaired), [
    'Wrote .cursor/rules/ax.mdc, .github/copilot-instructions.md.',
    'Kept as they are: AGENTS.md (the ax block was edited; use --force to replace it).',
    '1 file still needs attention.',
  ]);
  assert.deepEqual(repairResultLines({ ...repaired, fixed: [], kept: [], surfaces: [] }), ['No file was written.']);
});
