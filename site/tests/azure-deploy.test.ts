import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { cloudDeploys } from '../src/lib/cloud-deploy.mjs';

const site = join(import.meta.dirname, '..');
const repo = join(site, '..');
const script = join(site, 'scripts', 'write-azure-template.mjs');
const read = (...p: string[]) => readFileSync(join(...p), 'utf8');
const job = JSON.parse(read(repo, 'slim', 'azure', 'azuredeploy.json'));
const server = JSON.parse(read(repo, 'slim', 'azure', 'azuredeploy-server.json'));
const docs = join(site, 'src', 'content', 'docs');
const guide = read(docs, 'guides', 'headless-ax.md');
const installation = read(docs, 'getting-started', 'installation.md');
const byId = Object.fromEntries(cloudDeploys.map((d) => [d.id, d]));
const pinned = `ghcr.io/garywenneker/ax-slim:${JSON.parse(read(repo, 'deploy', 'registry', 'registry.json')).axVersion}-server`;

function generate(latest: string) {
	const dir = mkdtempSync(join(tmpdir(), 'ax-azure-'));
	try {
		mkdirSync(join(dir, 'public', 'releases'), { recursive: true });
		writeFileSync(join(dir, 'public', 'releases', 'latest.txt'), `${latest}\n`);
		execFileSync(process.execPath, [script], { cwd: dir, stdio: 'pipe' });
		const out = (name: string) => JSON.parse(readFileSync(join(dir, 'public', 'deploy', name), 'utf8'));
		return { job: out('azure-slim.json'), server: out('azure-slim-server.json') };
	} finally {
		rmSync(dir, { recursive: true, force: true });
	}
}

const withoutVersion = (t: any) => ({ ...t, parameters: { ...t.parameters, axVersion: undefined } });

test('published templates default to the newest release and are otherwise unchanged', () => {
	const out = generate('v12.3.4');
	for (const [published, source] of [[out.job, job], [out.server, server]]) {
		assert.equal(published.parameters.axVersion.defaultValue, '12.3.4');
		assert.deepEqual(withoutVersion(published), withoutVersion(source));
	}
});

test('generator rejects a malformed latest version', () => {
	assert.throws(() => generate('latest'));
});

test('job template runs the ubuntu image with ax-index-repo and keeps the repo URL secret', () => {
	assert.equal(job.parameters.repoUrl.type, 'securestring');
	const resource = job.resources.find((r: any) => r.type === 'Microsoft.App/jobs');
	assert.equal(resource.properties.configuration.triggerType, 'Manual');
	assert.deepEqual(resource.properties.template.containers[0].command, ['ax-index-repo']);
	assert.match(job.variables.image, /ax-slim:', parameters\('axVersion'\), '-ubuntu'/);
	assert.deepEqual(job.variables.baseEnv[0], { name: 'AX_REPO_URL', secretRef: 'ax-repo-url' });
	for (const cpu of job.parameters.cpu.allowedValues) assert.ok(job.variables.memoryForCpu[cpu], cpu);
});

test('server template runs the server image behind HTTPS ingress with secrets for URL and key', () => {
	assert.equal(server.parameters.repoUrl.type, 'securestring');
	assert.equal(server.parameters.apiKey.type, 'securestring');
	assert.equal(server.parameters.apiKey.minLength, 32);
	const app = server.resources.find((r: any) => r.type === 'Microsoft.App/containerApps');
	const { ingress, secrets } = app.properties.configuration;
	assert.deepEqual([ingress.external, ingress.targetPort, ingress.allowInsecure], [true, 8080, false]);
	assert.deepEqual(secrets.map((s: any) => s.name).sort(), ['ax-api-key', 'ax-repo-url']);
	const container = app.properties.template.containers[0];
	assert.equal(container.command, undefined, 'the -server image entry point is ax-serve-repo');
	assert.match(server.variables.image, /ax-slim:', parameters\('axVersion'\), '-server'/);
	assert.ok(server.variables.baseEnv.some((e: any) => e.name === 'AX_API_KEY' && e.secretRef === 'ax-api-key'));
	assert.ok(server.variables.baseEnv.some((e: any) => e.name === 'PORT' && e.value === '8080'));
	assert.match(container.env, /AX_PUBLIC_URL/);
	for (const cpu of server.parameters.cpu.allowedValues) assert.ok(server.variables.memoryForCpu[cpu], cpu);
});

test('Render blueprint and Koyeb link use the pinned server image without a command override', () => {
	const blueprint = read(repo, 'render.yaml');
	assert.ok(blueprint.includes(`url: ${pinned}\n`), 'render.yaml pins the registry version');
	assert.match(blueprint, /key: AX_API_KEY\n\s+generateValue: true/);
	assert.match(blueprint, /key: AX_REPO_URL\n\s+sync: false/);
	assert.doesNotMatch(blueprint, /dockerCommand/);
	const koyeb = new URL(byId.koyeb.url);
	assert.equal(koyeb.searchParams.get('image'), pinned);
	assert.equal(koyeb.searchParams.get('command'), null);
	assert.equal(koyeb.searchParams.get('ports'), '8080;http;/');
	assert.ok((koyeb.searchParams.get('env[AX_API_KEY]') ?? '').length < 32, 'placeholder key must be rejected');
});

test('slim README describes the Koyeb link without a command override', () => {
	const readme = read(repo, 'slim', 'README.md');
	const bullet = readme.match(/^- Koyeb:[^\n]*(?:\n {2}[^\n]*)*/m);
	assert.ok(bullet, 'README has a Koyeb bullet');
	assert.doesNotMatch(bullet[0], /image, command/);
	assert.match(bullet[0], /no\s+command\s+override/);
	const platforms = readme.slice(readme.indexOf('- Azure: `slim/azure/azuredeploy-server.json`'), bullet.index! + bullet[0].length);
	assert.doesNotMatch(platforms, /^- Build the image locally/m, 'the local build is not a deploy platform');
});

test('docs link every deploy button to the same URLs the homepage uses', () => {
	// The docs write the buttons as HTML links, so "&" in a URL is "&amp;" there.
	const href = (id: string) => `href="${byId[id].url.replaceAll('&', '&amp;')}"`;
	for (const id of ['azure-server', 'render', 'koyeb']) {
		assert.ok(guide.includes(href(id)), `guide: ${id}`);
		assert.ok(installation.includes(href(id)), `installation: ${id}`);
	}
	assert.ok(guide.includes(href('azure-job')), 'guide: azure-job');
	assert.match(guide, /^## Deploy to the cloud$/m);
});

test('homepage links to the deployment page instead of showing deploy buttons', () => {
	const home = read(site, 'src', 'components', 'MinimalHome.astro');
	const component = read(site, 'src', 'components', 'CloudDeploy.astro');
	assert.match(home, /<MinimalDownload \/>\s*<CloudDeploy \/>/);
	assert.match(component, /'\/deploy\/'/);
	assert.doesNotMatch(component, /class="ax-deploy"|cloudDeploys/);
	assert.deepEqual(cloudDeploys.filter((d) => d.featured).map((d) => d.id), ['azure-server', 'render', 'koyeb']);
});

test('server startup probe waits long enough for clone and index, within Azure limits', () => {
	// ax-serve-repo clones and indexes before the server binds, so the startup
	// probe has to outlast both. Container Apps allows periodSeconds 1-240,
	// failureThreshold 1-10 and initialDelaySeconds 0-60.
	const app = server.resources.find((r: any) => r.type === 'Microsoft.App/containerApps');
	const startup = app.properties.template.containers[0].probes.find((p: any) => p.type === 'Startup');
	const minutes = server.parameters.startupMinutes;
	assert.ok(minutes, 'startupMinutes parameter');
	assert.equal(minutes.type, 'int');
	assert.equal(startup.periodSeconds, "[mul(parameters('startupMinutes'), 6)]");
	assert.equal(startup.failureThreshold, 10);
	const budget = (m: number) => m * 6 * startup.failureThreshold + (startup.initialDelaySeconds ?? 0);
	assert.ok(minutes.minValue * 6 >= 1 && minutes.maxValue * 6 <= 240, 'periodSeconds stays within 1-240');
	assert.ok(budget(minutes.defaultValue) >= 30 * 60, 'default allows at least 30 minutes');
	assert.equal(budget(minutes.maxValue), minutes.maxValue * 60);
	assert.match(guide, /startupMinutes/);
});
