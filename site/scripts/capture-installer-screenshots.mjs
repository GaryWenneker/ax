/**
 * Terminal picture of the Windows installer for the documentation
 * (site/public/screenshots/install-slim-ps1-rollback.png).
 *
 *   node site/scripts/capture-installer-screenshots.mjs
 *
 * install-slim.ps1 really runs, with PowerShell 7 (`pwsh` on PATH), against a release
 * served from this computer: two test versions of a stand-in program, so the picture
 * needs no network and no Windows program. It installs the first, upgrades to the
 * second and goes back with -Rollback; the upgrade and the rollback are drawn.
 * Off Windows the installer skips the user PATH, and the install folder is a temp
 * folder, drawn as ~\ax-slim. The output is drawn like capture-cli-screenshots.mjs does.
 */
import { execFileSync, spawn, spawnSync } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(here, '../..');
const outDir = path.resolve(here, '../public/screenshots');
const work = mkdtempSync(path.join(os.tmpdir(), 'ax-installer-shots-'));
const install = path.join(work, 'ax-slim');
const releases = path.join(work, 'rel');
const TAGS = ['v0.0.1-test', 'v0.0.2-test'];

for (const tag of TAGS) {
  const bin = path.join(work, `ax-${tag}`);
  writeFileSync(bin, `#!/bin/sh\ncase "\${1:-}" in version) echo "ax ${tag.slice(1)} (headless)" ;; *) exit 2 ;; esac\n`);
  chmodSync(bin, 0o755);
  const dir = path.join(releases, tag);
  mkdirSync(dir, { recursive: true });
  for (const arch of ['x64', 'arm64']) {
    execFileSync('bash', [path.join(root, 'scripts/package-slim-release.sh'), `win32-${arch}`, bin], {
      env: { ...process.env, AX_DIST_DIR: dir }, stdio: 'ignore',
    });
  }
  const sums = execFileSync('bash', ['-c', 'if command -v sha256sum >/dev/null 2>&1; then sha256sum ax-slim-*.zip; else shasum -a 256 ax-slim-*.zip; fi'], { cwd: dir, encoding: 'utf8' });
  writeFileSync(path.join(dir, 'SHA256SUMS'), sums);
}

const port = await new Promise((resolve) => {
  const probe = net.createServer().listen(0, '127.0.0.1', () => {
    const { port: free } = probe.address();
    probe.close(() => resolve(free));
  });
});
const server = spawn('python3', ['-m', 'http.server', String(port), '--bind', '127.0.0.1'], { cwd: releases, stdio: 'ignore' });
for (let i = 0; i < 50; i += 1) {
  if (spawnSync('curl', ['-fs', `http://127.0.0.1:${port}/${TAGS[0]}/SHA256SUMS`]).status === 0) break;
  await new Promise((resolve) => setTimeout(resolve, 100));
}

/** Runs the installer and returns what it printed, with the temp folder shortened. */
function installer(args) {
  const base = `http://127.0.0.1:${port}`;
  const result = spawnSync('pwsh', ['-NoProfile', '-NonInteractive', '-File', path.join(root, 'install-slim.ps1'), ...args], {
    encoding: 'utf8',
    env: {
      ...process.env, LOCALAPPDATA: path.join(work, 'local'), AX_SLIM_INSTALL_DIR: install, AX_VERSION: '', AX_ROLLBACK: '',
      AX_SLIM_DOWNLOAD_BASE: base, AX_GITHUB_API: `${base}/no-api`, AX_LATEST_URL: `${base}/no-latest.txt`, NO_COLOR: '1',
    },
  });
  if (result.status !== 0) throw new Error(`install-slim.ps1 ${args.join(' ')} failed: ${result.stdout}${result.stderr}`);
  return `${result.stdout}${result.stderr}`.replace(/\x1b\[[0-9;]*m/g, '')
    .replaceAll(`${install}/bin/`, '~\\ax-slim\\bin\\').replaceAll(install, '~\\ax-slim').trimEnd();
}

const escapeHtml = (text) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
function terminalHtml(title, blocks) {
  const body = blocks.map(({ command, output }) =>
    `<div class="line"><span class="prompt">PS&gt;</span> <span class="cmd">${escapeHtml(command)}</span></div>` +
    (output ? `<pre>${escapeHtml(output)}</pre>` : '')).join('');
  return `<!doctype html><html><head><meta charset="utf-8"><style>
    html { background: #0a0a0a; }
    body { margin: 0; padding: 28px; width: 1144px; background: #0a0a0a; }
    .window { border: 1px solid #242a2e; border-radius: 12px; background: #0f1112; overflow: hidden; box-shadow: 0 12px 40px rgba(0,0,0,.5); }
    .bar { display: flex; align-items: center; gap: 8px; padding: 12px 16px; background: #14181a; border-bottom: 1px solid #242a2e; }
    .dot { width: 11px; height: 11px; border-radius: 50%; background: #333b40; }
    .title { margin-left: 10px; color: #8c979c; font: 13px ui-monospace, 'DejaVu Sans Mono', Menlo, Consolas, monospace; }
    .screen { padding: 18px 20px 22px; font: 14px/1.5 ui-monospace, 'DejaVu Sans Mono', Menlo, Consolas, monospace; color: #d8dee2; }
    .line { margin-top: 10px; } .line:first-child { margin-top: 0; }
    .prompt { color: #6c787e; } .cmd { color: #88c0d0; }
    pre { margin: 6px 0 0; font: inherit; white-space: pre-wrap; word-break: break-word; }
  </style></head><body><div class="window"><div class="bar"><span class="dot"></span><span class="dot"></span><span class="dot"></span><span class="title">${escapeHtml(title)}</span></div><div class="screen">${body}</div></div></body></html>`;
}

let browser;
try {
  installer(['-Version', TAGS[0]]);
  const blocks = [
    { command: `.\\install-slim.ps1 -Version ${TAGS[1]}`, output: installer(['-Version', TAGS[1]]) },
    { command: '.\\install-slim.ps1 -Rollback', output: installer(['-Rollback']) },
  ];
  const require = createRequire(import.meta.url);
  browser = await require('puppeteer').launch({
    headless: true,
    executablePath: process.env.AX_CHROME_PATH || undefined,
    args: ['--no-sandbox', '--disable-setuid-sandbox'],
  });
  mkdirSync(outDir, { recursive: true });
  const page = await browser.newPage();
  await page.setViewport({ width: 1200, height: 800, deviceScaleFactor: 1 });
  await page.setContent(terminalHtml('install-slim.ps1: upgrade, then back to the previous ax', blocks));
  await (await page.$('body')).screenshot({ path: path.join(outDir, 'install-slim-ps1-rollback.png') });
  console.log(`install-slim-ps1-rollback.png: ${blocks.map((block) => block.command).join('; ')}`);
} finally {
  if (browser) await browser.close();
  server.kill();
  rmSync(work, { recursive: true, force: true });
}
