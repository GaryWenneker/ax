import assert from 'node:assert/strict';
import { test } from 'node:test';
import { sessionListFrom } from './memoryModel.ts';
import { callsOfSession, clipLabel, handVaultSession, sessionLabel, sessionTitles, sessionsUnknown, shortSessionId, takeVaultSession } from './sessionLinkModel.ts';

test('a session is named by its title, else by its short id', () => {
  const { sessions } = sessionListFrom({
    sessions: [
      { id: 'axs_with_objective', objective: 'Link the log to the sessions' },
      { id: 'axs_without_notes', notes: false, agent: 'claude-code', turns: 3 },
    ],
  });
  const titles = sessionTitles(sessions);
  assert.equal(sessionLabel('axs_with_objective', titles), 'Link the log to the sessions');
  assert.equal(sessionLabel('axs_without_notes', titles), 'claude-code session · 3 turns, no notes');
  assert.equal(sessionLabel('axs_0123456789abcdef', titles), 'axs_012345…', 'an unknown session shows its short id');
  assert.equal(shortSessionId('chat-a'), 'chat-a', 'a short id stays whole');
  assert.equal(clipLabel('Link the log to the sessions', 12), 'Link the lo…');
  assert.equal(clipLabel('short'), 'short');
});

test('the calls of a session are checked row by row', () => {
  const entries = [{ id: 3, sessionId: 'a' }, { id: 2, sessionId: 'b' }, { id: 1, sessionId: null }];
  assert.deepEqual(callsOfSession(entries, 'a').map((e) => e.id), [3]);
  assert.deepEqual(callsOfSession(entries, 'z'), []);
  assert.equal(sessionsUnknown(entries), false);
  assert.equal(sessionsUnknown([{ sessionId: null }, { sessionId: null }]), true, 'an environment that records no session');
  assert.equal(sessionsUnknown([]), false, 'an empty log says nothing');
});

test('a session is handed to the Vault once', () => {
  const kept = new Map<string, string>();
  const storage = {
    getItem: (k: string) => kept.get(k) ?? null,
    setItem: (k: string, v: string) => { kept.set(k, v); },
    removeItem: (k: string) => { kept.delete(k); },
  };
  assert.equal(takeVaultSession(storage), '');
  handVaultSession(storage, 'axs_1');
  assert.equal(takeVaultSession(storage), 'axs_1');
  assert.equal(takeVaultSession(storage), '', 'taken once');
  const blocked = { getItem: () => { throw new Error('blocked'); }, setItem: () => { throw new Error('blocked'); }, removeItem: () => {} };
  handVaultSession(blocked, 'axs_1');
  assert.equal(takeVaultSession(blocked), '');
  assert.equal(takeVaultSession(null), '');
});
