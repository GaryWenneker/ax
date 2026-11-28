// Publishes the deployment templates from ../deploy (the single source) into public/deploy/
// so the Deployment Center can link and download them, and so the Deploy to Azure buttons
// find their ARM templates. Also writes src/generated/deploy-registry.json for the pages.
// Run by `npm run build` and `npm test`; the copies are not committed (see .gitignore).
//
// Published paths:
//   /deploy/registry/registry.json, /deploy/registry/schema-v1.json   the registry
//   /deploy/<path under deploy/>                                        every template the registry names
//   /deploy/containers/*                                                the older download names (guides/headless-ax)
import { cpSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const site = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repo = path.resolve(site, '..');
const deploy = path.join(repo, 'deploy');
const out = path.join(site, 'public/deploy');
const registry = JSON.parse(readFileSync(path.join(deploy, 'registry/registry.json'), 'utf8'));

// Generated folders are replaced as a whole; hand-kept files in public/deploy stay.
const generated = ['registry', 'containers', 'docker', 'podman', 'scripts', 'cloud-init', 'azure', 'aws', 'gcp',
  'terraform', 'kubernetes', 'kustomize', 'helm', 'openshift', 'nomad', 'pulumi', 'ansible', 'nas', 'portainer',
  'digitalocean', 'fly', 'railway', 'koyeb', 'render'];
for (const dir of generated) rmSync(path.join(out, dir), { recursive: true, force: true });

const skip = (src) => /(^|\/)(node_modules|\.terraform)(\/|$)/.test(src);
const copy = (from, to) => {
  if (!existsSync(from)) throw new Error(`write-deploy-assets: ${path.relative(repo, from)} does not exist`);
  mkdirSync(path.dirname(to), { recursive: true });
  cpSync(from, to, { recursive: true, filter: (src) => !skip(src) });
};

copy(path.join(deploy, 'registry/registry.json'), path.join(out, 'registry/registry.json'));
copy(path.join(deploy, 'registry/schema.json'), path.join(out, 'registry/schema-v1.json'));

// Where a repository path is published on the site (relative to /deploy/).
const publishedAt = (p) => {
  if (p.startsWith('deploy/')) return p.slice('deploy/'.length);
  if (p === 'render.yaml') return 'render/render.yaml';
  if (p.startsWith('.do/')) return `digitalocean/${path.basename(p)}`;
  if (p.startsWith('slim/azure/')) return `azure/job/${path.basename(p)}`;
  throw new Error(`write-deploy-assets: no published place for ${p}`);
};
const listFiles = (abs) => (statSync(abs).isDirectory()
  ? readdirSync(abs).flatMap((name) => (skip(path.join(abs, name)) ? [] : listFiles(path.join(abs, name))))
  : [abs]);

const paths = new Set();
for (const entry of registry.entries) for (const t of entry.templates ?? []) paths.add(t.path);
// For every template path: the files under it, as repository paths and site paths.
const published = {};
for (const p of paths) {
  const from = path.join(repo, p);
  copy(from, path.join(out, publishedAt(p)));
  published[p] = listFiles(from).map((abs) => {
    const repoPath = path.relative(repo, abs);
    const rest = path.relative(from, abs).split(path.sep).join('/');
    // Netlify does not serve hidden files (.helmignore, .terraform.lock.hcl): publish them
    // with a visible name; the configurator's package restores the original name.
    const visible = rest.split('/').map((seg) => (seg.startsWith('.') ? `dot${seg}` : seg)).join('/');
    const site = `/deploy/${path.posix.join(publishedAt(p), visible)}`.replace(/\/$/, '');
    if (visible !== rest) copy(abs, path.join(out, site.slice('/deploy/'.length)));
    return { repo: repoPath, site };
  });
}
// Files the templates fetch at boot (install-host.sh downloads the units and the Caddyfile).
for (const p of ['podman/quadlet', 'docker', 'scripts/install-host.sh']) copy(path.join(deploy, p), path.join(out, p));

// The older download names, linked from guides/headless-ax.md.
const compat = {
  'compose.yaml': 'docker/compose.yaml',
  Caddyfile: 'docker/Caddyfile',
  'ax.env': 'docker/ax.env.example',
  'ax-mcp.container': 'podman/quadlet/ax-mcp.container',
  'ax-caddy.container': 'podman/quadlet/ax-caddy.container',
  'ax-mcp.network': 'podman/quadlet/ax-mcp.network',
  'ax-data.volume': 'podman/quadlet/ax-data.volume',
};
for (const [name, from] of Object.entries(compat)) copy(path.join(deploy, from), path.join(out, 'containers', name));

// The Deployment Center reads the registry plus the text of the files it can fill in.
const fill = ['docker/ax.env.example', 'cloud-init/user-data.yaml'];
const files = Object.fromEntries(fill.map((p) => [p, readFileSync(path.join(deploy, p), 'utf8')]));
mkdirSync(path.join(site, 'src/generated'), { recursive: true });
writeFileSync(path.join(site, 'src/generated/deploy-registry.json'), JSON.stringify({ registry, files, published }, null, 2) + '\n');

console.log(`deploy assets: registry with ${registry.entries.length} entries, ${paths.size} template paths published under public/deploy/`);
