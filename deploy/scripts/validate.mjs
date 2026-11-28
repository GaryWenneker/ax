#!/usr/bin/env node
// Validates the deployment registry and templates without third-party tools (spec UD-02…UD-10).
//   node deploy/scripts/validate.mjs
// Template syntax (YAML/TOML/XML) is checked by deploy/tests/check_syntax.py; tool-specific
// validation (bicep, cfn-lint, helm, kubeconform, tofu, shellcheck) runs in
// .github/workflows/deploy-validate.yml. Exit code 1 on any failure.
import { existsSync, readFileSync } from 'node:fs';
import { GENERATED, PINNED_ROOTS, PIN_PATTERNS, abs, buildGenerated, filesUnder, readRegistry, readVersion } from './lib.mjs';

const failures = [];
const fail = (msg) => failures.push(msg);
const read = (path) => readFileSync(abs(path), 'utf8');
const version = readVersion();
const registry = readRegistry();
const schema = JSON.parse(read('deploy/registry/registry.schema.json'));

// ---------- 1. JSON Schema (the subset of 2020-12 the registry schema uses) ----------
function resolveRef(ref) {
	if (!ref.startsWith('#/')) throw new Error(`unsupported $ref ${ref}`);
	return ref.slice(2).split('/').reduce((node, key) => node[key], schema);
}
const typeOf = (v) => (v === null ? 'null' : Array.isArray(v) ? 'array' : Number.isInteger(v) ? 'integer' : typeof v);
function check(value, rule, path, errors) {
	if (rule.$ref) check(value, resolveRef(rule.$ref), path, errors);
	if (rule.type) {
		const types = [rule.type].flat();
		const t = typeOf(value);
		if (!types.includes(t) && !(t === 'integer' && types.includes('number'))) {
			errors.push(`${path}: expected ${types.join('|')}, got ${t}`);
			return;
		}
	}
	if ('const' in rule && JSON.stringify(value) !== JSON.stringify(rule.const)) errors.push(`${path}: must be ${JSON.stringify(rule.const)}`);
	if (rule.enum && !rule.enum.some((e) => JSON.stringify(e) === JSON.stringify(value))) errors.push(`${path}: ${JSON.stringify(value)} not in ${JSON.stringify(rule.enum)}`);
	if (typeof value === 'string') {
		if (rule.pattern && !new RegExp(rule.pattern, 'u').test(value)) errors.push(`${path}: does not match ${rule.pattern}`);
		if (rule.minLength !== undefined && [...value].length < rule.minLength) errors.push(`${path}: shorter than ${rule.minLength}`);
		if (rule.maxLength !== undefined && [...value].length > rule.maxLength) errors.push(`${path}: longer than ${rule.maxLength}`);
	}
	if (typeof value === 'number') {
		if (rule.exclusiveMinimum !== undefined && !(value > rule.exclusiveMinimum)) errors.push(`${path}: must be > ${rule.exclusiveMinimum}`);
	}
	if (Array.isArray(value)) {
		if (rule.minItems !== undefined && value.length < rule.minItems) errors.push(`${path}: fewer than ${rule.minItems} items`);
		if (rule.maxItems !== undefined && value.length > rule.maxItems) errors.push(`${path}: more than ${rule.maxItems} items`);
		if (rule.uniqueItems && new Set(value.map((v) => JSON.stringify(v))).size !== value.length) errors.push(`${path}: items not unique`);
		if (rule.items) value.forEach((v, i) => check(v, rule.items, `${path}[${i}]`, errors));
	}
	if (value && typeof value === 'object' && !Array.isArray(value)) {
		for (const key of rule.required ?? []) if (!(key in value)) errors.push(`${path}: missing ${key}`);
		for (const [key, v] of Object.entries(value)) {
			if (rule.properties?.[key]) check(v, rule.properties[key], `${path}.${key}`, errors);
			else if (rule.additionalProperties === false) errors.push(`${path}: unexpected ${key}`);
			else if (typeof rule.additionalProperties === 'object') check(v, rule.additionalProperties, `${path}.${key}`, errors);
		}
	}
	if (rule.not) {
		const inner = [];
		check(value, rule.not, path, inner);
		if (!inner.length) errors.push(`${path}: matches a forbidden schema`);
	}
	if (rule.anyOf && !rule.anyOf.some((r) => { const e = []; check(value, r, path, e); return !e.length; })) errors.push(`${path}: matches none of anyOf`);
	for (const sub of rule.allOf ?? []) {
		if (sub.if) {
			const cond = [];
			check(value, sub.if, path, cond);
			if (!cond.length && sub.then) check(value, sub.then, path, errors);
		} else check(value, sub, path, errors);
	}
}
const schemaErrors = [];
check(registry, schema, 'registry', schemaErrors);
schemaErrors.forEach(fail);

// ---------- 2. Cross-references ----------
const ids = registry.platforms.map((p) => p.id);
ids.filter((id, i) => ids.indexOf(id) !== i).forEach((id) => fail(`duplicate platform id ${id}`));
const PROFILES_BY_RUNTIME = { 'server-image': ['minimal', 'standard', 'enterprise'], standalone: ['server', 'replica', 'enterprise'] };
for (const p of registry.platforms) {
	for (const t of p.templates) if (!existsSync(abs(t))) fail(`${p.id}: template ${t} does not exist`);
	if (!existsSync(abs('site/public', p.logo))) fail(`${p.id}: logo ${p.logo} does not exist`);
	for (const prof of p.profiles) {
		if (!PROFILES_BY_RUNTIME[p.runtime].includes(prof)) fail(`${p.id}: profile ${prof} is not available for runtime ${p.runtime}`);
	}
	if (p.status !== 'unsupported' && !p.profiles.length) fail(`${p.id}: supported platform without profiles`);
	if (p.status === 'unsupported' && !p.limitations.length) fail(`${p.id}: unsupported without an explanation`);
	if (p.status === 'verified') fail(`${p.id}: "verified" needs an end-to-end deployment record in docs/specs/universal-deployment/EVIDENCE.md`);
	if (p.status !== 'unsupported' && p.deploy.type === 'download' && !p.templates.length && p.generator !== 'docker-run') fail(`${p.id}: download action without templates`);
	if (p.runtime === 'server-image' && p.image !== registry.runtimes['server-image'].image) fail(`${p.id}: image must be the server image`);
	if (p.runtime === 'server-image' && p.networking.udpDiscovery) fail(`${p.id}: UDP discovery is LAN-only (spec R3)`);
	if (p.networking.https === 'none' && !p.profiles.every((x) => x === 'minimal')) fail(`${p.id}: no TLS but offers more than the local minimal profile (spec R4)`);
	if (p.authentication.anonymous !== false) fail(`${p.id}: anonymous access`);
}
const ha = registry.profiles.find((p) => p.id === 'high-availability');
if (!ha || ha.supported !== false) fail('the high-availability profile must be listed as unsupported (spec R2)');

// ---------- 3. Release pins and generated files ----------
for (const root of PINNED_ROOTS) {
	for (const file of filesUnder(root)) {
		if (/\.(zip|png|svg)$/.test(file)) continue;
		const text = read(file);
		const isTemplate = !/^deploy\/(registry|scripts|tests|docs)\//.test(file);
		for (const pattern of PIN_PATTERNS) {
			for (const m of text.matchAll(pattern)) if (m[1] !== version) fail(`${file}: pinned to ${m[1]}, latest.txt is ${version}`);
		}
		if (isTemplate && /ax-slim:latest|latest-server|latest-ubuntu/.test(text)) fail(`${file}: uses a latest tag (spec R5)`);
	}
}
for (const [path, text] of Object.entries(buildGenerated())) {
	if (!existsSync(abs(path)) || read(path) !== text) fail(`${path} is out of date: run node deploy/scripts/render.mjs`);
}
if (!Object.keys(GENERATED).every((g) => registry.platforms.some((p) => p.templates.includes(g)))) fail('a generated template is not referenced by the registry');

// ---------- 4. Secure defaults ----------
const templateFiles = [...new Set(registry.platforms.flatMap((p) => p.templates).flatMap(filesUnder))];
for (const file of templateFiles) {
	// Comments may name what is forbidden; check code and values only.
	const text = read(file)
		.split('\n')
		.filter((line) => !/^\s*(#|\/\/|<!--)/.test(line))
		.join('\n');
	if (/\b[0-9a-f]{64}\b/i.test(text)) fail(`${file}: contains what looks like a 256-bit secret`);
	// ax requires at least 32 characters, so a real key is a long literal value.
	for (const m of text.matchAll(/AX_API_KEY[ \t]*[=:][ \t]*["']?([A-Za-z0-9._~+\/=-]{32,})["']?[ \t]*$/gm)) {
		fail(`${file}: AX_API_KEY set to a literal (${m[1].slice(0, 4)}…)`);
	}
	if (/ReadWriteMany|\bnfs:\s|type:\s*nfs/i.test(text)) fail(`${file}: network filesystem for ax data (spec R1)`);
	if (/azureFile/.test(text) && file !== 'deploy/azure/container-instances/main.bicep') fail(`${file}: Azure Files outside the Caddy sidecar (spec R1)`);
	if (/--push-port(?:[ \t]+|\s*\n\s*-[ \t]*)(?![ \t]*"?0"?\s)/.test(text)) fail(`${file}: UDP push enabled (spec R3)`);
	if (/privileged:\s*true|<Privileged>true/i.test(text)) fail(`${file}: privileged container`);
}
const mustContain = {
	'deploy/kubernetes/base/deployment.yaml': ['replicas: 1', 'type: Recreate', 'runAsNonRoot: true', 'allowPrivilegeEscalation: false', 'drop: ["ALL"]', 'readOnlyRootFilesystem: true', 'automountServiceAccountToken: false'],
	'deploy/helm/ax-mcp/templates/deployment.yaml': ['replicas: 1', 'type: Recreate', 'runAsNonRoot: true', 'allowPrivilegeEscalation: false', 'drop: ["ALL"]'],
	'deploy/kubernetes/base/service.yaml': ['type: ClusterIP'],
	'deploy/azure/container-apps/main.bicep': ['maxReplicas: 1', 'allowInsecure: false'],
	'deploy/aws/fargate/ax-mcp-fargate.yaml': ['DesiredCount: 1', 'MaximumPercent: 100', 'MinimumHealthyPercent: 0', 'Protocol: HTTPS'],
	'deploy/fly/fly.toml': ['min_machines_running = 1', 'force_https = true', '--ha=false'],
	'deploy/nomad/ax-mcp.nomad.hcl': ['count = 1'],
	'deploy/digitalocean/app.yaml': ['instance_count: 1'],
	'deploy/gcp/cloud-run/main.tf': ['max_instance_count = 1'],
	'deploy/standalone/compose.yaml': ['127.0.0.1:9070:9070', '"0"', 'user: "10001:10001"'],
	'deploy/linux/ax-mcp.service': ['User=ax-mcp', 'NoNewPrivileges=yes', 'ProtectSystem=strict'],
	'site/public/deploy/containers/compose.yaml': ['restart: unless-stopped'],
};
for (const [file, needles] of Object.entries(mustContain)) {
	const text = read(file);
	for (const n of needles) if (!text.includes(n)) fail(`${file}: missing "${n}"`);
}
// The ax container itself publishes no port in the Compose bundle: only Caddy (TLS) does.
const compose = read('site/public/deploy/containers/compose.yaml');
const axService = compose.split(/\n {2}caddy:\n/)[0];
if (/ports:/.test(axService)) fail('compose.yaml: the ax service must not publish ports (Caddy fronts it)');

if (failures.length) {
	console.error(`validate: ${failures.length} problem(s)`);
	for (const f of failures) console.error(`  - ${f}`);
	process.exit(1);
}
console.log(`validate: registry (${registry.platforms.length} platforms), ${templateFiles.length} template files and release pins (${version}) OK`);
