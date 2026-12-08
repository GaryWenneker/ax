import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test } from 'node:test';
import {
  CANCELLABLE_RUN_STATES, FINISHED_RUN_STATES, RUN_STATES, nextRunCall, mergeLogs, scheduleBody, scheduleStatus, sourceLink,
  editedSchedule, saveArgs, saveRefusal, scheduleForm, vendorRows, wallTimeIn, workerHost, zonedToUtc, EMPTY_SCHEDULE, hostDegraded, keptRead, agentRead, readSaysOff,
} from './orchestrationModel.ts';

const contract = JSON.parse(readFileSync(new URL('./orchestrationContract.json', import.meta.url), 'utf8')) as {
  actions: string[]; runStates: string[]; finishedRunStates: string[]; cancellableRunStates: string[];
};

test('U9: a once schedule is the wall time in its own timezone, whatever the browser zone', () => {
  for (const browser of ['UTC', 'America/New_York', 'Asia/Tokyo']) {
    process.env.TZ = browser;
    // Winter (CET, +1) and summer (CEST, +2).
    assert.equal(zonedToUtc('2027-01-15T09:00', 'Europe/Amsterdam'), Date.UTC(2027, 0, 15, 8, 0), browser);
    assert.equal(zonedToUtc('2027-07-15T09:00', 'Europe/Amsterdam'), Date.UTC(2027, 6, 15, 7, 0), browser);
    assert.equal(zonedToUtc('2027-01-15T09:00', 'UTC'), Date.UTC(2027, 0, 15, 9, 0), browser);
    const body = scheduleBody({ ...EMPTY_SCHEDULE, id: 'once', agent: 'a', kind: 'once', at: '2027-01-15T09:00', timezone: 'Europe/Amsterdam' });
    assert.deepEqual(body.trigger, { kind: 'once', at: Date.UTC(2027, 0, 15, 8, 0) }, browser);
    // Back again, for editing a stored schedule.
    assert.equal(wallTimeIn(Date.UTC(2027, 6, 15, 7, 0), 'Europe/Amsterdam'), '2027-07-15T09:00', browser);
  }
  process.env.TZ = 'UTC';
  assert.equal(zonedToUtc('2027-01-15T09:00', 'Not/AZone'), null);
  assert.equal(zonedToUtc('', 'UTC'), null);
});

// SPEC-09 C9, scenario 4 (admin model): a wall time in the spring gap is the
// first valid minute after the gap, as the server fires it; a wall time that
// happens twice in the autumn is its first occurrence. Whatever the browser zone.
test('C9: zonedToUtc puts a gap time at the first minute after it and a repeated time at its first occurrence', () => {
  for (const browser of ['UTC', 'America/New_York', 'Asia/Tokyo', 'Europe/Amsterdam']) {
    process.env.TZ = browser;
    // Amsterdam, 2026-03-29: 02:00 CET jumps to 03:00 CEST; 02:00-02:59 does not exist.
    assert.equal(zonedToUtc('2026-03-29T02:00', 'Europe/Amsterdam'), Date.UTC(2026, 2, 29, 1, 0), browser);
    assert.equal(zonedToUtc('2026-03-29T02:30', 'Europe/Amsterdam'), Date.UTC(2026, 2, 29, 1, 0), browser);
    assert.equal(zonedToUtc('2026-03-29T01:59', 'Europe/Amsterdam'), Date.UTC(2026, 2, 29, 0, 59), browser);
    assert.equal(zonedToUtc('2026-03-29T03:00', 'Europe/Amsterdam'), Date.UTC(2026, 2, 29, 1, 0), browser);
    // Amsterdam, 2026-10-25: 03:00 CEST goes back to 02:00 CET; 02:30 happens at 00:30 and 01:30 UTC.
    assert.equal(zonedToUtc('2026-10-25T02:30', 'Europe/Amsterdam'), Date.UTC(2026, 9, 25, 0, 30), browser);
    assert.equal(zonedToUtc('2026-10-25T02:00', 'Europe/Amsterdam'), Date.UTC(2026, 9, 25, 0, 0), browser);
    assert.equal(zonedToUtc('2026-10-25T03:00', 'Europe/Amsterdam'), Date.UTC(2026, 9, 25, 2, 0), browser);
    // Sydney springs forward in October: 2026-10-04 02:00 AEST becomes 03:00 AEDT.
    assert.equal(zonedToUtc('2026-10-04T02:30', 'Australia/Sydney'), Date.UTC(2026, 9, 3, 16, 0), browser);
    // Sydney goes back in April: 2027-04-04 03:00 AEDT becomes 02:00 AEST; 02:30 is first at +11:00.
    assert.equal(zonedToUtc('2027-04-04T02:30', 'Australia/Sydney'), Date.UTC(2027, 3, 3, 15, 30), browser);
    // Kolkata: +05:30 all year.
    assert.equal(zonedToUtc('2026-03-29T09:00', 'Asia/Kolkata'), Date.UTC(2026, 2, 29, 3, 30), browser);
    // Back to the wall time: the gap time shows as 03:00, the time it fires.
    assert.equal(wallTimeIn(zonedToUtc('2026-03-29T02:30', 'Europe/Amsterdam') ?? 0, 'Europe/Amsterdam'), '2026-03-29T03:00', browser);
  }
  process.env.TZ = 'UTC';
});

test('U10: RunDetail stops at a finished state and asks only for lines after the last seq', () => {
  assert.deepEqual([...FINISHED_RUN_STATES].sort(), [...contract.finishedRunStates].sort());
  // SPEC-11 U6: the State filter offers every state the server names.
  assert.deepEqual(RUN_STATES, contract.runStates);
  let calls = 0;
  let seq = 0;
  let state = 'running';
  const lines: { seq: number; text: string }[] = [];
  const answers = [
    { state: 'running', logs: [{ seq: 1, text: 'a' }, { seq: 2, text: 'b' }] },
    { state: 'running', logs: [{ seq: 3, text: 'c' }] },
    { state: 'completed', logs: [{ seq: 4, text: 'd' }] },
  ];
  for (let tick = 0; tick < 10; tick++) {
    const call = nextRunCall('r1', state, seq);
    if (call === null) break;
    assert.deepEqual(call, { action: 'run', id: 'r1', afterSeq: seq, limit: 500 });
    const answer = answers[calls] ?? answers[answers.length - 1]!;
    calls += 1;
    const merged = mergeLogs(lines, answer.logs);
    lines.splice(0, lines.length, ...merged.lines);
    seq = merged.lastSeq;
    state = answer.state;
  }
  // Three calls; none after `completed`.
  assert.equal(calls, 3);
  assert.deepEqual(lines.map((line) => line.text), ['a', 'b', 'c', 'd']);
  // A line sent twice is kept once.
  assert.deepEqual(mergeLogs([{ seq: 1, text: 'a' }], [{ seq: 1, text: 'a' }, { seq: 2, text: 'b' }]).lines.map((l) => l.seq), [1, 2]);
  assert.equal(nextRunCall('r1', 'completed', 0), null);
  // SPEC-11 U6: the log comes a page at a time; a finished run is read on while more lines follow.
  assert.deepEqual(nextRunCall('r1', 'completed', 500, true), { action: 'run', id: 'r1', afterSeq: 500, limit: 500 });
});

test('U8: a schedule is active only with the module on, the kill switch off and a host', () => {
  const on = { module: true, killSwitch: false, host: 'running' as const };
  assert.equal(scheduleStatus(true, on), 'active');
  assert.equal(scheduleStatus(false, on), 'paused');
  assert.equal(scheduleStatus(true, { ...on, module: false }), 'not running: module off');
  assert.equal(scheduleStatus(true, { ...on, killSwitch: true }), 'not running: kill switch');
  assert.equal(scheduleStatus(true, { ...on, host: 'absent' }), 'not running: no host');
  // What the environment did not say is not guessed.
  assert.equal(scheduleStatus(true, { module: true, killSwitch: null, host: null }), 'enabled; host not reported');
});

test('U8: workers say host absent; vendor cells link their source', () => {
  assert.equal(workerHost({ workers: [], host: 'absent' }), 'absent');
  assert.equal(workerHost({ workers: [{}], host: 'running' }), 'running');
  assert.equal(workerHost({ workers: [] }), 'not reported');
  assert.deepEqual(sourceLink('https://docs.example.com/agents'), { href: 'https://docs.example.com/agents', label: 'docs.example.com/agents' });
  assert.deepEqual(sourceLink('run:EVIDENCE-06.md#claude-run'), { href: null, label: 'recorded run EVIDENCE-06.md#claude-run' });
  assert.equal(sourceLink(null), null);
  const { vendors } = vendorRows({ matrix: { capabilities: ['headlessExecution'], vendors: [{ id: 'claude', name: 'Claude Code', capabilities: { headlessExecution: { state: 'supported', source: 'https://docs.example.com/x' } } }] } });
  assert.equal(vendors[0]?.sources.headlessExecution, 'https://docs.example.com/x');
});

test('U12: every action a button sends is one the server knows; run predicates match the server', () => {
  const dir = new URL('./pages/', import.meta.url);
  const used = new Set<string>();
  // The orchestration views, and the lines of other pages that call ax_orchestration.
  const views = ['orchestration.tsx', 'orchestrationEditors.tsx', 'agentTabs.tsx'];
  for (const file of readdirSync(dir).filter((name) => name.endsWith('.tsx'))) {
    const whole = readFileSync(join(dir.pathname, file), 'utf8');
    const source = views.includes(file) ? whole : whole.split('\n').filter((line) => line.includes("'ax_orchestration'")).join('\n');
    // Every `action: …` up to the end of its expression, with every quoted name in it.
    for (const match of source.matchAll(/\baction:\s*([^,}\n]+)/g)) {
      // A name compared against (`row.status === 'active'`) is a value, not an action.
      const sent = match[1]!.replace(/[!=]==\s*'[^']*'/g, '');
      for (const name of sent.matchAll(/'([a-z][A-Za-z]*)'/g)) used.add(name[1]!);
    }
  }
  assert.ok(used.size > 20, `found ${used.size}`);
  const unknown = [...used].filter((action) => !contract.actions.includes(action));
  assert.deepEqual(unknown, []);
  for (const state of CANCELLABLE_RUN_STATES) assert.ok(contract.cancellableRunStates.includes(state), state);
  assert.deepEqual([...CANCELLABLE_RUN_STATES].sort(), [...contract.cancellableRunStates].sort());
});

test('AOO-07-05: a stored schedule opens in the form and saves back with every field it had', () => {
  process.env.TZ = 'UTC';
  const stored = { id: 'nightly', agent: 'fixer', trigger: { kind: 'once', at: Date.UTC(2027, 0, 15, 8, 0) }, timezone: 'Europe/Amsterdam', overlap: 'queue', missed: 'run_once', maxConcurrent: 2, catchUpLimit: 5, prompt: 'go', endAt: 99 };
  const form = scheduleForm(stored);
  assert.equal(form.kind, 'once');
  assert.equal(form.at, '2027-01-15T09:00');
  assert.equal(form.timezone, 'Europe/Amsterdam');
  const cron = scheduleForm({ ...stored, trigger: { kind: 'interval', everySecs: 900 } });
  assert.equal(cron.kind, 'interval');
  assert.equal(cron.everyMinutes, 15);
  // Unedited fields go back as they were.
  const body = editedSchedule(stored, { ...form, prompt: 'changed' });
  // Hidden by overlap queue and missed run_once, they are not checked, but the stored values go back as they were.
  assert.equal(body.maxConcurrent, 2);
  assert.equal(body.catchUpLimit, 5);
  assert.equal(body.endAt, 99);
  assert.equal(body.prompt, 'changed');
  assert.deepEqual(body.trigger, { kind: 'once', at: Date.UTC(2027, 0, 15, 8, 0) });
});

test('AOO-07-05: a new definition is sent with create, a change with the version it starts from', () => {
  assert.deepEqual(saveArgs('scheduleSave', { id: 'a' }, null), { action: 'scheduleSave', body: { id: 'a' }, create: true });
  assert.deepEqual(saveArgs('workflowSave', { id: 'w' }, 3), { action: 'workflowSave', body: { id: 'w' }, basedOn: 3 });
  assert.ok(contract.actions.includes('scheduleSave') && contract.actions.includes('workflowSave') && contract.actions.includes('agentSave'));
});

test('AOO-07-05: exists and conflict refusals say what to do', () => {
  assert.deepEqual(saveRefusal('exists: schedule nightly is stored already; choose another id'),
    { kind: 'exists', message: 'exists: schedule nightly is stored already; choose another id', advice: 'Choose another id.' });
  assert.deepEqual(saveRefusal('conflict: schedule nightly is at version 4; the save was based on version 3. Reload it and compare'),
    { kind: 'conflict', message: 'conflict: schedule nightly is at version 4; the save was based on version 3. Reload it and compare', advice: 'Someone saved a newer version. Reload it, compare, and make the change again.' });
  assert.equal(saveRefusal('orchestration: not allowed').kind, 'other');
});

test('review 1: editing an event schedule keeps the trigger fields the form does not show', () => {
  const stored = {
    id: 'on-commit', agent: 'a', timezone: 'UTC', overlap: 'skip', missed: 'skip', prompt: 'old',
    trigger: { kind: 'event', eventType: 'git.commit', filter: { branch: 'main' }, debounceSecs: 60, cooldownSecs: 30, maxDepth: 2, allowSelf: true },
  };
  const form = { ...scheduleForm(stored), prompt: 'new' };
  const edited = editedSchedule(stored, form);
  assert.deepEqual(edited.trigger, stored.trigger);
  assert.equal(edited.prompt, 'new');
  // A changed event type keeps the other event fields.
  const retyped = editedSchedule(stored, { ...form, eventType: 'git.push' }) as { trigger: Record<string, unknown> };
  assert.equal(retyped.trigger.eventType, 'git.push');
  assert.deepEqual(retyped.trigger.filter, { branch: 'main' });
  // Another kind of trigger starts clean: no event fields on a cron trigger.
  const cron = editedSchedule(stored, { ...form, kind: 'cron', expression: '0 6 * * *' }) as { trigger: Record<string, unknown> };
  assert.deepEqual(cron.trigger, { kind: 'cron', expression: '0 6 * * *' });
});

test('review 1 (U2): with no service holding the lease the lists are degraded and say why', () => {
  assert.equal(hostDegraded({ readiness: { service: 'running' } }), null);
  assert.equal(hostDegraded(null), null);
  assert.equal(hostDegraded({ readiness: {} }), null);
  assert.match(hostDegraded({ readiness: { service: 'absent' } }) ?? '', /orchestration service does not run/);
  // Review 2: with the module off nothing new is recorded, and the off panel says so instead.
  assert.equal(hostDegraded({ module: { enabled: false }, readiness: { service: 'absent' } }), null);
});

test('review 6: a failed refresh keeps the last good read of an agent, its version and module state', () => {
  const good = { text: 'agent', isError: false, structuredContent: { agent: { version: 4, definition: { id: 'a' } }, module: { enabled: false } } };
  const refused = { text: 'orchestration: refused', isError: true, structuredContent: null };
  // A refusal or no answer keeps what was read before; a good answer replaces it.
  assert.equal(keptRead(good.structuredContent, refused), good.structuredContent);
  assert.equal(keptRead(good.structuredContent, null), good.structuredContent);
  const newer = { ...good, structuredContent: { agent: { version: 5, definition: { id: 'a' } } } };
  assert.equal(keptRead(good.structuredContent, newer), newer.structuredContent);
  assert.deepEqual(agentRead(good.structuredContent), { version: 4, definition: { id: 'a' }, moduleOff: true });
  assert.deepEqual(agentRead(newer.structuredContent), { version: 5, definition: { id: 'a' }, moduleOff: false });
  assert.deepEqual(agentRead(null), { version: null, definition: undefined, moduleOff: false });
});

test('review 10: a list read marked with the module off says so, for the schedule and workflow editors', () => {
  assert.equal(readSaysOff({ schedules: [], module: { enabled: false, reason: 'agent orchestration is off for this project' } }), true);
  assert.equal(readSaysOff({ workflows: [], module: { enabled: true } }), false);
  assert.equal(readSaysOff({ workflows: [] }), false);
  assert.equal(readSaysOff(null), false);
});
