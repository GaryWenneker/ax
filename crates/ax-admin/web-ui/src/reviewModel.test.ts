import assert from 'node:assert/strict';
import { test } from 'node:test';
import { approveArgs, approveAsk, effectLabel, parseInvalid, parseItem, parseQueue, queueSummary, rejectArgs, rejectAsk } from './reviewModel.ts';

const ROW = { kind: 'rule', id: 'launch-rule', scope: 'project', origin: 'Replica node office-mac', effect: 'replacement', changedFields: ['body', 'level'] };
const ITEM = { ...ROW, incomingContent: '---\nid: launch-rule\n---\nSay cedar.\n', currentContent: '---\nid: launch-rule\n---\nSay walnut.\n' };

test('I1: the queue is read, skills after rules, by id', () => {
  const queue = parseQueue({ items: [{ ...ROW, kind: 'skill', id: 'deploy' }, { ...ROW, id: 'zeta' }, ROW] });
  assert.deepEqual(queue?.map((r) => `${r.kind}:${r.id}`), ['rule:launch-rule', 'rule:zeta', 'skill:deploy']);
  assert.deepEqual(queue?.[0], { kind: 'rule', id: 'launch-rule', scope: 'project', origin: 'Replica node office-mac', effect: 'replacement', changedFields: ['body', 'level'] });
  assert.deepEqual(parseQueue({ items: [] }), []);
});

test('I1: anything else is refused, and odd rows are read safely', () => {
  for (const raw of [null, undefined, 'text', [], {}, { items: {} }]) assert.equal(parseQueue(raw), null);
  assert.deepEqual(
    parseQueue({ items: [{ id: '' }, 'x', { kind: 'other', id: 'a' }, { kind: 'skill', id: 'b', effect: 'odd', changedFields: 'body', origin: 7 }] }),
    // An unknown kind is no item; an unknown effect is said to be unknown.
    [{ kind: 'skill', id: 'b', scope: '', origin: '', effect: 'unknown', changedFields: [] }],
  );
});

test('I1: one item is read with both texts', () => {
  assert.deepEqual(parseItem(ITEM), { ...ROW, incoming: ITEM.incomingContent, current: ITEM.currentContent });
  assert.equal(parseItem({ ...ITEM, currentContent: null })?.current, null);
  // Without the received text there is nothing to decide on.
  for (const raw of [null, {}, ROW, { ...ITEM, incomingContent: 7 }, { ...ITEM, kind: 'other' }]) assert.equal(parseItem(raw), null);
});

test('I1: the effect and the queue are said in plain words', () => {
  assert.deepEqual(effectLabel('new'), { label: 'new', tone: 'info', about: 'Nothing with this name is active yet.' });
  assert.deepEqual(effectLabel('replacement'), { label: 'replaces the active one', tone: 'warn', about: 'Approving replaces the version agents receive now.' });
  assert.deepEqual(effectLabel('duplicate'), { label: 'same as active', tone: undefined, about: 'The active version already says exactly this.' });
  assert.equal(effectLabel('unknown').label, 'unknown effect');
  assert.equal(queueSummary([]), 'Nothing waits for review.');
  assert.equal(queueSummary([parseItem(ITEM)!]), '1 item waits for review.');
  assert.equal(queueSummary([parseItem(ITEM)!, parseItem(ITEM)!]), '2 items wait for review.');
});

test('I1: a decision carries the texts that were shown', () => {
  const item = parseItem(ITEM)!;
  assert.deepEqual(approveArgs(item), { action: 'approve', id: 'launch-rule', kind: 'rule', expected_incoming: ITEM.incomingContent, expected_current: ITEM.currentContent });
  // Nothing active: no expected_current is sent.
  assert.deepEqual(approveArgs({ ...item, current: null }), { action: 'approve', id: 'launch-rule', kind: 'rule', expected_incoming: ITEM.incomingContent });
  assert.deepEqual(rejectArgs(item), { action: 'reject', id: 'launch-rule', kind: 'rule', expected_incoming: ITEM.incomingContent });
});

test('I1: the questions say what happens to the active version', () => {
  const item = parseItem(ITEM)!;
  assert.deepEqual(approveAsk('Alpha admin', item), {
    title: 'Approve the rule launch-rule?',
    message: 'It replaces the active version: every agent of Alpha admin receives the new text from now on.',
    confirm: 'Approve',
  });
  assert.equal(approveAsk('Alpha admin', { ...item, effect: 'new', current: null }).message, 'It becomes active: every agent of Alpha admin receives it from now on.');
  assert.equal(approveAsk('Alpha admin', { ...item, kind: 'skill', effect: 'duplicate' }).title, 'Approve the skill launch-rule?');
  assert.equal(approveAsk('Alpha admin', { ...item, effect: 'duplicate' }).message, 'The active version already says exactly this; approving only clears it from the queue.');
  assert.deepEqual(rejectAsk('Alpha admin', item), {
    title: 'Reject the rule launch-rule?',
    message: 'The received version is removed from the queue of Alpha admin. The active version stays as it is.',
    confirm: 'Reject',
  });
  assert.equal(rejectAsk('Alpha admin', { ...item, effect: 'new', current: null }).message, 'The received version is removed from the queue of Alpha admin. Nothing becomes active.');
});

test('I1: staged files that cannot be read are listed, not hidden', () => {
  assert.deepEqual(parseInvalid({ items: [], invalid: [{ kind: 'rule', id: 'broken', error: 'level: unknown level NOPE', path: '/srv/x' }, { kind: 'skill', id: '', error: 'x' }, 'x', { kind: 'rule', id: 'quiet' }] }), [
    // Only the three fields; a row without an id is no row; a missing reason says so.
    { kind: 'rule', id: 'broken', error: 'level: unknown level NOPE' },
    { kind: 'rule', id: 'quiet', error: 'The server gave no reason.' },
  ]);
  for (const raw of [null, {}, { invalid: 'x' }, { items: [] }]) assert.deepEqual(parseInvalid(raw), []);
});

