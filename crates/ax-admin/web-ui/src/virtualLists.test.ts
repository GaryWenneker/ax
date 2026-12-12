// Every list in AX Admin is a virtual list (.agents/rules/ax-admin-infinite-scroll.mdc, Gary 2026-12-12):
// the scrollbar spans the whole list at once, only the rows in view are drawn, and only the
// window in view is read. This reads the pages and components and finds each place that renders
// rows (`.map(` of `<tr>`, `<li>` or a row component with a key). Each one must draw the rows of a
// virtual window: `rangeOf(win.start, win.end)` (useVirtualWindow, with useRangeSource for a list
// the server holds), `shown` of `useVirtualItems` / `<VirtualItems>` for a list the page holds, or
// carry a `fixed-list: <reason>` comment on the line of the map or the two above it, for a set
// that is small by nature (navigation, the parts of one row, a top-N summary).
// A list that grows page after page (ScrollEnd, useGrowing, useMorePages, a "Load more" button)
// fails, whatever it is called.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync, existsSync } from 'node:fs';
import { join } from 'node:path';

const here = new URL('.', import.meta.url).pathname;

function sources(): string[] {
  const out: string[] = [];
  for (const dir of ['pages', 'components', 'ui']) {
    for (const name of readdirSync(join(here, dir))) {
      if (name.endsWith('.tsx') && !name.includes('.test.')) out.push(join(dir, name));
    }
  }
  return out.sort();
}

export interface ListSite { file: string; line: number; receiver: string; ok: boolean; why: string }

/** Names of variables in `text` that hold a virtual window's indexes (`const weeks = rangeOf(…)`). */
function windowNames(text: string): Set<string> {
  const names = new Set<string>();
  for (const m of text.matchAll(/const (\w+) = rangeOf\(/g)) names.add(m[1] ?? '');
  return names;
}

/** The row-rendering map calls of one source file, with whether each is allowed. */
export function listSites(file: string, text: string): ListSite[] {
  const lines = text.split('\n');
  const virtualItems = text.includes('useVirtualItems(') || text.includes('<VirtualItems');
  const windows = windowNames(text);
  const sites: ListSite[] = [];
  lines.forEach((line, i) => {
    const m = /([\w.?()[\], ]+?)\.map\(/.exec(line);
    if (!m) return;
    const window = lines.slice(i, i + 4).join('\n');
    if (!/<(tr|li|[A-Z]\w*Row|Hit)\b[^>]*key=/.test(window)) return;
    const receiver = (m[1] ?? '').trim().split(/[\s{(]/).pop() ?? '';
    const marked = lines.slice(Math.max(0, i - 2), i + 1).some((l) => /fixed-list:\s*[A-Za-z]/.test(l));
    let ok = false;
    let why = 'renders rows without a virtual window, useVirtualItems or a fixed-list reason';
    if (marked) { ok = true; why = 'fixed-list'; }
    else if (/rangeOf\(win\.start, win\.end\)$/.test(line.slice(0, m.index + m[0].length - 5)) || windows.has(receiver)) { ok = true; why = 'virtual window'; }
    else if (virtualItems && /(^|\.)(shown|clientRows)$/.test(receiver)) { ok = true; why = 'useVirtualItems'; }
    sites.push({ file, line: i + 1, receiver, ok, why });
  });
  return sites;
}

/** Lists that grow page after page: what the old mechanism was called, and its buttons. */
export function growingLists(file: string, text: string): string[] {
  const out: string[] = [];
  text.split('\n').forEach((line, i) => {
    if (/\b(ScrollEnd|useGrowing|useMorePages|GROW_STEP)\b|<Growing\b|ui\/InfiniteScroll/.test(line)) out.push(`${file}:${i + 1} ${line.trim()}`);
    else if (/>\s*(Load|Show) more [a-z]+s\b/.test(line)) out.push(`${file}:${i + 1} ${line.trim()}`);
  });
  return out;
}

test('every list in AX Admin is a virtual list, or says why it is small by nature', () => {
  const bad: string[] = [];
  let total = 0;
  let virtual = 0;
  for (const file of sources()) {
    for (const site of listSites(file, readFileSync(join(here, file), 'utf8'))) {
      total += 1;
      if (site.why !== 'fixed-list' && site.ok) virtual += 1;
      if (!site.ok) bad.push(`${site.file}:${site.line} ${site.receiver}.map(…)`);
    }
  }
  assert.ok(total > 50, `found only ${total} lists; the finder is broken`);
  assert.ok(virtual > 40, `found only ${virtual} virtual lists; the finder is broken`);
  assert.deepEqual(bad, [], `lists that draw every row:\n${bad.join('\n')}`);
});

test('no list grows page after page (ScrollEnd, useGrowing, useMorePages, "Load more")', () => {
  const found = sources().flatMap((file) => growingLists(file, readFileSync(join(here, file), 'utf8')));
  assert.deepEqual(found, []);
  assert.equal(existsSync(join(here, 'ui', 'InfiniteScroll.tsx')), false, 'the growing list is gone');
});

test('the big lists read a window at a time from the server', () => {
  // Call log, Vault, Sessions, Runs and History: a range source with offsets, never all rows at once.
  const read = (file: string) => readFileSync(join(here, file), 'utf8');
  assert.match(read('pages/logs.tsx'), /useRangeSource[\s\S]*ax_logs[\s\S]*offset/);
  assert.equal((read('pages/memory.tsx').match(/useRangeSource</g) ?? []).length, 2, 'Vault and Sessions');
  assert.match(read('pages/orchestration.tsx'), /export function useRunsSource[\s\S]*useRangeSource/);
  assert.match(read('pages/history.tsx'), /useRangeSource<HistoryDay\[\]>/);
  assert.match(read('components/DataTable.tsx'), /useVirtualWindow\(/);
});

test('the finder tells a virtual list from one that draws every row or grows', () => {
  const bare = "const x = 1;\nreturn <ul>{rows.map((r) => (\n  <li key={r.id}>{r.name}</li>\n))}</ul>;";
  assert.equal(listSites('pages/a.tsx', bare)[0]?.ok, false);
  const items = "const v = useVirtualItems(rows);\nreturn <ul {...v.box}>{v.shown.map((r) => (\n  <li key={r.id}>{r.name}</li>\n))}</ul>;";
  assert.equal(listSites('pages/a.tsx', items)[0]?.ok, true);
  const win = "{rangeOf(win.start, win.end).map((index) => (\n  <tr key={index}><td /></tr>\n))}";
  assert.equal(listSites('pages/a.tsx', win)[0]?.ok, true);
  const named = "const weeks = rangeOf(win.start, win.end);\n{weeks.map((i) => <li key={i}>{i}</li>)}";
  assert.equal(listSites('pages/a.tsx', named)[0]?.ok, true);
  const fixed = "{/* fixed-list: the five tabs */}\n{TABS.map((t) => <li key={t}>{t}</li>)}";
  assert.equal(listSites('pages/a.tsx', fixed)[0]?.ok, true);
  const noReason = "{/* fixed-list: */}\n{TABS.map((t) => <li key={t}>{t}</li>)}";
  assert.equal(listSites('pages/a.tsx', noReason)[0]?.ok, false);
  assert.equal(growingLists('pages/a.tsx', "const grow = useGrowing(rows, 'rows');").length, 1);
  assert.equal(growingLists('pages/a.tsx', '<button>Load more rows</button>').length, 1);
  assert.equal(growingLists('pages/a.tsx', '<ScrollEnd what="rows" more onMore={f} />').length, 1);
});
