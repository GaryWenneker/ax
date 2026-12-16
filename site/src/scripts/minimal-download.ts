import {
  detectInstallOS, INSTALL_SLIM, INSTALL_SLIM_WINDOWS, packageFor, packages, type InstallOS,
} from '../lib/install-command.ts';

export type Arch = 'arm64' | 'x64';
const release = 'https://github.com/GaryWenneker/ax/releases/latest/download/';
/** Release archives of a product per platform. WSL2 runs the Linux archive. */
const archives = (prefix: string): Record<InstallOS, Record<Arch, string>> => ({
  macos: { arm64: `${prefix}-darwin-arm64.tar.gz`, x64: `${prefix}-darwin-x64.tar.gz` },
  linux: { arm64: `${prefix}-linux-arm64.tar.gz`, x64: `${prefix}-linux-x64.tar.gz` },
  wsl2: { arm64: `${prefix}-linux-arm64.tar.gz`, x64: `${prefix}-linux-x64.tar.gz` },
  windows: { arm64: `${prefix}-win32-arm64.zip`, x64: `${prefix}-win32-x64.zip` },
});
/** The homepage offers the headless ax archives. ax-admin archives stay on the release page. */
export const releaseAssets: Record<Product, Record<InstallOS, Record<Arch, string>>> = {
  slim: archives('ax-slim'),
};
export const getReleaseAsset = (os: InstallOS, arch: Arch, product: Product = 'slim') => release + releaseAssets[product][os][arch];
export const getDefaultArch = (os: InstallOS): Arch => os === 'macos' ? 'arm64' : 'x64';

const osLabel: Record<InstallOS, string> = { macos: 'macOS', linux: 'Linux', windows: 'Windows', wsl2: 'WSL2' };

/**
 * `slim` is ax, the headless build, and the only product the homepage installs.
 * `ax admin` downloads and serves the visual interface, so the site offers no separate admin download.
 * The full ax is not distributed.
 */
export type Product = 'slim';
/** What the installer offers first: ax, the headless build. */
export const defaultProduct: Product = 'slim';
/** What the homepage installer offers, in menu order; platforms are in menu order too. */
export const installProducts: Record<Product, { label: string; platforms: InstallOS[]; guide: string; help: string }> = {
  slim: {
    label: 'Headless ax',
    platforms: ['macos', 'linux', 'windows', 'wsl2'],
    guide: '/getting-started/installation/',
    help: 'Choose a platform to see the Homebrew or Chocolatey command.',
  },
};
const commands: Record<Product, Partial<Record<InstallOS, string>>> = {
  slim: { macos: INSTALL_SLIM, linux: INSTALL_SLIM, wsl2: INSTALL_SLIM, windows: INSTALL_SLIM_WINDOWS },
};
/** The install command for a product on a platform it supports. */
export const installerCommand = (os: InstallOS, product: Product = defaultProduct): string =>
  commands[product][os] ?? commands[product][installProducts[product].platforms[0]]!;
/** Keeps the platform when the product supports it; otherwise the nearest one it does. */
export function platformFor(product: Product, os: InstallOS | null): InstallOS | null {
  const supported = installProducts[product].platforms;
  if (os && supported.includes(os)) return os;
  if (os === 'wsl2' && supported.includes('linux')) return 'linux';
  if (os === null) return product === defaultProduct ? null : supported.includes('linux') ? 'linux' : supported[0];
  return supported[0];
}
const productTitle = (product: Product, os: InstallOS): string =>
  product === defaultProduct ? `Copy ${osLabel[os]} install command`
  : `Copy ${installProducts[product].label} ${osLabel[os]} install command`;
export const installerShell = (os: InstallOS): string => os === 'windows' ? 'PowerShell' : os === 'wsl2' ? 'your WSL2 Linux terminal' : os === 'macos' ? 'Terminal' : 'your Linux shell';

export function mountMinimalDownload(): void {
  const root = document.querySelector<HTMLElement>('[data-ax-downloader]');
  if (!root || root.dataset.ready === 'true') return;
  const main = root.querySelector<HTMLButtonElement>('[data-ax-download]');
  const title = root.querySelector<HTMLElement>('[data-ax-download-label]');
  const icon = root.querySelector<HTMLElement>('[data-ax-main-icon]');
  const summary = root.querySelector<HTMLElement>('[data-ax-platform-label]');
  const help = root.querySelector<HTMLElement>('[data-ax-platform-help]');
  const install = root.querySelector<HTMLElement>('[data-ax-install-panel]');
  const code = root.querySelector<HTMLElement>('[data-ax-install-code]');
  const instruction = root.querySelector<HTMLElement>('[data-ax-install-instruction]');
  const copy = root.querySelector<HTMLButtonElement>('[data-ax-install-copy]');
  const status = root.querySelector<HTMLElement>('[data-ax-install-status]');
  const guide = root.querySelector<HTMLAnchorElement>('[data-ax-guide]');
  const packageRows = [...root.querySelectorAll<HTMLElement>('[data-ax-package]')];
  const packageStatus = root.querySelector<HTMLElement>('[data-ax-package-status]');
  if (!main || !title || !icon || !summary || !help || !install || !code || !instruction || !copy || !status) return;
  root.dataset.ready = 'true';
  /** The Astro base ('' or e.g. '/ax'), so rewritten links work on the mirror too. */
  const siteBase = (root.dataset.axBase ?? '').replace(/\/$/, '');
  let os: InstallOS | null = null;
  let product: Product = defaultProduct;
  const buttons = [...root.querySelectorAll<HTMLButtonElement>('[data-ax-os]')];
  const productButtons = [...root.querySelectorAll<HTMLButtonElement>('[data-ax-product]')];
  const icons = new Map(buttons.map(button => [button.dataset.axOs, button.querySelector('.ax-os-icon')?.innerHTML || '']));
  let dismissTimer = 0;
  let request = 0;
  // Switching methods must also retire any pending clipboard feedback.
  function clearFeedback(): void {
    request++;
    if (!main || !copy) return;
    delete main.dataset.copied;
    delete copy.dataset.copied;
    copy.textContent = 'Copy install command';
    if (packageStatus) {
      packageStatus.textContent = '';
      delete packageStatus.dataset.error;
    }
    for (const row of packageRows) {
      const button = row.querySelector<HTMLButtonElement>('[data-ax-package-copy]');
      if (button) button.textContent = 'Copy';
    }
  }
  function concealInstall(immediate: boolean): void {
    window.clearTimeout(dismissTimer);
    if (!install) return;
    if (immediate || install.hidden) {
      install.classList.remove('is-fading');
      install.hidden = true;
      return;
    }
    install.classList.add('is-fading');
    const reduced = document.documentElement.dataset.axMotion === 'paused'
      || window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    dismissTimer = window.setTimeout(() => {
      install.classList.remove('is-fading');
      install.hidden = true;
      if (status) status.textContent = '';
    }, reduced ? 0 : 900);
  }
  function revealInstall(): void {
    if (!install) return;
    window.clearTimeout(dismissTimer);
    install.classList.remove('is-fading');
    install.hidden = false;
    dismissTimer = window.setTimeout(() => concealInstall(false), 1500);
  }
  function render(): void {
    if (!title || !summary || !main || !icon || !code || !instruction || !status) return;
    const supported = installProducts[product].platforms;
    buttons.forEach(button => {
      button.hidden = !supported.includes(button.dataset.axOs as InstallOS);
      button.setAttribute('aria-pressed', String(button.dataset.axOs === os));
    });
    productButtons.forEach(button => button.setAttribute('aria-pressed', String(button.dataset.axProduct === product)));
    if (help) {
      help.hidden = !!os;
      help.textContent = installProducts[product].help;
    }
    for (const row of packageRows) row.hidden = !os || row.dataset.axPackage !== packageFor[os];
    if (guide) guide.href = siteBase + installProducts[product].guide;
    status.textContent = '';
    title.textContent = os ? productTitle(product, os) : 'Choose your platform';
    // Without a platform the main button points at the platform choice instead of copying.
    main.dataset.axAction = os ? 'copy' : 'choose';
    summary.textContent = os ? `${osLabel[os]} · ${installerShell(os)}` : 'Select your development computer';
    icon.innerHTML = os ? icons.get(os) || '' : '';
    code.textContent = os ? installerCommand(os, product) : '';
    instruction.textContent = os ? `Copy and run in ${installerShell(os)}. The installer detects your CPU architecture.` : 'Choose the OS of the computer where Ax will run.';
  }
  buttons.forEach(button => button.addEventListener('click', () => {
    const selected = button.dataset.axOs;
    if (selected !== 'macos' && selected !== 'linux' && selected !== 'windows' && selected !== 'wsl2') return;
    os = selected;
    render();
    copyCommand(selected);
    // Choosing a platform copies its command; the copy light runs on the main button,
    // where "Copied" appears.
    main.dispatchEvent(new CustomEvent('ax:sheen', { bubbles: true }));
  }));
  productButtons.forEach(button => button.addEventListener('click', () => {
    const selected = button.dataset.axProduct;
    if (!selected || !(selected in installProducts)) return;
    product = selected as Product;
    os = platformFor(product, os);
    render();
  }));
  function copyCommand(selected: InstallOS): void {
    clearFeedback();
    const current = request;
    revealInstall();
    const chosen = product;
    const command = installerCommand(selected, chosen);
    code.textContent = command;
    void navigator.clipboard?.writeText(command).then(() => {
      if (current !== request || os !== selected || product !== chosen || !title || !main) return;
      status.textContent = 'Install command copied. Paste into your terminal and press Enter.';
      title.textContent = 'Copied';
      copy.textContent = 'Copied';
      main.dataset.copied = 'true';
      copy.dataset.copied = 'true';
      window.setTimeout(() => {
        if (current !== request || os !== selected || product !== chosen) return;
        title.textContent = productTitle(chosen, selected);
        copy.textContent = 'Copy install command';
        delete main.dataset.copied;
        delete copy.dataset.copied;
      }, 2000);
    }).catch(() => { if (current === request) status.textContent = 'Select and copy the command above.'; });
    if (!navigator.clipboard) status.textContent = 'Select and copy the command above.';
  }
  for (const row of packageRows) {
    const button = row.querySelector<HTMLButtonElement>('[data-ax-package-copy]');
    if (!button || !packageStatus) continue;
    button.addEventListener('click', async () => {
      if (!os || row.dataset.axPackage !== packageFor[os]) return;
      const pkg = packages[packageFor[os]];
      const selected = os;
      concealInstall(true);
      clearFeedback();
      render();
      const current = request;
      try {
        await navigator.clipboard.writeText(pkg.command);
        if (current !== request) return;
        button.textContent = 'Copied';
        packageStatus.textContent = `${pkg.name} command copied. Paste into ${installerShell(selected)}.`;
        window.setTimeout(() => {
          if (current !== request) return;
          button.textContent = 'Copy';
          packageStatus.textContent = '';
        }, 2500);
      } catch {
        if (current !== request) return;
        packageStatus.dataset.error = 'true';
        packageStatus.textContent = 'Select the command above and copy it manually.';
      }
    });
  }
  main.addEventListener('click', () => {
    if (!os) { buttons.find(button => !button.hidden)?.focus(); return; }
    copyCommand(os);
  });
  copy.addEventListener('click', () => {
    if (!os) return;
    copyCommand(os);
  });
  document.addEventListener('pointerdown', event => {
    if (!(event.target instanceof Node) || root.contains(event.target)) return;
    concealInstall(true);
  });
  document.addEventListener('keydown', event => {
    if (event.key !== 'Escape') return;
    concealInstall(true);
  });
  const nav = navigator as Navigator & { userAgentData?: { platform?: string } };
  os = detectInstallOS(nav.userAgentData?.platform || nav.platform, nav.userAgent, nav.maxTouchPoints);
  render();
}
