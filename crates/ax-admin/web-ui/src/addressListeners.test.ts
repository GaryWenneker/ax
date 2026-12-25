// A listener for address changes (`hashchange`) must not miss one. An effect that takes its
// listener off and puts it back when a dependency changes does: when another listener of the same
// event sets state first, React runs the waiting effects during the delivery of the event, and the
// browser skips a listener that was removed during delivery. The shell lost a page change that way
// (the address said Rules, the page still showed Skills).
// So every effect that listens for `hashchange` either subscribes once (an empty dependency list)
// or applies the address itself when it subscribes (it calls its handler before listening).
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';

const here = new URL('.', import.meta.url).pathname;

function sources(): string[] {
  const out: string[] = [];
  for (const dir of ['', 'pages', 'components', 'ui', 'store']) {
    for (const name of readdirSync(join(here, dir))) {
      if (/\.tsx?$/.test(name) && !name.includes('.test.')) out.push(join(dir, name));
    }
  }
  return out.sort();
}

export interface ListenerSite { file: string; line: number; handler: string; ok: boolean; why: string }

/** The `hashchange` subscriptions of one source file, with whether each can miss a change. */
export function listenerSites(file: string, text: string): ListenerSite[] {
  const lines = text.split('\n');
  const sites: ListenerSite[] = [];
  lines.forEach((line, i) => {
    const m = /addEventListener\('hashchange', (\w+)\)/.exec(line);
    if (!m) return;
    const handler = m[1] ?? '';
    const site = (ok: boolean, why: string) => sites.push({ file, line: i + 1, handler, ok, why });
    let start = i;
    while (start >= 0 && !/useEffect\(\(\) => \{/.test(lines[start] ?? '')) start--;
    if (start < 0) { site(false, 'not inside a useEffect this test can read'); return; }
    let end = i;
    let deps: string | null = null;
    for (; end < lines.length; end++) {
      const d = /^\s*\}, \[(.*)\]\);/.exec(lines[end] ?? '');
      if (d) { deps = (d[1] ?? '').trim(); break; }
    }
    if (deps === null) { site(false, 'the effect has no dependency list this test can read'); return; }
    if (deps === '') { site(true, 'subscribes once'); return; }
    const before = lines.slice(start, i).some((l) => l.trim() === `${handler}();`);
    if (before) { site(true, 'applies the address when it subscribes'); return; }
    site(false, `subscribes again when [${deps}] changes and does not call ${handler}() first`);
  });
  return sites;
}

test('an effect that subscribes again without applying the address is found', () => {
  const lost = [
    'useEffect(() => {',
    '  const onHash = () => setHash(window.location.hash);',
    "  window.addEventListener('hashchange', onHash);",
    "  return () => window.removeEventListener('hashchange', onHash);",
    '}, [pages]);',
  ].join('\n');
  assert.deepEqual(listenerSites('x.tsx', lost).map((s) => s.ok), [false]);
  assert.deepEqual(listenerSites('x.tsx', lost.replace('[pages]', '[]')).map((s) => s.ok), [true]);
  const applies = lost.replace("  window.addEventListener", "  onHash();\n  window.addEventListener");
  assert.deepEqual(listenerSites('x.tsx', applies).map((s) => s.ok), [true]);
});

test('no listener for address changes can miss one', () => {
  const sites = sources().flatMap((file) => listenerSites(file, readFileSync(join(here, file), 'utf8')));
  assert.ok(sites.some((s) => s.file === 'Shell.tsx'), 'the shell listens for address changes');
  const bad = sites.filter((s) => !s.ok).map((s) => `${s.file}:${s.line} ${s.handler}: ${s.why}`);
  assert.deepEqual(bad, []);
});
