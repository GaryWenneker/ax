// Provider marks for the Deployment Center, keyed by the registry's `logo` field. Brand
// marks come from simple-icons (CC0) in the brand's own colour; Microsoft and Amazon, which
// simple-icons does not carry, are drawn as their well-known marks. A brand colour too dark
// to read on the near-black cards is shown in the text colour instead.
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
const monograms = { oracle: 'OCI', windows: 'Win', 'cloud-init': 'ci' };

const CARD = [20, 20, 20]; // #141414, the card background
const lin = (c) => { const v = c / 255; return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; };
const lum = ([r, g, b]) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
const rgb = (hex) => [0, 2, 4].map((i) => parseInt(hex.slice(i, i + 2), 16));
/** Contrast ratio of a brand colour against the card background. */
export const contrastOnCard = (hex) => { const a = lum(rgb(hex)); const b = lum(CARD); return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05); };
/** The brand colour, or the text colour when the brand colour is too dark to read (under 3:1). */
export const markColor = (hex) => (contrastOnCard(hex) >= 3 ? `#${hex}` : 'currentColor');

const esc = (s) => String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);

/** SVG markup for a registry logo key; `title` names the provider for assistive technology. */
export function providerLogo(key, title, { color = true } = {}) {
  const label = `<title>${esc(title)}</title>`;
  const open = (viewBox) => `<svg viewBox="${viewBox}" role="img" aria-label="${esc(title)}">${label}`;
  if (key === 'ax') {
    return `${open('0 0 162 100')}<path fill="currentColor" d="M0 100 60 0l60 100H92L60 46.667 28 100ZM68 0h28l60 100h-28Z"/><path fill="${color ? '#88C0D0' : 'currentColor'}" d="M134 0h28l-29 48.333L119 25Z"/></svg>`;
  }
  if (key === 'azure') {
    const [a, b, c, d] = color ? ['#F25022', '#7FBA00', '#00A4EF', '#FFB900'] : Array(4).fill('currentColor');
    return `${open('0 0 24 24')}<path fill="${a}" d="M1 1h10.5v10.5H1z"/><path fill="${b}" d="M12.5 1H23v10.5H12.5z"/><path fill="${c}" d="M1 12.5h10.5V23H1z"/><path fill="${d}" d="M12.5 12.5H23V23H12.5z"/></svg>`;
  }
  if (key === 'aws') {
    const orange = color ? '#FF9900' : 'currentColor';
    return `${open('0 0 48 48')}<circle cx="24" cy="24" r="23" fill="${color ? '#232F3E' : 'none'}" stroke="${color ? '#3B4A5C' : 'currentColor'}"/><text x="24" y="24" text-anchor="middle" font-family="Arial, Helvetica, sans-serif" font-weight="700" font-size="14" fill="${color ? '#FFFFFF' : 'currentColor'}">aws</text><path d="M13 29.5c6.5 4 15.5 4 22 0" fill="none" stroke="${orange}" stroke-width="2.2" stroke-linecap="round"/><path d="M32 27.6l3.6 1.6-1.2 3.6" fill="none" stroke="${orange}" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/></svg>`;
  }
  const icon = brands[key];
  if (icon) return `${open('0 0 24 24')}<path fill="${color ? markColor(icon.hex) : 'currentColor'}" d="${icon.path}"/></svg>`;
  const text = monograms[key];
  if (!text) throw new Error(`provider-logos: no mark for "${key}"`);
  const size = text.length > 2 ? 8 : 10;
  return `${open('0 0 24 24')}<rect x="1" y="1" width="22" height="22" rx="4" fill="none" stroke="currentColor" stroke-width="1.5"/><text x="12" y="12" dy=".35em" text-anchor="middle" font-family="system-ui, sans-serif" font-weight="700" font-size="${size}" fill="currentColor">${esc(text)}</text></svg>`;
}

export const logoKeys = [...Object.keys(brands), ...Object.keys(monograms), 'ax', 'azure', 'aws'];
