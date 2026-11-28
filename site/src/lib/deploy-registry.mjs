// Build time only (Node): reads deploy/registry/registry.json with {version} resolved from
// public/releases/latest.txt. `root` is the site directory (the build runs there, like
// scripts/write-azure-template.mjs). Kept apart from deploy-center.mjs, which also runs in the browser.
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

export function loadRegistry(root = process.cwd()) {
	const version = readFileSync(join(root, 'public/releases/latest.txt'), 'utf8').trim().replace(/^v/, '');
	if (!/^\d+\.\d+\.\d+$/.test(version)) throw new Error(`latest.txt: expected vX.Y.Z, got ${version}`);
	const raw = readFileSync(join(root, '..', 'deploy/registry/registry.json'), 'utf8');
	const registry = JSON.parse(raw.replaceAll('{version}', version));
	if (registry.schemaVersion !== 1) throw new Error(`deploy registry schemaVersion ${registry.schemaVersion} is not supported`);
	return { ...registry, version };
}
