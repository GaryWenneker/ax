#!/usr/bin/env node
// Moves every deployment template to another ax release. It refuses unless the server, CLI
// and ubuntu images of that release exist on GHCR for every architecture, so the registry
// never points at an image that is not there. Then it rewrites the old version string in
// deploy/, render.yaml and .do/, regenerates the cloud-init user data and the ARM
// templates, and runs the registry check.
//
//   node deploy/scripts/set-version.mjs 10.1.3 [--skip-image-check]
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync, readdirSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const deployDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repo = path.resolve(deployDir, '..');
const registryFile = path.join(deployDir, 'registry/registry.json');
const registry = JSON.parse(readFileSync(registryFile, 'utf8'));
const next = process.argv[2]?.replace(/^v/, '');
if (!/^\d+\.\d+\.\d+$/.test(next ?? '')) {
  console.error('usage: set-version.mjs <x.y.z> [--skip-image-check]');
  process.exit(2);
}
const current = registry.axVersion;
if (next === current) {
  console.log(`already on ${current}`);
  process.exit(0);
}

if (!process.argv.includes('--skip-image-check')) {
  const repoPath = registry.image.repository.replace(/^ghcr\.io\//, '');
  const { token } = await (await fetch(`https://ghcr.io/token?scope=repository:${repoPath}:pull`)).json();
  for (const variant of Object.values(registry.image.variants)) {
    const tag = `${next}${variant.suffix}`;
    const res = await fetch(`https://ghcr.io/v2/${repoPath}/manifests/${tag}`, {
      headers: { Authorization: `Bearer ${token}`, Accept: 'application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json' },
    });
    if (!res.ok) {
      console.error(`refusing: ${registry.image.repository}:${tag} does not exist (HTTP ${res.status}); publish the release images first`);
      process.exit(1);
    }
    const archs = ((await res.json()).manifests ?? []).map((m) => m.platform?.architecture);
    for (const arch of registry.image.architectures) {
      if (!archs.includes(arch)) {
        console.error(`refusing: ${tag} has no linux/${arch}`);
        process.exit(1);
      }
    }
  }
}

const walk = (dir) => readdirSync(dir).flatMap((name) => {
  const p = path.join(dir, name);
  // The registry is updated below as data: its prose names versions on purpose.
  if (['node_modules', '.terraform', 'registry'].includes(name)) return [];
  return statSync(p).isDirectory() ? walk(p) : [p];
});
const targets = [...walk(deployDir), path.join(repo, 'render.yaml'), path.join(repo, '.do/deploy.template.yaml')]
  .filter((p) => existsSync(p) && /\.(ya?ml|json|bicep|tf|toml|hcl|xml|sh|md|ts|txt|container|example|tpl)$|Caddyfile$/.test(p))
  .filter((p) => !p.endsWith('package-lock.json') && !p.endsWith('package.json') && !p.endsWith('schema.json'));
const pattern = new RegExp(`(?<![\\d.])${current.replaceAll('.', '\\.')}(?![\\d.])`, 'g');
let changed = 0;
for (const file of targets) {
  const text = readFileSync(file, 'utf8');
  const updated = text.replace(pattern, next);
  if (updated !== text) {
    writeFileSync(file, updated);
    changed += 1;
  }
}
registry.axVersion = next;
// Deploy links carry the pinned image too (for example the Koyeb link), URL-encoded.
for (const entry of registry.entries) {
  if (entry.deploy?.url) entry.deploy.url = entry.deploy.url.replaceAll(`ax-slim%3A${current}`, `ax-slim%3A${next}`).replaceAll(`ax-slim:${current}`, `ax-slim:${next}`);
}
writeFileSync(registryFile, JSON.stringify(registry, null, 2) + '\n');
console.log(`moved ${changed} files from ${current} to ${next}`);

execFileSync('node', [path.join(deployDir, 'scripts/render-cloud-init.mjs')], { stdio: 'inherit' });
for (const dir of ['container-apps', 'container-instances', 'app-service', 'virtual-machine']) {
  const bicep = path.join(deployDir, 'azure', dir, 'main.bicep');
  if (!existsSync(bicep)) continue;
  try {
    execFileSync('az', ['bicep', 'build', '--file', bicep, '--outfile', path.join(deployDir, 'azure', dir, 'azuredeploy.json')], { stdio: 'inherit' });
  } catch {
    console.error(`could not regenerate ${dir}/azuredeploy.json (is the Azure CLI with Bicep installed?)`);
    process.exit(1);
  }
}
if (existsSync(path.join(deployDir, 'kubernetes/render.sh'))) {
  execFileSync('bash', [path.join(deployDir, 'kubernetes/render.sh')], { stdio: 'inherit' });
}
execFileSync('node', [path.join(deployDir, 'scripts/check-registry.mjs')], { stdio: 'inherit' });
