import assert from 'node:assert/strict';
import test from 'node:test';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { existsSync } from 'node:fs';
import {
  releaseAssets, getReleaseAsset, getDefaultArch, mountMinimalDownload,
  installProducts, installerCommand, platformFor, defaultProduct, type Product,
} from '../src/scripts/minimal-download.ts';

const site = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (p: string) => readFileSync(path.join(site, p), 'utf8');
const home = read('src/components/MinimalHome.astro');
const css = read('src/styles/minimal-home.css');
const page = read('src/pages/index.astro');
const download = read('src/components/MinimalDownload.astro');
const pkg = JSON.parse(read('package.json'));

// The approved copy, colors, and typography must stay in sync between
// the visible homepage, metadata, locally bundled font, and responsive rules.
test('approved three-line slogan, only control receives the accent', () => {
  assert.match(home, /<h1 class="ax-headline">\s*<span>Your context\.<\/span><span>Your rules\.<\/span><span class="ax-headline-accent">Your control\.<\/span><\/h1>/);
  assert.match(css, /\.ax-headline \.ax-headline-accent\s*\{color:var\(--ax-accent\)\}/);
  // The logo mark stands left of the slogan, outside the heading text.
  assert.match(home, /<div class="ax-hero-title">\s*<span class="ax-hero-mark"><AxMark \/><\/span>\s*<h1 class="ax-headline">/);
  assert.match(css, /\.ax-landing \.ax-hero-title \{[^}]*display: flex;[^}]*align-items: center;/);
  assert.doesNotMatch(home, /Your codebase|understood\.|Code context kept/);
  assert.match(page, /Your context\. Your rules\. Your control\./);
});

test('homepage copy describes ax as a CLI and MCP server and does not sell what is being phased out', () => {
  const deploy = read('src/components/CloudDeploy.astro');
  assert.match(page, /const description = 'Ax is a local-first CLI and MCP server[^']*Linux, macOS, Windows or WSL2[^']*container[^']*ax-admin is the visual interface\.'/);
  assert.match(home, /One native binary: a CLI and an MCP server\./);
  assert.match(deploy, />Deploy ax to the cloud</);
  assert.doesNotMatch(page + home + download + deploy, /Command Center|desktop client|ax web|ax desktop|native developer tool/i);
});

test('the homepage uses the system font stack and loads no web fonts', () => {
  assert.match(css, /--ax-font: -apple-system, BlinkMacSystemFont, "Segoe UI"/);
  assert.match(css, /\.ax-landing \.ax-headline \{[^}]*font-family: var\(--ax-font\)/);
  assert.doesNotMatch(page + css, /fontsource|Oxanium|Archivo|IBM Plex/);
  assert.doesNotMatch(page, /fonts\.googleapis\.com|fonts\.gstatic\.com/);
});

test('the homepage is calm: no backdrop, no motion control, no reveal, no effects', () => {
  assert.doesNotMatch(home, /DeckBackdrop|MotionControl|ScrollReveal|data-ax-reveal/);
  assert.doesNotMatch(css, /animation|@keyframes|transition|backdrop-filter|filter:|box-shadow|gradient|mix-blend-mode/);
  assert.doesNotMatch(css, /background-image:\s*url\(/);
  // One accent: Cursor frost for text, lines and fills, with dark text on fills.
  assert.match(css, /--ax-accent: #88c0d0;/);
  assert.match(css, /--ax-accent-fill: #88c0d0;/);
  assert.match(css, /\.ax-landing \.ax-download-primary \{[^}]*background: var\(--ax-accent-fill\);[^}]*color: var\(--ax-on-accent\)/);
  assert.match(css, /\.ax-landing \.ax-eyebrow \{[^}]*color: var\(--ax-dim\)/);
  // The page scrolls like a normal page.
  assert.doesNotMatch(css, /overflow:\s*hidden/);
  assert.match(css, /\.ax-landing \.ax-page \{[^}]*min-height: 100svh/);
});

test('backdrop layout: hero clears the copy, docs pages each get their own stable composition', async () => {
  const { backdropLayout, makeSparks, pageSeed } = await import('../src/scripts/deck-backdrop.ts');
  assert.deepEqual(backdropLayout('hero', 375, 812), { fx: 0.92, fy: 0.16, r: 0.5, k: 1, spin: 0 });
  assert.deepEqual(backdropLayout('hero', 768, 1024), { fx: 0.9, fy: 0.3, r: 0.44, k: 1, spin: 0 });
  const desktop = backdropLayout('hero', 1440, 900);
  assert.equal(desktop.fx, 0.76);
  assert.ok(desktop.r <= 0.4);
  assert.equal(pageSeed('/guides/memory/'), pageSeed('/guides/memory'));
  assert.notEqual(pageSeed('/guides/memory/'), pageSeed('/guides/policy-engine/'));
  for (const path of ['/getting-started/introduction/', '/guides/memory/', '/reference/cli/']) {
    const page = backdropLayout('page', 1440, 900, pageSeed(path));
    assert.equal(page.k, 0.45);
    assert.ok(page.fx >= 0.58 && page.fx <= 0.9, `${path} ring stays right of the article (${page.fx})`);
  }
  assert.deepEqual(makeSparks(5), makeSparks(5));
});

test('the halftone grid is a fixed page background, independent of the ring', async () => {
  const { gridWeight, backdropLayout, pageSeed } = await import('../src/scripts/deck-backdrop.ts');
  // Same weight field on every page: it depends on the viewport only, never on the ring layout.
  assert.equal(gridWeight.length, 3);
  const hero = backdropLayout('hero', 1440, 900);
  const docs = backdropLayout('page', 1440, 900, pageSeed('/guides/memory/'));
  assert.notDeepEqual([hero.fx, hero.fy], [docs.fx, docs.fy]);
  assert.ok(gridWeight(0.9, 0.45, 1.6) > 0.8, 'strong at the right edge');
  assert.ok(gridWeight(0.1, 0.45, 1.6) < 0, 'calm behind the copy on the left');
  // Phones: the grid gathers top-right and stays out from behind the full-width copy.
  assert.ok(gridWeight(0.95, 0.08, 0.46) > 0.9);
  assert.ok(gridWeight(0.3, 0.45, 0.46) < -0.5, 'at most a few faint dots behind the phone copy at wave peaks');
});

test('page changes carry the ring state so the ring travels like a deck slide change', async () => {
  const { readSavedState, RIBBONS } = await import('../src/scripts/deck-backdrop.ts');
  const bodies = RIBBONS.map(() => ({ fx: 0.76, fy: 0.5, vx: 0, vy: 0 }));
  const state = { at: 1_000_000, clock: 12.5, r: 0.4, k: 1, spin: 0, bodies };
  assert.deepEqual(readSavedState(JSON.stringify(state), 1_002_000), state);
  assert.equal(readSavedState(JSON.stringify(state), 1_000_000 + 16_000), null, 'stale state is ignored');
  assert.equal(readSavedState(JSON.stringify({ ...state, bodies: bodies.slice(1) }), 1_001_000), null);
  assert.equal(readSavedState(JSON.stringify({ ...state, clock: 'x' }), 1_001_000), null);
  assert.equal(readSavedState('{broken', 1_001_000), null);
  assert.equal(readSavedState(null, 1_001_000), null);
  // Layers follow on their own springs: mist trails, the bright core leads.
  const stiffness = RIBBONS.map((ribbon) => ribbon.K);
  assert.deepEqual([...stiffness].sort((x, y) => x - y), stiffness);
});

test('phones, small screens, weak CPUs and Windows start at a lighter quality tier', async () => {
  const { startTier, TIERS } = await import('../src/scripts/deck-backdrop.ts');
  const mac = 'Mozilla/5.0 (Macintosh; Intel Mac OS X 14_0)';
  assert.equal(startTier({ ua: mac, cores: 10, memory: 8, coarse: false, width: 1440 }), 0);
  assert.equal(startTier({ ua: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)', cores: 12, memory: 8, coarse: false, width: 1920 }), 1);
  assert.equal(startTier({ ua: mac, cores: 8, memory: 4, coarse: true, width: 390 }), 1);
  assert.equal(startTier({ ua: mac, cores: 4, memory: 8, coarse: false, width: 1440 }), 2);
  assert.equal(startTier({ ua: mac, cores: 8, memory: 2, coarse: true, width: 390 }), 3);
  assert.equal(TIERS.at(-1)?.every, 2, 'the lowest tier paces to a steady 30 fps');
});

test('the ring stays sharp at rest: never below screen resolution, Retina-sharp when affordable', async () => {
  const { canvasScale, TIERS } = await import('../src/scripts/deck-backdrop.ts');
  for (let tier = 0; tier < TIERS.length; tier++) {
    for (const [w, h, dpr] of [[1440, 900, 2], [2560, 1440, 2], [3840, 2160, 1], [390, 844, 3], [1024, 768, 1]]) {
      assert.ok(canvasScale(tier, dpr, w, h) >= 1, `tier ${tier} ${w}x${h}@${dpr}`);
    }
  }
  assert.equal(canvasScale(0, 2, 1440, 900), 2, 'full Retina on a laptop screen');
  assert.equal(canvasScale(1, 3, 390, 844), 1.5, 'phones draw at 1.5x');
  assert.equal(canvasScale(0, 1, 1920, 1080), 1, 'never above the device pixel ratio');
});

test('the quality monitor steps down on slow frames and back up when frames are fast', async () => {
  const { judgeFrames } = await import('../src/scripts/deck-backdrop.ts');
  const run = (frame: number, count: number, tier: number, tooSlow = new Set<number>()) => {
    const m = { n: 0, sum: 0, spikes: 0 };
    let t = tier;
    for (let i = 0; i < count; i++) {
      const next = judgeFrames(m, frame, t, tooSlow);
      if (next !== t) return next;
    }
    return t;
  };
  assert.equal(run(1 / 60, 200, 0), 0, '60 fps keeps the top tier');
  assert.equal(run(1 / 40, 30, 0), 1, 'a slow average steps down after 30 frames');
  assert.equal(run(1 / 120, 90, 2), 1, 'fast frames step back up after 90');
  assert.equal(run(1 / 120, 200, 2, new Set([1])), 2, 'never back into a tier that was too slow');
  const spiky = { n: 0, sum: 0, spikes: 0 };
  let tier = 0;
  for (let i = 0; i < 30 && tier === 0; i++) tier = judgeFrames(spiky, i % 6 === 0 ? 0.034 : 0.012, tier, new Set());
  assert.equal(tier, 1, 'repeated dropped frames step down even when the average looks fine');
});

test('installer offers commands with manual OS selection and keeps optional release assets', () => {
  assert.match(home, /<MinimalDownload\s*\/>/);
  for (const icon of ['macOS', 'Linux', 'Windows']) assert.match(download, new RegExp(`platformIcons\\.${icon}`));
  assert.match(download, /AX_RELEASE_VERSION/);
  // The platform and app choice is always visible: no toggle button, no hidden panel.
  assert.doesNotMatch(download, /data-ax-platform-toggle|Platforms and apps/);
  assert.match(download, /<div class="ax-platform-panel"[^>]*data-ax-platform-panel>/);
  assert.match(download, /data-ax-install-code/);
  assert.match(download, /data-ax-install-copy/);
  assert.match(download, /<button[^>]*data-ax-download/);
  assert.doesNotMatch(download, /releases\/latest\/download|Download for/);
  assert.match(read('src/scripts/minimal-download.ts'), /const command = installerCommand\(selected, chosen\);[\s\S]*writeText\(command\)/);
  // Six archives of headless ax and six of ax-admin; none of the full ax.
  const names = (product: Product) => [...new Set(Object.values(releaseAssets[product]).flatMap(assets => Object.values(assets)))];
  assert.deepEqual(Object.keys(releaseAssets), ['slim', 'admin']);
  assert.equal(names('slim').length, 6);
  assert.equal(names('admin').length, 6);
  for (const name of names('slim')) assert.match(name, /^ax-slim-(darwin|linux|win32)-(x64|arm64)\.(tar\.gz|zip)$/);
  for (const name of names('admin')) assert.match(name, /^ax-admin-(darwin|linux|win32)-(x64|arm64)\.(tar\.gz|zip)$/);
  assert.equal(getReleaseAsset('macos', 'arm64'), 'https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-darwin-arm64.tar.gz');
  assert.equal(getReleaseAsset('linux', 'x64'), 'https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-linux-x64.tar.gz');
  assert.equal(getReleaseAsset('windows', 'arm64'), 'https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-win32-arm64.zip');
  assert.equal(getReleaseAsset('windows', 'x64', 'admin'), 'https://github.com/GaryWenneker/ax/releases/latest/download/ax-admin-win32-x64.zip');
  assert.equal(getReleaseAsset('wsl2', 'x64'), getReleaseAsset('linux', 'x64'));
  assert.equal(getDefaultArch('macos'), 'arm64');
  assert.equal(getDefaultArch('windows'), 'x64');
});

test('homepage installer offers headless ax as Ax and the admin app, and not the full ax', () => {
  // Menu order: ax (the headless build) first. The full ax is not distributed.
  assert.deepEqual(Object.keys(installProducts), ['slim', 'admin']);
  assert.equal(defaultProduct, 'slim');
  assert.equal(installProducts.slim.label, 'Headless ax');
  assert.equal(installProducts.admin.label, 'Admin app');
  // The product is called headless ax on every platform, not headless Linux.
  assert.doesNotMatch(installProducts.slim.label, /linux/i);
  assert.deepEqual(installProducts.slim.platforms, ['macos', 'linux', 'windows', 'wsl2']);
  assert.deepEqual(installProducts.admin.platforms, ['macos', 'linux', 'windows']);
  // Without a product the command is the headless installer.
  assert.equal(installerCommand('macos'), 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh');
  assert.equal(installerCommand('windows'), 'irm https://getax.wenneker.io/install-slim.ps1 | iex');
  for (const os of ['macos', 'linux', 'wsl2'] as const) {
    assert.equal(installerCommand(os, 'slim'), 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh');
  }
  assert.equal(installerCommand('macos', 'admin'), 'curl -fsSL https://getax.wenneker.io/install-admin.sh | sh');
  assert.equal(installerCommand('linux', 'admin'), 'curl -fsSL https://getax.wenneker.io/install-admin.sh | sh');
  assert.equal(installerCommand('windows', 'admin'), 'irm https://getax.wenneker.io/install-admin.ps1 | iex');
  // Every command points at an installer the site actually serves.
  for (const product of Object.keys(installProducts) as Product[]) {
    for (const os of installProducts[product].platforms) {
      const file = installerCommand(os, product).match(/getax\.wenneker\.io\/([\w.-]+)/)?.[1];
      assert.ok(file && existsSync(path.join(site, 'public', file)), `${product}/${os}: ${file}`);
    }
  }
  // A platform the product does not support moves to one it does.
  assert.equal(platformFor('slim', 'macos'), 'macos');
  assert.equal(platformFor('slim', 'wsl2'), 'wsl2');
  assert.equal(platformFor('slim', 'windows'), 'windows');
  assert.equal(installerCommand('windows', 'slim'), 'irm https://getax.wenneker.io/install-slim.ps1 | iex');
  assert.equal(platformFor('admin', 'wsl2'), 'linux');
  assert.equal(platformFor('admin', 'windows'), 'windows');
  // An unknown platform stays unchosen for the default product; another product picks Linux.
  assert.equal(platformFor('slim', null), null);
  assert.equal(platformFor('admin', null), 'linux');
  assert.equal(installProducts.slim.guide, '/getting-started/installation/');
  assert.equal(installProducts.admin.guide, '/guides/remote-admin/');
  const installation = read('src/content/docs/getting-started/installation.md');
  // Chocolatey's ax-agent and ax-admin install headless ax and the admin app.
  assert.doesNotMatch(installation, /getax\.wenneker\.io\/install\.(sh|ps1)|brew install (?!garywenneker\/ax\/(ax|ax-admin)\b)|choco install (?!ax-agent|ax-admin)|npm install -g @garywenneker|cargo install/);
  // The menu is built from installProducts, so its order and labels are the ones above.
  assert.match(download, /productOptions = Object\.entries\(installProducts\)\.map\(\(\[id, product\]\) => \(\{ id, label: product\.label \}\)\)/);
  assert.match(download, /data-ax-product=\{product\.id\} aria-pressed=\{product\.id === defaultProduct \? 'true' : 'false'\}/);
  assert.doesNotMatch(download, /Headless ax/);
  // The command shown before the script runs, and without JavaScript, is the headless installer.
  assert.match(download, /<code data-ax-install-code>\{INSTALL_SLIM\}<\/code>/);
  const noscript = download.match(/<noscript>([\s\S]*?)<\/noscript>/)?.[1] ?? '';
  const order = ['{INSTALL_SLIM}', '{INSTALL_SLIM_WINDOWS}', '/guides/remote-admin/'].map(part => noscript.indexOf(part));
  assert.ok(order.every(at => at >= 0), 'noscript names both headless commands and the admin app');
  assert.deepEqual([...order].sort((a, b) => a - b), order, 'noscript leads with the headless commands');
  assert.doesNotMatch(download, /full ax/i);
  assert.doesNotMatch(download, /INSTALL_UNIX|INSTALL_WINDOWS\b/);
  assert.match(download, /data-ax-product=/);
  assert.match(download, /data-ax-guide/);
  // Without the extension Vite bundles the stale compiled minimal-download.js next to the source.
  assert.match(download, /import \{ mountMinimalDownload \} from '\.\.\/scripts\/minimal-download\.ts';/);
  assert.match(css, /\.ax-platform-options button\[hidden\]\{display:none/);
});

test('choosing a product limits the platforms, keeps the picker visible and copies its own command', async () => {
  const copied: string[] = [];
  type El = {
    sel: string; dataset: Record<string, string>; hidden: boolean; textContent: string; innerHTML: string;
    href: string; attrs: Record<string, string>; kids: El[]; on: Map<string, (() => void)[]>; events: string[];
    classList: { add: () => void; remove: () => void; contains: () => boolean };
    setAttribute: (n: string, v: string) => void; getAttribute: (n: string) => string | undefined;
    addEventListener: (t: string, fn: () => void) => void; contains: (n: unknown) => boolean;
    querySelector: (s: string) => El | null; querySelectorAll: (s: string) => El[];
    dispatchEvent: (event: Event) => boolean;
  };
  function el(sel: string, dataset: Record<string, string> = {}): El {
    const e: El = {
      sel, dataset, hidden: sel === '[data-ax-install-panel]',
      textContent: '', innerHTML: '', href: '', attrs: {}, kids: [], on: new Map(), events: [],
      classList: { add() {}, remove() {}, contains: () => false },
      setAttribute(n, v) { e.attrs[n] = v; },
      getAttribute(n) { return e.attrs[n]; },
      addEventListener(t, fn) { e.on.set(t, [...(e.on.get(t) ?? []), fn]); },
      contains(n) { return n === e || e.kids.some(k => k.contains(n)); },
      querySelector(s) { return e.querySelectorAll(s)[0] ?? null; },
      dispatchEvent(event) { e.events.push(event.type); return true; },
      querySelectorAll(s) {
        const out: El[] = [];
        const visit = (k: El) => { if (k.sel === s) out.push(k); k.kids.forEach(visit); };
        e.kids.forEach(visit);
        return out;
      },
    };
    return e;
  }
  const root = el('[data-ax-downloader]');
  const parts = Object.fromEntries([
    'data-ax-download', 'data-ax-download-label', 'data-ax-main-icon', 'data-ax-platform-label',
    'data-ax-platform-panel', 'data-ax-platform-help', 'data-ax-install-panel',
    'data-ax-install-code', 'data-ax-install-instruction', 'data-ax-install-copy', 'data-ax-install-status',
    'data-ax-guide',
  ].map(name => [name, el(`[${name}]`)]));
  const products = ['slim', 'admin'].map(p => el('[data-ax-product]', { axProduct: p }));
  const platforms = ['macos', 'linux', 'windows', 'wsl2'].map(os => el('[data-ax-os]', { axOs: os }));
  root.kids.push(...Object.values(parts), ...products, ...platforms);
  const click = (e: El) => (e.on.get('click') ?? []).forEach(fn => fn());
  const previous = { document: globalThis.document, window: globalThis.window, navigator: globalThis.navigator, Node: globalThis.Node };
  const set = (name: string, value: unknown) => Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  set('Node', class {});
  set('navigator', { clipboard: { writeText: async (t: string) => { copied.push(t); } }, platform: 'MacIntel', userAgent: 'Mozilla/5.0 (Macintosh)', maxTouchPoints: 0 });
  set('document', { documentElement: { dataset: {} }, addEventListener() {}, querySelector: (s: string) => (s === '[data-ax-downloader]' ? root : null) });
  set('window', { setTimeout: () => 0, clearTimeout() {}, matchMedia: () => ({ matches: false }) });
  try {
    mountMinimalDownload();
    const [slim, admin] = products;
    const [macos, linux, windows, wsl2] = platforms;
    // Headless ax is the default: pressed, on the primary button and in the command.
    assert.equal(slim.attrs['aria-pressed'], 'true');
    assert.equal(admin.attrs['aria-pressed'], 'false');
    assert.equal(parts['data-ax-install-code'].textContent, 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh');
    assert.equal(parts['data-ax-download-label'].textContent, 'Copy macOS install command');
    assert.equal(parts['data-ax-guide'].href, '/getting-started/installation/');
    click(parts['data-ax-download']);
    await Promise.resolve();
    assert.deepEqual(copied, ['curl -fsSL https://getax.wenneker.io/install-slim.sh | sh'], 'the primary button copies the headless installer');
    copied.length = 0;

    click(admin);
    assert.equal(parts['data-ax-platform-panel'].hidden, false, 'the picker stays visible');
    assert.equal(admin.attrs['aria-pressed'], 'true');
    assert.equal(slim.attrs['aria-pressed'], 'false');
    assert.equal(parts['data-ax-install-code'].textContent, 'curl -fsSL https://getax.wenneker.io/install-admin.sh | sh');
    assert.equal(parts['data-ax-download-label'].textContent, 'Copy ax-admin macOS install command');
    assert.equal(copied.length, 0, 'choosing a product does not copy yet');

    click(admin);
    assert.deepEqual(platforms.map(b => b.hidden), [false, false, false, true]);
    assert.equal(macos.attrs['aria-pressed'], 'true', 'macOS stays selected because ax-admin supports it');
    void linux;
    assert.equal(parts['data-ax-download'].dataset.axAction, 'copy', 'a detected platform makes the main button copy');
    assert.deepEqual(parts['data-ax-download'].events, []);
    click(windows);
    await Promise.resolve();
    assert.equal(parts['data-ax-platform-panel'].hidden, false, 'choosing a platform keeps the picker visible');
    // The copy light runs on the main button, where "Copied" appears.
    assert.deepEqual(parts['data-ax-download'].events, ['ax:sheen']);
    assert.deepEqual(copied, ['irm https://getax.wenneker.io/install-admin.ps1 | iex']);
    assert.equal(parts['data-ax-install-code'].textContent, 'irm https://getax.wenneker.io/install-admin.ps1 | iex');
    assert.equal(parts['data-ax-download-label'].textContent, 'Copied');
    click(admin);
    assert.equal(parts['data-ax-download-label'].textContent, 'Copy ax-admin Windows install command');
    assert.equal(parts['data-ax-guide'].href, '/guides/remote-admin/');

    click(macos);
    await Promise.resolve();
    assert.equal(copied.at(-1), 'curl -fsSL https://getax.wenneker.io/install-admin.sh | sh');

    click(slim);
    assert.equal(parts['data-ax-download-label'].textContent, 'Copy macOS install command');
    click(wsl2);
    await Promise.resolve();
    assert.equal(copied.at(-1), 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh');
    click(windows);
    await Promise.resolve();
    assert.equal(copied.at(-1), 'irm https://getax.wenneker.io/install-slim.ps1 | iex');
    assert.equal(parts['data-ax-guide'].href, '/getting-started/installation/');
  } finally {
    for (const [k, v] of Object.entries(previous)) set(k, v);
  }
});

test('copied install popup closes for another choice and fades out after 1.5 seconds', async () => {
  const timers: { fn: () => void; ms: number; dead: boolean }[] = [];
  const listeners = new Map<string, ((event: { target?: unknown; key?: string }) => void)[]>();
  function make(selectors: string[], dataset: Record<string, string> = {}) {
    const el: {
      selectors: string[];
      dataset: Record<string, string>;
      hidden: boolean;
      textContent: string;
      innerHTML: string;
      _kids: ReturnType<typeof make>[];
      _classes: Set<string>;
      classList: { add: (c: string) => void; remove: (c: string) => void; contains: (c: string) => boolean };
      _listeners: Map<string, (() => void)[]>;
      setAttribute: (name: string, value: string) => void;
      dispatchEvent: () => boolean;
      addEventListener: (type: string, fn: () => void) => void;
      contains: (node: unknown) => boolean;
      querySelector: (sel: string) => ReturnType<typeof make> | null;
      querySelectorAll: (sel: string) => ReturnType<typeof make>[];
    } = {
      selectors,
      dataset: { ...dataset },
      hidden: selectors.includes('[data-ax-install-panel]'),
      textContent: '',
      innerHTML: '',
      _kids: [],
      _classes: new Set<string>(),
      classList: {
        add: (c: string) => el._classes.add(c),
        remove: (c: string) => el._classes.delete(c),
        contains: (c: string) => el._classes.has(c),
      },
      _listeners: new Map(),
      setAttribute() {},
      dispatchEvent() { return true; },
      addEventListener(type: string, fn: () => void) {
        const list = el._listeners.get(type) ?? [];
        list.push(fn);
        el._listeners.set(type, list);
      },
      contains(node: unknown) {
        return node === el || el._kids.some(kid => kid.contains(node));
      },
      querySelector(sel: string) {
        return el.querySelectorAll(sel)[0] ?? null;
      },
      querySelectorAll(sel: string) {
        const found: ReturnType<typeof make>[] = [];
        const visit = (node: ReturnType<typeof make>) => {
          if (node.selectors.includes(sel)) found.push(node);
          node._kids.forEach(visit);
        };
        el._kids.forEach(visit);
        return found;
      },
    };
    return el;
  }
  const root = make(['[data-ax-downloader]']);
  const main = make(['[data-ax-download]']);
  const title = make(['[data-ax-download-label]']);
  const icon = make(['[data-ax-main-icon]']);
  const summary = make(['[data-ax-platform-label]']);
  const panel = make(['[data-ax-platform-panel]']);
  const help = make(['[data-ax-platform-help]']);
  const install = make(['[data-ax-install-panel]']);
  const code = make(['[data-ax-install-code]']);
  const instruction = make(['[data-ax-install-instruction]']);
  const copy = make(['[data-ax-install-copy]']);
  const status = make(['[data-ax-install-status]']);
  const linux = make(['[data-ax-os]'], { axOs: 'linux' });
  root._kids.push(main, title, icon, summary, panel, help, linux, install, code, instruction, copy, status);
  const previous = {
    document: globalThis.document,
    window: globalThis.window,
    navigator: globalThis.navigator,
    Node: globalThis.Node,
  };
  class DomNode {}
  function setGlobal(name: 'document' | 'window' | 'navigator' | 'Node', value: unknown) {
    Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
  }
  setGlobal('Node', DomNode);
  setGlobal('navigator', {
    clipboard: { writeText: async () => {} },
    platform: 'MacIntel',
    userAgent: 'Mozilla/5.0 (Macintosh)',
    maxTouchPoints: 0,
  });
  setGlobal('document', {
    documentElement: { dataset: {} },
    addEventListener(type: string, fn: (event: { target?: unknown; key?: string }) => void) {
      const list = listeners.get(type) ?? [];
      list.push(fn);
      listeners.set(type, list);
    },
    querySelector(sel: string) {
      return sel === '[data-ax-downloader]' ? root : null;
    },
  });
  setGlobal('window', {
    setTimeout(fn: () => void, ms: number) {
      timers.push({ fn, ms, dead: false });
      return timers.length;
    },
    clearTimeout(id: number) {
      const timer = timers[id - 1];
      if (timer) timer.dead = true;
    },
    matchMedia: () => ({ matches: false }),
  });
  function flush(ms: number) {
    const due = timers.filter(timer => !timer.dead && timer.ms === ms);
    for (const timer of due) {
      timer.dead = true;
      timer.fn();
    }
  }
  function click(el: { _listeners: Map<string, (() => void)[]> }) {
    for (const fn of el._listeners.get('click') ?? []) fn();
  }
  try {
    mountMinimalDownload();
    click(main);
    await Promise.resolve();
    assert.equal(install.hidden, false);
    click(linux);
    await Promise.resolve();
    assert.equal(install.hidden, false, 'another platform shows its own copied command');
    for (const fn of listeners.get('keydown') ?? []) fn({ key: 'Escape' });
    assert.equal(install.hidden, true, 'Escape closes the copied popup');
    click(main);
    await Promise.resolve();
    assert.equal(install.hidden, false);
    flush(1500);
    assert.equal(install.classList.contains('is-fading'), true);
    flush(900);
    assert.equal(install.hidden, true);
    click(main);
    await Promise.resolve();
    const outside = new DomNode();
    for (const fn of listeners.get('pointerdown') ?? []) fn({ target: outside });
    assert.equal(install.hidden, true, 'a click outside closes the copied popup');
  } finally {
    setGlobal('document', previous.document);
    setGlobal('window', previous.window);
    setGlobal('navigator', previous.navigator);
    setGlobal('Node', previous.Node);
  }
});

test('phone landing stacks the install controls and shows the picker on a solid surface', () => {
  const phone = css.slice(css.indexOf('@media (max-width: 600px)'));
  assert.ok(phone.startsWith('@media'), 'missing phone layout');
  assert.match(phone, /\.ax-download-row \{ flex-direction: column; \}/);
  assert.match(phone, /\.ax-platform-options \{ grid-template-columns: repeat\(2, minmax\(0, 1fr\)\); \}/);
  assert.doesNotMatch(css, /ax-other-platforms/);
  assert.match(css, /\.ax-landing \.ax-platform-panel \{[^}]*margin-top: 12px;[^}]*background: var\(--ax-surface\)/);
  assert.doesNotMatch(css, /\.ax-landing \.ax-platform-panel \{[^}]*position: absolute/);
  assert.match(css, /\.ax-landing \.ax-install-command \{[^}]*position: absolute;[^}]*background: var\(--ax-surface\)/);
});

test('a copied install button changes colour without animation', () => {
  assert.match(css, /\.ax-landing \.ax-download-primary\[data-copied="true"\],\s*\.ax-landing \.ax-install-command button\[data-copied="true"\] \{[^}]*background: var\(--ax-ink\)/);
  assert.doesNotMatch(css, /ax-copied-spark/);
});
