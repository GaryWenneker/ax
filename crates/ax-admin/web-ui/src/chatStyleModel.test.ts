import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  DEFAULT_MOMENTS, chatChanged, chatIsDefault, chatPayload, chatProblems, emojiProblem, parseChatStyle, type ChatStyle,
} from './chatStyleModel.ts';
import { parseSettings } from './settingsModel.ts';

const MOMENTS = [
  { key: 'done', label: 'Task done' }, { key: 'passed', label: 'Build or tests passed' }, { key: 'failed', label: 'Build or tests failed' },
  { key: 'warning', label: 'Warning, risk or irreversible step' }, { key: 'waiting', label: 'Waiting for your decision or password' }, { key: 'restart', label: 'Restart or install' },
];
const ANSWER = {
  settings: { 'chat.emoji': 'off', 'chat.emojiMoments': { ...DEFAULT_MOMENTS, done: '🎯' }, 'ui.verbose_mcp': true },
  schema: [
    { key: 'ui.verbose_mcp', group: 'agent', label: 'MCP output', description: '', type: 'boolean', default: true },
    { key: 'chat.emoji', group: 'chat', type: 'enum', label: 'Emoji in answers', options: [{ value: 'moments', label: 'Moments' }, { value: 'off', label: 'Off' }, { value: 'free', label: 'Free' }], default: 'moments', scope: 'project', description: 'Whether agents use emoji.' },
    { key: 'chat.emojiMoments', group: 'chat', type: 'emojiMap', label: 'Moment emoji', default: { ...DEFAULT_MOMENTS }, moments: MOMENTS, scope: 'project', description: 'One emoji per moment.' },
  ],
};

const style = (): ChatStyle => {
  const parsed = parseChatStyle(ANSWER);
  assert.ok(parsed);
  return parsed;
};

test('the chat settings are read with their labels and defaults', () => {
  const s = style();
  assert.equal(s.mode, 'off');
  assert.equal(s.defaultMode, 'moments');
  assert.equal(s.moments.done, '🎯');
  assert.equal(s.moments.waiting, '✋');
  assert.deepEqual(s.defaults, DEFAULT_MOMENTS);
  assert.deepEqual(s.list.map((m) => m.key), ['done', 'passed', 'failed', 'warning', 'waiting', 'restart']);
  assert.deepEqual(s.modes.map((m) => m.label), ['Moments', 'Off', 'Free']);
  assert.equal(s.about.moments, 'One emoji per moment.');
});

test('missing or odd chat values fall back to the defaults', () => {
  const s = parseChatStyle({ settings: { 'chat.emoji': 'loud', 'chat.emojiMoments': { done: 7, failed: '' } }, schema: [{ key: 'chat.emoji' }] });
  assert.ok(s);
  assert.equal(s.mode, 'moments');
  assert.deepEqual(s.moments, DEFAULT_MOMENTS);
  assert.equal(s.list.length, 6);
  assert.equal(s.list[0]?.label, 'Task done');
});

test('an answer without chat.emoji has no chat style', () => {
  for (const raw of [null, {}, { settings: {}, schema: [] }, { settings: {}, schema: [{ key: 'ui.verbose_mcp' }] }]) {
    assert.equal(parseChatStyle(raw), null);
  }
});

test('the generic settings leave the chat keys to their own section', () => {
  const data = parseSettings(ANSWER);
  assert.ok(data);
  assert.deepEqual(data.schema.map((d) => d.key), ['ui.verbose_mcp']);
  assert.equal(data.settings['chat.emoji'], undefined);
  assert.equal(data.chat?.mode, 'off');
  assert.equal(parseSettings({ settings: {}, schema: [] })?.chat, null);
});

test('a save sends only what changed, and a default map as null', () => {
  const s = style();
  const same = { mode: s.mode, moments: { ...s.moments } };
  assert.equal(chatChanged(s, same), false);
  assert.deepEqual(chatPayload(s, same), {});
  assert.deepEqual(chatPayload(s, { ...same, mode: 'moments' }), { 'chat.emoji': 'moments' });
  assert.deepEqual(chatPayload(s, { ...same, moments: { ...s.moments, failed: ' ❌ ' } }), { 'chat.emojiMoments': { ...s.moments, failed: '❌' } });
  const reset = { mode: s.defaultMode, moments: { ...s.defaults } };
  assert.equal(chatIsDefault(s, reset), true);
  assert.equal(chatIsDefault(s, same), false);
  assert.deepEqual(chatPayload(s, reset), { 'chat.emoji': 'moments', 'chat.emojiMoments': null });
});

test('each moment needs exactly one emoji while the mode is Moments', () => {
  assert.equal(emojiProblem('✅'), null);
  assert.equal(emojiProblem('⚠️'), null);
  assert.equal(emojiProblem('👍🏽'), null);
  assert.equal(emojiProblem('🇳🇱'), null);
  assert.equal(emojiProblem(''), 'Enter one emoji.');
  assert.equal(emojiProblem('ok'), 'Enter exactly one emoji.');
  assert.equal(emojiProblem('✅✅'), 'Enter exactly one emoji.');
  assert.equal(emojiProblem('x'), 'Enter exactly one emoji.');
  const s = style();
  const bad = { mode: 'moments' as const, moments: { ...s.moments, done: 'done' } };
  assert.deepEqual(chatProblems(s, bad), { done: 'Enter exactly one emoji.' });
  assert.deepEqual(chatProblems(s, { ...bad, mode: 'off' }), {});
});
