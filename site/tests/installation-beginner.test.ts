import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const site = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (name: string) => readFileSync(path.join(site, 'src/content/docs/getting-started', name), 'utf8');

function fencedCommands(markdown: string): string[] {
  return [...markdown.matchAll(/```[a-z]*\n([\s\S]*?)```/g)].map(match => match[1]);
}

test('installation leads with the shell, then ax install and ax init, and builds from source last', () => {
  const page = read('installation.md');
  const shell = page.indexOf('curl -fsSL https://getax.wenneker.io/install-slim.sh | sh');
  const windows = page.indexOf('irm https://getax.wenneker.io/install-slim.ps1 | iex');
  const connect = page.indexOf('```bash\nax install\n```');
  const init = page.indexOf('cd your-project\nax init\n');
  const source = page.indexOf('## Build ax yourself');
  assert.ok(shell > 0 && shell < connect, 'shell install comes before ax install');
  assert.ok(windows > shell && windows < connect, 'Windows shell install stays with the shell steps');
  assert.ok(connect < init, 'ax install comes before ax init');
  assert.ok(init < source, 'building from source is last');
  assert.equal(page.indexOf('\n## ', source + 1), -1, 'no section follows building from source');
  assert.match(page, /After `ax install`, run `ax init` in each directory where you want to use ax\./);
  assert.ok(page.indexOf('After `ax install`, run `ax init` in each directory where you want to use ax.') > connect);
  assert.match(page, /You do not run `ax init --all`/);
  assert.equal(fencedCommands(page).some(block => /^\s*ax init --all\s*$/m.test(block)), false);
  assert.equal(fencedCommands(page).some(block => /^ax init$/m.test(block)), true);
});

test('quickstart tells a new user to run ax init in one project', () => {
  const page = read('quickstart.md');
  assert.match(page, /curl -fsSL https:\/\/getax\.wenneker\.io\/install-slim\.sh \| sh/);
  assert.match(page, /^ax install$/m);
  assert.match(page, /cd your-project && ax init/);
  assert.match(page, /After `ax install`, run `ax init` in each directory where you want to use ax\./);
  assert.match(page, /You do not need `ax init --all`/);
  assert.equal(fencedCommands(page).some(block => /ax init --all/.test(block)), false);
});

test('no page offers a way to install the full ax', () => {
  const docs = path.join(site, 'src/content/docs');
  const pages = (readdirSync(docs, { recursive: true }) as string[]).filter(name => /\.mdx?$/.test(name));
  assert.ok(pages.length > 20);
  for (const name of pages) {
    const page = readFileSync(path.join(docs, name), 'utf8');
    for (const block of fencedCommands(page)) {
      assert.doesNotMatch(block, /getax\.wenneker\.io\/install\.(sh|ps1)|raw\.githubusercontent\.com\/GaryWenneker\/ax\/main\/install\.(sh|ps1)/, name);
      assert.doesNotMatch(block, /brew install ax|choco (install|upgrade) ax-agent|@garywenneker\/ax|cargo install .*ax-cli|reinstall-cli/, name);
    }
    assert.doesNotMatch(page, /releases\/(latest\/)?download\/(v[\d.]+\/)?ax-(darwin|linux|win32)-/, name);
  }
});
