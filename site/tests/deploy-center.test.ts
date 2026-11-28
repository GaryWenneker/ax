import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { cloudDeploys } from '../src/lib/cloud-deploy.mjs';
import { loadRegistry } from '../src/lib/deploy-registry.mjs';
import {
  applyReplace,
  fieldsFor,
  generate,
  groupByProvider,
  primaryAction,
  serviceLine,
} from '../src/lib/deploy-center.mjs';

// Deployment centre (/deploy/, spec docs/specs/universal-deployment UD-12..UD-16): the page, the
// docs and the downloads all come from deploy/registry/registry.json.
const site = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const read = (...parts: string[]) => readFileSync(path.join(site, ...parts), 'utf8');
const registry = loadRegistry(site);
const page = read('src/pages/deploy/index.astro');
const guide = read('src/content/docs/guides/deploy.md');
const supported = registry.platforms.filter((p: any) => p.status !== 'unsupported');

test('the page renders the registry instead of keeping its own list', () => {
  assert.match(page, /loadRegistry\(\)/);
  assert.match(page, /groupByProvider\(registry\.platforms\)/);
  assert.match(page, /registry\.platforms\.map\(/, 'one detail section per registry entry');
  for (const p of registry.platforms) {
    assert.doesNotMatch(page, new RegExp(`>${p.name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}<`), `${p.name} is hard-coded in the page`);
  }
});

test('every registry entry is reachable: a provider card, a logo and a detail anchor', () => {
  const groups = groupByProvider(registry.platforms);
  assert.equal(groups.flatMap((g: any) => g.platforms).length, registry.platforms.length);
  for (const g of groups) {
    assert.ok(existsSync(path.join(site, 'public', g.logo)), `${g.logo} exists`);
    assert.ok(serviceLine(g).length > 0 || g.platforms.every((p: any) => p.status === 'unsupported'), `${g.name} has a service line`);
    const action = primaryAction(g, cloudDeploys);
    assert.ok(action.label && action.platform, `${g.name} has an action`);
  }
  assert.match(page, /<article class="dc-detail" id=\{p\.id\}/);
});

test('one-click buttons are the providers’ own and match the homepage', () => {
  const byId = Object.fromEntries(cloudDeploys.map((d: any) => [d.id, d.url]));
  const azure = registry.platforms.find((p: any) => p.id === 'azure-container-apps');
  assert.equal(azure.deploy.url, byId['azure-server']);
  assert.match(azure.deploy.url, /^https:\/\/portal\.azure\.com\/#create\/Microsoft\.Template\/uri\//);
  const render = registry.platforms.find((p: any) => p.id === 'render');
  assert.equal(render.deploy.url, byId.render);
  const koyeb = registry.platforms.find((p: any) => p.id === 'koyeb');
  assert.equal(koyeb.deploy.urlFrom, 'site/src/lib/cloud-deploy.mjs#koyeb');
  // No platform without a native mechanism pretends to have one.
  for (const p of registry.platforms) {
    if (['azure', 'render', 'koyeb'].includes(p.deploy.type)) assert.ok(['azure-container-apps', 'render', 'koyeb'].includes(p.id), p.id);
  }
});

test('the configurator offers only settings that apply', () => {
  for (const p of registry.platforms) {
    const f = fieldsFor(p);
    assert.equal(f.replica, p.runtime === 'standalone', `${p.id}: replica fields`);
    assert.equal(f.admin, false);
    if (f.network) assert.ok(p.networking.privateNetworking, `${p.id}: private networking offered but not supported`);
    if (f.architecture) assert.ok(p.architectures.length > 1);
  }
});

test('generated configuration has commands, keeps keys out unless asked, and minimal stays on loopback', () => {
  for (const p of supported) {
    const out = generate(p, { version: registry.version, publicUrl: 'https://ax.acme.dev', repo: 'https://github.com/acme/app' });
    assert.ok(out.commands.length > 0, `${p.id}: no commands`);
    const text = JSON.stringify(out);
    assert.doesNotMatch(text, /\b[0-9a-f]{64}\b/, `${p.id}: a key appeared without being generated`);
    for (const file of out.files) {
      if (file.template) assert.ok(existsSync(path.join(site, '..', file.template)), `${p.id}: ${file.template}`);
    }
  }
  const key = 'a'.repeat(64);
  const helm = generate(registry.platforms.find((p: any) => p.id === 'helm'), { version: registry.version, key });
  assert.ok(helm.commands.some((c: string) => c.includes(key)), 'a generated key is used when the visitor asks for one');
  assert.match(helm.files[0].content, new RegExp(`tag: "${registry.version}-server"`));
  const minimal = generate(registry.platforms.find((p: any) => p.id === 'docker-compose'), { profile: 'minimal' });
  const compose = applyReplace(read('public/deploy/containers/compose.yaml'), minimal.files[0].replace);
  assert.match(compose, /"127\.0\.0\.1:443:443"/);
  assert.doesNotMatch(compose, /- "443:443"/);
  const run = generate(registry.platforms.find((p: any) => p.id === 'docker'), {});
  assert.match(run.commands[0], /-p 127\.0\.0\.1:8080:8080/);
  assert.match(run.commands[0], new RegExp(`ax-slim:${registry.version}-server`));
});

test('the deploy guide has a section for every anchor the registry links to', () => {
  const slug = (h: string) => h.toLowerCase().replace(/[^a-z0-9 -]/g, '').trim().replace(/\s+/g, '-');
  const anchors = new Set([...guide.matchAll(/^## (.+)$/gm)].map((m) => slug(m[1])));
  for (const p of registry.platforms) {
    const [url, hash] = p.docs.split('#');
    if (url.endsWith('/guides/deploy/') && hash) assert.ok(anchors.has(hash), `${p.id}: #${hash} missing in guides/deploy.md`);
    const local = url.replace('https://getax.wenneker.io', '');
    const doc = path.join(site, 'src/content/docs', local.replace(/^\/|\/$/g, '') + '.md');
    if (local.startsWith('/guides/')) assert.ok(existsSync(doc), `${p.id}: ${local} has no page`);
  }
});

test('build output: registry.json and one package per platform with templates', () => {
  const published = JSON.parse(read('public/deploy/registry.json'));
  assert.equal(published.version, registry.version);
  assert.doesNotMatch(JSON.stringify(published), /\{version\}/);
  for (const p of registry.platforms) {
    if (!p.templates.length) continue;
    assert.ok(existsSync(path.join(site, 'public/deploy/packages', `ax-${p.id}-${registry.version}.zip`)), `${p.id} package`);
  }
});

test('Netlify serves the page as HTML and only the Azure templates and registry as JSON', () => {
  const toml = read('netlify.toml');
  assert.doesNotMatch(toml, /for = "\/deploy\/\*"/, 'a /deploy/* JSON header would break the deployment centre');
  for (const file of ['azure-slim.json', 'azure-slim-server.json', 'registry.json']) {
    assert.match(toml, new RegExp(`for = "/deploy/${file.replace('.', '\\.')}"\\n {2}\\[headers\\.values\\]\\n {4}Access-Control-Allow-Origin = "\\*"\\n {4}Content-Type = "application/json`));
  }
});

test('the homepage and the docs link to the deployment centre', () => {
  assert.match(read('src/components/MinimalHome.astro'), /href=\{base \+ '\/deploy\/'\}>Deploy</);
  assert.match(read('src/components/CloudDeploy.astro'), /href=\{base \+ '\/deploy\/'\}/);
  assert.match(read('astro.config.mjs'), /slug: 'guides\/deploy'/);
  assert.match(read('package.json'), /render\.mjs --bump && node \.\.\/deploy\/scripts\/validate\.mjs && astro build/);
});

test('the page asks for no credentials and sends nothing', () => {
  assert.doesNotMatch(page, /type="password"|<form[^>]*action=|method="post"/i);
  assert.doesNotMatch(page, /fetch\((?!`\$\{base\}\/deploy\/templates\/)/, 'the only fetch reads published templates');
});
