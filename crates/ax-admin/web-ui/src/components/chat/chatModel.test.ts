import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  ask, asMarkdown, busy, contextFor, CONTEXT_CHARS, editAndResend, emptyChat, loadChat, looksLikeQuestion, questionOf, quote,
  reactionCount, regenerate, remove, saveChat, setAxReaction, toggleReaction, update, markLooking, settleReply, LOOKING, chatPeriod, type Chat,
} from './chatModel.ts';
import type { KeyValueStore } from './emojiModel.ts';

const memStore = (): KeyValueStore & { map: Map<string, string> } => {
  const map = new Map<string, string>();
  return { map, getItem: (k) => map.get(k) ?? null, setItem: (k, v) => { map.set(k, v); }, removeItem: (k) => { map.delete(k); } };
};

/** A chat with `n` finished question/answer pairs. */
function chatWith(n: number): Chat {
  let chat = emptyChat();
  for (let i = 1; i <= n; i++) {
    const r = ask(chat, `question ${i}`, i * 1000, { user: `q${i}`, reply: `a${i}` });
    chat = update(r.chat, r.replyId, { text: `answer ${i}`, state: 'done' });
  }
  return chat;
}

test('ask adds the question and a pending answer; the first question is the seed', () => {
  const r = ask(emptyChat(), '  What did I do yesterday?  ', 5, { user: 'q', reply: 'a' });
  assert.equal(r.chat.seed, 'What did I do yesterday?');
  assert.deepEqual(r.chat.messages.map((m) => [m.id, m.role, m.state]), [['q', 'user', 'done'], ['a', 'assistant', 'pending']]);
  assert.equal(r.chat.messages[1]?.replyTo, 'q');
  assert.equal(busy(r.chat)?.id, 'a');
  assert.equal(questionOf(r.chat, 'a')?.text, 'What did I do yesterday?');
});

test('the context window holds the last turns before the question, clipped, without failed answers', () => {
  let chat = chatWith(5);
  const r = ask(chat, 'follow up', 9000, { user: 'q6', reply: 'a6' });
  chat = r.chat;
  const ctx = contextFor(chat, 'a6');
  assert.equal(ctx.length, 6);
  assert.deepEqual(ctx[0], { role: 'user', text: 'question 3' });
  assert.deepEqual(ctx[5], { role: 'assistant', text: 'answer 5' });
  assert.equal(contextFor(chat, 'a6', 2).length, 2);
  // The first question has no earlier turns.
  assert.deepEqual(contextFor(chat, 'a1'), []);
  // A failed answer does not go along; a long one is clipped.
  chat = update(chat, 'a5', { state: 'failed' });
  chat = update(chat, 'a4', { text: 'x'.repeat(CONTEXT_CHARS * 2) });
  const ctx2 = contextFor(chat, 'a6');
  assert.ok(!ctx2.some((t) => t.text === 'answer 5'));
  assert.ok(ctx2.every((t) => t.text.length <= CONTEXT_CHARS));
});

test('reactions toggle, and ax and the person each count once', () => {
  let chat = chatWith(1);
  chat = setAxReaction(chat, 'q1', '🔍');
  assert.deepEqual(chat.messages[0]?.reactions, [{ emoji: '🔍', ax: true, mine: false }]);
  chat = toggleReaction(chat, 'q1', '🔍');
  assert.equal(reactionCount(chat.messages[0]!.reactions[0]!), 2);
  chat = toggleReaction(chat, 'q1', '🔍');
  assert.equal(reactionCount(chat.messages[0]!.reactions[0]!), 1);
  chat = toggleReaction(chat, 'a1', '👍');
  chat = toggleReaction(chat, 'a1', '🎉');
  assert.deepEqual(chat.messages[1]?.reactions.map((r) => r.emoji), ['👍', '🎉']);
  chat = toggleReaction(chat, 'a1', '👍');
  assert.deepEqual(chat.messages[1]?.reactions.map((r) => r.emoji), ['🎉']);
  // A new model reaction replaces the old one of ax, not the person's.
  chat = toggleReaction(chat, 'q1', '👀');
  chat = setAxReaction(chat, 'q1', '👀');
  assert.deepEqual(chat.messages[0]?.reactions, [{ emoji: '👀', ax: true, mine: true }]);
  chat = setAxReaction(chat, 'q1', null);
  assert.deepEqual(chat.messages[0]?.reactions, [{ emoji: '👀', ax: false, mine: true }]);
});

test('edit & resend replaces the question and drops what came after it', () => {
  const chat = chatWith(3);
  const r = editAndResend(chat, 'q2', 'question two, better', 7000, 'new');
  assert.ok(r);
  assert.deepEqual(r.chat.messages.map((m) => m.id), ['q1', 'a1', 'q2', 'new']);
  assert.equal(r.chat.messages[2]?.text, 'question two, better');
  assert.equal(r.chat.messages[2]?.edited, true);
  assert.equal(r.chat.messages[3]?.state, 'pending');
  assert.equal(editAndResend(chat, 'a1', 'x'), null);
  assert.equal(editAndResend(chat, 'q1', '   '), null);
  // Editing the first question changes the seed.
  assert.equal(editAndResend(chat, 'q1', 'first')?.chat.seed, 'first');
});

test('regenerate drops the answer and what followed, and waits for a new one', () => {
  const chat = chatWith(3);
  const r = regenerate(chat, 'a2', 8000, 'again');
  assert.ok(r);
  assert.deepEqual(r.chat.messages.map((m) => m.id), ['q1', 'a1', 'q2', 'again']);
  assert.equal(r.chat.messages[3]?.replyTo, 'q2');
  assert.equal(regenerate(chat, 'q1'), null);
});

test('delete takes a question with its answers; an empty chat has no seed', () => {
  const chat = chatWith(2);
  assert.deepEqual(remove(chat, 'q1').messages.map((m) => m.id), ['q2', 'a2']);
  assert.deepEqual(remove(chat, 'a2').messages.map((m) => m.id), ['q1', 'a1', 'q2']);
  assert.equal(remove(remove(chat, 'q1'), 'q2').seed, '');
});

test('the chat is kept per page in storage; an unfinished answer reads back as stopped', () => {
  const store = memStore();
  let chat = chatWith(1);
  chat = toggleReaction(chat, 'a1', '🎉');
  const r = ask(chat, 'more', 3000, { user: 'q2', reply: 'a2' });
  chat = update(r.chat, 'a2', { text: 'half', state: 'streaming' });
  saveChat(store, 'history', chat);
  assert.ok(store.map.has('ax-admin.chat.history'));
  const back = loadChat(store, 'history');
  assert.equal(back.seed, 'question 1');
  assert.deepEqual(back.messages.map((m) => m.state), ['done', 'done', 'done', 'stopped']);
  assert.deepEqual(back.messages[1]?.reactions, [{ emoji: '🎉', ax: false, mine: true }]);
  assert.deepEqual(loadChat(store, 'search'), emptyChat());
  saveChat(store, 'history', emptyChat());
  assert.ok(!store.map.has('ax-admin.chat.history'));
  store.setItem('ax-admin.chat.bad', '{nope');
  assert.deepEqual(loadChat(store, 'bad'), emptyChat());
  assert.deepEqual(loadChat(null, 'history'), emptyChat());
});

test('quote and Markdown copies', () => {
  const chat = chatWith(1);
  assert.equal(quote({ ...chat.messages[1]!, text: 'line one\n\nline two' }), '> line one\n>\n> line two\n\n');
  const md = asMarkdown(chat.messages[0]!, 'en-GB');
  assert.ok(md.startsWith('**You** · '));
  assert.ok(md.endsWith('\n\nquestion 1\n'));
  assert.ok(asMarkdown(chat.messages[1]!, 'en-GB').startsWith('**ax**'));
});

test('free text reads as a question', () => {
  for (const q of ['what did I do yesterday', 'Wat heb ik gisteren gedaan', 'commits about auth?', 'how does preflight work']) assert.ok(looksLikeQuestion(q), q);
  for (const q of ['settings', 'history', 'ru', 'api keys']) assert.ok(!looksLikeQuestion(q), q);
});

test('the palette puts Ask ax first for a question or a poor match, else last', async () => {
  const { askPlacement } = await import('./chatModel.ts');
  assert.equal(askPlacement('', ['History']), null);
  assert.equal(askPlacement('what did I do yesterday', ['History']), 'top');
  assert.equal(askPlacement('hist', ['History', 'Settings']), 'bottom');
  assert.equal(askPlacement('flux capacitor', ['History', 'Settings']), 'top');
  assert.equal(askPlacement('settings', []), 'top');
});

test('a page answer that stood in for the model, and its summary, survive a reload; a summary being written counts as busy', () => {
  const store = memStore();
  let r = ask(emptyChat('wat deed je gisteren'), 'wat deed je gisteren');
  let chat = update(r.chat, r.replyId, { text: 'Gisteren 3 chats.', state: 'done', byPage: true, fellBack: true });
  assert.equal(busy(chat), null);
  chat = update(chat, r.replyId, { summaryState: 'streaming', summary: 'Je werkte aan' });
  assert.equal(busy(chat)?.id, r.replyId);
  saveChat(store, 'history', chat);
  const back = loadChat(store, 'history');
  const answer = back.messages[1]!;
  assert.equal(answer.fellBack, true);
  assert.equal(loadChat(store, 'history').messages[1]!.view, undefined);
  assert.equal(answer.byPage, true);
  // A summary cut off by the reload is kept as far as it got.
  assert.equal(answer.summaryState, 'done');
  assert.equal(answer.summary, 'Je werkte aan');
  assert.equal(busy(back), null);
  r = ask(emptyChat('x'), 'x');
  saveChat(store, 'h2', update(r.chat, r.replyId, { state: 'done', byPage: true, summaryState: 'pending' }));
  assert.equal(loadChat(store, 'h2').messages[1]!.summaryState, 'failed');
});

test("a routed answer keeps its view across a reload", () => {
  const store = memStore();
  const r = ask(emptyChat('q'), 'q');
  saveChat(store, 'search', update(r.chat, r.replyId, { text: 'wie roept record_payment aan?', state: 'done', byPage: true, view: 'ask' }));
  assert.equal(loadChat(store, 'search').messages[1]!.view, 'ask');
});

test('a normal question and answer leave no reaction of ax on the question', () => {
  const r = ask(emptyChat('q'), 'wat deed ik gisteren');
  let chat = update(r.chat, r.replyId, { text: 'Je werkte aan', state: 'streaming' });
  chat = settleReply(chat, r.replyId, { text: 'Je werkte aan de history.', state: 'done' });
  assert.deepEqual(chat.messages[0]!.reactions, []);
});

test('only a slow answer gets 👀, and it goes when the answer arrives; the person’s reactions stay', () => {
  const r = ask(emptyChat('q'), 'q');
  let chat = toggleReaction(r.chat, r.questionId, '🎉');
  chat = markLooking(chat, r.replyId);
  assert.deepEqual(chat.messages[0]!.reactions.map((x) => [x.emoji, x.ax, x.mine]), [[LOOKING, true, false], ['🎉', false, true]]);
  chat = settleReply(chat, r.replyId, { text: 'done', state: 'done' });
  assert.deepEqual(chat.messages[0]!.reactions.map((x) => [x.emoji, x.ax, x.mine]), [['🎉', false, true]]);
  // An answer already written is not marked afterwards.
  assert.deepEqual(markLooking(chat, r.replyId), chat);
});

test('the chat period is the last answer that named one, before a given reply too', () => {
  const first = ask(emptyChat('wat deed je gisteren'), 'wat deed je gisteren', 1);
  let c = settleReply(first.chat, first.replyId, { text: 'a', state: 'done' });
  assert.equal(chatPeriod(c), null);
  let r = ask(c, 'toon dat van vandaag in een tabel', 2);
  const today = { label: 'Today', since: '2026-12-12', until: '2026-12-12' };
  c = settleReply(r.chat, r.replyId, { text: 'b', state: 'done', period: today });
  assert.deepEqual(chatPeriod(c), today);
  r = ask(c, 'en gisteren in een tabel', 3);
  // Before the new reply is written the chat is still about today.
  assert.deepEqual(chatPeriod(r.chat, r.replyId), today);
  const yesterday = { label: 'Yesterday', since: '2026-12-11', until: '2026-12-11' };
  c = settleReply(r.chat, r.replyId, { text: 'c', state: 'done', period: yesterday });
  assert.deepEqual(chatPeriod(c), yesterday);
  // Regenerating drops the reply's period until it is written again.
  const again = regenerate(c, r.replyId, 4, 'r4')!;
  assert.deepEqual(chatPeriod(again.chat), today);
});
