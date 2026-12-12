import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Every documented part of ax and ax-admin has a picture in the documentation.
// The pictures are generated (see .agents/rules/docs-with-features.mdc, "Screenshot rule").
const here = path.dirname(fileURLToPath(import.meta.url));
const docs = path.resolve(here, '../src/content/docs');
const shots = path.resolve(here, '../public/screenshots');
const pagesSource = readFileSync(path.resolve(here, '../../crates/ax-admin/web-ui/src/pages.ts'), 'utf8');

function docFiles(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const file = path.join(dir, entry.name);
    if (entry.isDirectory()) return docFiles(file);
    return /\.mdx?$/.test(entry.name) ? [file] : [];
  });
}

const referenced = new Map<string, string[]>();
for (const file of docFiles(docs)) {
  for (const match of readFileSync(file, 'utf8').matchAll(/\/screenshots\/([A-Za-z0-9._-]+\.(?:png|jpg|webp|svg))/g)) {
    referenced.set(match[1], [...(referenced.get(match[1]) ?? []), path.relative(docs, file)]);
  }
}

test('every ax-admin page has a picture in the ax-admin guide or its own page', () => {
  const list = pagesSource.slice(pagesSource.indexOf('export const PAGES'));
  const ids = [...list.matchAll(/\{ id: '([a-z0-9-]+)', mode: /g)].map((match) => match[1]);
  assert.ok(ids.length >= 20, 'the page list of ax-admin was not read');
  const guide = readFileSync(path.join(docs, 'guides/remote-admin.md'), 'utf8');
  const missing = ids.filter((id) => {
    const name = `ax-admin-page-${id}.png`;
    const own = path.join(docs, 'admin', `${id}.md`);
    const shown = guide.includes(`/screenshots/${name}`) || (existsSync(own) && readFileSync(own, 'utf8').includes(`/screenshots/${name}`));
    return !existsSync(path.join(shots, name)) || !shown;
  });
  assert.deepEqual(missing, [], 'Retake the ax-admin pictures and show each page in guides/remote-admin.md');
});

// An AX Admin page in the docs shows at least three pictures, and one more for every topic
// beyond that: a page with five `##` sections shows at least five (Gary, 2026-12-12).
function pictures(text: string): Set<string> {
  return new Set([...text.matchAll(/\/screenshots\/([A-Za-z0-9._-]+\.(?:png|jpg|webp|svg))/g)].map((match) => match[1]));
}

test('every ax-admin page has its own docs page in admin/, listed in the sidebar', () => {
  const list = pagesSource.slice(pagesSource.indexOf('export const PAGES'));
  const ids = [...list.matchAll(/\{ id: '([a-z0-9-]+)', mode: /g)].map((match) => match[1]);
  const sidebar = readFileSync(path.resolve(here, '../astro.config.mjs'), 'utf8');
  const missing = ids.filter((id) => !existsSync(path.join(docs, 'admin', `${id}.md`)) || !sidebar.includes(`'admin/${id}'`));
  assert.deepEqual(missing, [], 'Write site/src/content/docs/admin/<id>.md for the page and add it to the AX Admin sidebar group');
});

test('every AX Admin docs page shows at least three pictures, more with more topics', () => {
  const pages = [path.join(docs, 'guides/remote-admin.md'), ...docFiles(path.join(docs, 'admin'))];
  const short = pages.flatMap((file) => {
    const text = readFileSync(file, 'utf8');
    const topics = text.split('\n').filter((line) => line.startsWith('## ')).length;
    const need = Math.max(3, topics);
    const have = pictures(text).size;
    return have >= need ? [] : [`${path.relative(docs, file)}: ${have} of ${need}`];
  });
  assert.deepEqual(short, [], 'Add pictures: at least three per AX Admin page, and one per ## topic beyond three');
});

test('every picture the documentation shows exists', () => {
  const missing = [...referenced.keys()].filter((name) => !existsSync(path.join(shots, name)));
  assert.deepEqual(missing, []);
});

test('every generated picture is shown in the documentation', () => {
  const unused = readdirSync(shots)
    .filter((name) => /^(?:ax-admin-(?:page|detail)-|cli-).*\.png$/.test(name))
    .filter((name) => !referenced.has(name));
  assert.deepEqual(unused, [], 'A generated picture that no page shows: add it to the docs or remove it');
});
