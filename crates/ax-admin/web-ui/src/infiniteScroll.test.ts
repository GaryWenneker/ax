// Every list in AX Admin grows while it is scrolled (.agents/rules/ax-admin-infinite-scroll.mdc).
// This reads the pages and components and finds each place that renders rows
// (`.map(` of `<tr>` or `<li>` with a key). Each one must show the rows of
// `useGrowing` (`x.grown`, or `grown` inside `<Growing>`), be the shared `DataTable`, or carry a
// `fixed-list: <reason>` comment on the line of the map or the two above it,
// for a set that cannot grow (navigation, the parts of one row, a top-N summary).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const here = new URL('.', import.meta.url).pathname;

function sources(): string[] {
  const out: string[] = [];
  for (const dir of ['pages', 'components']) {
    for (const name of readdirSync(join(here, dir))) {
      if (name.endsWith('.tsx') && !name.includes('.test.')) out.push(join(dir, name));
    }
  }
  return out.sort();
}

export interface ListSite { file: string; line: number; receiver: string; ok: boolean; why: string }

/** The row-rendering map calls of one source file, with whether each is allowed. */
export function listSites(file: string, text: string): ListSite[] {
  const lines = text.split('\n');
  const growing = text.includes('useGrowing(') || text.includes('<Growing');
  const sites: ListSite[] = [];
  lines.forEach((line, i) => {
    const m = /([\w.?()[\]]+)\.map\(/.exec(line);
    if (!m) return;
    const window = lines.slice(i, i + 4).join('\n');
    if (!/<(tr|li)\b[^>]*key=/.test(window)) return;
    const receiver = m[1] ?? '';
    const marked = lines.slice(Math.max(0, i - 2), i + 1).some((l) => /fixed-list:\s*[A-Za-z]/.test(l));
    let ok = false;
    let why = 'renders rows without useGrowing, DataTable or a fixed-list reason';
    if (marked) { ok = true; why = 'fixed-list'; }
    else if (growing && /(^|\.)grown$/.test(receiver)) { ok = true; why = 'useGrowing'; }
    else if (file === join('components', 'DataTable.tsx') && receiver === 'view.rows') { ok = true; why = 'DataTable'; }
    sites.push({ file, line: i + 1, receiver, ok, why });
  });
  return sites;
}

test('every list in AX Admin grows while scrolled, or says why it cannot', () => {
  const bad: string[] = [];
  let total = 0;
  for (const file of sources()) {
    for (const site of listSites(file, readFileSync(join(here, file), 'utf8'))) {
      total += 1;
      if (!site.ok) bad.push(`${site.file}:${site.line} ${site.receiver}.map(…)`);
    }
  }
  assert.ok(total > 50, `found only ${total} lists; the finder is broken`);
  assert.deepEqual(bad, [], `lists without infinite scroll:\n${bad.join('\n')}`);
});

test('the finder tells a growing list from a bare one', () => {
  const bare = "const x = 1;\nreturn <ul>{rows.map((r) => (\n  <li key={r.id}>{r.name}</li>\n))}</ul>;";
  assert.equal(listSites('pages/a.tsx', bare)[0]?.ok, false);
  const grown = "const grow = useGrowing(rows, 'rows');\nreturn <ul>{grow.grown.map((r) => (\n  <li key={r.id}>{r.name}</li>\n))}</ul>;";
  assert.equal(listSites('pages/a.tsx', grown)[0]?.ok, true);
  const fixed = "{/* fixed-list: the five tabs */}\n{TABS.map((t) => <li key={t}>{t}</li>)}";
  assert.equal(listSites('pages/a.tsx', fixed)[0]?.ok, true);
  const noReason = "{/* fixed-list: */}\n{TABS.map((t) => <li key={t}>{t}</li>)}";
  assert.equal(listSites('pages/a.tsx', noReason)[0]?.ok, false);
});
