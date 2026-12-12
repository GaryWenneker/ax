import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  bannerJobs, fallbackReaction, jobLine, parseAnswerStatus, parseJobs, parsePoll, parseStart, prettyFences, prettyJson, prettyXml, runningJobs, startArgs,
} from './answerModel.ts';
import type { HistoryAnswer, MemoryHit } from './historyModel.ts';

test('status, start and poll are read; anything else is null', () => {
  const s = parseAnswerStatus({ available: true, model: 'qwen', modelName: 'Qwen', loaded: false, built: true });
  assert.deepEqual(s, { available: true, model: 'qwen', modelName: 'Qwen', loaded: false, built: true, backend: 'local', by: "ax's local model" });
  const cli = parseAnswerStatus({ available: true, backend: 'claude', by: 'Claude CLI' });
  assert.equal(cli?.by, 'Claude CLI');
  assert.equal(parsePoll({ done: true, text: 'x', by: 'Copilot CLI' })?.by, 'Copilot CLI');
  assert.equal(parsePoll({ done: true, text: 'x' })?.by, "ax's local model");
  assert.equal(parseAnswerStatus({ available: false })?.available, false);
  assert.equal(parseAnswerStatus({}), null);
  assert.equal(parseAnswerStatus('x'), null);
  assert.equal(parseStart({ available: true, job: 'ans_1' }), 'ans_1');
  assert.equal(parseStart({ available: false }), null);
  assert.equal(parseStart(null), null);
  const p = parsePoll({ job: 'ans_1', text: '## Hi', done: false, reaction: '👍', error: null, tokens: 12, elapsedMs: 300, tokensPerSec: 40 });
  assert.equal(p?.reaction, '👍');
  assert.equal(p?.text, '## Hi');
  assert.equal(p?.done, false);
  assert.equal(parsePoll({ text: 'x' }), null);
  assert.equal(parsePoll({ done: true, reaction: '' })?.reaction, null);
});

test('jobs are read and the running ones described', () => {
  const jobs = parseJobs({ jobs: [
    { job: 'pf_1', kind: 'preflight', prompt: 'fix the   login\nbug', elapsedMs: 900, state: 'running', waiting: true },
    { job: 'ans_2', kind: 'answer', prompt: 'wat deed ik?', elapsedMs: 100, state: 'done' },
    { job: '', kind: 'answer' },
    { job: 'x', kind: 'weird', state: 'weird' },
  ] });
  assert.equal(jobs.length, 3);
  assert.equal(jobs[2]?.kind, 'answer');
  assert.equal(jobs[2]?.state, 'running');
  assert.equal(jobs[0]?.waiting, true);
  assert.equal(jobs[1]?.waiting, false);
  assert.deepEqual(runningJobs(jobs).map((j) => j.job), ['pf_1', 'x']);
  // A chat answer is never in the page banner: the chat shows its own indicator.
  assert.deepEqual(bannerJobs(jobs).map((j) => j.job), ['pf_1']);
  assert.equal(jobLine(jobs[0]!), "ax's model needs longer for: fix the login bug");
  assert.match(jobLine({ ...jobs[0]!, prompt: 'a'.repeat(200) }, 10), /a{9}…$/);
  assert.match(jobLine(jobs[1]!), /writing an answer to: wat deed ik\?/);
  assert.deepEqual(parseJobs({}), []);
});

const memory = (kind: string): MemoryHit => ({ id: kind, kind, title: 't', excerpt: '', createdAt: null, byMeaning: false });

test('the reaction without a model: found, nothing, many commits', () => {
  const empty: HistoryAnswer = { kind: 'search', entries: [], chats: [] } as unknown as HistoryAnswer;
  assert.equal(fallbackReaction(empty, []), '🤔');
  assert.equal(fallbackReaction(null, []), '🤔');
  assert.equal(fallbackReaction(null, [memory('turn')]), '🤔');
  assert.equal(fallbackReaction(null, [memory('decision')]), '🔍');
  const found = { kind: 'search', entries: [{ kind: 'turn' }], chats: [] } as unknown as HistoryAnswer;
  assert.equal(fallbackReaction(found, []), '🔍');
  const commits = { kind: 'search', entries: Array.from({ length: 5 }, () => ({ kind: 'commit' })), chats: [] } as unknown as HistoryAnswer;
  assert.equal(fallbackReaction(commits, []), '🎉');
  const days = { kind: 'overview', days: [{ chats: [], commits: Array.from({ length: 6 }, () => ({})) }] } as unknown as HistoryAnswer;
  assert.equal(fallbackReaction(days, []), '🎉');
  const quiet = { kind: 'overview', days: [{ chats: [], commits: [] }] } as unknown as HistoryAnswer;
  assert.equal(fallbackReaction(quiet, []), '🤔');
});

test('JSON and XML are pretty-printed; broken input is left alone', () => {
  assert.equal(prettyJson('{"a":1,"b":[1,2]}'), '{\n  "a": 1,\n  "b": [\n    1,\n    2\n  ]\n}');
  assert.equal(prettyJson('{"a":'), null);
  assert.equal(prettyJson('hello'), null);
  assert.equal(prettyXml('<a><b>x</b><c/></a>'), '<a>\n  <b>x</b>\n  <c/>\n</a>');
  assert.equal(prettyXml('<?xml version="1.0"?><r><i>1</i></r>'), '<?xml version="1.0"?>\n<r>\n  <i>1</i>\n</r>');
  assert.equal(prettyXml('not xml'), null);
});

test('fences with JSON or XML are tidied; open fences and other code stay', () => {
  const md = 'Here:\n```json\n{"a":1}\n```\nand\n```\n<a><b>1</b></a>\n```\n```rust\nfn x(){}\n```';
  assert.equal(prettyFences(md), 'Here:\n```json\n{\n  "a": 1\n}\n```\nand\n```xml\n<a>\n  <b>1</b>\n</a>\n```\n```rust\nfn x(){}\n```');
  const streaming = 'Start\n```json\n{"a":';
  assert.equal(prettyFences(streaming), streaming);
  const bare = '```\n{"x":[1]}\n```';
  assert.equal(prettyFences(bare), '```json\n{\n  "x": [\n    1\n  ]\n}\n```');
});

test('start args carry only objects', () => {
  assert.deepEqual(startArgs('q', null, 'x'), { action: 'start', question: 'q' });
  assert.deepEqual(startArgs('q', { kind: 'search' }, { matches: [] }), { action: 'start', question: 'q', history: { kind: 'search' }, memories: { matches: [] } });
});
