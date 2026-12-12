import assert from 'node:assert/strict';
import { test } from 'node:test';
import { chipOf, isPreflightText, noteOf, policySections, preflightParts, sectionLabel } from './preflightViewModel.ts';

// The shape of a real `ax preflight` answer (crates/ax-policy/src/format.rs, ax-skill-catalog audit.rs).
const PREFLIGHT = `# Ax context

Project: \`/Users/me/ax\`

<ax_policy note="Team rules and skills matched for this prompt — apply before editing.">
## Rules (always apply)

### [CRITICAL] english-only

All UI text is English.

## Rules (matched for this prompt)

_Unchanged since earlier in this session (bodies not resent): slim-ax-only (CRITICAL), [redacted] (CRITICAL), docs-with-features (WARNING), skill release. If they are not in your context, call \`ax_rules\` / \`ax_skill\` by name._

## Suggested skills

### skill: release-checklist (summary)

Prepare a release.

</ax_policy>
<ax_audits note="Edit these files. Leave each skill and rule enabled.">
<ax_audit kind="skill" name="domain" file="/Users/me/ax/.agents/skills/domain/SKILL.md">
Edit this file. Leave it enabled.
- warn missing-file: .ax/domain-graph.json Add that file or remove the reference.
- error bad-front-matter: line 3 Fix it.
</ax_audit>

</ax_audits>

<ax_chat session=f2b2be56-f559 graph=32cf>Pass "session": "f2b2be56" to every call.</ax_chat>
<ax_section name="project_memory">
- admin-ui: AX Admin UI conventions
</ax_section>
<ax_other x="1">
kept
</ax_other>`;

test('a preflight answer is recognised by its heading or its own tags', () => {
  assert.equal(isPreflightText(PREFLIGHT), true);
  assert.equal(isPreflightText('<ax_chat session=x>hi</ax_chat>'), true);
  assert.equal(isPreflightText('# Other\n<b>x</b>'), false);
});

test('the parts are the header, policy, audits, chat, sections and unknown tags', () => {
  const parts = preflightParts(PREFLIGHT);
  assert.deepEqual(parts.map((p) => p.kind), ['header', 'policy', 'audits', 'chat', 'section', 'node']);
  assert.deepEqual(parts[0], { kind: 'header', title: 'Ax context', project: '/Users/me/ax', text: '' });
  const chat = parts[3]!;
  assert.deepEqual(chat, { kind: 'chat', session: 'f2b2be56-f559', text: 'Pass "session": "f2b2be56" to every call.' });
  const section = parts[4]!;
  assert.ok(section.kind === 'section' && section.name === 'project_memory');
});

test('policy sections hold sent rules, skills and the unchanged list as chips', () => {
  const policy = preflightParts(PREFLIGHT)[1]!;
  assert.ok(policy.kind === 'policy');
  assert.equal(policy.note, 'Team rules and skills matched for this prompt — apply before editing.');
  assert.deepEqual(policy.sections.map((s) => s.heading), ['Rules (always apply)', 'Rules (matched for this prompt)', 'Suggested skills']);
  assert.deepEqual(policy.sections[0]!.items, [{ kind: 'rule', id: 'english-only', level: 'CRITICAL', summary: false, body: 'All UI text is English.' }]);
  assert.deepEqual(policy.sections[2]!.items.map((i) => [i.kind, i.id, i.summary]), [['skill', 'release-checklist', true]]);
  const note = policy.sections[1]!.notes[0]!;
  assert.equal(note.label, 'Unchanged since earlier in this session (bodies not resent)');
  assert.deepEqual(note.chips, [
    { id: 'slim-ax-only', kind: 'rule', level: 'CRITICAL', redacted: false },
    { id: '', kind: 'rule', level: 'CRITICAL', redacted: true },
    { id: 'docs-with-features', kind: 'rule', level: 'WARNING', redacted: false },
    { id: 'release', kind: 'skill', level: '', redacted: false },
  ]);
  assert.equal(note.after, 'If they are not in your context, call `ax_rules` / `ax_skill` by name.');
});

test('each audit has its kind, name, file, message and findings', () => {
  const audits = preflightParts(PREFLIGHT)[2]!;
  assert.ok(audits.kind === 'audits');
  assert.deepEqual(audits.audits, [{
    kind: 'skill', name: 'domain', file: '/Users/me/ax/.agents/skills/domain/SKILL.md', message: 'Edit this file. Leave it enabled.',
    findings: [
      { severity: 'warn', check: 'missing-file', text: '.ax/domain-graph.json Add that file or remove the reference.' },
      { severity: 'error', check: 'bad-front-matter', text: 'line 3 Fix it.' },
    ],
  }]);
});

test('notes, chips and labels on their own', () => {
  assert.equal(noteOf('Plain text.'), null);
  assert.deepEqual(noteOf('_Contextual rules truncated: a, b. Call `ax_rules` with your prompt for full bodies._')?.chips.map((c) => c.id), ['a', 'b']);
  assert.deepEqual(chipOf('x (INFO)'), { id: 'x', kind: 'rule', level: 'INFO', redacted: false });
  assert.equal(policySections('_Loaded by your IDE with identical text (bodies not resent): a (CRITICAL)._').sections[0]?.notes.length, 1);
  assert.equal(sectionLabel('project_memory'), 'Project memory');
});

test('newer ax sends the policy without its tag: the lead line and its sections become the policy card', () => {
  const text = `# Ax context

Project: \`/tmp/alpha\`

Apply matched rules and skills before editing.

## Rules (always apply)

### [CRITICAL] english-only

English only.

## Skills (always apply)

_Unchanged since earlier in this session (bodies not resent): skill old-coder. If they are not in your context, call \`ax_skill\` by name._

PR review comments: English (reviews.commentLanguage=en)

## Context tools

Use \`ax_expand\` for large replies.
<ax_chat session=axs_1 graph=g>Pass it.</ax_chat>

## Index

1 files; 5 nodes; 1 edges.`;
  const parts = preflightParts(text);
  assert.deepEqual(parts.map((p) => (p.kind === 'section' ? `section:${p.name}` : p.kind)), ['header', 'policy', 'section:Context tools', 'chat', 'section:Index']);
  const policy = parts[1]!;
  assert.ok(policy.kind === 'policy');
  assert.equal(policy.note, 'Apply matched rules and skills before editing.');
  assert.deepEqual(policy.sections.map((s) => s.heading), ['Rules (always apply)', 'Skills (always apply)']);
  assert.deepEqual(policy.sections[1]!.notes[0]!.chips, [{ id: 'old-coder', kind: 'skill', level: '', redacted: false }]);
  assert.equal(policy.sections[1]!.text, 'PR review comments: English (reviews.commentLanguage=en)');
  assert.equal(sectionLabel('Context tools'), 'Context tools');
});
