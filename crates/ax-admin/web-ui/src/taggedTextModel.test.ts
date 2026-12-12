import assert from 'node:assert/strict';
import { test } from 'node:test';
import { cleanMarkupTitle, hasTagLines, parseTagged, readTag, tagPieces, type TaggedNode } from './taggedTextModel.ts';

// The shape of a real `ax preflight` answer.
const PREFLIGHT = `# Ax context

Project: \`/Users/me/ax\`

<ax_policy note="Team rules and skills matched for this prompt — apply before editing.">
## Rules (always apply)

## Rules (matched for this prompt)

_Unchanged since earlier in this session (bodies not resent): english-only (CRITICAL)._

</ax_policy>
<ax_audits note="Edit these files. Leave each skill and rule enabled.">
<ax_audit kind="skill" name="domain" file="/Users/me/ax/.agents/skills/domain/SKILL.md">
Edit this file. Leave it enabled.
- warn missing-file: .ax/domain-graph.json Add that file or remove the reference.
</ax_audit>

</ax_audits>

PR review comments: Nederlands (reviews.commentLanguage=nl)

<ax_chat session=f2b2be56-f559-48f4-82b6-11b10eea2bd2 graph=32cf3ee731cae28c>Pass "session": "f2b2be56" to every ax tool call.</ax_chat>
<ax_section name="nudge">
<ax_session_nudge>5 turns since the notes were last written.</ax_session_nudge>
</ax_section>
<ax_section name="spec">
spec: link-plans
approved: v3`;

const shape = (nodes: TaggedNode[]): unknown[] => nodes.map((n) => (n.kind === 'text' ? 'md' : n.kind === 'tag' ? `${n.closing ? '/' : ''}${n.tag.name}` : { [n.tag.name]: shape(n.children) }));

test('a preflight answer becomes Markdown runs and tag blocks, nested as written', () => {
  assert.deepEqual(shape(parseTagged(PREFLIGHT)), [
    'md',
    { ax_policy: ['md'] },
    { ax_audits: [{ ax_audit: ['md'] }] },
    'md',
    { ax_chat: ['md'] },
    { ax_section: [{ ax_session_nudge: ['md'] }] },
    // Never closed: the tag stays a coloured line, its text follows it unframed.
    'ax_section',
    'md',
  ]);
});

test('attributes are read quoted, unquoted and with > inside quotes', () => {
  const policy = parseTagged(PREFLIGHT).find((n) => n.kind === 'block' && n.tag.name === 'ax_policy');
  assert.ok(policy && policy.kind === 'block');
  assert.deepEqual(policy.tag.attrs, [{ name: 'note', value: 'Team rules and skills matched for this prompt — apply before editing.', quote: '"' }]);
  const chat = readTag('<ax_chat session=f2b2 graph=32cf>');
  assert.deepEqual(chat?.tag.attrs.map((a) => [a.name, a.value, a.quote]), [['session', 'f2b2', ''], ['graph', '32cf', '']]);
  assert.equal(readTag('<a title="x > y">')?.tag.attrs[0]?.value, 'x > y');
  assert.equal(readTag('<br/>')?.tag.selfClosing, true);
  assert.equal(readTag('< not a tag>'), null);
  assert.equal(readTag('<a b="unclosed>'), null);
});

test('the Markdown inside a block is kept for the Markdown renderer', () => {
  const audit = parseTagged('<ax_audit kind="skill">\nEdit this file.\n- warn one\n- warn two\n</ax_audit>');
  assert.equal(audit.length, 1);
  const block = audit[0]!;
  assert.ok(block.kind === 'block');
  assert.equal(block.lines, 3);
  assert.deepEqual(block.children, [{ kind: 'text', text: 'Edit this file.\n- warn one\n- warn two' }]);
});

test('tags inside a code fence are text, and a stray closer is a lone tag', () => {
  const nodes = parseTagged('```xml\n<a>\n</a>\n```\n</b>');
  assert.deepEqual(shape(nodes), ['md', '/b']);
  assert.equal((nodes[0] as { text: string }).text, '```xml\n<a>\n</a>\n```');
});

test('a block may end on the line of its last text', () => {
  assert.deepEqual(shape(parseTagged('<note>\nfirst\nlast words.</note>\nafter')), [{ note: ['md'] }, 'md']);
});

test('only text with tag lines is shown as tagged text', () => {
  assert.equal(hasTagLines(PREFLIGHT), true);
  assert.equal(hasTagLines('# Title\n\nUse `<id>` here, a < b > c.'), false);
  assert.equal(hasTagLines('```\n<a>\n</a>\n```'), false);
});

test('a tag is coloured by part: name, attribute names and values', () => {
  const tag = readTag('<ax_audit kind="skill" open>')!.tag;
  assert.deepEqual(tagPieces(tag).map((p) => [p.text, p.cls]), [
    ['<', 'hljs-punctuation'], ['ax_audit', 'hljs-name'],
    [' ', ''], ['kind', 'hljs-attr'], ['=', 'hljs-punctuation'], ['"skill"', 'hljs-string'],
    [' ', ''], ['open', 'hljs-attr'],
    ['>', 'hljs-punctuation'],
  ]);
  assert.equal(tagPieces(tag, true).map((p) => p.text).join(''), '</ax_audit>');
});

test('a title written as markup gets a clean title and the session it names', () => {
  assert.deepEqual(cleanMarkupTitle('<project_claude_message session="session_01Ti" thread_id="cm'), { title: 'Message from the project coordinator', session: 'session_01Ti' });
  assert.deepEqual(cleanMarkupTitle('<relay from="coordinator" session="s1" current-time="2026-12-11T07:39:3…'), { title: 'Relayed message from the coordinator', session: 's1' });
  assert.equal(cleanMarkupTitle('<task-notification>')?.title, 'Background task finished');
  assert.equal(cleanMarkupTitle('<command-name>/clear</command-name>')?.title, 'Command /clear');
  assert.equal(cleanMarkupTitle('<some_wrapper>Fix the ledger totals</some_wrapper>')?.title, 'Fix the ledger totals');
  assert.equal(cleanMarkupTitle('<odd_thing>')?.title, 'Odd thing');
  assert.equal(cleanMarkupTitle('Fix the ledger'), null);
});
