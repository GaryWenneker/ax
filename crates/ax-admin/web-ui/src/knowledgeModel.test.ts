import assert from 'node:assert/strict';
import { test } from 'node:test';
import { exportAsk, exportSummary, parseExport, parseKnowledge, parsePublish, parseValidation, publishAsk, publishSummary, statusLine, validationSummary } from './knowledgeModel.ts';

const STATUS = { enabled: true, outDir: '.ax/knowledge', usable: true, problem: null, bundle: true, written: 1795900000000 };

test('E2: an ax_knowledge_export status is read, and anything else is refused', () => {
  assert.deepEqual(parseKnowledge(STATUS), { enabled: true, outDir: '.ax/knowledge', usable: true, problem: null, bundle: true, written: 1795900000000, canPublish: false });
  for (const raw of [null, undefined, 'text', [], {}, { enabled: true }, { outDir: 7, enabled: true }]) assert.equal(parseKnowledge(raw), null);
  // Truthy is not true, and a missing time is no time.
  assert.deepEqual(parseKnowledge({ enabled: 'yes', outDir: 'docs/okf', usable: 1, bundle: 'true', written: '5', problem: 7 }), { enabled: false, outDir: 'docs/okf', usable: false, problem: null, bundle: false, written: null, canPublish: false });
});

test('E2: the status line says what can be done next', () => {
  const now = 1795900000000 + 5 * 60_000;
  const status = parseKnowledge(STATUS);
  assert.ok(status);
  assert.deepEqual(statusLine(status, now), { tone: 'ok', label: 'bundle written 5 minutes ago', canExport: true, canValidate: true });
  assert.deepEqual(statusLine({ ...status, bundle: false, written: null }, now), { tone: 'idle', label: 'no bundle yet', canExport: true, canValidate: false });
  assert.deepEqual(statusLine({ ...status, enabled: false }, now), { tone: 'warn', label: 'switched off in ax.json', canExport: false, canValidate: true });
  assert.deepEqual(statusLine({ ...status, usable: false, problem: 'The export folder is not inside the project', bundle: false, written: null }, now), { tone: 'error', label: 'the export folder is not usable', canExport: false, canValidate: false });
  assert.equal(statusLine({ ...status, written: now - 30_000 }, now).label, 'bundle written just now');
  assert.equal(statusLine({ ...status, written: now - 3 * 3_600_000 }, now).label, 'bundle written 3 hours ago');
  assert.equal(statusLine({ ...status, written: now - 49 * 3_600_000 }, now).label, 'bundle written 2 days ago');
  assert.equal(statusLine({ ...status, written: now - 60_000 }, now).label, 'bundle written 1 minute ago');
  assert.equal(statusLine({ ...status, written: null }, now).label, 'a bundle is there');
});

test('E2: an export answer is read and summed up', () => {
  const answer = parseExport({ exported: 12, byKind: { function: 9, struct: 3, odd: 'x' }, outDir: '.ax/knowledge' });
  assert.deepEqual(answer, { exported: 12, byKind: [['function', 9], ['struct', 3]], outDir: '.ax/knowledge' });
  assert.equal(exportSummary(answer!), 'Exported 12 pages to .ax/knowledge.');
  assert.equal(exportSummary({ exported: 1, byKind: [], outDir: 'docs' }), 'Exported 1 page to docs.');
  for (const raw of [null, {}, { exported: '12' }, { exported: -1, outDir: 'x' }, { exported: 1.5, outDir: 'x' }, STATUS]) assert.equal(parseExport(raw), null);
});

test('E2: a validation answer is read and summed up', () => {
  const good = parseValidation({ ok: true, missingIndex: false, pages: 12, danglingLinks: [], danglingLinkCount: 0 });
  assert.deepEqual(good, { ok: true, missingIndex: false, pages: 12, danglingLinks: [], danglingLinkCount: 0 });
  assert.equal(validationSummary(good!), '12 pages, no problems.');
  const bad = parseValidation({ ok: false, missingIndex: true, pages: 3, danglingLinks: ['a.md -> b.md', 7], danglingLinkCount: 250 });
  assert.deepEqual(bad?.danglingLinks, ['a.md -> b.md']);
  assert.equal(validationSummary(bad!), '3 pages. The index page is missing. 250 links lead nowhere; the first 1 are listed.');
  const one = parseValidation({ ok: false, missingIndex: false, pages: 1, danglingLinks: ['x'], danglingLinkCount: 1 });
  assert.equal(validationSummary(one!), '1 page. 1 link leads nowhere.');
  // An older server sends no count: the list is all there is.
  assert.equal(parseValidation({ ok: false, missingIndex: false, pages: 2, danglingLinks: ['x', 'y'] })?.danglingLinkCount, 2);
  for (const raw of [null, {}, { ok: 'yes', pages: 1 }, { ok: true }]) assert.equal(parseValidation(raw), null);
});

test('E2: the question before an export names the environment and the folder', () => {
  assert.deepEqual(exportAsk('Alpha admin', '.ax/knowledge', true), {
    title: 'Export the knowledge of Alpha admin?',
    message: 'The bundle in .ax/knowledge on that machine is replaced.',
    confirm: 'Export',
  });
  assert.equal(exportAsk('Alpha admin', 'docs/okf', false).message, 'A bundle is written to docs/okf on that machine.');
});

test('L3: publishing is offered only when the project switched it on and named a remote', () => {
  const wiki = (enabled: unknown, remote: unknown) => parseKnowledge({ ...STATUS, wiki: { enabled, remote } })?.canPublish;
  assert.equal(wiki(true, true), true);
  assert.equal(wiki(true, false), false);
  assert.equal(wiki(false, true), false);
  assert.equal(wiki('yes', 1), false);
  assert.equal(parseKnowledge({ ...STATUS, wiki: 'x' })?.canPublish, false);
});

test('L3: a publish answer is read and summed up', () => {
  const read = (raw: Record<string, unknown>) => parsePublish({ subdir: 'ax-knowledge', filesCopied: 12, committed: false, pushed: false, dryRun: false, ...raw });
  assert.deepEqual(read({ committed: true, pushed: true }), { subdir: 'ax-knowledge', filesCopied: 12, committed: true, pushed: true, dryRun: false });
  assert.equal(publishSummary(read({ committed: true, pushed: true })!), 'Published 12 pages to the wiki, under ax-knowledge.');
  assert.equal(publishSummary(read({ dryRun: true })!), 'A publish would copy 12 pages to the wiki, under ax-knowledge. Nothing was changed.');
  assert.equal(publishSummary(read({ committed: true })!), 'Committed 12 pages in the server\'s wiki clone. They were not pushed.');
  assert.equal(publishSummary(read({})!), 'The wiki already holds this bundle. Nothing was published.');
  assert.equal(publishSummary(read({ filesCopied: 1, committed: true, pushed: true })!), 'Published 1 page to the wiki, under ax-knowledge.');
  // Truthy is not pushed.
  assert.equal(read({ pushed: 'yes', committed: 1 })?.pushed, false);
  for (const raw of [null, {}, { filesCopied: '3' }, { exported: 3, outDir: 'x' }]) assert.equal(parsePublish(raw), null);
});

test('L3: the question before a publish says whose credentials push', () => {
  assert.deepEqual(publishAsk('Alpha admin'), {
    title: 'Publish the knowledge of Alpha admin to its wiki?',
    message: 'The server copies the bundle into the wiki remote of the project, commits and pushes, with the git credentials of the server machine.',
    confirm: 'Publish',
  });
});

