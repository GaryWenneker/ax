// Deployment centre (/deploy/): everything the page shows comes from deploy/registry/registry.json.
// Browser-safe: used at build time by src/pages/deploy/index.astro and in the browser by its
// configurator (deploy-registry.mjs loads the file at build time). Checked by tests/deploy-center.test.ts. No secrets leave the browser: the configurator only
// assembles text from what the visitor types.

export const STATUS_ORDER = ['verified', 'validated', 'experimental', 'unsupported'];
export const STATUS_LABEL = { verified: 'Verified', validated: 'Validated', experimental: 'Experimental', unsupported: 'Unsupported' };
export const COMPLEXITY_LABEL = { low: 'Low', medium: 'Medium', high: 'High' };
export const HTTPS_LABEL = {
	platform: 'HTTPS by the platform',
	caddy: 'HTTPS by Caddy (Let’s Encrypt)',
	ingress: 'HTTPS by your ingress',
	'user-proxy': 'HTTPS by your reverse proxy',
	none: 'Loopback only, no TLS',
};
export const REPO = 'https://github.com/GaryWenneker/ax';
const KEY_PLACEHOLDER = '"$(openssl rand -hex 32)"';

/** Deploy URL for an entry; Koyeb's lives in cloud-deploy.mjs (shared with the homepage). */
export function deployUrl(platform, cloudDeploys = []) {
	if (platform.deploy.url) return platform.deploy.url;
	if (platform.deploy.urlFrom) {
		const id = platform.deploy.urlFrom.split('#')[1];
		return cloudDeploys.find((d) => d.id === id)?.url;
	}
	return undefined;
}

export const packageUrl = (platform, version, base = '') =>
	platform.templates.length ? `${base}/deploy/packages/ax-${platform.id}-${version}.zip` : undefined;

export const sourceUrl = (platform) => {
	const first = platform.templates[0];
	return first ? `${REPO}/tree/main/${first}` : `${REPO}/tree/main/deploy`;
};

/** Best (most proven) status among a provider's methods, for the card badge. */
export const bestStatus = (platforms) =>
	STATUS_ORDER.find((s) => platforms.some((p) => p.status === s)) ?? 'experimental';

// The providers most people look for first (the owner's mockup); the rest follow registry order.
const PRIORITY = ['azure', 'aws', 'googlecloud', 'docker', 'kubernetes', 'helm', 'podman', 'digitalocean', 'hetzner'];
const rank = (provider) => (PRIORITY.includes(provider) ? PRIORITY.indexOf(provider) : PRIORITY.length);

/** Short labels for the filter pills; the full category name is the accessible name. */
export const CATEGORY_SHORT = { local: 'Local', containers: 'Containers', cloud: 'Cloud', kubernetes: 'Kubernetes', vm: 'VMs', enterprise: 'Enterprise', nas: 'NAS', iac: 'IaC' };

/** Providers in display order, each with its methods. */
export function groupByProvider(platforms) {
	const groups = new Map();
	for (const p of platforms) {
		if (!groups.has(p.provider)) groups.set(p.provider, { provider: p.provider, name: p.providerName, logo: p.logo, platforms: [] });
		groups.get(p.provider).platforms.push(p);
	}
	return [...groups.values()].sort((x, y) => rank(x.provider) - rank(y.provider)).map((g) => ({
		...g,
		categories: [...new Set(g.platforms.flatMap((p) => p.categories))],
		status: bestStatus(g.platforms),
	}));
}

/** Short service line under a provider name: "Container Apps · AKS · VM". */
const SHORT = {
	'azure-container-apps': 'Container Apps', 'azure-container-instances': 'ACI', 'azure-aks': 'AKS', 'azure-app-service': 'App Service', 'azure-vm': 'VM',
	'aws-fargate': 'Fargate', 'aws-ecs': 'ECS', 'aws-ec2': 'EC2', 'aws-eks': 'EKS',
	'gcp-cloud-run': 'Cloud Run', 'gcp-compute-engine': 'Compute Engine', 'gcp-gke': 'GKE',
	docker: 'Run', 'docker-compose': 'Compose', 'standalone-node': 'Standalone node',
	podman: 'Run', 'podman-compose': 'Compose', 'podman-quadlet': 'Quadlet',
	kubernetes: 'Manifests', kustomize: 'Kustomize', 'linux-bare-metal': 'systemd service', 'linux-vm': 'cloud-init',
	digitalocean: 'App Platform', 'proxmox-vm': 'VM',
	hetzner: 'Cloud server', oracle: 'Compute · Ampere', scaleway: 'Instances', ovhcloud: 'Public Cloud', vultr: 'Cloud Compute',
	railway: 'Image service', render: 'Blueprint', koyeb: 'Deploy URL', fly: 'Machines', rancher: 'Helm chart', openshift: 'Kustomize · Route',
	k3s: 'Manifests', microk8s: 'Helm', nomad: 'Service job', terraform: 'Modules', opentofu: 'Modules', pulumi: 'TypeScript',
	ansible: 'Playbook', 'cloud-init': '#cloud-config', unraid: 'Docker template', synology: 'Container Manager', qnap: 'Container Station',
	truenas: 'Apps (YAML)', portainer: 'Stack', helm: 'Chart',
};
export const shortName = (p) => SHORT[p.id] ?? (p.name.startsWith(`${p.providerName} `) ? p.name.slice(p.providerName.length + 1) : p.name).replace(/ \(.*\)$/, '');
export function serviceLine(group) {
	return group.platforms.filter((p) => p.status !== 'unsupported').map(shortName).join(' · ');
}

/** The one action a provider card shows: a native one-click button when there is one. */
export function primaryAction(group, cloudDeploys = []) {
	const button = group.platforms.find((p) => ['azure', 'render', 'koyeb'].includes(p.deploy.type) && deployUrl(p, cloudDeploys));
	if (button) return { label: button.deploy.label, href: deployUrl(button, cloudDeploys), external: true, platform: button.id };
	const usable = group.platforms.find((p) => p.status !== 'unsupported');
	return { label: usable ? 'Configure' : 'Details', platform: (usable ?? group.platforms[0]).id };
}

export const minResources = (p) => `${p.resources.minCpu} vCPU · ${p.resources.minMemoryGiB} GiB`;
export const storageLabel = (p) =>
	({ yes: 'Persistent', optional: 'Optional volume', no: 'Ephemeral (rebuilt on start)' })[p.storage.persistent];

/** Lowercase text the search box matches against. */
export const searchText = (group) =>
	[group.name, ...group.platforms.flatMap((p) => [p.name, p.description, p.id, ...p.categories])].join(' ').toLowerCase();

// ---------------- Configurator ----------------

/** Which configurator fields make sense for an entry (spec UD-13: only valid settings). */
export function fieldsFor(platform) {
	const g = platform.generator;
	const server = platform.runtime === 'server-image';
	const resources = ['helm', 'kubernetes', 'openshift', 'nomad', 'fly', 'azure-container-apps', 'aws-fargate', 'gcp-cloud-run'].includes(g);
	return {
		publicUrl: server && g !== 'docker-run',
		repo: server,
		ref: server,
		writes: server,
		generateKey: server && !['cloud-init', 'systemd', 'aws-ec2', 'terraform', 'ansible', 'render', 'koyeb'].includes(g) && platform.id !== 'azure-vm',
		architecture: platform.architectures.length > 1,
		resources,
		storage: g === 'helm',
		network: platform.networking.privateNetworking && ['helm', 'kubernetes', 'azure-container-apps', 'aws-fargate', 'gcp-cloud-run'].includes(g),
		replica: platform.runtime === 'standalone',
		admin: false,
		autoUpdates: false,
	};
}

const sh = (v) => (/^[A-Za-z0-9_./:@%+=,-]*$/.test(v) ? v : `'${String(v).replaceAll("'", "'\\''")}'`);
const host = (url) => url.replace(/^https:\/\//, '').replace(/\/.*$/, '');

/** Normalised options with defaults. */
export function normalise(o = {}) {
	return {
		profile: o.profile ?? 'standard',
		publicUrl: (o.publicUrl || 'https://ax.example.com').replace(/\/+$/, ''),
		repo: o.repo || 'https://github.com/OWNER/REPO',
		ref: o.ref ?? '',
		writes: Boolean(o.writes),
		key: o.key || '',
		arch: o.arch ?? 'amd64',
		cpu: Number(o.cpu) || 1,
		memory: Number(o.memory) || 2,
		persist: Boolean(o.persist),
		privateNet: Boolean(o.privateNet),
		primaryUrl: o.primaryUrl || 'https://primary.example.com',
		role: o.role ?? 'primary',
		version: o.version,
	};
}

/**
 * Generated configuration for an entry: { files: [{ name, content? , template?, replace? }], commands, notes }.
 * `template` files are fetched from /deploy/templates/<path> and get `replace` applied.
 */
export function generate(platform, options = {}) {
	const o = normalise(options);
	const image = platform.image;
	const keyArg = o.key ? sh(o.key) : KEY_PLACEHOLDER;
	const env = [`AX_PUBLIC_URL=${o.publicUrl}`, `AX_REPO_URL=${o.repo}`, `AX_API_KEY=${o.key}`]
		.concat(o.ref ? [`AX_REPO_REF=${o.ref}`] : [])
		.concat(o.writes ? ['AX_API_KEY_WRITE=1'] : []);
	const envFile = { name: 'ax.env', content: `${env.join('\n')}\n` };
	const notes = [];
	if (!o.key && fieldsFor(platform).generateKey) notes.push('Generate the key yourself (openssl rand -hex 32) or tick “Generate a key in this browser”. Nothing is sent anywhere.');
	const t = (path, replace) => ({ name: path.split('/').pop(), template: path, replace });
	const gen = {
		'docker-run': () => ({
			files: [],
			commands: [`${platform.provider === 'podman' ? 'podman' : 'docker'} run -d --name ax-mcp --restart unless-stopped -p 127.0.0.1:8080:8080 -e AX_PUBLIC_URL=https://localhost -e AX_REPO_URL=${sh(o.repo)}${o.ref ? ` -e AX_REPO_REF=${sh(o.ref)}` : ''} -e AX_API_KEY=${keyArg} ${image}`],
		}),
		compose: () => {
			const files = [t('site/public/deploy/containers/compose.yaml'), t('site/public/deploy/containers/Caddyfile'), envFile];
			if (o.profile === 'minimal') {
				files[0].replace = { '"80:80"': '"127.0.0.1:80:80"', '"443:443"': '"127.0.0.1:443:443"', '"443:443/udp"': '"127.0.0.1:443:443/udp"' };
				files[2] = { name: 'ax.env', content: envFile.content.replace(/^AX_PUBLIC_URL=.*$/m, 'AX_PUBLIC_URL=https://localhost') };
			}
			return { files, commands: [platform.provider === 'podman' ? 'podman compose up -d' : 'docker compose up -d'] };
		},
		quadlet: () => ({
			files: [t('site/public/deploy/containers/ax-mcp.container'), t('site/public/deploy/containers/ax-mcp.network'), t('site/public/deploy/containers/ax-caddy.container'), t('site/public/deploy/containers/Caddyfile'), envFile],
			commands: ['mkdir -p ~/.config/containers/systemd ~/.config/ax-mcp', 'cp ax-mcp.container ax-mcp.network ax-caddy.container ~/.config/containers/systemd/', 'cp ax.env Caddyfile ~/.config/ax-mcp/', 'systemctl --user daemon-reload && systemctl --user start ax-caddy'],
		}),
		systemd: () => ({
			files: [t('deploy/linux/Caddyfile', { 'ax.example.com': host(o.publicUrl) })],
			commands: [`sudo sh install-server.sh --public-url ${sh(o.publicUrl)} --repo ${sh(o.repo)}${o.ref ? ` --ref ${sh(o.ref)}` : ''}`, 'sudo apt-get install -y caddy && sudo cp Caddyfile /etc/caddy/Caddyfile && sudo systemctl reload caddy'],
		}),
		'cloud-init': () => ({
			files: [t('deploy/cloud-init/ax-mcp.yaml', { __AX_PUBLIC_URL__: o.publicUrl, __AX_REPO_URL__: o.repo, __AX_REPO_REF__: o.ref })],
			commands: platform.install.map((s) => s.command),
		}),
		helm: () => {
			const values = [
				'ax:',
				`  publicUrl: ${o.publicUrl}`,
				'  existingSecret: ax-mcp',
				`  allowWrites: ${o.writes}`,
				...(o.ref ? [`  repoRef: ${o.ref}`] : []),
				'image:',
				`  tag: "${options.version ?? ''}-server"`.replace('"-server"', '""'),
				'ingress:',
				`  enabled: ${!o.privateNet}`,
				...(!o.privateNet ? [`  host: ${host(o.publicUrl)}`] : []),
				'persistence:',
				`  enabled: ${o.persist}`,
				'resources:',
				'  requests:',
				`    cpu: ${Math.max(0.25, o.cpu / 4)}`,
				`    memory: ${Math.max(512, o.memory * 256)}Mi`,
				'  limits:',
				`    memory: ${o.memory}Gi`,
				...(platform.id === 'openshift' ? ['fixedUid: false'] : []),
			];
			const helm = platform.id === 'microk8s' ? 'microk8s helm3' : 'helm';
			return {
				files: [{ name: 'values.yaml', content: `${values.join('\n')}\n` }],
				commands: [
					`kubectl create namespace ax`,
					`kubectl -n ax create secret generic ax-mcp --from-literal=AX_REPO_URL=${sh(o.repo)} --from-literal=AX_API_KEY=${keyArg}`,
					`${helm} install ax-mcp ./ax-mcp -n ax -f values.yaml`,
				],
			};
		},
		kubernetes: () => k8s('ingress'),
		openshift: () => k8s('openshift'),
		nomad: () => ({
			files: [t('deploy/nomad/ax-mcp.nomad.hcl')],
			commands: [`nomad var put nomad/jobs/ax-mcp AX_REPO_URL=${sh(o.repo)} AX_API_KEY=${keyArg}`, `nomad job run -var public_url=${sh(o.publicUrl)} ax-mcp.nomad.hcl`],
		}),
		fly: () => {
			const app = host(o.publicUrl).endsWith('.fly.dev') ? host(o.publicUrl).replace('.fly.dev', '') : 'ax-mcp-REPLACE';
			return {
				files: [t('deploy/fly/fly.toml', { APP_NAME: app, 'memory = "2gb"': `memory = "${o.memory}gb"` })],
				commands: [`fly apps create ${app}`, `fly secrets set --app ${app} AX_REPO_URL=${sh(o.repo)} AX_API_KEY=${keyArg}`, 'fly deploy --config fly.toml --ha=false'],
			};
		},
		'digitalocean-app': () => ({
			files: [t('deploy/digitalocean/app.yaml', { 'https://github.com/OWNER/REPO': o.repo, CHANGE_ME: o.key || 'CHANGE_ME' })],
			commands: ['doctl apps create --spec app.yaml'],
		}),
		'azure-container-apps': () => ({
			files: [],
			commands: [`az deployment group create -g my-rg -f main.bicep -p repoUrl=${sh(o.repo)} apiKey=${keyArg} cpu=${['0.5', '1.0', '2.0'].includes(o.cpu.toFixed(1)) ? o.cpu.toFixed(1) : '1.0'}${o.ref ? ` repoRef=${sh(o.ref)}` : ''}${o.writes ? ' allowWrites=true' : ''}${o.privateNet ? ' internalOnly=true infrastructureSubnetId=<subnet-resource-id>' : ''}`],
		}),
		'azure-cli': () => {
			const extra = {
				'azure-container-instances': ` apiKey=${keyArg} dnsLabel=${host(o.publicUrl).split('.')[0]}`,
				'azure-app-service': ` apiKey=${keyArg} appName=${host(o.publicUrl).split('.')[0]}`,
				'azure-vm': ` dnsLabel=${host(o.publicUrl).split('.')[0]} sshPublicKey="$(cat ~/.ssh/id_ed25519.pub)" sshSourceCidr=<your-ip>/32${o.arch === 'arm64' ? ' architecture=arm64 vmSize=Standard_B2ps_v2' : ''}`,
			}[platform.id] ?? '';
			return { files: [], commands: ['az group create -n my-rg -l westeurope', `az deployment group create -g my-rg -f main.bicep -p repoUrl=${sh(o.repo)}${extra}${o.ref ? ` repoRef=${sh(o.ref)}` : ''}`] };
		},
		'aws-fargate': () => ({
			files: [],
			commands: [
				`aws secretsmanager create-secret --name ax-mcp/repo-url --secret-string ${sh(o.repo)}`,
				`aws secretsmanager create-secret --name ax-mcp/api-key --secret-string ${keyArg}`,
				`aws cloudformation deploy --stack-name ax-mcp --template-file ax-mcp-fargate.yaml --capabilities CAPABILITY_IAM --parameter-overrides PublicUrl=${o.publicUrl} CertificateArn=<acm-arn> RepoUrlSecretArn=<repo-url-secret-arn> ApiKeySecretArn=<api-key-secret-arn> VpcId=<vpc-id> SubnetIds=<subnet-a>,<subnet-b> CpuArchitecture=${o.arch === 'arm64' ? 'ARM64' : 'X86_64'}${o.privateNet ? ' Scheme=internal' : ''}${o.ref ? ` RepoRef=${sh(o.ref)}` : ''}`,
			],
		}),
		'aws-ec2': () => ({
			files: [],
			commands: [`aws cloudformation deploy --stack-name ax-mcp --template-file ax-mcp-ec2.yaml --capabilities CAPABILITY_IAM --parameter-overrides PublicUrl=${o.publicUrl} RepoUrl=${sh(o.repo)} VpcId=<vpc-id> SubnetId=<public-subnet-id>${o.arch === 'arm64' ? ' InstanceType=t4g.medium ImageId=/aws/service/canonical/ubuntu/server/24.04/stable/current/arm64/hvm/ebs-gp3/ami-id' : ''}`],
		}),
		'gcp-cloud-run': () => ({
			files: [{ name: 'terraform.tfvars', content: `project_id   = "my-project"\nrepo_url     = "${o.repo}"\nrepo_ref     = "${o.ref}"\nallow_writes = ${o.writes}\npublic       = ${!o.privateNet}\n` }],
			commands: [`tofu init && tofu apply -var api_key=${keyArg}`],
		}),
		terraform: () => ({
			files: [{ name: 'terraform.tfvars', content: `public_url = "${o.publicUrl}"\nrepo_url   = "${o.repo}"\nrepo_ref   = "${o.ref}"\n` }],
			commands: [`cd terraform/hetzner && ${platform.id === 'opentofu' ? 'tofu' : 'terraform'} init && ${platform.id === 'opentofu' ? 'tofu' : 'terraform'} apply -var-file=../../terraform.tfvars`],
		}),
		pulumi: () => ({
			files: [],
			commands: ['cd pulumi && npm install', `pulumi config set publicUrl ${o.publicUrl}`, `pulumi config set --secret repoUrl ${sh(o.repo)}`, `pulumi config set ingressHost ${host(o.publicUrl)}`, 'pulumi up'],
		}),
		ansible: () => ({
			files: [],
			commands: [`ansible-playbook -i inventory ansible/ax-mcp.yml -e ax_public_url=${o.publicUrl} -e ax_repo_url=${sh(o.repo)}${o.ref ? ` -e ax_repo_ref=${sh(o.ref)}` : ''}`],
		}),
		unraid: () => ({ files: [t('deploy/nas/unraid/ax-mcp.xml')], commands: platform.install.map((s) => s.command) }),
		'standalone-compose': () => {
			const init = o.role === 'replica'
				? `ax server init --config replica.json --role replica --cluster my-cluster --project project --path ./replica-project --primary ${o.primaryUrl}`
				: 'ax server init --config primary.json --role primary --cluster my-cluster --project project --path ./primary-project';
			return {
				files: [t('deploy/standalone/compose.yaml')],
				commands: [init, 'export AX_SERVER_KNOWLEDGE_TOKEN="$(openssl rand -hex 16)"   # same value on primary and replicas', 'docker compose -f deploy/standalone/compose.yaml up -d --build'],
				notes: o.role === 'replica' ? ['Replicas poll the primary over HTTPS every 60 s. UDP push stays off outside a trusted LAN.'] : [],
			};
		},
		'env-only': () => ({ files: [envFile], commands: platform.install.map((s) => s.command) }),
		none: () => ({ files: [], commands: [], notes: platform.limitations }),
	};
	function k8s(overlay) {
		const cm = `apiVersion: v1\nkind: ConfigMap\nmetadata:\n  name: ax-mcp-config\ndata:\n  AX_PUBLIC_URL: ${o.publicUrl}\n  AX_REPO_REF: "${o.ref}"\n  AX_API_KEY_WRITE: "${o.writes ? 1 : 0}"\n  AX_PROJECT_ID: project\n`;
		const ov = o.privateNet && overlay !== 'openshift' ? 'private' : overlay;
		const cli = overlay === 'openshift' ? 'oc' : platform.id === 'k3s' ? 'sudo k3s kubectl' : 'kubectl';
		return {
			files: [{ name: 'configmap.yaml', content: cm }],
			commands: [
				`${cli} create namespace ax`,
				`${cli} -n ax create secret generic ax-mcp --from-literal=AX_REPO_URL=${sh(o.repo)} --from-literal=AX_API_KEY=${keyArg}`,
				'cp configmap.yaml kubernetes/base/configmap.yaml',
				...(ov === 'ingress' ? [`sed -i 's/ax.example.com/${host(o.publicUrl)}/g' kubernetes/overlays/ingress/ingress.yaml`] : []),
				...(ov === 'openshift' ? [`sed -i 's/ax.apps.example.com/${host(o.publicUrl)}/' kubernetes/overlays/openshift/route.yaml`] : []),
				`${cli} -n ax apply -k kubernetes/overlays/${ov}`,
			],
		};
	}
	const out = (gen[platform.generator] ?? gen.none)();
	return { files: out.files, commands: out.commands, notes: [...notes, ...(out.notes ?? [])] };
}

/** Applies a template file's replacements. */
export function applyReplace(text, replace = {}) {
	return Object.entries(replace).reduce((acc, [from, to]) => acc.split(from).join(to), text);
}
