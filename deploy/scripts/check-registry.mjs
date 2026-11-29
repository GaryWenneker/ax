#!/usr/bin/env node
// Checks deploy/registry/registry.json: the JSON Schema, the references between entries,
// that every template file exists, that nothing uses a `latest` tag, and that every pinned
// image tag in the templates is the registry's axVersion. With --online it also checks
// that the images exist on GHCR for every architecture and that deploy links answer.
// With --report FILE it writes a JSON health report (used by the maintenance workflow).
//
//   cd deploy && npm ci && node scripts/check-registry.mjs [--online] [--report health.json]
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import Ajv2020 from 'ajv/dist/2020.js';

const deployDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repo = path.resolve(deployDir, '..');
const registry = JSON.parse(readFileSync(path.join(deployDir, 'registry/registry.json'), 'utf8'));
const schema = JSON.parse(readFileSync(path.join(deployDir, 'registry/schema.json'), 'utf8'));
const online = process.argv.includes('--online');
const reportAt = process.argv.indexOf('--report');
const reportFile = reportAt > 0 ? process.argv[reportAt + 1] : null;

const errors = [];
const warnings = [];
const fail = (msg) => errors.push(msg);

// 1. Schema.
// strictRequired is off: the if/then/else of an entry requires properties declared on the entry.
const ajv = new Ajv2020({ allErrors: true, strict: true, strictRequired: false });
const validate = ajv.compile(schema);
if (!validate(registry)) {
  for (const e of validate.errors) fail(`schema: ${e.instancePath || '/'} ${e.message}`);
}

// 2. References and status rules.
const ids = new Set();
const unsupportedProfiles = new Set(registry.profiles.filter((p) => p.status === 'unsupported').map((p) => p.id));
const categories = new Set(registry.categories.map((c) => c.id));
for (const e of registry.entries) {
  if (ids.has(e.id)) fail(`${e.id}: duplicate id`);
  ids.add(e.id);
  for (const c of [e.category, ...(e.also ?? [])]) if (!categories.has(c)) fail(`${e.id}: unknown category ${c}`);
  for (const p of e.profiles) if (unsupportedProfiles.has(p)) fail(`${e.id}: offers the unsupported profile ${p}`);
  if (['verified', 'validated'].includes(e.status) && !e.validation.lastValidated) {
    fail(`${e.id}: status ${e.status} needs validation.lastValidated`);
  }
  if (e.status === 'verified' && !e.validation.evidence) fail(`${e.id}: status verified needs validation.evidence`);
  if (e.deploy?.kind === 'one-click' && !e.deploy.url) fail(`${e.id}: a one-click deploy needs a url`);
  for (const t of e.templates ?? []) {
    const p = path.join(repo, t.path);
    if (!existsSync(p)) fail(`${e.id}: template ${t.path} does not exist`);
  }
}

// 3. Pinned versions in every template file.
const version = registry.axVersion;
const walk = (dir) => readdirSync(dir).flatMap((name) => {
  const p = path.join(dir, name);
  if (['node_modules', '.terraform', 'registry', 'charts'].includes(name)) return [];
  return statSync(p).isDirectory() ? walk(p) : [p];
});
const files = [...walk(deployDir), path.join(repo, 'render.yaml'), path.join(repo, '.do/deploy.template.yaml')]
  .filter((p) => existsSync(p) && !/\.(png|svg|lock|lock\.hcl)$/.test(p) && !p.endsWith('package-lock.json'));
const latest = /garywenneker\/ax-slim:latest|ax-slim:latest|\blatest-server\b|\blatest-ubuntu\b/;
for (const file of files) {
  const text = readFileSync(file, 'utf8');
  const rel = path.relative(repo, file);
  if (text.charCodeAt(0) === 0xfeff) fail(`${rel}: has a byte order mark`);
  if (latest.test(text) && !rel.startsWith('deploy/scripts/check-registry')) fail(`${rel}: uses a latest tag`);
  for (const m of text.matchAll(/ax-slim:(\d+\.\d+\.\d+)/g)) {
    if (m[1] !== version) fail(`${rel}: pins ax-slim:${m[1]}, the registry says ${version}`);
  }
}

// Deploy links and commands in the registry name the pinned image too.
for (const e of registry.entries) {
  const texts = [e.deploy?.url ? decodeURIComponent(e.deploy.url) : '', ...(e.commands ?? []).map((c) => c.run)];
  for (const text of texts) {
    if (latest.test(text)) fail(`${e.id}: a deploy link or command uses a latest tag`);
    for (const m of text.matchAll(/ax-slim:(\d+\.\d+\.\d+)/g)) {
      if (m[1] !== version) fail(`${e.id}: deploy link or command pins ax-slim:${m[1]}, the registry says ${version}`);
    }
  }
}

// 4. Online: images and links.
const health = { checkedAt: new Date().toISOString(), axVersion: version, images: {}, links: {} };
if (online) {
  const repoPath = registry.image.repository.replace(/^ghcr\.io\//, '');
  const tokenRes = await fetch(`https://ghcr.io/token?scope=repository:${repoPath}:pull`);
  const { token } = await tokenRes.json();
  for (const [name, variant] of Object.entries(registry.image.variants)) {
    const tag = `${version}${variant.suffix}`;
    const res = await fetch(`https://ghcr.io/v2/${repoPath}/manifests/${tag}`, {
      headers: { Authorization: `Bearer ${token}`, Accept: 'application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json' },
    });
    if (!res.ok) { fail(`image ${registry.image.repository}:${tag} (${name}) not found: HTTP ${res.status}`); health.images[tag] = 'missing'; continue; }
    const index = await res.json();
    const archs = (index.manifests ?? []).filter((m) => m.platform?.os === 'linux').map((m) => m.platform.architecture);
    for (const arch of registry.image.architectures) if (!archs.includes(arch)) fail(`image ${tag} has no linux/${arch}`);
    health.images[tag] = archs.join(',');
  }
  const urls = [...new Set(registry.entries.flatMap((e) => [e.deploy?.url].filter(Boolean)))];
  for (const url of urls) {
    try {
      const res = await fetch(url, { method: 'GET', redirect: 'follow', signal: AbortSignal.timeout(20000) });
      health.links[url] = res.status;
      // Consoles answer 401/403 for anonymous requests; only a 404 or 5xx means the link broke.
      if (res.status === 404 || res.status >= 500) fail(`deploy link ${url} answers ${res.status}`);
    } catch (err) {
      health.links[url] = String(err.cause?.code ?? err.message);
      warnings.push(`deploy link ${url} could not be reached: ${health.links[url]}`);
    }
  }
}

const counts = Object.groupBy(registry.entries, (e) => e.status);
health.entries = registry.entries.map((e) => ({ id: e.id, status: e.status, lastValidated: e.validation.lastValidated }));
health.errors = errors;
health.warnings = warnings;
if (reportFile) writeFileSync(reportFile, JSON.stringify(health, null, 2) + '\n');

for (const w of warnings) console.warn(`warning: ${w}`);
console.log(`registry: ${registry.entries.length} entries (${Object.entries(counts).map(([k, v]) => `${v.length} ${k}`).join(', ')}), ax ${version}, ${files.length} files checked${online ? ', images and links checked' : ''}`);
if (errors.length) {
  for (const e of errors) console.error(`error: ${e}`);
  process.exit(1);
}
