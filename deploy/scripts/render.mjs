#!/usr/bin/env node
// Renders the deployment ecosystem from deploy/registry/registry.json.
//
//   node deploy/scripts/render.mjs           generated templates in deploy/ + website output
//   node deploy/scripts/render.mjs --bump    first move every release pin to latest.txt
//   node deploy/scripts/render.mjs --check   fail if a generated file in deploy/ is out of date
//
// Website output (not committed, see site/.gitignore) under site/public/deploy/:
//   registry.json          the registry with {version} resolved, plus "version"
//   templates/<path>       every template the registry references, at its repository path
//   packages/<id>.zip      one download per platform: its templates and a README
// Release integration: run with --bump after latest.txt moves to a new release (spec UD-11).
import { mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { basename, dirname } from 'node:path';
import {
	GENERATED,
	PINNED_ROOTS,
	PIN_PATTERNS,
	abs,
	buildGenerated,
	filesUnder,
	readRegistry,
	readVersion,
	resolveVersion,
	zip,
} from './lib.mjs';

const args = new Set(process.argv.slice(2));
const version = readVersion();
const log = (msg) => console.log(`render: ${msg}`);

if (args.has('--bump')) {
	let changed = 0;
	for (const root of PINNED_ROOTS) {
		for (const file of filesUnder(root)) {
			// Generated files are rebuilt from their (bumped) sources below.
			if (/\.(zip|png|svg)$/.test(file) || file in GENERATED) continue;
			const text = readFileSync(abs(file), 'utf8');
			let next = text;
			for (const pattern of PIN_PATTERNS) {
				next = next.replace(pattern, (match, found) => match.replace(found, version));
			}
			if (next !== text) {
				writeFileSync(abs(file), next);
				changed++;
				log(`pinned ${file} to ${version}`);
			}
		}
	}
	log(`${changed} file(s) bumped`);
}

const generated = buildGenerated();
if (args.has('--check')) {
	const stale = Object.entries(generated).filter(([path, text]) => {
		try {
			return readFileSync(abs(path), 'utf8') !== text;
		} catch {
			return true;
		}
	});
	for (const [path] of stale) console.error(`render: ${path} is out of date; run node deploy/scripts/render.mjs`);
	process.exit(stale.length ? 1 : 0);
}
for (const [path, text] of Object.entries(generated)) {
	writeFileSync(abs(path), text);
	log(`wrote ${path}`);
}

// ---------- website output ----------
const registry = readRegistry();
const out = abs('site/public/deploy');
for (const dir of ['templates', 'packages']) rmSync(`${out}/${dir}`, { recursive: true, force: true });
mkdirSync(`${out}/templates`, { recursive: true });
mkdirSync(`${out}/packages`, { recursive: true });

const resolved = resolveVersion(registry, version);
resolved.version = version;
writeFileSync(`${out}/registry.json`, `${JSON.stringify(resolved, null, 2)}\n`);

// Names inside a package. When every file sits in one directory, the package is flat. Otherwise it
// keeps the layout below deploy/, so relative references (Bicep loadTextContent, Terraform module
// sources, Kustomize bases, the Pulumi chart path) still resolve; files from elsewhere in the
// repository go next to the first deploy/ file. ax-serve-repo loses its .sh suffix because
// deploy/linux/install-server.sh installs it under that name.
const RENAMES = { 'slim/ax-serve-repo.sh': 'ax-serve-repo' };
function packageNames(files) {
	const flat = new Set(files.map(dirname)).size === 1;
	const home = files.find((f) => f.startsWith('deploy/'));
	const homeDir = home ? dirname(home).slice('deploy/'.length) : '';
	return files.map((file) => {
		const name = RENAMES[file] ?? basename(file);
		if (flat) return name;
		if (file.startsWith('deploy/')) return file.slice('deploy/'.length);
		return homeDir ? `${homeDir}/${name}` : name;
	});
}

const copied = new Set();
let packages = 0;
for (const platform of resolved.platforms) {
	const files = [...new Set(platform.templates.flatMap(filesUnder))];
	const names = packageNames(files);
	const entries = files.map((file, i) => {
		const data = readFileSync(abs(file));
		if (!copied.has(file)) {
			mkdirSync(dirname(`${out}/templates/${file}`), { recursive: true });
			writeFileSync(`${out}/templates/${file}`, data);
			copied.add(file);
		}
		const executable = /\.sh$|ax-serve-repo$/.test(file);
		return { name: names[i], data, mode: executable ? 0o755 : 0o644 };
	});
	if (!entries.length) continue;
	const duplicate = names.find((n, i) => names.indexOf(n) !== i);
	if (duplicate) throw new Error(`${platform.id}: two templates map to ${duplicate}`);
	const readme = [
		`ax ${version} — ${platform.name}`,
		'',
		platform.description,
		'',
		`Status: ${platform.status} — ${platform.statusReason}`,
		'',
		'Install:',
		...platform.install.map((step) => `  ${step.label}: ${step.command}`),
		'',
		...(platform.limitations.length ? ['Limitations:', ...platform.limitations.map((l) => `  - ${l}`), ''] : []),
		`Guide: ${platform.docs}`,
		`Deployment centre: https://getax.wenneker.io/deploy/#${platform.id}`,
		'',
	].join('\n');
	entries.unshift({ name: 'README.txt', data: Buffer.from(readme) });
	writeFileSync(`${out}/packages/ax-${platform.id}-${version}.zip`, zip(entries));
	packages++;
}
log(`site/public/deploy: registry.json, ${copied.size} template files, ${packages} packages (ax ${version})`);
