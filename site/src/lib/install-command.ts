/**
 * Platform-specific installation. A browser cannot identify Windows' WSL distro.
 * The site installs headless ax only. `ax admin` brings the visual interface with it.
 * The full ax is not distributed.
 */
/** Headless ax: Linux, WSL2 and macOS (workstations, servers, containers, sandboxes). */
export const INSTALL_SLIM = 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh';
/** Headless ax on Windows (PowerShell). */
export const INSTALL_SLIM_WINDOWS = 'irm https://getax.wenneker.io/install-slim.ps1 | iex';
export type InstallOS = 'macos' | 'linux' | 'wsl2' | 'windows';

export const packages = {
  brew: {
    name: 'Homebrew',
    url: 'https://github.com/GaryWenneker/homebrew-ax',
    command: 'brew install garywenneker/ax/ax',
  },
  choco: {
    name: 'Chocolatey',
    url: 'https://community.chocolatey.org/packages/ax-agent',
    command: 'choco install ax-agent -y',
  },
};

// WSL2 installs the Linux binary inside the distribution.
export const packageFor: Record<InstallOS, keyof typeof packages> = {
  macos: 'brew', linux: 'brew', wsl2: 'brew', windows: 'choco',
};

export function detectInstallOS(platform: string, userAgent = '', touchPoints = 0): InstallOS | null {
  const info = `${platform} ${userAgent}`;
  if (/android|iphone|ipad|ipod/i.test(info) || (/mac/i.test(platform) && touchPoints > 1)) return null;
  if (/wsl|microsoft.*linux|linux.*microsoft/i.test(info)) return 'wsl2';
  if (/windows|win32|win64/i.test(info)) return 'windows';
  if (/macintosh|macintel|macos|macppc/i.test(info)) return 'macos';
  if (/linux/i.test(info)) return 'linux';
  return null;
}

export function prefersWindowsInstall(platform: string, userAgent = ''): boolean {
  return detectInstallOS(platform, userAgent) === 'windows';
}
export function installCommandFor(platform: string, userAgent = ''): string {
  return prefersWindowsInstall(platform, userAgent) ? INSTALL_SLIM_WINDOWS : INSTALL_SLIM;
}
