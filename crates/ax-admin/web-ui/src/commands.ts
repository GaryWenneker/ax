// Commands AX Admin shows to copy into a terminal, written for the computer
// AX Admin runs on. ax-admin detects that computer (GET /api/host) and every
// page writes its commands through this one helper, so macOS and Linux get
// sh/zsh syntax and Windows gets PowerShell (`ax.exe`, `$env:USERPROFILE`).
// Commands that must run in a project folder start with `cd "<folder>"`.

export type ShellKind = 'posix' | 'powershell';

export interface HostInfo {
  /** `macos`, `linux`, `windows`, … as ax-admin reports it. */
  os: string;
  shell: ShellKind;
  /** The user's home folder. */
  home: string;
  /** `ax`, or `ax.exe` on Windows. */
  axProgram: string;
  /** `ax-admin`, or `ax-admin.exe` on Windows. */
  adminProgram: string;
  /** `/`, or `\` on Windows. */
  separator: string;
}

/** Used until ax-admin has answered, and by an older ax-admin without /api/host. */
export const UNKNOWN_HOST: HostInfo = { os: 'unknown', shell: 'posix', home: '', axProgram: 'ax', adminProgram: 'ax-admin', separator: '/' };

/** Reads the host answer of ax-admin; anything unexpected gives `UNKNOWN_HOST`. */
export function hostFrom(value: unknown): HostInfo {
  if (typeof value !== 'object' || value === null) return UNKNOWN_HOST;
  const v = value as Record<string, unknown>;
  const shell: ShellKind = v.shell === 'powershell' ? 'powershell' : 'posix';
  const str = (x: unknown, fallback: string) => (typeof x === 'string' && x ? x : fallback);
  return {
    os: str(v.os, 'unknown'),
    shell,
    home: str(v.home, ''),
    axProgram: str(v.axProgram, shell === 'powershell' ? 'ax.exe' : 'ax'),
    adminProgram: str(v.adminProgram, shell === 'powershell' ? 'ax-admin.exe' : 'ax-admin'),
    separator: str(v.separator, shell === 'powershell' ? '\\' : '/'),
  };
}

/** A name for the computer's shell, for labels. */
export function shellName(host: HostInfo): string {
  if (host.shell === 'powershell') return 'Windows PowerShell';
  if (host.os === 'macos') return 'macOS Terminal';
  if (host.os === 'linux') return 'Linux shell';
  return 'Terminal';
}

/** Always quoted: `"…"` when nothing in it is special to the shell, `'…'` otherwise. */
export function quote(shell: ShellKind, value: string): string {
  if (shell === 'powershell') {
    return /[$`"]/.test(value) ? `'${value.replace(/'/g, "''")}'` : `"${value}"`;
  }
  return /[$`"\\!]/.test(value) ? `'${value.replace(/'/g, `'\\''`)}'` : `"${value}"`;
}

/** Quoted only when it has to be (white space or a character the shell reads). */
export function arg(shell: ShellKind, value: string): string {
  const plain = shell === 'powershell' ? /^[A-Za-z0-9_.:\\/+=,-]+$/ : /^[A-Za-z0-9_.:/+=,@%-]+$/;
  return value !== '' && plain.test(value) ? value : quote(shell, value);
}

/** `cd "<folder>"`. */
export function cd(shell: ShellKind, folder: string): string {
  return `cd ${quote(shell, folder)}`;
}

/** `ax …` with the program name of this computer. */
export function ax(host: HostInfo, ...args: string[]): string {
  return [host.axProgram, ...args].join(' ');
}

/** Lines that must run in `folder`, after a `cd` there. Without a folder the lines alone. */
export function inFolder(host: HostInfo, folder: string | null | undefined, lines: readonly string[]): string {
  return folder ? [cd(host.shell, folder), ...lines].join('\n') : lines.join('\n');
}

/** The user-wide configuration: `~/.ax/remote-mcp.json`, or `"$env:USERPROFILE\.ax\remote-mcp.json"`. */
export function homeConfig(host: HostInfo): string {
  return host.shell === 'powershell' ? '"$env:USERPROFILE\\.ax\\remote-mcp.json"' : '~/.ax/remote-mcp.json';
}

function joinPath(host: HostInfo, ...parts: string[]): string {
  const sep = host.separator;
  return parts.map((p, i) => (i === 0 ? p.replace(/[\\/]+$/, '') : p.replace(/^[\\/]+|[\\/]+$/g, ''))).join(sep);
}

/** The configuration of a folder, written relative to that folder (after `cd` there). */
export const FOLDER_CONFIG = ['.ax', 'remote-mcp.json'] as const;

/** `config` as an argument for a command that runs in `folder`: relative when it is inside it. */
export function configArg(host: HostInfo, folder: string, config: string): string {
  const base = folder.replace(/[\\/]+$/, '');
  const inside = config.startsWith(base + '/') || config.startsWith(base + '\\');
  const shown = inside ? config.slice(base.length + 1).replace(/[\\/]/g, host.separator) : config;
  return arg(host.shell, shown);
}

/** The default configuration path of `folder`, as the computer writes it. */
export function folderConfigPath(host: HostInfo, folder: string): string {
  return joinPath(host, folder, ...FOLDER_CONFIG);
}

/** `ax mcp remote serve …` for a configuration and port. */
export function serveCommand(host: HostInfo, config: string, port: number): string {
  return ax(host, 'mcp', 'remote', 'serve', '--config', config, '--port', String(port));
}

export interface FolderCommands {
  /** Index the project. */
  index: string;
  /** Create the configuration and the first admin key (printed once). */
  init: string;
  /** Start the server. */
  serve: string;
  /** Add an admin key to the configuration. */
  key: string;
}

/** Every command for an environment in `folder` on `port`, each starting with the `cd` there. */
export function folderCommands(host: HostInfo, folder: string, port: number, config?: string): FolderCommands {
  const c = configArg(host, folder, config ?? folderConfigPath(host, folder));
  return {
    index: inFolder(host, folder, [ax(host, 'init', '.'), ax(host, 'index', '.')]),
    init: inFolder(host, folder, [ax(host, 'mcp', 'remote', 'init', '--config', c, '--port', String(port))]),
    serve: inFolder(host, folder, [serveCommand(host, c, port)]),
    key: inFolder(host, folder, [ax(host, 'mcp', 'remote', 'key', '--config', c)]),
  };
}

/** A service manager that keeps an ax alive, as ax-admin reports it. */
export interface ManagedBy {
  by: 'launchd' | 'systemd' | 'windows-service' | 'ax-stack' | string;
  name: string;
  axStack: boolean;
  uid: number | null;
}

/** The commands to restart or stop an ax that a service manager owns, best first. */
export function managedCommands(host: HostInfo, m: ManagedBy): { label: string; value: string }[] {
  const out: { label: string; value: string }[] = [];
  if (m.axStack || m.by === 'ax-stack') {
    out.push({ label: 'Restart with ax-stack', value: 'ax-stack restart' }, { label: 'Status with ax-stack', value: 'ax-stack status' });
  }
  const name = arg(host.shell, m.name);
  if (m.by === 'launchd') {
    const target = `gui/${m.uid ?? '$(id -u)'}/${m.name}`;
    out.push({ label: 'Restart with launchd', value: `launchctl kickstart -k ${target}` }, { label: 'Stop with launchd', value: `launchctl bootout ${target}` });
  } else if (m.by === 'systemd') {
    out.push({ label: 'Restart with systemd', value: `systemctl --user restart ${name}` }, { label: 'Stop with systemd', value: `systemctl --user stop ${name}` });
  } else if (m.by === 'windows-service') {
    out.push({ label: 'Restart the service', value: `Restart-Service -Name ${quote('powershell', m.name)}` }, { label: 'Stop the service', value: `Stop-Service -Name ${quote('powershell', m.name)}` });
  } else if (m.by === 'ax-stack' && !m.axStack) {
    out.push({ label: 'Stop with ax-stack', value: 'ax-stack stop' });
  }
  return out;
}

/** `/Users/me/x` as `~/x` on macOS and Linux, for display only. */
export function shortPath(host: HostInfo, path: string): string {
  if (host.shell === 'posix' && host.home && (path === host.home || path.startsWith(host.home + '/'))) return '~' + path.slice(host.home.length);
  return path;
}

/** What `ax init` is asked for from AX Admin. `ides` null: ax chooses (saved list, else found IDEs). */
export interface InitChoice {
  profile: string; workspace: boolean; hooks?: boolean; ides: readonly string[] | null; servePort: number | null;
  /** How agents use ax: `mcp` or `cli` (`--mode`). Left out: what the project saved, else MCP. */
  mode?: 'mcp' | 'cli' | null;
  /** Extras beside what MCP or CLI needs (`--with`): policy, stacks, savings, statusline. None when left out. */
  extras?: readonly string[];
  /** Claude Code's status line runs `ax statusline` (plan limits): the extra `statusline`. Off when left out. */
  statusline?: boolean;
  /** Skill and rule ids: on top of the profile, or (profile `custom`) exactly these. */
  select?: readonly string[];
  /** Profile `import`: the selection file `ax configure --export` wrote. */
  importFile?: string;
  /** A team policy folder or git repository (`--shared-policy`). */
  sharedPolicy?: string;
}

/**
 * The commands AX Admin runs to initialize `folder`, as a person would type them here: `ax init`
 * with the IDE answer, and `ax mcp remote init` when serving is asked for and the configuration
 * is not there yet. Never `--force`.
 */
/** The profiles that switch bundled rules or skills on: choosing one is choosing the extra `policy`. */
const POLICY_PROFILES = new Set(['recommended', 'full', 'custom', 'import']);

/** The `--with` list `ax init` gets, in the order AX Admin's server writes it. */
export function initExtras(choice: InitChoice): string[] {
  const out: string[] = [];
  for (const e of choice.extras ?? []) if (!out.includes(e)) out.push(e);
  if (choice.statusline === true && !out.includes('statusline')) out.push('statusline');
  const select = (choice.select ?? []).filter((id) => id.trim());
  if ((POLICY_PROFILES.has(choice.profile) || (select.length > 0 && choice.profile !== 'import')) && !out.includes('policy')) out.push('policy');
  return out;
}

export function initCommands(host: HostInfo, folder: string, choice: InitChoice, configExists = false): string {
  const select = (choice.select ?? []).filter((id) => id.trim()).map((id) => id.trim());
  const extras = initExtras(choice);
  const head = [...(choice.mode ? ['--mode', choice.mode] : []), ...(extras.length > 0 ? ['--with', extras.join(',')] : [])];
  const skills = choice.profile === 'import'
    ? ['--import', choice.importFile ?? '']
    : choice.profile === 'custom' ? [] : ['--profile', choice.profile];
  const init = ax(host, 'init', '.', '--non-interactive', ...head, ...skills, ...(select.length > 0 && choice.profile !== 'import' ? ['--select', select.join(',')] : []), ...(choice.sharedPolicy?.trim() ? ['--shared-policy', choice.sharedPolicy.trim()] : []), ...(choice.workspace ? ['--workspace'] : []), ...(choice.hooks === false ? ['--no-hooks'] : []));
  const ides = choice.ides === null ? null : choice.ides.length === 0 ? 'none' : choice.ides.join(' ');
  const lines: string[] = [];
  if (ides !== null) lines.push(host.shell === 'powershell' ? `$env:AX_INIT_IDES = ${quote(host.shell, ides)}` : `export AX_INIT_IDES=${arg(host.shell, ides)}`);
  lines.push(init);
  if (choice.servePort !== null && !configExists) {
    const config = folderConfigPath(host, folder);
    lines.push(ax(host, 'mcp', 'remote', 'init', '--config', configArg(host, folder, config), '--path', '.', '--port', String(choice.servePort)));
  }
  return inFolder(host, folder, lines);
}
