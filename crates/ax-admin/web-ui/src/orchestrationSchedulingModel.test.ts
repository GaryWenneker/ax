import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  editedSchedule, eventTypeChoice, eventTypeFromChoice, eventTypesOf, EMPTY_SCHEDULE, KNOWN_EVENT_TYPES, refusedFire, policyWords, scheduleBody, scheduleForm,
  OVERDUE_TEXT, scheduleProblems, scheduleRows, scheduleStatusWithFire, upcomingDays, upcomingOf, weekDays, CUSTOM_EVENT, nextTimesOf, nextUpcoming,
  upcomingWeekEnd, upcomingInWeek, upcomingCappedInWeek, scheduleSendBody, NOT_FIRING, noFireTimeText, calendar, previewTimesOf, lastFireOf, restoredAsLoading, upcomingPassed, zoneOptions, currentPreview, previewKeyOf, heldBack, legacyEventTypeNote, when, zonedToUtc, zoneReadable, CALENDAR_HINT,
  FINISHED, finishedStatus, nextRunNote, finishedText, planningNotFiring, unplannedText,
} from './orchestrationModel.ts';
import { filterValues } from './dataTableModel.ts';
import { eventDetailOf, eventQuery, eventRows, runsFilterOf, EVENT_OUTCOMES } from './orchestrationPagesModel.ts';

// SPEC-09 09-D (admin): the schedule editor per kind (U1, G2), C2, plain language (U4, G9),
// blocking reasons (U7, G20), upcoming times (U3, G7, G8) and the Events page (U5, G12, G13).

const base = { ...EMPTY_SCHEDULE, id: 'on-deploy', agent: 'fixer' };

test('C2: a new schedule runs once after a missed time; a stored one keeps its value', () => {
  assert.equal(EMPTY_SCHEDULE.missed, 'runOnce');
  assert.equal(scheduleForm({ id: 'a', agent: 'b', trigger: { kind: 'cron', expression: '0 6 * * *' } }).missed, 'runOnce');
  assert.equal(scheduleForm({ id: 'a', agent: 'b', trigger: { kind: 'cron', expression: '0 6 * * *' }, missed: 'skip' }).missed, 'skip');
});

test('U1: an event form with every field becomes the stored trigger and comes back the same', () => {
  const form = {
    ...base, kind: 'event' as const, eventType: 'custom.deploy',
    filter: [{ key: 'env', value: 'prod' }, { key: 'repo.branch', value: 'main' }],
    debounceSecs: '30', maxWaitSecs: '300', cooldownSecs: '600', maxDepth: '2', allowSelf: true, maxAgeSecs: '7200',
    maxRunsPerHour: '4', priority: '5', timezone: 'Europe/Amsterdam', startAt: '2027-01-15T09:00', endAt: '2027-02-15T09:00',
  };
  const body = scheduleBody(form);
  assert.deepEqual(body.trigger, {
    kind: 'event', eventType: 'custom.deploy', filter: { env: 'prod', 'repo.branch': 'main' },
    debounceSecs: 30, maxWaitSecs: 300, cooldownSecs: 600, maxDepth: 2, allowSelf: true, maxAgeSecs: 7200,
  });
  assert.equal(body.maxRunsPerHour, 4);
  assert.equal(body.priority, 5);
  assert.equal(body.startAt, Date.UTC(2027, 0, 15, 8, 0));
  assert.equal(body.endAt, Date.UTC(2027, 1, 15, 8, 0));
  assert.equal(body.missed, 'runOnce');
  assert.ok(!('maxConcurrent' in body) && !('catchUpLimit' in body), 'unset fields are left to the server');
  const back = scheduleForm(body);
  assert.deepEqual(back, form);
});

test('U1: empty optional fields are left out, so the server defaults apply', () => {
  const body = scheduleBody({ ...base, kind: 'event', eventType: 'git.commit' });
  assert.deepEqual(body.trigger, { kind: 'event', eventType: 'git.commit' });
  for (const key of ['maxRunsPerHour', 'maxConcurrent', 'catchUpLimit', 'priority', 'startAt', 'endAt']) assert.ok(!(key in body), key);
  // A time trigger carries no event field.
  assert.deepEqual(scheduleBody({ ...base, debounceSecs: '30', filter: [{ key: 'a', value: 'b' }] }).trigger, { kind: 'cron', expression: '*/30 * * * *' });
  const parallel = scheduleBody({ ...base, overlap: 'parallel', maxConcurrent: '3', missed: 'catchUp', catchUpLimit: '7' });
  assert.equal(parallel.maxConcurrent, 3);
  assert.equal(parallel.catchUpLimit, 7);
});

test('U1: an edit keeps the fields the form does not show, and a cleared field is cleared', () => {
  process.env.TZ = 'UTC';
  const stored = {
    id: 'on-commit', agent: 'a', timezone: 'Europe/Amsterdam', overlap: 'skip', missed: 'skip', prompt: 'old', maxConcurrent: 2, catchUpLimit: 5,
    maxRunsPerHour: 6, startAt: 1_800_000_000_123,
    trigger: { kind: 'event', eventType: 'git.commit', filter: { branch: 'main' }, debounceSecs: 60, cooldownSecs: 30, maxDepth: 2 },
  };
  const form = scheduleForm(stored);
  // Unchanged, the start keeps its milliseconds (the form shows minutes), and the policy fields
  // that overlap skip and missed skip hide go back as stored (AOO-07-05).
  assert.deepEqual(editedSchedule(stored, form), stored);
  const cleared = editedSchedule(stored, { ...form, maxRunsPerHour: '', debounceSecs: '', filter: [] }) as Record<string, unknown> & { trigger: Record<string, unknown> };
  assert.ok(!('maxRunsPerHour' in cleared));
  assert.deepEqual(cleared.trigger, { kind: 'event', eventType: 'git.commit', cooldownSecs: 30, maxDepth: 2 });
  // A field the policy hides is kept as stored: the user cannot see it, so cannot have cleared it.
  assert.equal(cleared.maxConcurrent, 2);
});

test('U2 mirrored: the form names each field outside its bounds', () => {
  const event = { ...base, kind: 'event' as const, eventType: 'git.commit' };
  assert.deepEqual(scheduleProblems(event), []);
  assert.deepEqual(scheduleProblems({ ...event, eventType: 'git.push' }),
    ['Event type (eventType) is one of the types ax records, or custom.<name> with a-z, 0-9, dot, dash and underscore.']);
  assert.deepEqual(scheduleProblems({ ...event, eventType: 'custom.' }),
    ['Event type (eventType) is one of the types ax records, or custom.<name> with a-z, 0-9, dot, dash and underscore.']);
  assert.deepEqual(scheduleProblems({ ...event, eventType: 'custom.deploy-1' }), []);
  assert.deepEqual(scheduleProblems({ ...event, filter: [{ key: 'a b', value: 'x' }] }), ['Filter key "a b" is 1 to 64 of A-Z, a-z, 0-9, underscore, dot and dash.']);
  assert.deepEqual(scheduleProblems({ ...event, filter: [{ key: '', value: 'x' }] }), ['A filter row needs a key.']);
  assert.deepEqual(scheduleProblems({ ...event, filter: [{ key: 'a', value: '1' }, { key: 'a', value: '2' }] }), ['Filter key "a" is used twice.']);
  assert.deepEqual(scheduleProblems({ ...event, filter: [{ key: 'a', value: 'x'.repeat(257) }] }), ['Filter value of "a" is at most 256 characters.']);
  assert.deepEqual(scheduleProblems({ ...event, filter: Array.from({ length: 17 }, (_, i) => ({ key: `k${i}`, value: 'v' })) }), ['Filter (filter) has at most 16 rows.']);
  assert.deepEqual(scheduleProblems({ ...event, maxDepth: '0' }), ['Max depth (maxDepth) is a whole number from 1 to 10.']);
  assert.deepEqual(scheduleProblems({ ...event, maxDepth: '2.5' }), ['Max depth (maxDepth) is a whole number from 1 to 10.']);
  assert.deepEqual(scheduleProblems({ ...event, debounceSecs: '86401' }), ['Debounce (debounceSecs) is a whole number from 0 to 86400.']);
  assert.deepEqual(scheduleProblems({ ...event, cooldownSecs: '-1' }), ['Cooldown (cooldownSecs) is a whole number from 0 to 86400.']);
  assert.deepEqual(scheduleProblems({ ...event, debounceSecs: '60', maxWaitSecs: '30' }), ['Max wait (maxWaitSecs) is a whole number from 60 to 864000.']);
  assert.deepEqual(scheduleProblems({ ...event, maxAgeSecs: '0' }), ['Max age (maxAgeSecs) is a whole number from 1 to 604800.']);
  assert.deepEqual(scheduleProblems({ ...event, maxRunsPerHour: '3601' }), ['Runs per hour (maxRunsPerHour) is a whole number from 1 to 3600.']);
  assert.deepEqual(scheduleProblems({ ...base, overlap: 'parallel', maxConcurrent: '0' }), ['At the same time (maxConcurrent) is a whole number from 1 to 100.']);
  assert.deepEqual(scheduleProblems({ ...base, missed: 'catchUp', catchUpLimit: '51' }), ['Catch-up limit (catchUpLimit) is a whole number from 0 to 50.']);
  assert.deepEqual(scheduleProblems({ ...base, priority: 'high' }), ['Priority (priority) is a whole number.']);
  assert.deepEqual(scheduleProblems({ ...base, priority: '-3' }), []);
  assert.deepEqual(scheduleProblems({ ...base, startAt: '2027-02-01T09:00', endAt: '2027-01-01T09:00' }), ['End (endAt) is after the start (startAt).']);
  // Event fields of another kind are not checked: they are not sent.
  assert.deepEqual(scheduleProblems({ ...base, maxDepth: '0' }), []);
});

test('G13: the event type is a known type or a labelled custom one', () => {
  assert.deepEqual([...KNOWN_EVENT_TYPES], ['run.completed', 'run.failed', 'spec.updated', 'spec.approved', 'plan.updated', 'plan.approved', 'memory.changed', 'git.commit']);
  assert.deepEqual(eventTypeChoice('git.commit'), { choice: 'git.commit', customName: '' });
  assert.deepEqual(eventTypeChoice('custom.deploy'), { choice: CUSTOM_EVENT, customName: 'deploy' });
  assert.deepEqual(eventTypeChoice('custom.'), { choice: CUSTOM_EVENT, customName: '' });
  assert.equal(eventTypeFromChoice(CUSTOM_EVENT, 'deploy'), 'custom.deploy');
  assert.equal(eventTypeFromChoice('spec.updated', 'ignored'), 'spec.updated');
  const read = eventTypesOf({ types: [{ type: 'git.commit', description: 'ax records it for each new commit', reserved: true }], custom: 'custom.<name>, recorded with ax event emit' });
  assert.deepEqual(read, { types: [{ type: 'git.commit', description: 'ax records it for each new commit', reserved: true }], custom: 'custom.<name>, recorded with ax event emit' });
  assert.deepEqual(eventTypesOf(null), { types: [], custom: '' });
});

test('U4: the table shows the server description; tokens only as a fallback', () => {
  const rows = scheduleRows({ schedules: [{
    schedule: { id: 's', agent: 'a', trigger: { kind: 'cron', expression: '0 9 * * 1-5' }, timezone: 'Europe/Amsterdam', overlap: 'skip', missed: 'runOnce' },
    enabled: true, version: 1,
    description: { trigger: 'Weekdays at 09:00 (Europe/Amsterdam)', overlap: 'If a run is still going: skip this one.', missed: 'If ax was off at a fire time: run once when back.', clockChanges: null, window: null, text: 'Weekdays at 09:00 (Europe/Amsterdam). If a run is still going: skip this one. If ax was off at a fire time: run once when back.' },
  }] });
  assert.equal(rows[0]?.trigger, 'Weekdays at 09:00 (Europe/Amsterdam)');
  assert.equal(rows[0]?.overlap, 'skip this one');
  assert.equal(rows[0]?.missed, 'run once when back');
  assert.match(String(rows[0]?.description), /^Weekdays at 09:00/);
  assert.equal(policyWords('An event older than 1 hour when ax handles it is not acted on.'), 'An event older than 1 hour when ax handles it is not acted on.');
});

test('U7, G20: a refused last fire reads "Not firing" with what to do, never "active"', () => {
  const ctx = { module: true, killSwitch: false, host: 'running' as const };
  const refused = { at: 5, outcome: 'refused', reason: 'agent e2e-x is disabled', runId: null, notFiring: null };
  assert.deepEqual(refusedFire(refused), { status: 'Not firing', sentence: 'Not firing: agent e2e-x is disabled', advice: 'Enable the agent, or pause this schedule.' });
  assert.equal(scheduleStatusWithFire(true, ctx, refused), 'Not firing');
  assert.equal(scheduleStatusWithFire(false, ctx, refused), 'paused');
  assert.equal(scheduleStatusWithFire(true, { ...ctx, killSwitch: true }, refused), 'not running: kill switch');
  assert.equal(scheduleStatusWithFire(true, ctx, { ...refused, outcome: 'started', reason: 'run r is queued', runId: 'r' }), 'active');
  assert.equal(scheduleStatusWithFire(true, ctx, null), 'active');
  // Review 09-1 finding 3: a throttle is not a refusal; expired and outside_window are never a last fire.
  for (const outcome of ['rate_limited', 'cooldown', 'expired', 'outside_window']) assert.equal(refusedFire({ ...refused, outcome }), null, outcome);
  assert.match(refusedFire({ ...refused, reason: 'over budget: the daily limit is reached' })?.advice ?? '', /Budgets/);
  assert.match(refusedFire({ ...refused, reason: 'orchestration is off: kill switch is on' })?.advice ?? '', /kill switch/);
  assert.match(refusedFire({ ...refused, reason: 'something else' })?.advice ?? '', /pause this schedule/);
  for (const outcome of ['started', 'skipped', 'missed']) assert.equal(refusedFire({ ...refused, outcome }), null, outcome);
  const rows = scheduleRows({ schedules: [{ schedule: { id: 's', agent: 'a', trigger: { kind: 'manual' } }, enabled: true, version: 1, lastFire: { at: 9, outcome: 'refused', reason: 'agent a is disabled', runId: null } }] });
  assert.equal(rows[0]?.lastOutcome, 'refused');
  assert.equal(rows[0]?.lastReason, 'agent a is disabled');
  assert.equal(rows[0]?.lastFireAt, 9);
  assert.equal(rows[0]?.lastRunId, null);
});

const amsterdam = (at: number, local: string, offset: string, dstShift: boolean, id = 'nightly') => ({
  scheduleId: id, agent: 'writer', at, atUtc: new Date(at).toISOString().replace('.000', ''), local, timezone: 'Europe/Amsterdam', offset, dstShift,
  trigger: 'Every day at 02:30 (Europe/Amsterdam)', overlap: 'If a run is still going: skip this one.', missed: 'If ax was off at a fire time: run once when back.',
});

test('U3, G8: upcoming times group per viewer day with the authoritative time and a worded clock-change mark', () => {
  // Amsterdam 2026-03-29: 02:30 does not exist; the fire is at 03:00 +02:00 (01:00 UTC).
  const raw = { from: Date.UTC(2026, 2, 28), to: Date.UTC(2026, 2, 30), capped: false, cap: 500, entries: [
    amsterdam(Date.UTC(2026, 2, 28, 1, 30), '2026-03-28 02:30 +01:00 Europe/Amsterdam', '+01:00', false),
    amsterdam(Date.UTC(2026, 2, 29, 1, 0), '2026-03-29 03:00 +02:00 Europe/Amsterdam', '+02:00', true),
    amsterdam(Date.UTC(2026, 2, 29, 9, 15), '2026-03-29 11:15 +02:00 Europe/Amsterdam', '+02:00', false, 'hourly'),
  ] };
  const read = upcomingOf(raw);
  assert.equal(read.entries.length, 3);
  assert.equal(read.capped, false);
  const days = upcomingDays(read.entries, 'America/New_York');
  // New York (-04:00 after its own change on 8 March): 21:30 on the 27th, 21:00 on the 28th, 05:15 on the 29th.
  assert.deepEqual(days.map((day) => [day.key, day.label, day.times.map((t) => t.viewerTime)]), [
    ['2026-03-27', 'Fri 27 Mar', ['21:30']],
    ['2026-03-28', 'Sat 28 Mar', ['21:00']],
    ['2026-03-29', 'Sun 29 Mar', ['05:15']],
  ]);
  const shifted = days[1]!.times[0]!;
  assert.equal(shifted.authoritative, '2026-03-29 03:00 +02:00 Europe/Amsterdam');
  assert.equal(shifted.utc, '2026-03-29T01:00:00Z');
  assert.equal(shifted.dst, 'Clock change: Europe/Amsterdam is now at +02:00');
  assert.equal(days[0]!.times[0]!.dst, null);
  assert.equal(shifted.policies, 'If a run is still going: skip this one. If ax was off at a fire time: run once when back.');
  assert.deepEqual(upcomingOf({ entries: 'nope' }), { entries: [], capped: false, cap: 0, unplanned: [] });
});

// SPEC-09 09-E: the Overview's next runs are the first upcoming times, each with its day, your time and the schedule's clock.
test('U3: the next upcoming times are the first in order, each with its day in your zone and the schedule\'s own clock', () => {
  const read = upcomingOf({ entries: [
    amsterdam(Date.UTC(2026, 2, 29, 9, 15), '2026-03-29 11:15 +02:00 Europe/Amsterdam', '+02:00', false, 'hourly'),
    amsterdam(Date.UTC(2026, 2, 28, 1, 30), '2026-03-28 02:30 +01:00 Europe/Amsterdam', '+01:00', false),
    amsterdam(Date.UTC(2026, 2, 29, 1, 0), '2026-03-29 03:00 +02:00 Europe/Amsterdam', '+02:00', true),
  ] });
  const next = nextUpcoming(read.entries, 2, 'America/New_York');
  assert.deepEqual(next.map((t) => [t.day, t.viewerTime, t.authoritative, t.scheduleId]), [
    ['Fri 27 Mar', '21:30', '2026-03-28 02:30 +01:00 Europe/Amsterdam', 'nightly'],
    ['Sat 28 Mar', '21:00', '2026-03-29 03:00 +02:00 Europe/Amsterdam', 'nightly'],
  ]);
  assert.equal(next[1]!.dst, 'Clock change: Europe/Amsterdam is now at +02:00');
  assert.equal(next[0]!.trigger, 'Every day at 02:30 (Europe/Amsterdam)');
  assert.equal(next[0]!.policies, 'If a run is still going: skip this one. If ax was off at a fire time: run once when back.');
  assert.equal(nextUpcoming(read.entries, 10, 'UTC').length, 3);
  assert.deepEqual(nextUpcoming([], 10, 'UTC'), []);
});

// SPEC-09 G8: one schedule's next fire times, with the schedule's own clock when the server gives it.
test('G8: the next fire times of one schedule read the entries, or the bare times of an older server', () => {
  assert.deepEqual(nextTimesOf({ times: [5, 6], entries: [{ at: 5, local: '2026-03-28 02:30 +01:00 Europe/Amsterdam' }, { at: 'x' }, { at: 6 }] }), [
    { at: 5, local: '2026-03-28 02:30 +01:00 Europe/Amsterdam', overdue: false }, { at: 6, local: '', overdue: false },
  ]);
  assert.deepEqual(nextTimesOf({ times: [5, 'x', 6] }), [{ at: 5, local: '', overdue: false }, { at: 6, local: '', overdue: false }]);
  assert.deepEqual(nextTimesOf(null), []);
  assert.deepEqual(nextTimesOf({ entries: 'no' }), []);
});

test('U3: the week calendar has seven days from the first, empty days included', () => {
  const read = upcomingOf({ entries: [amsterdam(Date.UTC(2026, 2, 29, 1, 0), '2026-03-29 03:00 +02:00 Europe/Amsterdam', '+02:00', true)] });
  const week = weekDays(Date.UTC(2026, 2, 27, 12), read.entries, 'UTC');
  assert.deepEqual(week.map((day) => day.key), ['2026-03-27', '2026-03-28', '2026-03-29', '2026-03-30', '2026-03-31', '2026-04-01', '2026-04-02']);
  assert.deepEqual(week.map((day) => day.times.length), [0, 0, 1, 0, 0, 0, 0]);
  assert.equal(week[2]!.times[0]!.viewerTime, '01:00');
});

test('U5, G12: an event row has the source label, correlation, cause and the outcome summary', () => {
  const rows = eventRows({ events: [{
    id: 'e1', type: 'custom.deploy', source: 'ci', external: true, sourceLabel: 'external: ci', at: 5, correlationId: 'corr-1', causationRun: 'run-1234567890', originAgent: 'fixer',
    depth: 1, payload: { env: 'prod' }, processed: true, outcomeCounts: { started: 1, cooldown: 1 }, outcomeSummary: '2 schedules: 1 cooldown, 1 started',
  }] });
  assert.deepEqual(rows[0], {
    id: 'e1', type: 'custom.deploy', source: 'external: ci', at: 5, correlation: 'corr-1', origin: 'fixer (run run-1234)', causeRun: 'run-1234567890',
    depth: 1, outcome: '2 schedules: 1 cooldown, 1 started', payload: '{"env":"prod"}',
  });
  // An older answer without a label or summary still reads, and says what it does not know.
  const old = eventRows({ events: [{ id: 'e2', type: 't', source: 's', at: 1, payload: null, processed: false, depth: 0, correlationId: 'c' }] })[0];
  assert.equal(old?.source, 's');
  assert.equal(old?.origin, null);
  assert.equal(old?.outcome, 'waiting to be handled');
  assert.deepEqual(eventRows(null), []);
});

test('U5: the event detail has one row per listening schedule with its run', () => {
  const detail = eventDetailOf({
    id: 'e1', type: 'custom.x', source: 'e2e', external: true, sourceLabel: 'external: e2e', at: 5, correlationId: 'c', causationRun: null, originAgent: null, depth: 0,
    payload: { a: 1 }, processed: true,
    rows: [
      { scheduleId: 'on-x', agent: 'writer', outcome: 'started', reason: 'run r1 is queued', runId: 'r1', recorded: true, at: 6 },
      { scheduleId: 'paused-x', agent: 'writer', outcome: 'paused', reason: 'the schedule is paused', runId: null, recorded: false, at: null },
    ],
  });
  assert.equal(detail.source, 'external: e2e');
  assert.equal(detail.correlation, 'c');
  assert.equal(detail.payload, '{\n  "a": 1\n}');
  assert.deepEqual(detail.rows.map((row) => [row.schedule, row.outcome, row.runId]), [['on-x', 'started', 'r1'], ['paused-x', 'paused', null]]);
  assert.equal(eventDetailOf(null).rows.length, 0);
});

test('U5: the event filters go to the server, empty ones left out', () => {
  assert.deepEqual(eventQuery({ type: ' custom.x ', outcome: '', correlation: '', fromRun: '' }, 200), { action: 'events', limit: 200, type: 'custom.x' });
  assert.deepEqual(eventQuery({ type: '', outcome: 'refused', correlation: 'c', fromRun: 'r' }, 50), { action: 'events', limit: 50, outcome: 'refused', correlation: 'c', fromRun: 'r' });
  for (const outcome of ['started', 'skipped', 'refused', 'rate_limited', 'cooldown', 'expired', 'outside_window', 'self_trigger', 'too_deep', 'pending']) assert.ok(EVENT_OUTCOMES.includes(outcome), outcome);
});

test('U5: the runs page reads a run, an event or a correlation from its address', () => {
  assert.deepEqual(runsFilterOf('event:e1'), { args: { event: 'e1' }, label: 'Runs started by event e1', run: null });
  assert.deepEqual(runsFilterOf('correlation:c 1'), { args: { correlation: 'c 1' }, label: 'Runs with correlation c 1', run: null });
  assert.deepEqual(runsFilterOf('run:r1'), { args: {}, label: null, run: 'r1' });
  assert.deepEqual(runsFilterOf(null), { args: {}, label: null, run: null });
  assert.deepEqual(runsFilterOf('nonsense'), { args: {}, label: null, run: null });
});

// ---- Review 09 round 1 ----

test('review 09-1 finding 2, review 09-3 U7: a refused last fire is "Not firing" with the server\'s sentence; no last fire says nothing', () => {
  const ctx = { module: true, killSwitch: false, host: 'running' as const };
  const notFiring = 'Not firing: agent e2e-x is disabled — enable it or pause this schedule';
  const refused = { at: Date.UTC(2026, 11, 4, 9, 30), outcome: 'refused', reason: 'agent e2e-x is disabled', runId: null, notFiring };
  assert.deepEqual(refusedFire(refused), { status: 'Not firing', sentence: notFiring, advice: null });
  assert.equal(scheduleStatusWithFire(true, ctx, refused), 'Not firing');
  // Without a time the sentence is the same: the drawer says the time beside it.
  assert.equal(refusedFire({ ...refused, at: null })?.sentence, notFiring);
  // Precedence: paused, module off, kill switch and no host come first.
  assert.equal(scheduleStatusWithFire(false, ctx, refused), 'paused');
  assert.equal(scheduleStatusWithFire(true, { ...ctx, module: false }, refused), 'not running: module off');
  assert.equal(scheduleStatusWithFire(true, { ...ctx, killSwitch: true }, refused), 'not running: kill switch');
  assert.equal(scheduleStatusWithFire(true, { ...ctx, host: 'absent' }, refused), 'not running: no host');
  // The server clears lastFire on a save or resume: no last fire is no blocking status.
  assert.equal(scheduleStatusWithFire(true, ctx, null), 'active');
  assert.equal(scheduleStatusWithFire(true, { ...ctx, host: null }, null), 'enabled; host not reported');
});

test('review 09-1 finding 3: only refused blocks; cooldown and maxRunsPerHour hold a fire back, said as a neutral note', () => {
  const ctx = { module: true, killSwitch: false, host: 'running' as const };
  const fire = { at: 5, outcome: 'cooldown', reason: 'inside the cooldown of 600 seconds', runId: null };
  for (const outcome of ['cooldown', 'rate_limited', 'missed', 'skipped', 'started', 'expired', 'outside_window']) {
    assert.equal(refusedFire({ ...fire, outcome }), null, outcome);
    assert.equal(scheduleStatusWithFire(true, ctx, { ...fire, outcome }), 'active', outcome);
  }
  assert.equal(heldBack(fire), 'Last fire held back by cooldown: inside the cooldown of 600 seconds');
  assert.equal(heldBack({ ...fire, outcome: 'rate_limited', reason: '12 runs in the last hour' }), 'Last fire held back by maxRunsPerHour: 12 runs in the last hour');
  for (const outcome of ['refused', 'started', 'skipped', 'missed']) assert.equal(heldBack({ ...fire, outcome }), null, outcome);
  assert.equal(heldBack(null), null);
});

test('review 09-1 finding 4: the seventh day of your zone ends at the midnight that starts the eighth', () => {
  // 19:00 on Fri 4 Dec in Tokyo: midnight that starts Fri 11 Dec in Tokyo.
  assert.equal(upcomingWeekEnd(Date.UTC(2026, 11, 4, 10, 0, 30), 'Asia/Tokyo'), Date.UTC(2026, 11, 10, 15, 0));
  // Across a clock change the seventh day still ends at local midnight (Amsterdam, 29 Mar 2026).
  assert.equal(upcomingWeekEnd(Date.UTC(2026, 2, 25, 12), 'Europe/Amsterdam'), Date.UTC(2026, 3, 1, 0) - 2 * 3_600_000);
});

const upcomingAt = (at: number) => ({ scheduleId: 's', agent: 'a', at, atUtc: '', local: '', timezone: 'Asia/Tokyo', offset: '+09:00', dstShift: false, trigger: '', overlap: '', missed: '' });
const timesIn = (days: readonly { times: readonly unknown[] }[]) => days.reduce((n, day) => n + day.times.length, 0);

test('review 09-2 finding 1: a 0 0 * * * fire at the end of the seventh day is in neither the list nor the week', () => {
  // 19:00:30 on Fri 4 Dec in Tokyo. The server's default window is now to seven days later.
  const now = Date.UTC(2026, 11, 4, 10, 0, 30);
  // `0 0 * * *` in Tokyo: each local midnight of the server's window, the last the one that starts the eighth day.
  const answer = Array.from({ length: 7 }, (_, i) => upcomingAt(Date.UTC(2026, 11, 4, 15) + i * 86_400_000));
  assert.ok(answer.at(-1)!.at <= now + 7 * 86_400_000);
  const shown = upcomingInWeek(answer, now, 'Asia/Tokyo');
  assert.equal(shown.length, 6);
  assert.ok(shown.every((entry) => entry.at < upcomingWeekEnd(now, 'Asia/Tokyo')));
  assert.equal(timesIn(upcomingDays(shown, 'Asia/Tokyo')), 6);
  assert.equal(timesIn(weekDays(now, shown, 'Asia/Tokyo')), 6, 'the week holds every time the list holds');
});

test('review 09-2 findings 2 and 4: one read serves every minute; a passed time is dropped at render, and the list and the week agree', () => {
  const read = Date.UTC(2026, 11, 4, 10, 0, 30);
  const answer = [upcomingAt(read + 30_000), upcomingAt(read + 90_000), upcomingAt(Date.UTC(2026, 11, 10, 14, 59)), upcomingAt(Date.UTC(2026, 11, 10, 15, 0))];
  // Read at 19:00:30; shown two minutes later: the first two have passed.
  const later = read + 120_000;
  const shown = upcomingInWeek(answer, later, 'Asia/Tokyo');
  assert.deepEqual(shown.map((entry) => entry.at), [Date.UTC(2026, 11, 10, 14, 59)]);
  assert.equal(timesIn(upcomingDays(shown, 'Asia/Tokyo')), timesIn(weekDays(later, shown, 'Asia/Tokyo')));
  // A time at now is not passed.
  assert.equal(upcomingInWeek([upcomingAt(later)], later, 'Asia/Tokyo').length, 1);
  // The server's default end (now + 7 days) is never before the end of the seventh day in a zone without
  // a clock change: today's midnight is at or before now.
  for (const at of [Date.UTC(2026, 11, 4, 15, 0), Date.UTC(2026, 11, 5, 14, 59, 59)]) assert.ok(upcomingWeekEnd(at, 'Asia/Tokyo') <= at + 7 * 86_400_000);
});

test('review 09-1 finding 5, review 09-2 finding 5: no next fire time is said by trigger kind and by its end', () => {
  const now = Date.UTC(2026, 11, 4, 10);
  assert.equal(noFireTimeText('once'), 'No fire time left: the once time has passed.');
  // Past its end.
  assert.equal(noFireTimeText('cron', now - 1, now), 'No fire time left: it is after its end (endAt).');
  assert.equal(noFireTimeText('interval', now, now), 'No fire time left: it is after its end (endAt).');
  // No end, or an end still ahead: a cron that never matches (`0 0 30 2 *`) or a start far ahead.
  assert.equal(noFireTimeText('cron', null, now), 'No fire time in the coming period.');
  assert.equal(noFireTimeText('cron'), 'No fire time in the coming period.');
  assert.equal(noFireTimeText('interval', now + 86_400_000, now), 'No fire time in the coming period.');
  for (const kind of ['event', 'startup', 'manual']) assert.equal(noFireTimeText(kind), 'No fire time of its own: it runs on an event, at startup or when triggered.', kind);
  const rows = scheduleRows({ schedules: [
    { schedule: { id: 's', agent: 'a', trigger: { kind: 'once', at: 5 } }, enabled: true, version: 1 },
    { schedule: { id: 'e', agent: 'a', trigger: { kind: 'cron', expression: '0 0 30 2 *' }, endAt: now - 1 }, enabled: true, version: 1 },
  ] });
  assert.equal(rows[0]?.kind, 'once');
  assert.equal(rows[0]?.endAt, null);
  assert.equal(rows[1]?.endAt, now - 1);
});

test('review 09-2 finding 6, review 09-3 U7: the status a filter groups on is "Not firing"; the server\'s sentence is its detail', () => {
  const ctx = { module: true, killSwitch: false, host: 'running' as const };
  const a = { at: Date.UTC(2026, 11, 4, 9, 30), outcome: 'refused', reason: 'agent a is disabled', runId: null, notFiring: 'Not firing: agent a is disabled — enable it or pause this schedule' };
  const b = { at: Date.UTC(2026, 11, 3, 8, 0), outcome: 'refused', reason: 'over budget: the daily limit is reached', runId: null, notFiring: null };
  assert.equal(NOT_FIRING, 'Not firing');
  assert.equal(scheduleStatusWithFire(true, ctx, a), scheduleStatusWithFire(true, ctx, b));
  assert.equal(refusedFire(a)?.status, NOT_FIRING);
  assert.equal(refusedFire(b)?.sentence, 'Not firing: over budget: the daily limit is reached');
  assert.match(refusedFire(b)?.advice ?? '', /Budgets/);
  // Precedence stays: paused and the kill switch come first.
  assert.equal(scheduleStatusWithFire(false, ctx, a), 'paused');
  assert.equal(scheduleStatusWithFire(true, { ...ctx, killSwitch: true }, a), 'not running: kill switch');
});

test('review 09-1 finding 6: a field the policy hides is not checked; a new value is not sent, a stored one is kept', () => {
  const hidden = { ...base, overlap: 'skip', maxConcurrent: '0', missed: 'runOnce', catchUpLimit: '99' };
  assert.deepEqual(scheduleProblems(hidden), []);
  const body = scheduleBody(hidden);
  assert.ok(!('maxConcurrent' in body) && !('catchUpLimit' in body));
  // Shown, they are checked and sent.
  assert.deepEqual(scheduleProblems({ ...hidden, overlap: 'parallel' }), ['At the same time (maxConcurrent) is a whole number from 1 to 100.']);
  assert.equal(scheduleBody({ ...hidden, overlap: 'parallel', maxConcurrent: '3' }).maxConcurrent, 3);
  assert.equal(scheduleBody({ ...hidden, missed: 'catchUp', catchUpLimit: '7' }).catchUpLimit, 7);
  // An edit keeps a stored value the form hides, unchecked and unchanged, even when the hidden text was edited (AOO-07-05).
  const stored = { id: 'on-commit', agent: 'a', trigger: { kind: 'cron', expression: '0 6 * * *' }, timezone: 'UTC', overlap: 'queue', missed: 'skip', prompt: 'p', maxConcurrent: 2, catchUpLimit: 5 };
  const edited = editedSchedule(stored, { ...scheduleForm(stored), maxConcurrent: '0', catchUpLimit: '' });
  assert.equal(edited.maxConcurrent, 2);
  assert.equal(edited.catchUpLimit, 5);
  assert.deepEqual(scheduleProblems({ ...scheduleForm(stored), maxConcurrent: '0' }), []);
  const shown = editedSchedule({ ...stored, overlap: 'parallel', missed: 'catchUp' }, scheduleForm({ ...stored, overlap: 'parallel', missed: 'catchUp' }));
  assert.equal(shown.maxConcurrent, 2);
  assert.equal(shown.catchUpLimit, 5);
});

test('review 09-1 finding 6: a stored legacy event type is said as no longer accepted, never shown as custom.<it>', () => {
  assert.deepEqual(eventTypeChoice('deploy'), { choice: 'deploy', customName: '', legacy: true });
  assert.equal(legacyEventTypeNote('deploy'), 'The stored type deploy is no longer accepted: change it to one of the types ax records or to custom.<name>.');
  for (const type of ['git.commit', 'custom.deploy', 'custom.']) {
    assert.equal(legacyEventTypeNote(type), null, type);
    assert.notEqual(eventTypeChoice(type).legacy, true, type);
  }
  assert.ok(scheduleProblems({ ...base, kind: 'event', eventType: 'deploy' }).length > 0, 'it cannot be saved as it is');
});

test('review 09-1 finding 7: the outcome filter offers every outcome the server stores for an event', () => {
  // crates/ax-orchestrator/src/events.rs: refusal(), ignore(), fire_event(), the debounce path and fire_outcome().
  const stored = ['started', 'skipped', 'refused', 'rate_limited', 'cooldown', 'expired', 'outside_window', 'self_trigger', 'too_deep', 'pending', 'debounced'];
  assert.deepEqual([...EVENT_OUTCOMES].sort(), [...stored].sort());
});

test('review 09-1 finding 8: a preview asked for an earlier version of the form is not the preview of the form', () => {
  const form = { ...base, kind: 'cron' as const, expression: '0 6 * * *' };
  const held = { key: previewKeyOf(form), times: [1, 2], error: null };
  assert.equal(currentPreview(held, form), held);
  assert.equal(currentPreview(held, { ...form, expression: '0 7 * * *' }), null);
  assert.equal(currentPreview(held, { ...form, prompt: 'changed' }), null);
  assert.equal(currentPreview(null, form), null);
});

// ---- Review 09 round 3 ----

test('review 09-3 G8/U3: the editor preview shows each time in your zone and on the schedule\'s clock, the calendar by the schedule\'s date', () => {
  // 23:30 UTC on 4 Dec 2026 is 08:30 on 5 Dec in Tokyo; 01:00 UTC on 5 Dec is 10:00 on 5 Dec in Tokyo.
  const late = Date.UTC(2026, 11, 4, 23, 30);
  const early = Date.UTC(2026, 11, 5, 1, 0);
  const next = Date.UTC(2026, 11, 6, 0, 0);
  assert.deepEqual(previewTimesOf([late, early], 'Asia/Tokyo'), [
    { at: late, local: '2026-12-05 08:30 +09:00 Asia/Tokyo' }, { at: early, local: '2026-12-05 10:00 +09:00 Asia/Tokyo' },
  ]);
  assert.deepEqual(previewTimesOf([late], 'Europe/Amsterdam'), [{ at: late, local: '2026-12-05 00:30 +01:00 Europe/Amsterdam' }]);
  assert.deepEqual(previewTimesOf([late], 'Not/AZone'), [{ at: late, local: '' }]);
  // Grouped by the schedule's date, not the viewer's: in UTC the first time is on 4 Dec, in Tokyo on 5 Dec.
  const days = calendar([late, early, next], 'Asia/Tokyo', 'UTC');
  assert.deepEqual(days.map((day) => day.day), ['Sat 5 Dec', 'Sun 6 Dec']);
  // Review 09-4: the first time is on 4 Dec for you, so it carries your date.
  assert.deepEqual(days[0]?.times, [{ at: late, yours: 'Fri 4 Dec 23:30', wall: '08:30', dst: null }, { at: early, yours: '01:00', wall: '10:00', dst: null }]);
  assert.deepEqual(days[1]?.times, [{ at: next, yours: '00:00', wall: '09:00', dst: null }]);
});

test('review 09-3 U7: a refused last fire is "Not firing", with the server\'s sentence; a sentence from the reason only without one', () => {
  const ctx = { module: true, killSwitch: false, host: 'running' as const };
  const notFiring = 'Not firing: agent e2e-x is disabled — enable it or pause this schedule';
  const refused = { at: 5, outcome: 'refused', reason: 'agent e2e-x is disabled', runId: null, notFiring };
  assert.equal(NOT_FIRING, 'Not firing');
  assert.deepEqual(refusedFire(refused), { status: 'Not firing', sentence: notFiring, advice: null });
  assert.equal(scheduleStatusWithFire(true, ctx, refused), 'Not firing');
  // An older server sends no sentence: the reason makes one, and the advice is the admin's.
  assert.deepEqual(refusedFire({ ...refused, notFiring: null }), { status: 'Not firing', sentence: 'Not firing: agent e2e-x is disabled', advice: 'Enable the agent, or pause this schedule.' });
  assert.equal(lastFireOf({ at: 5, outcome: 'refused', reason: 'r', notFiring })?.notFiring, notFiring);
  assert.equal(lastFireOf({ at: 5, outcome: 'refused', reason: 'r' })?.notFiring, null);
  const rows = scheduleRows({ schedules: [{ schedule: { id: 's', agent: 'a', trigger: { kind: 'manual' } }, enabled: true, version: 1, lastFire: { at: 9, outcome: 'refused', reason: 'agent a is disabled', runId: null, notFiring } }] });
  assert.equal(rows[0]?.lastNotFiring, notFiring);
});

test('review 09-3: a restored upcoming answer with nothing left to show is loading until the read returns; a failed read stays a failure', () => {
  const result = { text: '', structuredContent: { entries: [] }, isError: false };
  const empty = () => true;
  const restored = { result, error: null, loading: false, refreshing: true, at: 0 };
  assert.deepEqual(restoredAsLoading(restored, empty), { ...restored, result: null, loading: true, refreshing: false });
  // An answer read now is what it says, empty included, once no read is in flight (review 09-4).
  assert.equal(restoredAsLoading({ ...restored, at: 7, refreshing: false }, empty).result, result);
  // A restored answer that still has times shows them while the read runs.
  assert.equal(restoredAsLoading(restored, () => false).result, result);
  // A failed read is the failure, never an empty result or a skeleton.
  assert.equal(restoredAsLoading({ ...restored, error: 'offline' }, empty).error, 'offline');
  assert.equal(restoredAsLoading({ ...restored, error: 'offline' }, empty).result, result);
});

test('review 09-3: the timezone list holds the stored zone even when the browser does not list it', () => {
  const zones = ['Asia/Calcutta', 'Europe/Amsterdam'];
  assert.deepEqual(zoneOptions(zones, 'Asia/Kolkata'), ['UTC', 'Asia/Kolkata', 'Asia/Calcutta', 'Europe/Amsterdam']);
  assert.deepEqual(zoneOptions(zones, 'Europe/Amsterdam'), ['UTC', 'Asia/Calcutta', 'Europe/Amsterdam']);
  assert.deepEqual(zoneOptions(['UTC', ...zones], 'US/Eastern'), ['UTC', 'US/Eastern', 'Asia/Calcutta', 'Europe/Amsterdam']);
  assert.deepEqual(zoneOptions(zones, ''), ['UTC', 'Asia/Calcutta', 'Europe/Amsterdam']);
});

// Review 09-4 (admin): the editor calendar, the upcoming read and the timezone list.

test('review 09-4 G8/U3: a time whose day is another day for you carries your date', () => {
  // Tokyo 08:00 on Tue 8 Dec 2026 is 15:00 on Mon 7 Dec in Los Angeles.
  const at = Date.UTC(2026, 11, 7, 23, 0);
  const days = calendar([at], 'Asia/Tokyo', 'America/Los_Angeles');
  assert.equal(days[0]!.day, 'Tue 8 Dec');
  assert.deepEqual(days[0]!.times, [{ at, yours: 'Mon 7 Dec 15:00', wall: '08:00', dst: null }]);
  // The same day for you: only your time.
  assert.equal(calendar([at], 'Asia/Tokyo', 'Asia/Seoul')[0]!.times[0]!.yours, '08:00');
  assert.equal(CALENDAR_HINT('Asia/Tokyo'), 'Days on the clock of Asia/Tokyo; each time is yours, with your date when it is another day for you, then the schedule\'s.');
});

test('review 09-4: a zone this browser cannot read groups by your date and says so, not UTC as the schedule\'s clock', () => {
  const at = Date.UTC(2026, 11, 7, 23, 0);
  const days = calendar([at], 'Not/AZone', 'Asia/Tokyo');
  assert.deepEqual(days.map((day) => day.day), ['Tue 8 Dec']);
  assert.deepEqual(days[0]!.times, [{ at, yours: '08:00', wall: '', dst: null }]);
  assert.equal(zoneReadable('Not/AZone'), false);
  assert.equal(zoneReadable('Asia/Tokyo'), true);
  assert.equal(CALENDAR_HINT('Not/AZone'), 'This browser cannot show the clock of Not/AZone: days and times are yours.');
});

test('review 09-4: the stored zone stays in the list after another zone is picked', () => {
  const browser = ['UTC', 'Asia/Calcutta', 'Europe/Amsterdam'];
  assert.deepEqual(zoneOptions(browser, 'Europe/Amsterdam', 'Asia/Kolkata'), ['UTC', 'Asia/Kolkata', 'Asia/Calcutta', 'Europe/Amsterdam']);
  // A current value the browser does not list either is kept too, once.
  assert.deepEqual(zoneOptions(browser, 'US/Eastern', 'Asia/Kolkata'), ['UTC', 'US/Eastern', 'Asia/Kolkata', 'Asia/Calcutta', 'Europe/Amsterdam']);
  assert.deepEqual(zoneOptions(browser, 'Asia/Kolkata', 'Asia/Kolkata'), ['UTC', 'Asia/Kolkata', 'Asia/Calcutta', 'Europe/Amsterdam']);
});

test('review 09-4 G10/C9: the calendar tells the two times of a repeated hour apart and marks the clock change', () => {
  const a = zonedToUtc('2026-10-25T02:30', 'Europe/Amsterdam')!;
  const b = a + 3_600_000;
  const c = b + 3_600_000;
  const days = calendar([a, b, c], 'Europe/Amsterdam', 'Europe/Amsterdam');
  assert.deepEqual(days[0]!.times, [
    { at: a, yours: '02:30 +02:00', wall: '02:30 +02:00', dst: null },
    { at: b, yours: '02:30 +01:00', wall: '02:30 +01:00', dst: 'Clock change: Europe/Amsterdam is now at +01:00' },
    { at: c, yours: '03:30', wall: '03:30', dst: null },
  ]);
  // Right after the spring gap: 02:30 does not exist on 29 Mar 2026, so it fires at 03:00.
  const before = zonedToUtc('2026-03-28T02:30', 'Europe/Amsterdam')!;
  const gap = zonedToUtc('2026-03-29T02:30', 'Europe/Amsterdam')!;
  const spring = calendar([before, gap], 'Europe/Amsterdam', 'UTC');
  assert.deepEqual(spring[1]!.times, [{ at: gap, yours: '01:00', wall: '03:00 +02:00', dst: 'Clock change: Europe/Amsterdam is now at +02:00' }]);
});

test('review 09-4: an upcoming answer with nothing left while a read is in flight is loading, whatever its age', () => {
  const result = { text: '', structuredContent: { entries: [] }, isError: false };
  const inMemory = { result, error: null, loading: false, refreshing: true, at: 7 };
  assert.deepEqual(restoredAsLoading(inMemory, () => true), { ...inMemory, result: null, loading: true, refreshing: false });
  // No read in flight: the answer is what it says, empty included.
  assert.equal(restoredAsLoading({ ...inMemory, refreshing: false }, () => true).result, result);
  // A failed read is the failure.
  assert.equal(restoredAsLoading({ ...inMemory, error: 'offline' }, () => true).error, 'offline');
});

test('review 09-4: an answer the server sent empty stays empty while the next read runs (no skeleton each minute)', () => {
  const result = { text: '', structuredContent: { entries: [] }, isError: false };
  const inMemory = { result, error: null, loading: false, refreshing: true, at: 7 };
  // Nothing was sent, so nothing went stale: the empty answer stays, read after read.
  assert.equal(restoredAsLoading(inMemory, () => true, () => false).result, result);
  // Times were sent and have all passed: loading until the read returns.
  assert.equal(restoredAsLoading(inMemory, () => true, () => true).loading, true);
  // A restored answer is loading even when it was empty: it may be old.
  assert.equal(restoredAsLoading({ ...inMemory, at: 0, refreshing: false }, () => true, () => false).loading, true);
});

// Review 09-5 (admin).

test('review 09-5: only an answer with a time that has passed is stale; times past the week are not', () => {
  const now = Date.UTC(2026, 11, 7, 9, 0);
  const entry = (at: number) => ({ at }) as unknown as Parameters<typeof upcomingPassed>[0][number];
  // A fire after the end of the seventh day but inside the server's window: nothing passed.
  assert.equal(upcomingPassed([entry(now + 7 * 86_400_000 - 60_000)], now), false);
  assert.equal(upcomingPassed([], now), false);
  // A time before now has passed since the answer was read.
  assert.equal(upcomingPassed([entry(now - 1), entry(now + 3_600_000)], now), true);
});

test('review 09-5: an unchanged edit keeps the stored window when the browser cannot read the zone', () => {
  const stored = {
    id: 'x', agent: 'a', timezone: 'Factory', trigger: { kind: 'cron', expression: '0 6 * * *' },
    startAt: Date.UTC(2027, 0, 1), endAt: Date.UTC(2027, 5, 1), overlap: 'skip', missed: 'runOnce', prompt: '',
  };
  assert.equal(zoneReadable('Factory'), false);
  const out = editedSchedule(stored, scheduleForm(stored));
  assert.equal(out.startAt, stored.startAt);
  assert.equal(out.endAt, stored.endAt);
  // A readable zone still saves what the form says: a cleared end goes away.
  const readable = { ...stored, timezone: 'Europe/Amsterdam' };
  const cleared = editedSchedule(readable, { ...scheduleForm(readable), endAt: '' });
  assert.equal('endAt' in cleared, false);
});

test('review 09-6: picking a readable zone for a schedule stored in an unreadable one keeps its window', () => {
  const stored = {
    id: 'x', agent: 'a', timezone: 'Factory', trigger: { kind: 'cron', expression: '0 6 * * *' },
    startAt: Date.UTC(2027, 0, 1), endAt: Date.UTC(2027, 5, 1), overlap: 'skip', missed: 'runOnce', prompt: '',
  };
  // The form shows the stored window as empty (it cannot be read); the user only picks another zone.
  const out = editedSchedule(stored, { ...scheduleForm(stored), timezone: 'Europe/Amsterdam' });
  assert.equal(out.timezone, 'Europe/Amsterdam');
  assert.equal(out.startAt, stored.startAt);
  assert.equal(out.endAt, stored.endAt);
  // A window the user enters replaces it.
  const set = editedSchedule(stored, { ...scheduleForm(stored), timezone: 'UTC', startAt: '2027-03-01T00:00' });
  assert.equal(set.startAt, Date.UTC(2027, 2, 1));
  assert.equal(set.endAt, stored.endAt);
});

test('review 09-8 F3: Check and preview of an edit sends the body Save sends; a new schedule sends the form', () => {
  // 2026-10-25 02:30 in Europe/Amsterdam happens twice: 00:30Z (CEST) and 01:30Z (CET).
  const second = Date.UTC(2026, 9, 25, 1, 30);
  const stored = {
    id: 'o', agent: 'a', timezone: 'Europe/Amsterdam', overlap: 'skip', missed: 'runOnce', maxConcurrent: 1, catchUpLimit: 3, prompt: '', priority: 0,
    trigger: { kind: 'once', at: second },
  };
  const form = { ...scheduleForm(stored), prompt: 'changed' };
  const edit = scheduleSendBody(form, { stored });
  assert.deepEqual(edit, editedSchedule(stored, form));
  assert.equal((edit.trigger as { at: number }).at, second);
  // A cron window start in the fold.
  const s2 = { ...stored, trigger: { kind: 'cron', expression: '*/15 * * * *' }, startAt: second };
  assert.equal(scheduleSendBody(scheduleForm(s2), { stored: s2 }).startAt, second);
  // A window stored in a zone this browser cannot read goes back as stored.
  const s3 = { ...stored, timezone: 'Factory', trigger: { kind: 'cron', expression: '0 6 * * *' }, startAt: Date.UTC(2027, 0, 1) };
  assert.equal(scheduleSendBody(scheduleForm(s3), { stored: s3 }).startAt, s3.startAt);
  // A new schedule: the form's own body.
  assert.deepEqual(scheduleSendBody(form, null), scheduleBody(form));
});

test('review 09-8 F4: the capped note is said only when the cap cut inside the week', () => {
  const zone = 'Europe/Amsterdam';
  const now = Date.UTC(2026, 11, 5, 21, 0);
  const end = upcomingWeekEnd(now, zone);
  const entry = (at: number) => ({ at }) as unknown as Parameters<typeof upcomingPassed>[0][number];
  const inWeek = Array.from({ length: 400 }, (_, i) => entry(now + 60_000 + i * 60_000));
  const after = Array.from({ length: 100 }, (_, i) => entry(end + i * 60_000));
  // The overflow lies after the week: nothing of this week is missing.
  assert.equal(upcomingCappedInWeek({ entries: [...inWeek, ...after], capped: true, cap: 500 }, now, zone), false);
  // A last entry exactly at the week's end belongs to the eighth day.
  assert.equal(upcomingCappedInWeek({ entries: [...inWeek, entry(end)], capped: true, cap: 401 }, now, zone), false);
  // The cap cut inside the week: its last time is before the end, so later times of this week are hidden.
  assert.equal(upcomingCappedInWeek({ entries: inWeek, capped: true, cap: 400 }, now, zone), true);
  // The order of the answer does not matter: the latest time decides.
  assert.equal(upcomingCappedInWeek({ entries: [...after, ...inWeek], capped: true, cap: 500 }, now, zone), false);
  // Not capped, or capped with nothing: no note.
  assert.equal(upcomingCappedInWeek({ entries: inWeek, capped: false, cap: 500 }, now, zone), false);
  assert.equal(upcomingCappedInWeek({ entries: [], capped: true, cap: 500 }, now, zone), false);
});

// Review 09-9: a time that passed while the scheduler was not running is listed first and marked overdue.
test('review 09-9: an overdue next fire time is marked, and says it fires on the next pass', () => {
  const read = nextTimesOf({ times: [1, 9], overdue: 1, entries: [{ at: 1, local: 'a', overdue: true }, { at: 9, local: 'b', overdue: false }] });
  assert.deepEqual(read, [{ at: 1, local: 'a', overdue: true }, { at: 9, local: 'b', overdue: false }]);
  assert.equal(OVERDUE_TEXT, 'overdue: passed without a fire; the scheduler fires it on its next pass once it runs');
});

// ---- Review 09 round 12 ----

const r12Ctx = { module: true, killSwitch: false, host: 'running' as const };
const r12Now = Date.UTC(2026, 11, 5, 12, 0);
const r12Row = (fields: Record<string, unknown>) => scheduleRows({ schedules: [{ enabled: true, version: 1, nextRunAt: null, ...fields }] })[0]!;
const r12Status = (row: ReturnType<typeof r12Row>, ctx: Parameters<typeof scheduleStatusWithFire>[1] = r12Ctx) =>
  scheduleStatusWithFire(row.status === 'active', ctx, lastFireOf(row.lastOutcome ? { at: row.lastFireAt, outcome: row.lastOutcome, reason: row.lastReason, runId: row.lastRunId } : null), row.finished === 1);

test('review 09-12 finding 1: an enabled time-based schedule the server plans no fire for is "finished", with the no-fire-time sentence', () => {
  const once = r12Row({
    schedule: { id: 'o', agent: 'a', trigger: { kind: 'once', at: r12Now - 3_600_000 }, timezone: 'UTC' },
    nextFire: null, lastFire: { at: r12Now - 3_600_000, outcome: 'started', reason: 'run r is completed', runId: 'r' },
  });
  assert.equal(once.finished, 1);
  assert.equal(r12Status(once), FINISHED);
  assert.equal(FINISHED, 'finished');
  assert.deepEqual(finishedStatus(String(once.kind), null), { status: 'finished', sentence: 'No fire time left: the once time has passed.' });
  const ended = r12Row({
    schedule: { id: 'c', agent: 'a', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'UTC', endAt: r12Now - 86_400_000 },
    nextFire: null,
  });
  assert.equal(r12Status(ended), 'finished');
  // Review 09-13 finding 1: the finished sentence, whether the end passed or not.
  assert.equal(finishedStatus('cron', ended.endAt as number).sentence, finishedText('cron', r12Now - 86_400_000));
  // The interval past its end too.
  assert.equal(r12Status(r12Row({ schedule: { id: 'i', agent: 'a', trigger: { kind: 'interval', everySecs: 60 } }, nextFire: null })), 'finished');
});

test('review 09-12 finding 1: event, manual and startup triggers, paused ones and an older answer are never "finished"', () => {
  for (const kind of ['event', 'manual', 'startup']) {
    const row = r12Row({ schedule: { id: kind, agent: 'a', trigger: { kind, eventType: 'git.push' } }, nextFire: null });
    assert.equal(row.finished, 0, kind);
    assert.equal(r12Status(row), 'active', kind);
  }
  const paused = r12Row({ enabled: false, schedule: { id: 'p', agent: 'a', trigger: { kind: 'once', at: 1 } }, nextFire: null });
  assert.equal(r12Status(paused), 'paused');
  // An older server sends no nextFire: its stored nextRunAt decides (the scheduler fires only a stored
  // time, so an enabled time-based schedule without one has none left), never the browser clock.
  const old = r12Row({ schedule: { id: 'o', agent: 'a', trigger: { kind: 'once', at: 1 } }, nextRunAt: r12Now + 60_000 });
  assert.equal(old.finished, 0, 'a stored time is still to fire, whatever the once time says');
  assert.equal(r12Status(old), 'active');
  assert.equal(r12Row({ schedule: { id: 'o', agent: 'a', trigger: { kind: 'once', at: 1 } } }).finished, 1);
});

test('review 09-12 finding 1: order is paused, not running, Not firing, finished, then active', () => {
  const row = r12Row({ schedule: { id: 'o', agent: 'a', trigger: { kind: 'once', at: 1 } }, nextFire: null });
  const refused = { at: 1, outcome: 'refused', reason: 'agent a is disabled', runId: null };
  assert.equal(scheduleStatusWithFire(false, r12Ctx, null, true), 'paused');
  assert.equal(scheduleStatusWithFire(true, { ...r12Ctx, killSwitch: true }, null, true), 'not running: kill switch');
  assert.equal(scheduleStatusWithFire(true, { ...r12Ctx, host: 'absent' }, null, true), 'not running: no host');
  assert.equal(scheduleStatusWithFire(true, r12Ctx, refused, true), NOT_FIRING);
  assert.equal(scheduleStatusWithFire(true, r12Ctx, null, true), 'finished');
  assert.equal(scheduleStatusWithFire(true, { ...r12Ctx, host: null }, null, true), 'finished');
  assert.equal(scheduleStatusWithFire(true, r12Ctx, null, false), 'active');
  assert.equal(scheduleStatusWithFire(true, r12Ctx, null), 'active');
  // The Status column's filter offers it.
  const rows = [row, r12Row({ schedule: { id: 'b', agent: 'a', trigger: { kind: 'manual' } }, nextFire: null })].map((r) => ({ ...r, status: r12Status(r) }));
  assert.deepEqual(filterValues(rows, 'status'), ['active', 'finished']);
});

test('review 09-12 finding 2: Next run is the server\'s planned next fire, marked when overdue; the stored time is the fallback', () => {
  const late = r12Row({
    schedule: { id: 'l', agent: 'a', trigger: { kind: 'cron', expression: '0 * * * *' }, missed: 'skip' },
    nextRunAt: r12Now - 3_600_000, nextFire: { at: r12Now + 3_600_000, overdue: false },
  });
  assert.equal(late.nextRun, r12Now + 3_600_000);
  assert.equal(late.nextOverdue, 0);
  const overdue = r12Row({ schedule: { id: 'o', agent: 'a', trigger: { kind: 'once', at: r12Now - 600_000 } }, nextRunAt: r12Now - 600_000, nextFire: { at: r12Now - 600_000, overdue: true } });
  assert.equal(overdue.nextRun, r12Now - 600_000);
  assert.equal(overdue.nextOverdue, 1);
  assert.deepEqual(nextRunNote(overdue), { text: '(overdue)', title: OVERDUE_TEXT });
  assert.equal(nextRunNote(late), null);
  // No fire left: no time.
  assert.equal(r12Row({ schedule: { id: 'f', agent: 'a', trigger: { kind: 'once', at: 1 } }, nextFire: null }).nextRun, null);
  // A paused schedule has no next run, whatever it would fire if resumed.
  assert.equal(r12Row({ enabled: false, schedule: { id: 'p', agent: 'a', trigger: { kind: 'cron', expression: '0 * * * *' } }, nextFire: { at: r12Now + 60_000, overdue: false } }).nextRun, null);
  // An older server: the stored time, never marked.
  const old = r12Row({ schedule: { id: 'x', agent: 'a', trigger: { kind: 'cron', expression: '0 * * * *' } }, nextRunAt: r12Now - 3_600_000 });
  assert.equal(old.nextRun, r12Now - 3_600_000);
  assert.equal(old.nextOverdue, 0);
});

// ---- Review 09 round 13 ----

test('review 09-13 finding 1: a cron finished before its endAt says no fire time is left, not "in the coming period"', () => {
  // Daily 09:00, endAt today 17:00, read at 12:00: the next match (tomorrow 09:00) falls after the end.
  const endAt = Date.UTC(2026, 11, 5, 17, 0);
  const row = r12Row({ schedule: { id: 'c', agent: 'a', trigger: { kind: 'cron', expression: '0 9 * * *' }, timezone: 'UTC', endAt }, nextFire: null });
  assert.equal(row.finished, 1);
  assert.equal(r12Status(row), FINISHED);
  const { sentence } = finishedStatus(String(row.kind), row.endAt as number);
  assert.equal(sentence, 'No fire time left: its next time would fall after its end (endAt).');
  // The drawer's and the agent editor's empty lines say the same for a finished row.
  assert.equal(finishedText('cron', endAt), sentence);
  assert.equal(finishedText('interval', endAt), 'No fire time left: its next time would fall after its end (endAt).');
  assert.equal(finishedText('interval', r12Now - 1), 'No fire time left: its next time would fall after its end (endAt).');
  assert.equal(finishedText('once', null), 'No fire time left: the once time has passed.');
  assert.equal(finishedText('once', endAt), 'No fire time left: the once time has passed.');
  // Without an end: neutral.
  assert.equal(finishedText('cron', null), 'No fire time left.');
  assert.equal(finishedText('interval', null), 'No fire time left.');
  for (const kind of ['once', 'cron', 'interval']) assert.match(finishedText(kind, endAt), /^No fire time left/, kind);
  // The editor preview still reads a draft by its end (not finished).
  assert.equal(noFireTimeText('cron', endAt, r12Now), 'No fire time in the coming period.');
});

test('review 09-13 finding 2: a schedule whose next fire cannot be worked out is "Not firing", not finished', () => {
  const error = 'invalid definition: timezone "Mars/Olympus" is not known';
  const row = r12Row({ schedule: { id: 'b', agent: 'a', trigger: { kind: 'cron', expression: '0 * * * *' }, timezone: 'Mars/Olympus' }, nextRunAt: r12Now - 3_600_000, nextFire: null, nextFireError: error });
  assert.equal(row.finished, 0, 'not planned is not finished');
  assert.equal(row.nextFireError, error);
  assert.equal(row.nextRun, null);
  const status = scheduleStatusWithFire(true, r12Ctx, null, Number(row.finished) === 1, row.nextFireError as string);
  assert.equal(status, NOT_FIRING);
  assert.equal(planningNotFiring(error), `Not firing: its next fire time cannot be worked out: ${error} — fix the schedule or pause it`);
  // Order unchanged: paused and not running come first; a refused last fire is Not firing too.
  assert.equal(scheduleStatusWithFire(false, r12Ctx, null, false, error), 'paused');
  assert.equal(scheduleStatusWithFire(true, { ...r12Ctx, killSwitch: true }, null, false, error), 'not running: kill switch');
  assert.equal(scheduleStatusWithFire(true, { ...r12Ctx, host: null }, null, false, error), NOT_FIRING);
  assert.equal(scheduleStatusWithFire(true, r12Ctx, { at: 1, outcome: 'refused', reason: 'agent a is disabled', runId: null }, false, error), NOT_FIRING);
  // A planned row carries none.
  assert.equal(r12Row({ schedule: { id: 'p', agent: 'a', trigger: { kind: 'cron', expression: '0 * * * *' } }, nextFire: { at: r12Now + 60_000, overdue: false }, nextFireError: null }).nextFireError, null);
  assert.equal(r12Row({ schedule: { id: 'o', agent: 'a', trigger: { kind: 'once', at: 1 } }, nextFire: null }).nextFireError, null);
  // A paused row with an error is paused, and not finished.
  const paused = r12Row({ enabled: false, schedule: { id: 'q', agent: 'a', trigger: { kind: 'cron', expression: '0 * * * *' } }, nextFire: null, nextFireError: error });
  assert.equal(paused.finished, 0);
  assert.equal(scheduleStatusWithFire(false, r12Ctx, null, Number(paused.finished) === 1, paused.nextFireError as string), 'paused');
});

// ---- Review 09 round 14 ----

test('review 09-14 finding 2: the upcoming read names each schedule it cannot plan; a missing field reads as none', () => {
  const error = 'invalid definition: timezone "Mars/Olympus" is not known';
  const read = upcomingOf({
    entries: [{ scheduleId: 'every', agent: 'a', at: r12Now + 3_600_000, atUtc: '', local: '', timezone: 'UTC', offset: '+00:00', dstShift: false, trigger: '', overlap: '', missed: '' }],
    capped: false, cap: 500, unplanned: [{ scheduleId: 'broken', error }, { scheduleId: '', error: 'no id' }, 'junk'],
  });
  assert.equal(read.entries.length, 1, 'the listed times stay');
  assert.deepEqual(read.unplanned, [{ scheduleId: 'broken', error }]);
  assert.equal(unplannedText(read.unplanned[0]!), `broken: its next fire time cannot be worked out: ${error}`);
  // An older server sends no unplanned field.
  assert.deepEqual(upcomingOf({ entries: [], capped: false, cap: 500 }).unplanned, []);
  assert.deepEqual(upcomingOf(null).unplanned, []);
});

test('review 09-14 finding 4: the editor refuses a once outside Starts at and Ends at, as the server does', () => {
  const once = { ...base, kind: 'once' as const, timezone: 'UTC', at: '2027-01-10T09:00' };
  const message = 'The once time must lie between Starts at (startAt) and Ends at (endAt).';
  assert.ok(scheduleProblems({ ...once, startAt: '2027-01-11T09:00' }).includes(message));
  assert.ok(scheduleProblems({ ...once, endAt: '2027-01-09T09:00' }).includes(message));
  assert.ok(!scheduleProblems({ ...once, startAt: '2027-01-10T09:00', endAt: '2027-01-10T09:00' }).includes(message), 'its own start and end are inside');
  assert.ok(!scheduleProblems({ ...once, startAt: '2027-01-01T09:00', endAt: '2027-02-01T09:00' }).includes(message));
  assert.ok(!scheduleProblems(once).includes(message));
  // Only a once: a cron with the same window is not refused for it.
  assert.ok(!scheduleProblems({ ...once, kind: 'cron', expression: '0 9 * * *', startAt: '2027-01-11T09:00' }).includes(message));
});

test('review 09-14 finding 4: a finished once outside its window says so, not that its time passed', () => {
  const now = Date.now();
  const at = now + 5 * 86_400_000;
  const endAt = now + 3 * 86_400_000;
  const row = r12Row({ schedule: { id: 'o', agent: 'a', trigger: { kind: 'once', at }, timezone: 'UTC', endAt }, nextFire: null, nextFireError: null });
  assert.equal(row.finished, 1);
  assert.equal(row.onceAt, at);
  assert.equal(row.startAt, null);
  const outside = 'No fire time left: its time falls outside its start and end.';
  assert.equal(finishedText(String(row.kind), row.endAt as number, { at: row.onceAt as number, startAt: null }), outside);
  assert.equal(finishedStatus('once', endAt, { at, startAt: null }).sentence, outside);
  // Before its start (a once stored before the check), whether it passed or not.
  assert.equal(finishedText('once', null, { at: now - 60_000, startAt: now + 3_600_000 }), outside);
  assert.equal(finishedText('once', null, { at: now + 60_000, startAt: now + 3_600_000 }), outside);
  // Inside its window: the time really passed.
  assert.equal(finishedText('once', endAt, { at: now - 60_000, startAt: now - 3_600_000 }), 'No fire time left: the once time has passed.');
  // Without the once time (an older caller): as before.
  assert.equal(finishedText('once', endAt), 'No fire time left: the once time has passed.');
  // Not a once: the once time is not read.
  assert.equal(r12Row({ schedule: { id: 'c', agent: 'a', trigger: { kind: 'cron', expression: '0 9 * * *' }, startAt: 5 }, nextFire: null }).onceAt, null);
});

// Review 09-15: the once window is judged on the milliseconds Save sends, as the server does.
const ONCE_WINDOW = 'The once time must lie between Starts at (startAt) and Ends at (endAt).';
const serverInWindow = (b: Record<string, unknown>) => {
  const at = (b.trigger as { at: number }).at;
  const s = b.startAt as number | undefined; const e = b.endAt as number | undefined;
  return (s === undefined || at >= s) && (e === undefined || at <= e);
};

test('review 09-15: an unchanged edit of a stored once in a fold hour is not blocked', () => {
  // Europe/Amsterdam, 2027-10-31: 02:00-02:59 happens twice (00:xxZ, then 01:xxZ).
  const stored = {
    id: 'fold', agent: 'a', timezone: 'Europe/Amsterdam', overlap: 'skip', missed: 'runOnce', prompt: '',
    startAt: Date.UTC(2027, 9, 31, 0, 30),
    trigger: { kind: 'once', at: Date.UTC(2027, 9, 31, 1, 15) },
  };
  const form = scheduleForm(stored);
  assert.equal(serverInWindow(scheduleSendBody(form, { stored })), true);
  assert.ok(!scheduleProblems(form, { stored }).includes(ONCE_WINDOW));
});

test('review 09-15: a stored startAt with seconds is judged as stored', () => {
  const stored = {
    id: 'sec', agent: 'a', timezone: 'UTC', overlap: 'skip', missed: 'runOnce', prompt: '',
    startAt: Date.UTC(2027, 0, 10, 9, 0, 30),
    trigger: { kind: 'once', at: Date.UTC(2027, 0, 10, 10, 0) },
  };
  const form = { ...scheduleForm(stored), at: '2027-01-10T09:00' };
  const body = scheduleSendBody(form, { stored });
  assert.equal(serverInWindow(body), false);
  assert.ok(scheduleProblems(form, { stored }).includes(ONCE_WINDOW));
});
