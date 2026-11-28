// Provider marks for the Deployment Center, keyed by the registry's `logo` field. Brand
// marks come from simple-icons (CC0, the brands' own shapes); providers that simple-icons
// does not carry (Microsoft, Amazon, Oracle, cloud-init) get a plain monogram rather than a
// redrawn logo. Everything is rendered in the text colour (monochrome design).
import {
  siAnsible, siDigitalocean, siDocker, siFlydotio, siGooglecloud, siHashicorp, siHelm, siHetzner, siK3s,
  siKoyeb, siKubernetes, siLinux, siNomad, siOpentofu, siOvh, siPodman, siPortainer, siProxmox, siPulumi,
  siQnap, siRailway, siRancher, siRedhatopenshift, siRender, siScaleway, siSynology, siTerraform, siTruenas,
  siUbuntu, siUnraid, siVultr,
} from 'simple-icons';

const brands = {
  ansible: siAnsible, digitalocean: siDigitalocean, docker: siDocker, fly: siFlydotio, gcp: siGooglecloud,
  hashicorp: siHashicorp, helm: siHelm, hetzner: siHetzner, k3s: siK3s, koyeb: siKoyeb, kubernetes: siKubernetes,
  linux: siLinux, nomad: siNomad, opentofu: siOpentofu, ovh: siOvh, podman: siPodman, portainer: siPortainer,
  proxmox: siProxmox, pulumi: siPulumi, qnap: siQnap, railway: siRailway, rancher: siRancher, openshift: siRedhatopenshift,
  render: siRender, scaleway: siScaleway, synology: siSynology, terraform: siTerraform, truenas: siTruenas,
  ubuntu: siUbuntu, unraid: siUnraid, vultr: siVultr, microk8s: siUbuntu,
};
const monograms = { azure: 'Az', aws: 'aws', oracle: 'OCI', windows: 'Win', 'cloud-init': 'ci' };

/** SVG markup for a registry logo key; `title` is the provider name for assistive technology. */
export function providerLogo(key, title) {
  const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
  const label = `<title>${esc(title)}</title>`;
  if (key === 'ax') {
    return `<svg viewBox="0 0 162 100" role="img" aria-label="${esc(title)}">${label}<path fill="currentColor" d="M0 100 60 0l60 100H92L60 46.667 28 100ZM68 0h28l60 100h-28Z"/><path fill="currentColor" opacity=".7" d="M134 0h28l-29 48.333L119 25Z"/></svg>`;
  }
  const icon = brands[key];
  if (icon) return `<svg viewBox="0 0 24 24" role="img" aria-label="${esc(title)}">${label}<path fill="currentColor" d="${icon.path}"/></svg>`;
  const text = monograms[key];
  if (!text) throw new Error(`provider-logos: no mark for "${key}"`);
  const size = text.length > 2 ? 8 : 10;
  return `<svg viewBox="0 0 24 24" role="img" aria-label="${esc(title)}">${label}<rect x="1" y="1" width="22" height="22" rx="4" fill="none" stroke="currentColor" stroke-width="1.5"/><text x="12" y="12" dy=".35em" text-anchor="middle" font-family="system-ui, sans-serif" font-weight="700" font-size="${size}" fill="currentColor">${esc(text)}</text></svg>`;
}

export const logoKeys = [...Object.keys(brands), ...Object.keys(monograms), 'ax'];
