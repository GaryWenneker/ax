// Deployment Center (/deploy/): filters the platform cards and runs the configurator. The
// configurator only shows settings the chosen platform supports, makes the API key with
// crypto.getRandomValues, fills in the settings files, and builds the download package as a
// ZIP in the browser from the published templates. Nothing is sent to any server: the only
// requests are GETs for the template files on this site.

type Entry = any;
type Data = { registry: any; files: Record<string, string>; published: Record<string, { repo: string; site: string }[]> };
type Output = { name: string; text: string; note?: string };

// ---------- Configuration builders (pure, tested in tests/deploy-centre.test.ts) ----------

export type Settings = {
	entry: Entry; version: string; profile: string; arch: string; repoUrl: string; hostname: string;
	projectId: string; apiKey: string; write: boolean; private: boolean; cpu: number; memoryGiB: number; storageGiB: number;
};

const HELM = new Set(['helm', 'azure-kubernetes-service', 'aws-eks', 'gcp-gke', 'k3s', 'microk8s', 'rancher']);
const COMPOSE = new Set(['docker-compose', 'podman-compose', 'portainer', 'synology', 'qnap', 'truenas']);
const QUADLET = new Set(['podman-quadlet', 'linux-server', 'ansible']);
const CLOUD_INIT = new Set(['linux-vm', 'proxmox', 'oracle-cloud', 'scaleway', 'ovhcloud', 'vultr', 'cloud-init']);
const TERRAFORM: Record<string, string> = {
	'hetzner-cloud': 'hetzner', 'digitalocean-droplet': 'digitalocean', 'gcp-compute-engine': 'gcp-compute',
	'gcp-cloud-run': 'gcp-cloud-run', terraform: 'hetzner', opentofu: 'hetzner',
};
const HOSTNAME_HTTPS = new Set(['caddy', 'load-balancer', 'ingress']);

/** The image the platform runs. */
export const imageOf = (registry: any, s: Settings) =>
	`${registry.image.repository}:${s.version}${registry.image.variants[s.entry.image ?? 'server']?.suffix ?? '-server'}`;

/** Whether the configurator asks for a hostname. */
export const needsHostname = (e: Entry) => HOSTNAME_HTTPS.has(e.networking?.https) || ['docker', 'podman'].includes(e.id);

/** Whether the configurator offers resource settings. */
export const hasResources = (e: Entry) =>
	HELM.has(e.id) || ['kubernetes', 'kustomize', 'openshift', 'nomad', 'pulumi'].includes(e.id) || e.provider === 'Microsoft Azure' ||
	e.provider === 'Amazon Web Services' || e.provider === 'Google Cloud';

const publicUrl = (s: Settings) => (s.hostname ? `https://${s.hostname.replace(/^https?:\/\//, '').replace(/\/.*$/, '')}` : 'https://ax.example.com');
const q = (v: string) => `'${v.replace(/'/g, `'\\''`)}'`;

/** ax.env with the user's values (the same names the templates read). */
export function axEnv(template: string, s: Settings): string {
	let text = template
		.replace(/^AX_PUBLIC_URL=.*$/m, `AX_PUBLIC_URL=${publicUrl(s)}`)
		.replace(/^AX_REPO_URL=.*$/m, `AX_REPO_URL=${s.repoUrl || 'https://github.com/OWNER/REPO'}`)
		.replace(/^AX_API_KEY=.*$/m, `AX_API_KEY=${s.apiKey}`);
	const extra = [s.write ? 'AX_API_KEY_WRITE=1' : '', s.projectId && s.projectId !== 'project' ? `AX_PROJECT_ID=${s.projectId}` : ''].filter(Boolean);
	if (extra.length) text += `\n# Set by the Deployment Center:\n${extra.join('\n')}\n`;
	return text;
}

/** The cloud-init user data with the three placeholder lines filled in. */
export function userData(template: string, s: Settings): string {
	return template
		.replace(/^ {6}AX_PUBLIC_URL=https:\/\/ax\.example\.com$/m, `      AX_PUBLIC_URL=${publicUrl(s)}`)
		.replace(/^ {6}AX_REPO_URL=https:\/\/github\.com\/OWNER\/REPO$/m, `      AX_REPO_URL=${s.repoUrl || 'https://github.com/OWNER/REPO'}`)
		.replace(/^ {6}AX_API_KEY=$/m, `      AX_API_KEY=${s.apiKey}${s.write ? '\n      AX_API_KEY_WRITE=1' : ''}${s.projectId && s.projectId !== 'project' ? `\n      AX_PROJECT_ID=${s.projectId}` : ''}`);
}

/** Settings files and commands for one platform. */
export function build(data: Data, s: Settings): { outputs: Output[]; notes: string[] } {
	const { registry, files } = data;
	const e = s.entry;
	const image = imageOf(registry, s);
	const outputs: Output[] = [];
	const notes: string[] = [];
	const repo = s.repoUrl || 'https://github.com/OWNER/REPO';
	const mcpUrl = `${publicUrl(s)}/projects/${s.projectId || 'project'}/mcp`;
	const persistent = e.storage?.persistent;

	if (e.image === 'none') {
		outputs.push({ name: 'commands.sh', text: (e.commands ?? []).map((c: any) => `# ${c.label}\n${c.run}`).join('\n\n') + '\n' });
		return { outputs, notes: ['Agents start ax over stdio; no key or server is needed.'] };
	}
	if (!s.repoUrl) notes.push('Enter the repository URL; the files below use a placeholder until you do.');
	if (needsHostname(e) && !s.hostname) notes.push('Enter the public hostname; point its DNS at the server before the first start.');
	if (!persistent) notes.push(`State is not kept on ${e.name}. ${e.storage.summary.replace(/^No safe persistent storage: /, '')}`);
	if (s.profile === 'server') notes.push('ax-admin connects to this server with the key, but its management pages need the admin grant, which ax ' + s.version + ' cannot give a key it creates at start.');

	if (e.id === 'docker' || e.id === 'podman') {
		const engine = e.id;
		outputs.push({ name: 'ax.env', text: axEnv(files['docker/ax.env.example'], s) });
		outputs.push({ name: 'run.sh', text: `# Start ax with ${engine} (listens on 127.0.0.1:8080; put an HTTPS proxy in front for ${publicUrl(s)}).
chmod 600 ax.env
${engine} volume create ax-mcp-data
${engine} run -d --name ax-mcp --restart unless-stopped \\
  --cap-drop ALL --security-opt no-new-privileges \\
  --env-file ax.env -e AX_WORKDIR=/home/ax/project \\
  -v ax-mcp-data:/home/ax -p 127.0.0.1:8080:8080 \\
  ${image}
` });
	} else if (COMPOSE.has(e.id)) {
		outputs.push({ name: 'ax.env', text: axEnv(files['docker/ax.env.example'], s) });
		outputs.push({ name: 'commands.sh', text: `# In the folder with compose.yaml, Caddyfile and ax.env:\nchmod 600 ax.env\n${e.id === 'podman-compose' ? 'podman' : 'docker'} compose up -d\n# Agents connect to ${mcpUrl}\n` });
	} else if (QUADLET.has(e.id)) {
		outputs.push({ name: 'ax.env', text: axEnv(files['docker/ax.env.example'], s) });
		if (e.id === 'ansible') {
			outputs.push({ name: 'commands.sh', text: `ansible-playbook -i inventory.ini playbook.yml \\\n  -e ax_domain=${q(s.hostname || 'ax.example.com')} -e ax_repo_url=${q(repo)} -e ax_api_key=${q(s.apiKey)}${s.write ? ' -e ax_api_key_write=1' : ''}\n` });
		} else {
			outputs.push({ name: 'commands.sh', text: `# On the Linux host, as root (Podman 4.4 or newer):\nsudo AX_PUBLIC_URL=${q(publicUrl(s))} AX_REPO_URL=${q(repo)} AX_API_KEY=${q(s.apiKey)}${s.write ? ' AX_API_KEY_WRITE=1' : ''}${s.projectId !== 'project' ? ` AX_PROJECT_ID=${q(s.projectId)}` : ''} \\\n  sh install-host.sh\n` });
		}
	} else if (CLOUD_INIT.has(e.id)) {
		outputs.push({ name: 'user-data.yaml', text: userData(files['cloud-init/user-data.yaml'], s), note: 'Paste as cloud-init user data when you create the VM.' });
	} else if (HELM.has(e.id) || e.id === 'pulumi') {
		const values = e.templates?.find((t: any) => t.path.startsWith('deploy/helm/values/'))?.path.split('/').pop();
		outputs.push({ name: 'install.sh', text: `kubectl create namespace ax
kubectl -n ax create secret generic ax-mcp \\
  --from-literal=AX_REPO_URL=${q(repo)} --from-literal=AX_API_KEY=${q(s.apiKey)}
helm install ax-mcp ./helm/ax-mcp --namespace ax${values ? ` -f ./helm/values/${values}` : ''} \\
  --set publicUrl=${publicUrl(s)} --set projectId=${s.projectId || 'project'} --set apiKeyWrite=${s.write} \\
  --set image.tag=${s.version}-server --set persistence.size=${s.storageGiB}Gi \\
  --set resources.requests.cpu=${s.cpu} --set resources.requests.memory=${s.memoryGiB}Gi${s.private ? ' \\\n  --set ingress.enabled=false' : ''}
` });
	} else if (['kubernetes', 'kustomize', 'openshift'].includes(e.id)) {
		const target = e.id === 'kubernetes' ? '-f kubernetes/ax-mcp.yaml' : e.id === 'openshift' ? '-k openshift' : `-k kustomize/${s.private ? 'overlays/enterprise' : 'base'}`;
		outputs.push({ name: 'install.sh', text: `kubectl create namespace ax
kubectl -n ax create secret generic ax-mcp \\
  --from-literal=AX_REPO_URL=${q(repo)} --from-literal=AX_API_KEY=${q(s.apiKey)}
# Set AX_PUBLIC_URL=${publicUrl(s)} in the ConfigMap ax-mcp before applying.
kubectl -n ax apply ${target}
` });
	} else if (e.id === 'nomad') {
		outputs.push({ name: 'install.sh', text: `nomad var put nomad/jobs/ax-mcp AX_REPO_URL=${q(repo)} AX_API_KEY=${q(s.apiKey)}\nnomad job run -var public_url=${publicUrl(s)} -var project_id=${s.projectId || 'project'} nomad/ax-mcp.nomad.hcl\n` });
	} else if (e.provider === 'Microsoft Azure') {
		const dir = { 'azure-container-apps': 'container-apps', 'azure-container-instances': 'container-instances', 'azure-app-service': 'app-service', 'azure-vm': 'virtual-machine' }[e.id as string];
		const params = [`repoUrl=${q(repo)}`, `apiKey=${q(s.apiKey)}`];
		if (e.id === 'azure-container-apps' && s.private) params.push('internalOnly=true infrastructureSubnetId=<subnet id>');
		if (e.id === 'azure-vm') params.push(`adminPublicKey=${q('<ssh public key>')} sshSourceAddress=<your IP>${s.hostname ? ` domain=${s.hostname}` : ''}${s.arch === 'arm64' ? ' architecture=arm64' : ''}`);
		outputs.push({ name: 'deploy.sh', text: `az group create --name ax-mcp --location westeurope
az deployment group create --resource-group ax-mcp \\
  --template-file azure/${dir}/main.bicep \\
  --parameters ${params.join(' ')}
` });
	} else if (e.provider === 'Amazon Web Services') {
		if (e.id === 'aws-ec2') {
			outputs.push({ name: 'deploy.sh', text: `aws cloudformation deploy --template-file aws/ec2/template.yaml --stack-name ax-mcp --capabilities CAPABILITY_IAM \\
  --parameter-overrides VpcId=<vpc> SubnetId=<subnet> DomainName=${s.hostname || 'ax.example.com'} RepoUrl=${q(repo)} ApiKey=${q(s.apiKey)} Architecture=${s.arch}${s.write ? ' ApiKeyWrite=1' : ''}
` });
		} else {
			outputs.push({ name: 'deploy.sh', text: `repo_arn=$(aws secretsmanager create-secret --name ax-mcp/repo-url --secret-string ${q(repo)} --query ARN --output text)
key_arn=$(aws secretsmanager create-secret --name ax-mcp/api-key --secret-string ${q(s.apiKey)} --query ARN --output text)
aws cloudformation deploy --template-file aws/ecs-fargate/template.yaml --stack-name ax-mcp --capabilities CAPABILITY_IAM \\
  --parameter-overrides VpcId=<vpc> SubnetIds=<subnet-a>,<subnet-b> CertificateArn=<acm arn> \\
  DomainName=${s.hostname || 'ax.example.com'} RepoUrlSecretArn="$repo_arn" ApiKeySecretArn="$key_arn" CpuArchitecture=${s.arch === 'arm64' ? 'ARM64' : 'X86_64'}${s.write ? ' ApiKeyWrite=1' : ''}
` });
		}
	} else if (TERRAFORM[e.id]) {
		outputs.push({ name: 'terraform.tfvars', text: `# terraform.tfvars for deploy/terraform/${TERRAFORM[e.id]}: keep this file private.
repo_url = "${repo}"
api_key  = "${s.apiKey}"
${e.id === 'gcp-cloud-run' ? `public_url = "${publicUrl(s)}"\ningress    = "${s.private ? 'internal' : 'all'}"` : `domain   = "${s.hostname || 'ax.example.com'}"`}
` });
		outputs.push({ name: 'commands.sh', text: `cd terraform/${TERRAFORM[e.id]}\n${e.id === 'opentofu' ? 'tofu' : 'terraform'} init\n${e.id === 'opentofu' ? 'tofu' : 'terraform'} apply -var-file=terraform.tfvars\n` });
		notes.push('Check variables.tf of the module for the other required variables (project, region, SSH key).');
	} else if (e.id === 'digitalocean-droplet') {
		outputs.push({ name: 'user-data.yaml', text: userData(files['cloud-init/user-data.yaml'], s), note: 'Paste as user data when you create the Droplet.' });
	} else if (e.id === 'fly-io') {
		outputs.push({ name: 'commands.sh', text: `fly launch --copy-config --no-deploy\nfly secrets set AX_REPO_URL=${q(repo)} AX_API_KEY=${q(s.apiKey)}${s.write ? ' AX_API_KEY_WRITE=1' : ''}\nfly deploy\n` });
	} else {
		// One-click and console platforms: the values to paste into the provider's form.
		outputs.push({ name: 'settings.txt', text: `Values for ${e.name} (enter them as secrets where the form offers it):
AX_REPO_URL=${repo}
AX_API_KEY=${s.apiKey}
${s.write ? 'AX_API_KEY_WRITE=1\n' : ''}${s.projectId !== 'project' ? `AX_PROJECT_ID=${s.projectId}\n` : ''}Image: ${image}
Agents connect to <the service URL>/projects/${s.projectId || 'project'}/mcp with Authorization: Bearer <AX_API_KEY>.
` });
	}
	outputs.push({ name: 'CONNECT.txt', text: `MCP endpoint: ${needsHostname(e) ? mcpUrl : `<the service URL>/projects/${s.projectId || 'project'}/mcp`}
Header: Authorization: Bearer <AX_API_KEY from the settings>
Image: ${image}
Profile: ${s.profile}; architecture: ${s.arch}; ${persistent ? 'state kept on a volume' : 'state rebuilt at every start'}.
Registry entry: https://getax.wenneker.io/deploy/#${e.id}
` });
	return { outputs, notes };
}

// ---------- ZIP (stored, no compression) ----------

const crcTable = (() => {
	const t = new Uint32Array(256);
	for (let n = 0; n < 256; n++) { let c = n; for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1; t[n] = c >>> 0; }
	return t;
})();
const crc32 = (b: Uint8Array) => { let c = 0xffffffff; for (const x of b) c = crcTable[(c ^ x) & 0xff] ^ (c >>> 8); return (c ^ 0xffffffff) >>> 0; };

/** A ZIP archive of the given files (stored), readable by every unzip tool. */
export function zip(files: { name: string; data: Uint8Array }[]): Uint8Array {
	const enc = new TextEncoder();
	const local: Uint8Array[] = [];
	const central: Uint8Array[] = [];
	let offset = 0;
	for (const f of files) {
		const name = enc.encode(f.name);
		const crc = crc32(f.data);
		const h = new DataView(new ArrayBuffer(30));
		h.setUint32(0, 0x04034b50, true); h.setUint16(4, 20, true); h.setUint16(6, 0x0800, true); h.setUint16(8, 0, true);
		h.setUint32(14, crc, true); h.setUint32(18, f.data.length, true); h.setUint32(22, f.data.length, true); h.setUint16(26, name.length, true);
		local.push(new Uint8Array(h.buffer), name, f.data);
		const c = new DataView(new ArrayBuffer(46));
		c.setUint32(0, 0x02014b50, true); c.setUint16(4, 20, true); c.setUint16(6, 20, true); c.setUint16(8, 0x0800, true);
		c.setUint32(16, crc, true); c.setUint32(20, f.data.length, true); c.setUint32(24, f.data.length, true); c.setUint16(28, name.length, true);
		c.setUint32(38, (f.name.endsWith('.sh') ? 0o100755 : 0o100644) << 16, true); c.setUint32(42, offset, true);
		central.push(new Uint8Array(c.buffer), name);
		offset += 30 + name.length + f.data.length;
	}
	const size = central.reduce((n, b) => n + b.length, 0);
	const end = new DataView(new ArrayBuffer(22));
	end.setUint32(0, 0x06054b50, true); end.setUint16(8, files.length, true); end.setUint16(10, files.length, true);
	end.setUint32(12, size, true); end.setUint32(16, offset, true);
	const parts = [...local, ...central, new Uint8Array(end.buffer)];
	const out = new Uint8Array(parts.reduce((n, b) => n + b.length, 0));
	let at = 0;
	for (const p of parts) { out.set(p, at); at += p.length; }
	return out;
}

/** A random API key: 64 hex characters from the browser's cryptographic generator. */
export function newKey(): string {
	const bytes = new Uint8Array(32);
	crypto.getRandomValues(bytes);
	return [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
}

// ---------- Page ----------

export function mountDeployCentre() {
	const data: Data = JSON.parse(document.getElementById('dc-data')!.textContent!);
	const { registry } = data;
	const byId = new Map<string, Entry>(registry.entries.map((e: Entry) => [e.id, e]));
	const profileName = Object.fromEntries(registry.profiles.map((p: any) => [p.id, p.name]));

	// Filters.
	const cards = [...document.querySelectorAll<HTMLElement>('.dc-card')];
	const search = document.getElementById('dc-search') as HTMLInputElement;
	const category = document.getElementById('dc-category') as HTMLSelectElement;
	const status = document.getElementById('dc-status') as HTMLSelectElement;
	const profile = document.getElementById('dc-profile') as HTMLSelectElement;
	const count = document.getElementById('dc-count')!;
	const empty = document.getElementById('dc-empty')!;
	const filter = () => {
		const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
		let shown = 0;
		for (const card of cards) {
			const ok = words.every((w) => card.dataset.search!.includes(w)) &&
				(!category.value || card.dataset.categories!.split(' ').includes(category.value)) &&
				(!status.value || card.dataset.status === status.value) &&
				(!profile.value || card.dataset.profiles!.split(' ').includes(profile.value));
			card.hidden = !ok;
			if (ok) shown++;
		}
		count.textContent = `${shown} of ${cards.length} platforms`;
		empty.hidden = shown > 0;
	};
	for (const el of [search, category, status, profile]) el.addEventListener('input', filter);

	// Configurator.
	const form = document.getElementById('dc-form') as HTMLFormElement;
	const field = (name: string) => form.elements.namedItem(name) as HTMLInputElement & HTMLSelectElement;
	const platform = document.getElementById('dc-platform') as HTMLSelectElement;
	const notesEl = document.getElementById('dc-notes')!;
	const filesEl = document.getElementById('dc-files')!;
	const deployLink = document.getElementById('dc-deploy') as HTMLAnchorElement;
	const docsLink = document.getElementById('dc-docs') as HTMLAnchorElement;
	field('apiKey').value = newKey();
	let current: { outputs: Output[] } = { outputs: [] };

	const setOptions = (select: HTMLSelectElement, values: string[], label: (v: string) => string) => {
		const keep = select.value;
		select.replaceChildren(...values.map((v) => new Option(label(v), v)));
		if (values.includes(keep)) select.value = keep;
	};
	const show = (key: string, visible: boolean) => {
		for (const el of form.querySelectorAll<HTMLElement>(`[data-when="${key}"]`)) el.hidden = !visible;
	};
	const settings = (): Settings => ({
		entry: byId.get(platform.value), version: field('version').value, profile: field('profile').value, arch: field('arch').value,
		repoUrl: field('repoUrl').value.trim(), hostname: field('hostname').value.trim(), projectId: field('projectId').value.trim() || 'project',
		apiKey: field('apiKey').value, write: field('write').checked, private: field('private').checked,
		cpu: Number(field('cpu').value), memoryGiB: Number(field('memory').value), storageGiB: Number(field('storage').value),
	});
	const render = () => {
		const e = byId.get(platform.value);
		setOptions(field('profile'), e.profiles, (p) => profileName[p]);
		setOptions(field('arch'), e.platforms.architectures, (a) => a);
		const server = e.image !== 'none';
		show('server', server);
		show('hostname', server && needsHostname(e));
		show('private', server && e.networking.private && e.profiles.includes('enterprise'));
		show('resources', server && hasResources(e));
		show('storage', e.storage.persistent);
		show('profiles', e.profiles.length > 1);
		show('arch', true);
		if (!(e.networking.private && e.profiles.includes('enterprise'))) field('private').checked = false;
		const s = settings();
		const { outputs, notes } = build(data, s);
		current = { outputs };
		notesEl.replaceChildren(...notes.map((n) => Object.assign(document.createElement('p'), { textContent: n })));
		filesEl.replaceChildren(...outputs.map((o) => {
			const box = document.createElement('div');
			box.className = 'dc-file';
			const head = document.createElement('div');
			head.className = 'dc-file-head';
			const title = Object.assign(document.createElement('strong'), { textContent: o.name });
			const copy = Object.assign(document.createElement('button'), { type: 'button', className: 'dc-button', textContent: 'Copy' });
			copy.addEventListener('click', () => { void navigator.clipboard?.writeText(o.text).then(() => { copy.textContent = 'Copied'; }); });
			head.append(title, copy);
			const pre = document.createElement('pre');
			pre.append(Object.assign(document.createElement('code'), { textContent: o.text }));
			box.append(head);
			if (o.note) box.append(Object.assign(document.createElement('p'), { textContent: o.note }));
			box.append(pre);
			return box;
		}));
		deployLink.hidden = !e.deploy?.url;
		if (e.deploy?.url) { deployLink.href = e.deploy.url; deployLink.textContent = e.deploy.label; }
		docsLink.href = `#${e.id}`;
	};
	form.addEventListener('input', render);
	form.addEventListener('submit', (ev) => ev.preventDefault());
	document.getElementById('dc-new-key')!.addEventListener('click', () => { field('apiKey').value = newKey(); render(); });
	for (const button of document.querySelectorAll<HTMLButtonElement>('[data-copy]')) {
		const label = button.textContent;
		button.addEventListener('click', () => {
			void navigator.clipboard?.writeText(button.dataset.copy!).then(() => {
				button.textContent = 'Copied';
				setTimeout(() => { button.textContent = label; }, 1500);
			});
		});
	}
	for (const button of document.querySelectorAll<HTMLButtonElement>('[data-configure]')) {
		button.addEventListener('click', () => {
			platform.value = button.dataset.configure!;
			render();
			document.getElementById('configure')!.scrollIntoView({ block: 'start' });
			platform.focus({ preventScroll: true });
		});
	}
	document.getElementById('dc-download')!.addEventListener('click', async () => {
		const e = byId.get(platform.value);
		const enc = new TextEncoder();
		const out: { name: string; data: Uint8Array }[] = [];
		const seen = new Set<string>();
		for (const t of e.templates ?? []) {
			for (const f of data.published[t.path] ?? []) {
				const name = `ax-${e.id}/${f.repo.replace(/^deploy\//, '')}`;
				if (seen.has(name)) continue;
				seen.add(name);
				const res = await fetch(f.site);
				if (!res.ok) throw new Error(`${f.site}: HTTP ${res.status}`);
				out.push({ name, data: new Uint8Array(await res.arrayBuffer()) });
			}
		}
		for (const o of current.outputs) out.push({ name: `ax-${e.id}/${o.name}`, data: enc.encode(o.text) });
		const blob = new Blob([zip(out)], { type: 'application/zip' });
		const a = Object.assign(document.createElement('a'), { href: URL.createObjectURL(blob), download: `ax-${e.id}-${field('version').value}.zip` });
		a.click();
		setTimeout(() => URL.revokeObjectURL(a.href), 10000);
	});
	const fromHash = location.hash.slice(1);
	if (byId.has(fromHash) && byId.get(fromHash).status !== 'unsupported') platform.value = fromHash;
	render();
}
