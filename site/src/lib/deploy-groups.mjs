// Groups the registry entries into the provider cards of the Deployment Center (/deploy/).
// The registry stays the only list: this file only decides which entries share a card, in
// which order the cards appear and what a card's one action is. Every entry is on exactly
// one card (tests/deploy-centre.test.ts).

/** Entries that share a card with a broader platform. */
const groupOfId = {
  helm: 'kubernetes', kustomize: 'kubernetes', k3s: 'kubernetes', microk8s: 'kubernetes', rancher: 'kubernetes',
  'docker-compose': 'docker', 'native-linux-macos': 'native', 'native-windows': 'native',
  'linux-server': 'linux', 'linux-vm': 'linux', 'cloud-init': 'linux',
  terraform: 'terraform', opentofu: 'terraform', 'podman-compose': 'podman', 'podman-quadlet': 'podman',
};
const groupOfProvider = {
  'Microsoft Azure': 'azure', 'Amazon Web Services': 'aws', 'Google Cloud': 'gcp', DigitalOcean: 'digitalocean',
};

/** Card order and names. A group not listed here is placed after these, in registry order. */
const CARDS = [
  ['azure', 'Microsoft Azure', 'azure'], ['aws', 'Amazon Web Services', 'aws'], ['gcp', 'Google Cloud', 'gcp'],
  ['docker', 'Docker', 'docker'], ['kubernetes', 'Kubernetes', 'kubernetes'], ['podman', 'Podman', 'podman'],
  ['linux', 'Linux servers', 'linux'], ['native', 'Native install', 'ax'], ['hetzner-cloud', 'Hetzner Cloud', 'hetzner'],
  ['digitalocean', 'DigitalOcean', 'digitalocean'], ['openshift', 'Red Hat OpenShift', 'openshift'],
  ['oracle-cloud', 'Oracle Cloud', 'oracle'], ['scaleway', 'Scaleway', 'scaleway'], ['ovhcloud', 'OVHcloud', 'ovh'],
  ['vultr', 'Vultr', 'vultr'], ['render', 'Render', 'render'], ['koyeb', 'Koyeb', 'koyeb'], ['railway', 'Railway', 'railway'],
  ['fly-io', 'Fly.io', 'fly'], ['proxmox', 'Proxmox VE', 'proxmox'], ['synology', 'Synology', 'synology'],
  ['qnap', 'QNAP', 'qnap'], ['truenas', 'TrueNAS', 'truenas'], ['unraid', 'Unraid', 'unraid'],
  ['portainer', 'Portainer', 'portainer'], ['nomad', 'Nomad', 'nomad'], ['terraform', 'Terraform / OpenTofu', 'terraform'],
  ['pulumi', 'Pulumi', 'pulumi'], ['ansible', 'Ansible', 'ansible'],
];

/** Short service names on a card ("Container Apps · AKS · VM"). */
const shortName = {
  'azure-container-apps': 'Container Apps', 'azure-container-apps-job': 'Index job', 'azure-container-instances': 'Container Instances',
  'azure-app-service': 'App Service', 'azure-kubernetes-service': 'AKS', 'azure-vm': 'VM',
  'aws-ecs-fargate': 'Fargate', 'aws-ecs': 'ECS', 'aws-ec2': 'EC2', 'aws-eks': 'EKS', 'aws-app-runner': 'App Runner',
  'gcp-cloud-run': 'Cloud Run', 'gcp-compute-engine': 'Compute Engine', 'gcp-gke': 'GKE',
  docker: 'Local', 'docker-compose': 'Compose', kubernetes: 'Manifests', helm: 'Helm', kustomize: 'Kustomize',
  k3s: 'K3s', microk8s: 'MicroK8s', rancher: 'Rancher', podman: 'Podman', 'podman-compose': 'Compose',
  'podman-quadlet': 'Quadlet', 'linux-server': 'Bare metal', 'linux-vm': 'VM', 'cloud-init': 'cloud-init',
  'native-linux-macos': 'Linux · WSL2', 'native-windows': 'Windows', terraform: 'Terraform', opentofu: 'OpenTofu',
  'digitalocean-app-platform': 'App Platform', 'digitalocean-droplet': 'Droplet',
};

/** The (at most three) services a card names first; the rest are in the options list. */
const highlights = {
  azure: ['azure-container-apps', 'azure-kubernetes-service', 'azure-vm'],
  aws: ['aws-ecs', 'aws-ecs-fargate', 'aws-ec2'],
  gcp: ['gcp-cloud-run', 'gcp-gke'],
  docker: ['docker', 'docker-compose'],
  kubernetes: ['helm', 'kubernetes', 'k3s'],
};

const STATUS = ['verified', 'validated', 'experimental', 'unsupported'];
const best = (entries) => STATUS.find((s) => entries.some((e) => e.status === s)) ?? 'unsupported';

/** The card key of a registry entry. */
export const groupKey = (e) => groupOfId[e.id] ?? groupOfProvider[e.provider] ?? e.id;

/** Filter pills: which cards each one shows. */
export const PILLS = [
  ['all', 'All platforms'], ['cloud', 'Cloud'], ['containers', 'Containers'], ['enterprise', 'Enterprise'], ['self-hosted', 'Self-hosted'],
];

/** The provider cards, in order, each with its entries, services, tags and one action. */
export function providerCards(registry) {
  const byGroup = new Map();
  for (const e of registry.entries) {
    const key = groupKey(e);
    if (!byGroup.has(key)) byGroup.set(key, []);
    byGroup.get(key).push(e);
  }
  const known = new Map(CARDS.map(([key, name, logo]) => [key, { name, logo }]));
  const keys = [...CARDS.map(([k]) => k).filter((k) => byGroup.has(k)), ...[...byGroup.keys()].filter((k) => !known.has(k))];
  return keys.map((key) => {
    const entries = byGroup.get(key);
    const first = entries[0];
    const meta = known.get(key) ?? { name: first.name, logo: first.logo };
    const usable = entries.filter((e) => e.status !== 'unsupported');
    const cats = new Set(entries.flatMap((e) => [e.category, ...(e.also ?? [])]));
    const tags = [];
    if (cats.has('cloud')) tags.push('cloud'); else tags.push('self-hosted');
    if (cats.has('containers') || cats.has('kubernetes')) tags.push('containers');
    if (cats.has('enterprise')) tags.push('enterprise');
    // One action per card: the featured or first one-click deploy, else configure the first usable entry.
    const oneClick = usable.find((e) => e.featured && e.deploy?.kind === 'one-click') ?? usable.find((e) => e.deploy?.kind === 'one-click');
    const action = oneClick
      ? { kind: 'link', label: oneClick.deploy.label, url: oneClick.deploy.url, entry: oneClick.id }
      : { kind: 'configure', label: usable.some((e) => e.image !== 'none') ? 'Configure deployment' : 'Get install command', entry: usable[0]?.id ?? first.id };
    return {
      key, name: meta.name, logo: meta.logo, entries, tags, status: best(usable.length ? usable : entries),
      services: (highlights[key] ?? entries.map((e) => e.id)).slice(0, 3).map((id) => shortName[id] ?? entries.find((e) => e.id === id)?.name ?? id),
      action,
    };
  });
}
