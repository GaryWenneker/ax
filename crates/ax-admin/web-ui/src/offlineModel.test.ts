import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  EMPTY_FILTER, SETTINGS, UNKNOWN, actionLine, age, applyCommand, checkNumber, clientTotal, diagnostics, filterArgs,
  health, listingLine, parseAudit, parseClients, parseFindings, parseInspection, parseListing, parseSettings,
  parseStatus, reasonText, settingsPatch, shown, storageShare,
} from './offlineModel.ts';

const STATUS = {
  spool: '/p/.ax/offline',
  enabled: true,
  databaseProject: 'proj',
  status: {
    pending: 3, pending_incomplete: 0, processing: 0, synced: 10, rejected: 0, conflicts: 1, receipts: 14, ignored: 0,
    oldest_pending_age_seconds: 120, storage_bytes: 512, storage_limit_bytes: 1024, project_id: 'proj',
  },
  snapshot: { present: true, stale: false, validUntil: null },
  snapshotAgeSeconds: 30,
  configWarnings: ['offline.max_storage_mb 0 is outside 1..=10240; 1 used'],
  sync: {
    runs: 4, failures: 1, consecutive_failures: 0, last_attempt_at: '2026-12-03T10:00:00Z', last_success_at: '2026-12-03T10:00:00Z',
    last_failure_at: null, last_duration_ms: 12, last_trigger: 'periodic', last_outcome: 'done', last_error: null,
    last_counts: { accepted: 2 }, suppressed: 0,
  },
  triggers: { autoSync: true, startup: true, preflight: true, reconnect: true, periodicSeconds: 30 },
};

test('G.2: the status is read field by field', () => {
  const s = parseStatus(STATUS);
  assert.ok(s);
  assert.equal(s.available, true);
  assert.deepEqual(s.counts, { pending: 3, pendingIncomplete: 0, processing: 0, synced: 10, rejected: 0, conflicts: 1, ignored: 0 });
  assert.equal(s.oldestPendingAgeSeconds, 120);
  assert.equal(storageShare(s), 0.5);
  assert.deepEqual(s.snapshot, { present: true, stale: false, ageSeconds: 30 });
  assert.equal(s.sync?.lastDurationMs, 12);
  assert.equal(s.sync?.lastAccepted, 2);
  assert.equal(s.triggers?.periodicSeconds, 30);
  assert.equal(s.warnings.length, 1);
  assert.equal(health(s), 'attention');
});

test('G.2: a value the server did not send stays unknown, never zero', () => {
  const s = parseStatus({ spool: '/p', status: { pending: 'many', conflicts: -1 } });
  assert.ok(s);
  assert.equal(s.counts?.pending, null);
  assert.equal(s.counts?.conflicts, null);
  assert.equal(shown(s.counts?.pending ?? null), UNKNOWN);
  assert.equal(age(null), UNKNOWN);
  assert.equal(s.sync, null);
  assert.equal(storageShare(s), null);
  assert.equal(shown(0), '0');
  assert.equal(shown(1234), '1,234');
});

test('G.2: health names the worst state first', () => {
  const base = parseStatus(STATUS)!;
  assert.equal(health({ ...base, enabled: false }), 'disabled');
  assert.equal(health(parseStatus({ spool: null, error: 'no spool', enabled: true })!), 'absent');
  assert.equal(health({ ...base, spoolProject: 'other' }), 'mismatch');
  assert.equal(health({ ...base, sync: { ...base.sync!, consecutiveFailures: 3 } }), 'failing');
  assert.equal(health({ ...base, counts: { ...base.counts!, conflicts: 0 } }), 'healthy');
  for (const raw of [null, 'x', [], {}]) assert.equal(parseStatus(raw), null);
});

test('G.3: listings, filters and one event', () => {
  const listing = parseListing({
    folder: 'pending', total: 120, matched: 3, scan_truncated: false,
    events: [{ event_id: 'e1', folder: 'pending', event_type: 'memory.deleted', session_id: 's1', plan_id: 'p1', age_seconds: 4 }, { nope: true }],
  });
  assert.ok(listing);
  assert.equal(listing.events.length, 1);
  assert.equal(listing.events[0]?.sessionId, 's1');
  assert.equal(listing.events[0]?.attempts, null);
  assert.equal(listingLine(listing, true), '3 of 120 match');
  assert.equal(listingLine(listing, false), '120 events');
  assert.equal(listingLine({ ...listing, scanTruncated: true }, true), '3 of 120 match (only the oldest 5,000 were read)');
  // A conflicts answer wraps the listing.
  assert.equal(parseListing({ conflicts: { folder: 'conflicts', total: 1, events: [{ event_id: 'c' }] } })?.events[0]?.eventId, 'c');
  assert.equal(parseListing({}), null);

  assert.equal(filterArgs(EMPTY_FILTER), null);
  assert.deepEqual(filterArgs({ ...EMPTY_FILTER, sessionId: ' s1 ', planId: '' }), { sessionId: 's1' });

  const inspection = parseInspection({
    event_id: 'e1', folder: 'conflicts', content_hash: 'abc', size_bytes: 10, envelope: { event_type: 'memory.deleted' },
    payload: null, payload_keys: ['memory_id'], payload_withheld: 'credential_detected', receipt: { status: 'conflict' },
    reason: ['destructive_change_needs_review', 'waits for a person'],
  });
  assert.ok(inspection);
  assert.equal(inspection.payloadWithheld, 'credential_detected');
  assert.deepEqual(inspection.reason, { code: 'destructive_change_needs_review', detail: 'waits for a person' });
  assert.match(reasonText('destructive_change_needs_review'), /authorizes/);
  // Without a reason file, the receipt's reason is shown (engine conflicts keep it there).
  assert.deepEqual(parseInspection({ event_id: 'e2', receipt: { reason: 'destructive_change_needs_review' } })?.reason,
    { code: 'destructive_change_needs_review', detail: '' });
  assert.deepEqual(parseInspection({ event_id: 'e3', receipt: { reason: 'credential_detected: $.payload.body looks like a credential' } })?.reason,
    { code: 'credential_detected', detail: '$.payload.body looks like a credential' });
  assert.equal(parseInspection({ event_id: 'e4' })?.reason, null);
  assert.equal(reasonText('brand_new_code'), 'brand new code');
  assert.equal(applyCommand('e1'), 'ax offline resolve e1 --apply --yes --note "<why>"');
});

test('G.4 and G.5: one line per recovery answer, findings and the audit trail', () => {
  assert.equal(actionLine('sync', { import: { status: 'done', accepted: 2, alreadyImported: 0, deferred: 1, conflicts: 0, rejected: 0 } }),
    '2 imported, 0 already there, 1 deferred, 0 conflicts, 0 rejected.');
  assert.equal(actionLine('sync', { import: { status: 'idle' } }), 'Nothing was waiting.');
  assert.match(actionLine('sync', { import: { status: 'partial', accepted: 1 } }), /^Partly done.*UNKNOWN already there/);
  assert.equal(actionLine('validate', { checked: 4, invalid: 1 }), '4 checked, 1 invalid. Nothing was moved.');
  assert.equal(actionLine('retry', { retried: [{}] }), '1 event is back in pending.');
  assert.equal(actionLine('resolve', { from: 'conflicts', to: 'rejected' }), 'Moved from conflicts to rejected; recorded in the audit trail.');
  assert.equal(actionLine('prune', { dryRun: true, pruned: ['a', 'b'] }), '2 acknowledged events past retention would be deleted.');

  assert.deepEqual(parseFindings({ findings: [{ level: 'error', code: 'project_mismatch', detail: 'x' }, { level: 'odd', code: 'c' }, {}] }), [
    { level: 'error', code: 'project_mismatch', detail: 'x' },
    { level: 'info', code: 'c', detail: '' },
  ]);
  assert.deepEqual(parseAudit({ resolutions: [{ event_id: 'e', action: 'dismiss', from: 'conflicts', to: 'rejected', actor: 'mcp', at: 't' }] }), [
    { eventId: 'e', action: 'dismiss', from: 'conflicts', to: 'rejected', actor: 'mcp', note: null, at: 't' },
  ]);
});

test('G.6: clients are last known, and a total with an unknown part is unknown', () => {
  const clients = parseClients({
    clients: [
      { client_id: 'aaaa1111', label: 'laptop', state: 'RECENT', age_seconds: 30, pending: 2, conflicts: 0, rejected: 0, uploads: 3 },
      { client_id: 'bbbb2222', state: 'LAST_KNOWN', age_seconds: 90_000, pending: 5 },
      { label: 'no id' },
    ],
    unlisted: 'UNKNOWN',
  });
  assert.ok(clients);
  assert.equal(clients.length, 2);
  assert.equal(clients[1]?.state, 'LAST_KNOWN');
  assert.equal(clients[1]?.conflicts, null);
  assert.equal(clientTotal(clients, 'pending'), 7);
  assert.equal(clientTotal(clients, 'conflicts'), null);
  assert.equal(clientTotal([], 'pending'), 0);
  assert.equal(parseClients({}), null);
  assert.equal(age(90_000), '25 h');
});

test('G.7: settings are checked before a save and only changes are sent', () => {
  const settings = parseSettings({ effective: { retention_days: 7, auto_sync: true }, project: { retention_days: 7 }, userKeys: ['enabled'], warnings: [] });
  assert.ok(settings);
  assert.deepEqual(settings.userKeys, ['enabled']);
  const interval = SETTINGS.find((d) => d.key === 'sync_interval_seconds')!;
  assert.deepEqual(checkNumber(interval, '0'), { value: 0 });
  assert.deepEqual(checkNumber(interval, '4'), { error: '0 (off) or 5 to 86,400' });
  assert.deepEqual(checkNumber(interval, '1.5'), { error: 'A whole number' });
  const retention = SETTINGS.find((d) => d.key === 'retention_days')!;
  assert.deepEqual(checkNumber(retention, ' 30 '), { value: 30 });
  assert.deepEqual(settingsPatch(settings.effective, { retention_days: 7, auto_sync: false }), { auto_sync: false });
  assert.equal(parseSettings({}), null);
});

test('G.7: exported diagnostics never carry payloads or credentials', () => {
  const file = diagnostics({
    status: STATUS,
    inspected: { payload: { body: 'secret plan' }, events: [{ body: 'x' }], headers: { Authorization: 'Bearer t' } },
  }, new Date('2026-12-03T10:00:00Z'));
  const text = JSON.stringify(file);
  assert.equal(file.kind, 'ax.offline.diagnostics');
  assert.equal(file.exportedAt, '2026-12-03T10:00:00.000Z');
  assert.ok(!text.includes('secret plan'));
  assert.ok(!text.includes('Bearer t'));
  assert.ok(text.includes('"pending":3'));
});
