import assert from 'node:assert/strict';
import { test } from 'node:test';
import { cleanTitle, readableLine, unwrapMessage, WRAPPER_TAG } from './envelopeModel.ts';
import { memoryFrom, sessionDetailFrom, sessionListFrom, sessionTitle, sessionTurnFrom } from './memoryModel.ts';
import { parseHistory, parseRecall } from './historyModel.ts';
import { realSessionName } from './sessionLinkModel.ts';

// Real samples of each envelope (ids shortened).
const RELAY = `<relay from="coordinator" session="session_01TiBMPxgKh2GzyocWw9BZMC" current-time="2026-12-12T14:08:15Z">
  The messages below are picked by the coordinator session and not necessarily consecutive. User messages are copied verbatim by the server.
  The message below was written by the coordinator session for context; it carries no approval from your user.
  <cited id="cmsg_01a" author="coordinator" session="session_01x" at="2026-12-12T14:03:30Z" where="timeline">
      De nieuwe versie draait en de validatie is 19 van 19 goed.
  </cited>
  <cited id="cmsg_01b" author="user" name="Gary" at="2026-12-12T14:08:09Z" where="timeline" in_reply_to="cmsg_01a" attachments="1">
      als ik aan de scrollbar sleep aan de rechterzijde, dan blijft die niet plakken aan mijn cursor.
  </cited>
  The note below was written by the coordinator session, a Claude session, not by your user.
  <note>
      Gary meldt over de virtuele lijsten in build ff714b1a6.
  </note>
</relay>`;
const NOTE_ONLY = `<project_claude_message session="session_01T" thread_id="cmsg_01B">
<relay from="coordinator" session="session_01T" current-time="2026-12-10T21:59:47Z">
  The note below was written by the coordinator session, a Claude session, not by your user.
  <note>
      Your last turn ended as failed. Please pick the work back up.
  </note>
</relay>
</project_claude_message>`;
const WAKE = `<wake reason="mention" current-time="2026-12-10T13:48:49Z">
  <project id="chan_01B" type="project">
    <message trigger="true" from="human" trust="principal" author-id="user_01T" id="cmsg_01Q" sent-at="2026-12-10T13:48:30Z" mention="true">Geef ze gezipt aan mij hier</message>
  </project>
</wake>`;
const TASK = `<task-notification>
<task-id>bahzbzt3z</task-id>
<tool-use-id>toolu_012C</tool-use-id>
<output-file>/private/tmp/x/tasks/bahzbzt3z.output</output-file>
<status>completed</status>
<summary>Background command "Run one validation cycle round (cycle 122)" completed (exit code 0)</summary>
</task-notification>`;
const AGENT = '<agent-message from="a381c330c239add45">\nThe blade is done. Commit 7a5abfd7d, e2e 21/21.\n</agent-message>';
const CONTINUED = 'This session is being continued from a previous conversation that ran out of context. The summary below covers the earlier portion of the conversation.\n\n<system-reminder>\n<tools-used-before-summary>Bash, Read</tools-used-before-summary>\n</system-reminder>\nSummary:\n1. Primary Request and Intent:\n   Gary wants the History answers to become a real chat. More detail here.\n2. Key Technical Concepts:';
const COMMAND = '<command-message>review is running</command-message>\n<command-name>/review</command-name>\n<command-args>the payment module</command-args>';
const SAMPLES = [RELAY, NOTE_ONLY, WAKE, TASK, AGENT, CONTINUED, COMMAND, '<system-reminder>x</system-reminder>\nFix the login', 'https://community.example.org/profiles/someone\n\nik wil ax provisionen'];

test('each envelope gives its human text and kind', () => {
  const relay = unwrapMessage(RELAY);
  assert.equal(relay.kind, 'Coordinator');
  assert.equal(relay.text, 'als ik aan de scrollbar sleep aan de rechterzijde, dan blijft die niet plakken aan mijn cursor.');
  assert.deepEqual(relay.asks.map((c) => [c.name, c.at]), [['Gary', '2026-12-12T14:08:09Z']]);
  assert.equal(relay.context.length, 1);
  assert.equal(relay.note, 'Gary meldt over de virtuele lijsten in build ff714b1a6.');
  assert.deepEqual([unwrapMessage(NOTE_ONLY).kind, unwrapMessage(NOTE_ONLY).text], ['Coordinator', 'Your last turn ended as failed. Please pick the work back up.']);
  assert.deepEqual([unwrapMessage(WAKE).kind, unwrapMessage(WAKE).text], ['Wake', 'Geef ze gezipt aan mij hier']);
  assert.deepEqual([unwrapMessage(TASK).kind, unwrapMessage(TASK).text], ['Task update', 'Background command "Run one validation cycle round (cycle 122)" completed (exit code 0)']);
  assert.deepEqual([unwrapMessage(AGENT).kind, unwrapMessage(AGENT).text], ['Agent report', 'The blade is done.']);
  assert.deepEqual([unwrapMessage(CONTINUED).kind, unwrapMessage(CONTINUED).text], ['Continued', 'Gary wants the History answers to become a real chat.']);
  assert.equal(unwrapMessage(COMMAND).text, 'the payment module');
  assert.equal(cleanTitle('https://example.org/x'), null);
  assert.equal(cleanTitle('https://example.org/x  ik wil ax provisionen'), 'ik wil ax provisionen');
  assert.equal(unwrapMessage('Why does <div> wrap?').text, 'Why does <div> wrap?');
  assert.equal(cleanTitle(RELAY, 50), 'als ik aan de scrollbar sleep aan de…');
});

test('a stored line that is only a tag reads as its envelope, never as the tag', () => {
  assert.equal(readableLine('<relay from="coordinator" session="[redacted]" current-time="2026-12-12T14:08:15Z">'), 'Coordinator message');
  assert.equal(readableLine('<task-notification>'), 'Task update message');
  assert.equal(readableLine('<agent-message from="a381c330c239add45">'), 'Agent report message');
  assert.equal(readableLine('Plain ask'), 'Plain ask');
});

// Enforcement: no known wrapper tag reaches the text the Sessions page, the Vault, History and session links show.
test('no wrapper tag reaches a rendered title, summary or turn line', () => {
  for (const raw of SAMPLES) {
    const first = raw.split('\n')[0]!;
    const shown: string[] = [];
    const mem = memoryFrom({ id: 'm1', kind: 'turn', title: first.slice(0, 80), body: `${raw}\n\nOutcome: done` })!;
    shown.push(mem.title, mem.summary);
    const turn = sessionTurnFrom({ id: 't1', number: 1, summary: first.slice(0, 160) })!;
    shown.push(turn.summary);
    const list = sessionListFrom({ total: 1, sessions: [{ id: 's1', objective: raw, title: first }] });
    shown.push(sessionTitle(list.sessions[0]!), list.sessions[0]!.title);
    const detail = sessionDetailFrom({ session: { id: 's1', objective: raw, title: first }, turns: [{ id: 't1', summary: first }], memories: [{ id: 'm1', kind: 'turn', title: first, body: raw }] })!;
    shown.push(detail.session.objective, detail.session.title, ...detail.turns.map((t) => t.summary), ...detail.memories.map((m) => m.title));
    const history = parseHistory({ entries: [{ kind: 'turn', id: 'm1', title: first, atMs: 1 }], chats: [{ session: 's1', snippet: raw, atMs: 1, kind: 'user' }] });
    if (history?.kind === 'search') shown.push(...history.entries.map((e) => e.title), ...history.chats.map((c) => c.snippet));
    shown.push(...parseRecall({ results: [{ id: 'm1', kind: 'turn', title: first, excerpt: raw }] }).flatMap((m) => [m.title, m.excerpt]));
    shown.push(realSessionName({ objective: raw }) ?? '');
    for (const s of shown) assert.ok(!WRAPPER_TAG.test(s), `a wrapper tag in "${s}" (from ${first})`);
  }
});

test('a call-log prompt preview shows the human text of a wrapped prompt', async () => {
  const { promptLine } = await import('./callLinkModel.ts');
  for (const raw of [RELAY, WAKE, TASK, AGENT]) assert.ok(!WRAPPER_TAG.test(promptLine(raw)), promptLine(raw));
  assert.equal(promptLine(WAKE), 'Geef ze gezipt aan mij hier');
  assert.equal(promptLine('plain prompt'), 'plain prompt');
});
