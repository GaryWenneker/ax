import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

// Docker/Podman downloads for the headless remote MCP server (guides/headless-ax).
const site = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dir = path.join(site, 'public/deploy/containers');
const FILES = ['compose.yaml', 'Caddyfile', 'ax.env', 'ax-mcp.network', 'ax-mcp.container', 'ax-caddy.container', 'ax-data.volume'];
const read = (name: string) => readFileSync(path.join(dir, name), 'utf8');
/** Escapes every regular-expression metacharacter, so a value matches literally. */
const literal = (text: string) => text.replace(/[\\^$.*+?()[\]{}|/-]/g, '\\$&');
const release = readFileSync(path.join(site, 'public/releases/latest.txt'), 'utf8').trim().replace(/^v/, '');
const serveRepo = readFileSync(path.join(site, '..', 'slim/ax-serve-repo.sh'), 'utf8');
const guide = readFileSync(path.join(site, 'src/content/docs/guides/headless-ax.md'), 'utf8');

test('every container download exists as UTF-8 without a byte order mark', () => {
  for (const name of FILES) {
    assert.ok(existsSync(path.join(dir, name)), name);
    const bytes = readFileSync(path.join(dir, name));
    assert.notDeepEqual([...bytes.subarray(0, 3)], [0xef, 0xbb, 0xbf], `${name} has a BOM`);
  }
});

test('images are pinned: ax to the published release, Caddy to an exact version', () => {
  const ax = `ghcr.io/garywenneker/ax-slim:${release}-server`;
  assert.match(read('compose.yaml'), new RegExp(`image: ${literal(ax)}\\n`),
    `compose.yaml must use ${ax}; update it when latest.txt moves to a new release`);
  assert.match(read('ax-mcp.container'), new RegExp(`^Image=${literal(ax)}$`, 'm'),
    `ax-mcp.container must use ${ax}`);
  const caddy = read('compose.yaml').match(/image: (docker\.io\/library\/caddy:\d+\.\d+\.\d+)\n/)?.[1];
  assert.ok(caddy, 'Caddy is pinned to an exact version in compose.yaml');
  assert.match(read('ax-caddy.container'), new RegExp(`^Image=${literal(caddy)}$`, 'm'));
  for (const name of FILES) assert.doesNotMatch(read(name), /:latest\b|latest-server/, `${name} uses a latest tag`);
});

test('Caddy reaches the ax container on the port the server listens on', () => {
  assert.match(serveRepo, /port="\$\{PORT:-8080\}"/);
  assert.match(read('Caddyfile'), /^\{\$AX_PUBLIC_URL\} \{\n\treverse_proxy ax:8080\n\}/m);
  // The upstream name "ax" is the Compose service and the Quadlet container name.
  assert.match(read('compose.yaml'), /^ {2}ax:\n/m);
  assert.match(read('ax-mcp.container'), /^ContainerName=ax$/m);
  assert.match(read('compose.yaml'), /- \.\/Caddyfile:\/etc\/caddy\/Caddyfile:ro,z/);
  assert.match(read('ax-caddy.container'), /^Volume=%E\/ax-mcp\/Caddyfile:\/etc\/caddy\/Caddyfile:ro,Z$/m);
  for (const port of ['80:80', '443:443', '443:443/udp']) {
    assert.match(read('compose.yaml'), new RegExp(`- "${port}"`));
    assert.match(read('ax-caddy.container'), new RegExp(`^PublishPort=${port}$`, 'm'));
  }
});

test('both containers read ax.env, and Podman starts them on one network in order', () => {
  assert.equal(read('compose.yaml').match(/env_file: ax\.env/g)?.length, 2);
  for (const name of ['ax-mcp.container', 'ax-caddy.container']) {
    assert.match(read(name), /^EnvironmentFile=%E\/ax-mcp\/ax\.env$/m, name);
    assert.match(read(name), /^Network=ax-mcp\.network$/m, name);
    assert.match(read(name), /^WantedBy=default\.target$/m, name);
  }
  assert.match(read('ax-mcp.network'), /^\[Network\]\nNetworkName=ax-mcp$/m);
  assert.match(read('ax-caddy.container'), /^Requires=ax-mcp\.service$/m);
  assert.match(read('ax-caddy.container'), /^After=ax-mcp\.service$/m);
});

test('ax.env sets only variables the server reads, and ships without a key', () => {
  const env = read('ax.env');
  const set = [...env.matchAll(/^(AX_[A-Z_]+)=/gm)].map(m => m[1]);
  assert.deepEqual(set, ['AX_PUBLIC_URL', 'AX_REPO_URL', 'AX_API_KEY']);
  assert.match(env, /^AX_API_KEY=$/m, 'an empty key makes the server refuse to start');
  for (const name of new Set([...env.matchAll(/\b(AX_[A-Z_]+)\b/g)].map(m => m[1]))) {
    assert.match(serveRepo, new RegExp(`\\b${name}\\b`), `${name} is not read by ax-serve-repo`);
  }
  assert.match(env, /^AX_PUBLIC_URL=https:\/\/[^/\s]+$/m);
});

test('the headless ax guide links every download', () => {
  for (const name of FILES) {
    assert.match(guide, new RegExp(`\\(/deploy/containers/${literal(name)}\\)`), name);
  }
  assert.match(guide, /^## Run it yourself with Docker or Podman$/m);
  assert.match(guide, /docker compose up -d/);
  assert.match(guide, /podman compose up -d/);
  assert.match(guide, /systemctl --user start ax-caddy/);
  // Rootless Podman refuses ports below 1024 under Compose as well as under Quadlet.
  const compose = guide.split('### Docker or Podman Compose')[1]?.split('### Podman as a systemd service')[0] ?? '';
  assert.match(compose, /net\.ipv4\.ip_unprivileged_port_start=80/);
});

test('the compose healthchecks survive Podman splitting the command on spaces', () => {
  // Podman stores a CMD healthcheck split on spaces, so a script with a space
  // would run only up to it and report healthy while ax is not listening.
  for (const name of ['docker/compose.yaml', 'portainer/compose.yaml']) {
    const compose = readFileSync(path.join(site, '..', 'deploy', name), 'utf8');
    const line = compose.match(/^\s*test: (\[.*\])$/m)?.[1];
    assert.ok(line, `${name} has a healthcheck test`);
    const command: string[] = JSON.parse(line);
    assert.deepEqual(command.slice(0, 4), ['CMD', 'perl', '-MIO::Socket::INET', '-e'], name);
    for (const arg of command) assert.doesNotMatch(arg, /\s/, `${name}: "${arg}" contains whitespace`);
    assert.match(command[4], /GET\\x20\/health\\x20/, `${name} asks /health`);
    assert.match(command[4], /"ready":true/, `${name} needs ready:true`);
  }
});
