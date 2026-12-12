import assert from 'node:assert/strict';
import { test } from 'node:test';
import { areaOf, areaOfPath, featureGroups, groupAsk, groupsAnswer, groupsTable } from './featureGroups.ts';
import { periodRows } from './answerViews.ts';
import type { HistoryDay } from './historyModel.ts';

test('a follow-up that asks to group by feature or topic is recognised', () => {
  for (const q of ['kan je dat groeperen qua functionaliteit?', 'groepeer per onderwerp', 'group it by feature', 'per functionaliteit graag', 'can you group that?', 'deel het in per thema']) {
    assert.equal(groupAsk(q), true, q);
  }
  // Per day or per project is a layout of its own; other questions are not a grouping.
  for (const q of ['groepeer per dag', 'group by project', 'zet het in een tabel', 'wat deed je gisteren', 'welke groep mensen?']) {
    assert.equal(groupAsk(q), false, q);
  }
});

test('the area comes from scope, prefix, merge branch, path or words', () => {
  assert.equal(areaOf('feat(admin): smaller buttons'), 'admin');
  assert.equal(areaOf('fix(ax-mcp): poll returns the text'), 'mcp');
  assert.equal(areaOf('docs: history guide'), 'docs');
  assert.equal(areaOf('AX Admin: Semantic search section in Settings'), 'admin');
  assert.equal(areaOf('Docs: semantic search guide, ax model reference'), 'docs');
  assert.equal(areaOf('Site: offer only headless ax'), 'docs');
  assert.equal(areaOf('Build(deps): Bump which from 6.0.3 to 8.0.7'), 'deps');
  assert.equal(areaOf('Merge pull request #557 from GaryWenneker/release/pointer-v2026.10.1'), 'release');
  assert.equal(areaOf("Merge branch 'worktree-agent-a0535321b156a01db' into next/history-admin"), 'history');
  assert.equal(areaOf('Semantic memory search core: model catalogue, pull, folder import'), 'model');
  assert.equal(areaOf('History by period, agent, folder and commit; project memory'), 'history');
  assert.equal(areaOf('Project memory over remote MCP for AX Admin; screenshots of History'), 'memory');
  assert.equal(areaOf('Log every CLI command with an MCP twin like the MCP call'), 'cli');
  assert.equal(areaOf('Remote MCP server: OAuth sign-in'), 'mcp');
  assert.equal(areaOf('Tap standard output on Windows too'), null);
  assert.equal(areaOfPath('crates/ax-admin/web-ui/src/pages/history.tsx'), 'admin');
  assert.equal(areaOfPath('crates/ax-mcp/src/tools.rs'), 'mcp');
  assert.equal(areaOfPath('site/src/content/docs/guides/memory.md'), 'docs');
  assert.equal(areaOfPath('README.md'), null);
});

const days: HistoryDay[] = [{
  day: '2026-12-11', requests: 5,
  chats: [
    { project: '/io/ax', session: 's1', title: 'Klopt: de tweede sessie doet oneindig scrollen voor alle AX Admin-lijsten', agent: 'claude', sourceDir: '/io/ax', turns: [{ atMs: 5000, turn: 't1', request: 'oneindig scrollen', answer: null }] },
    { project: '/io/ax', session: 's2', title: 'Publiceer altijd zonder te vragen', agent: 'claude', sourceDir: '/io/ax', turns: [{ atMs: 4000, turn: 't2', request: 'Publiceer altijd zonder te vragen', answer: null }] },
  ],
  commits: [
    { atMs: 3000, hash: 'aaaaaaa1', subject: 'AX Admin colours XML in call details', folder: '/io/ax', remote: null },
    { atMs: 2900, hash: 'aaaaaaa2', subject: 'Merge pull request #555 from GaryWenneker/next/xml-colour', folder: '/io/ax', remote: null },
    { atMs: 2800, hash: 'bbbbbbb1', subject: 'Move the deployment templates to v2026.10.1', folder: '/io/ax', remote: null },
    { atMs: 2700, hash: 'bbbbbbb2', subject: 'Version 2026.10.1; docs name the XML colouring', folder: '/io/ax', remote: null },
    { atMs: 2600, hash: 'ccccccc1', subject: 'Build(deps): Bump console from 0.16.6 to 0.16.7', folder: '/io/ax', remote: null },
    { atMs: 2500, hash: 'ddddddd1', subject: 'Tap standard output on Windows too', folder: '/io/ax', remote: null },
  ],
}];

test('a period groups into areas, biggest first and Other last, every row once', () => {
  const rows = periodRows(days);
  const groups = featureGroups(rows, 'nl');
  assert.deepEqual(groups.map((g) => g.area), ['release', 'admin', 'deps', 'other']);
  assert.equal(groups.reduce((n, g) => n + g.rows.length, 0), rows.length);
  const admin = groups.find((g) => g.area === 'admin')!;
  assert.equal(admin.label, 'AX Admin');
  assert.deepEqual([admin.chats, admin.commits], [1, 1]);
  // The same rows give the same groups.
  assert.deepEqual(featureGroups(rows, 'nl'), groups);
  assert.equal(featureGroups(rows, 'en').at(-1)!.label, 'Other');
});

test('the grouped answer is Markdown with counts, short hashes and no invented rows', () => {
  const md = groupsAnswer(periodRows(days), 'nl');
  assert.match(md, /^Het werk van deze periode in 4 groepen/);
  assert.match(md, /\*\*Release en deploy\*\* \(1 chat, 2 commits\)/);
  assert.match(md, /- `bbbbbbb` Move the deployment templates to v2026\.10\.1/);
  assert.match(md, /\*\*Overig\*\* \(2 commits\)/);
  // A merge commit is counted but not listed when its group has other work.
  assert.doesNotMatch(md, /Merge pull request #555/);
  assert.match(groupsAnswer(periodRows(days), 'en', 1), /- … and 1 more/);
  assert.equal(groupsAnswer([], 'en'), 'There is nothing to group in this period.');
});

test('grouped and in a table: one row per area with counts and examples', () => {
  const md = groupsTable(periodRows(days), 'nl');
  const lines = md.split('\n');
  assert.match(lines[0]!, /^Het werk van deze periode in 4 groepen/);
  assert.equal(lines[2], '| Onderwerp | Commits | Chats | Voorbeelden |');
  assert.equal(lines.filter((l) => l.startsWith('| ') && !l.startsWith('| Onderwerp') && !l.startsWith('| ---')).length, 4);
  assert.match(md, /\| AX Admin \| 1 \| 1 \| /);
  assert.doesNotMatch(md, /Merge pull request #555/);
  assert.match(groupsTable(periodRows(days), 'en'), /\| Area \| Commits \| Chats \| Examples \|/);
  assert.equal(groupsTable([], 'en'), 'There is nothing to group in this period.');
});
