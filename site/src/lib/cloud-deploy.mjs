// One-click cloud deployments, read from the deployment registry (deploy/registry/registry.json),
// the only list of deployment options. The homepage shows the server entries marked
// `featured`; the deployment centre (/deploy/) shows every entry. Checked by
// tests/azure-deploy.test.ts and tests/deploy-centre.test.ts.
import registry from '../../../deploy/registry/registry.json' with { type: 'json' };

const kindOf = (entry) => (entry.image === 'ubuntu' ? 'index once' : 'MCP server');
// The ids the docs and the homepage used before the registry existed.
const legacyId = { 'azure-container-apps': 'azure-server', 'azure-container-apps-job': 'azure-job' };

export const cloudDeploys = registry.entries
	.filter((e) => e.deploy?.kind === 'one-click' && e.homeLabel)
	.map((e) => ({
		id: legacyId[e.id] ?? e.id,
		registryId: e.id,
		label: e.homeLabel,
		kind: kindOf(e),
		url: e.deploy.url,
		provider: e.logo,
		featured: e.featured === true,
	}));
