#!/usr/bin/env node
// Deployment health report (spec: continuous maintenance). Checks, for the pinned release and the
// newest GitHub release:
//   - the server image exists on ghcr.io for amd64 and arm64
//   - every https link in the registry answers (docs, deploy buttons, consoles)
//   - whether latest.txt is behind the newest release (then: render.mjs --bump)
// and writes Markdown with every platform's status.
//   node deploy/scripts/health-report.mjs [--out report.md] [--json result.json]
// Exit code 2 when something needs attention (missing image, broken link, newer release).
import { writeFileSync } from 'node:fs';
import { readRegistry, readVersion } from './lib.mjs';

const argv = process.argv.slice(2);
const opt = (name) => (argv.includes(name) ? argv[argv.indexOf(name) + 1] : undefined);
const registry = readRegistry();
const pinned = readVersion();
const TIMEOUT = 15000;

async function get(url, init = {}) {
	const ctrl = new AbortController();
	const timer = setTimeout(() => ctrl.abort(), TIMEOUT);
	try {
		return await fetch(url, { redirect: 'manual', ...init, signal: ctrl.signal, headers: { 'user-agent': 'ax-deploy-health', ...init.headers } });
	} finally {
		clearTimeout(timer);
	}
}

async function newestRelease() {
	const res = await get('https://api.github.com/repos/GaryWenneker/ax/releases?per_page=20', {
		headers: { accept: 'application/vnd.github+json', ...(process.env.GITHUB_TOKEN ? { authorization: `Bearer ${process.env.GITHUB_TOKEN}` } : {}) },
	});
	if (!res.ok) throw new Error(`GitHub API ${res.status}`);
	const cmp = (a, b) => a.split('.').map(Number).reduce((r, n, i) => r || n - b.split('.').map(Number)[i], 0);
	return (await res.json())
		.filter((r) => !r.draft && !r.prerelease && /^v\d+\.\d+\.\d+$/.test(r.tag_name))
		.map((r) => r.tag_name.slice(1))
		.sort(cmp)
		.at(-1);
}

async function imageArchitectures(tag) {
	const repo = 'garywenneker/ax-slim';
	const tokenRes = await get(`https://ghcr.io/token?scope=repository:${repo}:pull`);
	if (!tokenRes.ok) throw new Error(`ghcr token ${tokenRes.status}`);
	const { token } = await tokenRes.json();
	const res = await get(`https://ghcr.io/v2/${repo}/manifests/${tag}`, {
		headers: {
			authorization: `Bearer ${token}`,
			accept: 'application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json',
		},
	});
	if (res.status === 404) return [];
	if (!res.ok) throw new Error(`ghcr manifest ${res.status}`);
	const index = await res.json();
	return (index.manifests ?? []).map((m) => m.platform?.architecture).filter((a) => a && a !== 'unknown');
}

async function checkLink(url) {
	try {
		let res = await get(url, { method: 'HEAD' });
		if (res.status === 405 || res.status === 403) res = await get(url);
		// Consoles and portals redirect to a sign-in page: a redirect is a live link.
		return { url, status: res.status, ok: res.status < 400 };
	} catch (err) {
		return { url, status: 0, ok: false, error: String(err.message ?? err) };
	}
}

const attention = [];
const result = { pinned, checkedAt: new Date().toISOString(), images: {}, links: [], newest: null };

try {
	result.newest = await newestRelease();
	if (result.newest && result.newest !== pinned) attention.push(`Release ${result.newest} is out; latest.txt pins ${pinned}. Run node deploy/scripts/render.mjs --bump after updating latest.txt.`);
} catch (err) {
	attention.push(`Could not read releases: ${err.message}`);
}

for (const version of new Set([pinned, result.newest].filter(Boolean))) {
	const tag = `${version}-server`;
	try {
		const archs = await imageArchitectures(tag);
		result.images[tag] = archs;
		for (const arch of registry.runtimes['server-image'].architectures) {
			if (!archs.includes(arch)) attention.push(`ghcr.io/garywenneker/ax-slim:${tag} has no ${arch} image.`);
		}
	} catch (err) {
		result.images[tag] = null;
		attention.push(`Could not check ghcr.io/garywenneker/ax-slim:${tag}: ${err.message}`);
	}
}

const urls = new Set();
for (const p of registry.platforms) {
	urls.add(p.docs.split('#')[0]);
	if (p.deploy.url) urls.add(p.deploy.url);
}
for (const url of urls) {
	const r = await checkLink(url);
	result.links.push(r);
	if (!r.ok) attention.push(`Link ${url} answered ${r.status || r.error}.`);
}

const count = (s) => registry.platforms.filter((p) => p.status === s).length;
const lines = [
	`# ax deployment health — ${result.checkedAt.slice(0, 10)}`,
	'',
	`Pinned release: **${pinned}** · newest release: **${result.newest ?? 'unknown'}**`,
	'',
	`Platforms: ${registry.platforms.length} — verified ${count('verified')}, validated ${count('validated')}, experimental ${count('experimental')}, unsupported ${count('unsupported')}.`,
	'',
	'## Needs attention',
	'',
	...(attention.length ? attention.map((a) => `- ${a}`) : ['Nothing.']),
	'',
	'## Images',
	'',
	'| Tag | Architectures |',
	'|---|---|',
	...Object.entries(result.images).map(([tag, archs]) => `| \`${tag}\` | ${archs ? archs.join(', ') || 'missing' : 'not checked'} |`),
	'',
	'## Platforms',
	'',
	'| Platform | Status | Validation | Last validated | Pending |',
	'|---|---|---|---|---|',
	...registry.platforms.map((p) => `| ${p.name} | ${p.status} | ${p.validation.status} | ${p.validation.lastValidated} | ${(p.validation.pending ?? []).join(', ')} |`),
	'',
	'## Links',
	'',
	'| URL | Status |',
	'|---|---|',
	...result.links.map((l) => `| ${l.url} | ${l.ok ? l.status : `**${l.status || l.error}**`} |`),
	'',
];
const markdown = lines.join('\n');
if (opt('--out')) writeFileSync(opt('--out'), markdown);
else console.log(markdown);
if (opt('--json')) writeFileSync(opt('--json'), `${JSON.stringify({ ...result, attention }, null, 2)}\n`);
process.exit(attention.length ? 2 : 0);
