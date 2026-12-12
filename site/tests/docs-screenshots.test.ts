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

// At least two pictures per two paragraphs, on every docs page (Gary, 2026-12-13): a page shows
// at least as many distinct pictures as it has paragraphs, and never more than two paragraphs
// follow each other without a picture. Headings, lists, tables, code and asides are not
// paragraphs. Pages that do not meet this yet are listed in screenshot-density-backlog.json;
// that list only gets shorter.
export function density(text: string): { paragraphs: number; pictures: number; longestRun: number } {
  const body = text.replace(/^---\n[\s\S]*?\n---\n/, '').replace(/```[\s\S]*?```/g, '');
  let paragraphs = 0;
  let run = 0;
  let longestRun = 0;
  for (const block of body.split(/\n\s*\n/).map((b) => b.trim()).filter(Boolean)) {
    if (/!\[[^\]]*\]\(|<img /.test(block)) {
      run = 0;
      continue;
    }
    const first = block.split('\n')[0];
    if (/^(#|\||[-*+] |\d+\. |<|import |:::|>|\*\*Related)/.test(first)) continue;
    paragraphs += 1;
    run += 1;
    longestRun = Math.max(longestRun, run);
  }
  return { paragraphs, pictures: pictures(text).size, longestRun };
}

const backlog: string[] = JSON.parse(readFileSync(path.join(here, 'screenshot-density-backlog.json'), 'utf8'));

// Reference pages (reference/) describe one command or tool per section: there every `##` or
// `###` section shows at least one picture of its real output instead (Gary, 2026-12-13).
export function sectionsWithoutPicture(text: string): string[] {
  const body = text.replace(/^---\n[\s\S]*?\n---\n/, '').replace(/```[\s\S]*?```/g, '');
  return body.split(/\n(?=#{2,3} )/).slice(1)
    .filter((section) => !/!\[[^\]]*\]\(|<img /.test(section))
    .map((section) => section.split('\n')[0]);
}

function densityShortfall(file: string): string | null {
  const relative = path.relative(docs, file);
  if (relative.startsWith('reference/')) {
    const bare = sectionsWithoutPicture(readFileSync(file, 'utf8'));
    return bare.length ? `${relative}: ${bare.length} sections without a picture, first ${bare[0]}` : null;
  }
  const { paragraphs, pictures: have, longestRun } = density(readFileSync(file, 'utf8'));
  if (have >= paragraphs && longestRun <= 2) return null;
  return `${path.relative(docs, file)}: ${have} pictures for ${paragraphs} paragraphs, ${longestRun} paragraphs in a row without one`;
}

test('every docs page shows at least two pictures per two paragraphs, a reference page one per section', () => {
  const short = docFiles(docs)
    .filter((file) => !backlog.includes(path.relative(docs, file)))
    .map(densityShortfall)
    .filter(Boolean);
  assert.deepEqual(short, [], 'Add pictures near the text: at least as many as paragraphs, never three paragraphs in a row without one');
});

test('the screenshot backlog only lists pages that exist and still fall short', () => {
  const done = backlog.filter((page) => !existsSync(path.join(docs, page)) || densityShortfall(path.join(docs, page)) === null);
  assert.deepEqual(done, [], 'Remove these pages from tests/screenshot-density-backlog.json');
});

// No light-theme pictures on the site, and never the same picture twice on one page (Gary,
// 2026-12-13): the site is dark, and a second picture shows something the first does not.
test('the docs show no light-theme pictures', () => {
  const light = [...referenced.keys()].filter((name) => /-light\.(?:png|jpg|webp)$/.test(name));
  const files = readdirSync(shots).filter((name) => /^ax-admin-.*-light\.png$/.test(name));
  assert.deepEqual([...light, ...files], [], 'Remove the light-theme pictures; the site shows AX Admin in its dark theme only');
});

test('no page shows the same picture twice', () => {
  const twice = docFiles(docs).flatMap((file) => {
    const names = [...readFileSync(file, 'utf8').matchAll(/\/screenshots\/([A-Za-z0-9._-]+\.(?:png|jpg|webp|svg))/g)].map((match) => match[1]);
    return names.filter((name, i) => names.indexOf(name) !== i).map((name) => `${path.relative(docs, file)}: ${name}`);
  });
  assert.deepEqual(twice, [], 'Show another picture: a second one must show something the first does not');
});

// A light-theme picture under any name: the mean grey value of every picture a page shows
// stays dark. A picture with a light background (an old light Command Center shot) fails.
test('every picture on the site is dark', async () => {
  const { default: sharp } = await import('sharp');
  const light: string[] = [];
  for (const name of referenced.keys()) {
    if (!name.endsWith('.png')) continue;
    const file = path.join(shots, name);
    if (!existsSync(file)) continue;
    const { channels } = await sharp(file).greyscale().stats();
    if (channels[0].mean > 100) light.push(`${name} (${Math.round(channels[0].mean)})`);
  }
  assert.deepEqual(light, [], 'Take this picture in the dark theme');
});
