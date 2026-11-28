import assert from 'node:assert/strict';
import test from 'node:test';
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { contrastOnCard, markColor, providerLogo } from '../src/lib/provider-logos.mjs';
import { PILLS, providerCards } from '../src/lib/deploy-groups.mjs';
import { axEnv, build, hasResources, needsHostname, newKey, userData, zip } from '../src/scripts/deploy-centre.ts';

// The Deployment Center (/deploy/) and its configurator, generated from deploy/registry.
const site = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repo = path.resolve(site, '..');
const data = JSON.parse(readFileSync(path.join(site, 'src/generated/deploy-registry.json'), 'utf8'));
const { registry } = data;
const byId = new Map(registry.entries.map((e: any) => [e.id, e]));
const page = readFileSync(path.join(site, 'src/pages/deploy/index.astro'), 'utf8');
const key = 'k'.repeat(64);
const settings = (id: string, extra: Record<string, unknown> = {}) => ({
  entry: byId.get(id), version: registry.axVersion, profile: 'server', arch: 'amd64', repoUrl: 'https://github.com/acme/app',
  hostname: 'ax.acme.dev', projectId: 'project', apiKey: key, write: false, private: false, cpu: 0.5, memoryGiB: 1, storageGiB: 5, ...extra,
});

test('the generated data is the registry, and every template is published on the site', () => {
  assert.deepEqual(registry, JSON.parse(readFileSync(path.join(repo, 'deploy/registry/registry.json'), 'utf8')));
  for (const e of registry.entries) {
    for (const t of e.templates ?? []) {
      const files = data.published[t.path];
      assert.ok(files?.length, `${e.id}: ${t.path} is published`);
      for (const f of files) assert.ok(existsSync(path.join(site, 'public', f.site)), `${f.site} exists`);
    }
  }
  assert.ok(existsSync(path.join(site, 'public/deploy/registry/registry.json')));
  assert.ok(existsSync(path.join(site, 'public/deploy/registry/schema-v1.json')));
});

test('every entry has a mark, and the page builds its cards and filters from the registry', () => {
  for (const e of registry.entries) assert.match(providerLogo(e.logo, e.provider), /^<svg[^>]+role="img"/, e.id);
  assert.match(page, /import data from '\.\.\/\.\.\/generated\/deploy-registry\.json'/);
  assert.match(page, /cards\.map\(\(c: any\) =>/);
  assert.match(page, /<h1 id="dc-title">Deploy Ax anywhere\.<\/h1>/);
  for (const id of ['dc-search', 'dc-providers', 'dc-platform', 'dc-download']) assert.match(page, new RegExp(`id="${id}"`));
  assert.deepEqual(PILLS.map(([, label]: [string, string]) => label), ['All platforms', 'Cloud', 'Containers', 'Enterprise', 'Self-hosted']);
  // The configurator lists only platforms that can run ax.
  assert.match(page, /e\.status !== 'unsupported'\)\.map/);
});

test('every registry entry is on exactly one provider card, and each card has one action', () => {
  const cards = providerCards(registry);
  const ids = cards.flatMap((c: any) => c.entries.map((e: any) => e.id));
  assert.equal(ids.length, registry.entries.length);
  assert.deepEqual(new Set(ids), new Set(registry.entries.map((e: any) => e.id)));
  assert.deepEqual(cards.slice(0, 4).map((c: any) => c.name), ['Microsoft Azure', 'Amazon Web Services', 'Google Cloud', 'Docker']);
  const byKey = Object.fromEntries(cards.map((c: any) => [c.key, c]));
  assert.equal(byKey.azure.action.label, 'Deploy to Azure');
  assert.equal(byKey.azure.action.entry, 'azure-container-apps');
  assert.equal(byKey.aws.action.kind, 'configure', 'AWS has no Launch Stack button');
  assert.ok(byKey.azure.tags.includes('cloud') && byKey.docker.tags.includes('self-hosted') && byKey.kubernetes.tags.includes('containers'));
  for (const c of cards) assert.ok(c.action.label && c.services.length && c.services.length <= 3, c.key);
  assert.deepEqual(byKey.azure.services, ['Container Apps', 'AKS', 'VM']);
  assert.deepEqual(byKey.aws.services, ['ECS', 'Fargate', 'EC2']);
});

test('brand colours on the cards are readable, or fall back to the text colour', () => {
  assert.ok(contrastOnCard('2496ED') >= 3, 'Docker blue is used');
  assert.equal(markColor('24175B'), 'currentColor', 'Fly.io purple is too dark on the card');
  for (const e of registry.entries) {
    for (const m of providerLogo(e.logo, e.provider).matchAll(/fill="#([0-9A-Fa-f]{6})"/g)) {
      if (['azure', 'aws', 'ax'].includes(e.logo)) continue;
      assert.ok(contrastOnCard(m[1]) >= 3, `${e.logo} #${m[1]}`);
    }
  }
});

test('one-click buttons only where the provider offers one; AWS has none', () => {
  const allowed = new Set(['portal.azure.com', 'render.com', 'app.koyeb.com', 'cloud.digitalocean.com']);
  for (const e of registry.entries) {
    if (e.deploy?.kind !== 'one-click') continue;
    assert.ok(allowed.has(new URL(e.deploy.url).host), `${e.id}: ${e.deploy.url}`);
  }
  for (const e of registry.entries.filter((x: any) => x.provider === 'Amazon Web Services')) {
    assert.notEqual(e.deploy?.kind, 'one-click', `${e.id} cannot have a Launch Stack button (templates must be on S3)`);
  }
  // Every Deploy to Azure button opens a template that this site publishes.
  for (const e of registry.entries.filter((x: any) => x.deploy?.url?.startsWith('https://portal.azure.com/'))) {
    const template = decodeURIComponent(e.deploy.url.split('/uri/')[1]).replace('https://getax.wenneker.io', '');
    const local = template === '/deploy/azure-slim.json' ? null : path.join(site, 'public', template);
    if (local) assert.ok(existsSync(local), `${e.id}: ${template}`);
  }
});

test('the settings file and the cloud-init user data get exactly the user values', () => {
  const env = axEnv(data.files['docker/ax.env.example'], settings('docker-compose', { write: true }));
  assert.match(env, /^AX_PUBLIC_URL=https:\/\/ax\.acme\.dev$/m);
  assert.match(env, /^AX_REPO_URL=https:\/\/github\.com\/acme\/app$/m);
  assert.match(env, new RegExp(`^AX_API_KEY=${key}$`, 'm'));
  assert.match(env, /^AX_API_KEY_WRITE=1$/m);
  const ud = userData(data.files['cloud-init/user-data.yaml'], settings('linux-vm'));
  assert.match(ud, /^ {6}AX_PUBLIC_URL=https:\/\/ax\.acme\.dev$/m);
  assert.match(ud, new RegExp(`^ {6}AX_API_KEY=${key}$`, 'm'));
  assert.equal(ud.split(key).length - 1, 1, 'the key appears once, in the env file only');
  assert.doesNotMatch(ud, /^ {6}AX_REPO_URL=https:\/\/github\.com\/OWNER\/REPO$/m);
});

test('the configurator offers only what a platform supports and never a latest tag', () => {
  assert.equal(needsHostname(byId.get('azure-container-apps')), false, 'Container Apps has its own HTTPS name');
  assert.equal(needsHostname(byId.get('docker-compose')), true);
  assert.equal(hasResources(byId.get('helm')), true);
  assert.equal(hasResources(byId.get('synology')), false);
  for (const e of registry.entries.filter((x: any) => x.status !== 'unsupported')) {
    const { outputs } = build(data, settings(e.id, { profile: e.profiles[0], arch: e.platforms.architectures[0] }));
    assert.ok(outputs.length > 0, e.id);
    for (const o of outputs) assert.doesNotMatch(o.text, /ax-slim:latest|latest-server/, `${e.id}/${o.name}`);
  }
  const helm = build(data, settings('azure-kubernetes-service')).outputs.find((o) => o.name === 'install.sh')!.text;
  assert.match(helm, /create secret generic ax-mcp/);
  assert.match(helm, /-f \.\/helm\/values\/aks\.yaml/);
  assert.match(helm, /--set publicUrl=https:\/\/ax\.acme\.dev/);
  const fargate = build(data, settings('aws-ecs-fargate', { arch: 'arm64' })).outputs.find((o) => o.name === 'deploy.sh')!.text;
  assert.match(fargate, /secretsmanager create-secret --name ax-mcp\/api-key/);
  assert.match(fargate, /CpuArchitecture=ARM64/);
  const { notes } = build(data, settings('azure-container-apps'));
  assert.ok(notes.some((n) => n.startsWith('State is not kept on')), 'storage limitation is shown');
});

test('keys come from the cryptographic generator and the package is a valid ZIP', () => {
  const a = newKey();
  assert.match(a, /^[0-9a-f]{64}$/);
  assert.notEqual(a, newKey());
  const dir = mkdtempSync(path.join(tmpdir(), 'ax-zip-'));
  const file = path.join(dir, 'p.zip');
  writeFileSync(file, zip([{ name: 'ax/a.txt', data: new TextEncoder().encode('hello\n') }, { name: 'ax/run.sh', data: new TextEncoder().encode('echo ok\n') }]));
  const listing = execFileSync('unzip', ['-l', file], { encoding: 'utf8' });
  assert.match(listing, /ax\/a\.txt/);
  assert.match(listing, /ax\/run\.sh/);
  execFileSync('unzip', ['-tq', file]);
  assert.equal(execFileSync('unzip', ['-p', file, 'ax/a.txt'], { encoding: 'utf8' }), 'hello\n');
});

test('the Deployment Center is in the docs navigation and nothing is posted anywhere', () => {
  assert.match(readFileSync(path.join(site, 'astro.config.mjs'), 'utf8'), /label: 'Deployment Center', link: '\/deploy\/'/);
  // The top navigation of the homepage and of the docs links it.
  assert.match(readFileSync(path.join(site, 'src/components/MinimalHome.astro'), 'utf8'), /<a href=\{base \+ '\/deploy\/'\} aria-label="Deployment Center"><span class="ax-nav-full">Deployment Center<\/span>/);
  assert.match(readFileSync(path.join(site, 'src/components/SocialIcons.astro'), 'utf8'), /href=\{`\$\{base\}\/deploy\/`\}>Deployment Center<\/a>/);
  const script = readFileSync(path.join(site, 'src/scripts/deploy-centre.ts'), 'utf8');
  assert.doesNotMatch(script, /method:\s*'POST'|sendBeacon|XMLHttpRequest|localStorage/);
  assert.match(script, /crypto\.getRandomValues/);
});
