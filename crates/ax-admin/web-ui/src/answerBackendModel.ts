// Settings → Answer model: which writer words ax's answers on this machine — ax's local
// model or a vendor CLI that is installed and signed in here (`ax_answer` backends).
// No API keys: a CLI uses its own login. Pure, so it is tested with node.

export type BackendId = 'local' | 'claude' | 'copilot' | 'codex' | 'cursor';
export type OsId = 'macos' | 'linux' | 'windows';

export interface InstallCommand {
  label: string;
  command: string;
  os: OsId[];
}

export interface InstallHelp {
  docs: string;
  /** The commands for this machine's OS. */
  commands: InstallCommand[];
  /** Commands for other systems, behind "Other systems". */
  other: InstallCommand[];
  login: string;
}

export interface CliBackend {
  id: Exclude<BackendId, 'local'>;
  label: string;
  product: string;
  installed: boolean;
  path: string | null;
  version: string | null;
  /** `null`: no cheap check; Test tells. */
  signedIn: boolean | null;
  account: string | null;
  note: string | null;
  install: InstallHelp;
}

export interface Platform {
  os: OsId;
  family: string | null;
  arch: string;
}

export interface Backends {
  chosen: BackendId;
  platform: Platform;
  backends: CliBackend[];
  note: string;
  localAvailable: boolean;
}

export interface TestResult {
  ok: boolean;
  text: string;
  ms: number;
  error: string | null;
}

const IDS: readonly BackendId[] = ['local', 'claude', 'copilot', 'codex', 'cursor'];
const OSES: readonly OsId[] = ['macos', 'linux', 'windows'];
const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const orNull = (v: unknown): string | null => text(v) || null;

function commands(raw: unknown): InstallCommand[] {
  return Array.isArray(raw)
    ? raw.filter(isRecord).map((c) => ({
      label: text(c.label),
      command: text(c.command),
      os: Array.isArray(c.os) ? c.os.filter((o): o is OsId => OSES.includes(o as OsId)) : [],
    })).filter((c) => c.command)
    : [];
}

/** `action=backends`. `null` when it is not one (an older server). */
export function parseBackends(raw: unknown): Backends | null {
  if (!isRecord(raw) || !Array.isArray(raw.backends)) return null;
  const chosen = IDS.includes(raw.chosen as BackendId) ? (raw.chosen as BackendId) : 'local';
  const p = isRecord(raw.platform) ? raw.platform : {};
  const backends: CliBackend[] = raw.backends.filter(isRecord).flatMap((b) => {
    const id = text(b.id) as BackendId;
    if (!IDS.includes(id) || id === 'local') return [];
    const install = isRecord(b.install) ? b.install : {};
    return [{
      id,
      label: text(b.label) || id,
      product: text(b.product) || text(b.label) || id,
      installed: b.installed === true,
      path: orNull(b.path),
      version: orNull(b.version),
      signedIn: typeof b.signedIn === 'boolean' ? b.signedIn : null,
      account: orNull(b.account),
      note: orNull(b.note),
      install: {
        docs: text(install.docs),
        commands: commands(install.commands),
        other: commands(install.other),
        login: text(install.login),
      },
    }];
  });
  return {
    chosen,
    platform: {
      os: OSES.includes(p.os as OsId) ? (p.os as OsId) : 'linux',
      family: orNull(p.family),
      arch: text(p.arch),
    },
    backends,
    note: text(raw.note),
    localAvailable: raw.localAvailable === true,
  };
}

/** `action=test`. */
export function parseTest(raw: unknown): TestResult | null {
  if (!isRecord(raw) || typeof raw.ok !== 'boolean') return null;
  return {
    ok: raw.ok,
    text: text(raw.text),
    ms: typeof raw.ms === 'number' && raw.ms >= 0 ? raw.ms : 0,
    error: orNull(raw.error),
  };
}

/** One line on a CLI's state on this machine. */
export function stateLine(b: CliBackend): string {
  if (!b.installed) return 'Not installed on this machine';
  const v = b.version ? ` ${b.version}` : '';
  if (b.signedIn === false) return `Installed${v} · not signed in`;
  if (b.signedIn === true) return `Installed${v} · signed in${b.account ? ` (${b.account})` : ''}`;
  return `Installed${v} · sign-in unknown; use Test`;
}

/** Whether a CLI can be chosen now (installed; a known sign-out blocks it). */
export function choosable(b: CliBackend): boolean {
  return b.installed && b.signedIn !== false;
}

/** Whether to show how to install or sign in. */
export function needsSetup(b: CliBackend): boolean {
  return !b.installed || b.signedIn === false;
}

/** The machine in words, e.g. "macOS (arm64)" or "Linux, Debian family (x86_64)". */
export function platformLine(p: Platform): string {
  const name = p.os === 'macos' ? 'macOS' : p.os === 'windows' ? 'Windows' : 'Linux';
  const family = p.os === 'linux' && p.family && p.family !== 'other' ? `, ${p.family.charAt(0).toUpperCase()}${p.family.slice(1)} family` : '';
  const arch = p.arch === 'aarch64' ? 'arm64' : p.arch;
  return `${name}${family}${arch ? ` (${arch})` : ''}`;
}

/** The shell language of a command for highlighting. */
export function commandLanguage(c: InstallCommand): 'bash' | 'powershell' {
  return c.os.length === 1 && c.os[0] === 'windows' ? 'powershell' : 'bash';
}

/** The label a backend is shown with in the choice. */
export function choiceLabel(id: BackendId, backends: readonly CliBackend[]): string {
  if (id === 'local') return "ax's local model";
  return backends.find((b) => b.id === id)?.label ?? id;
}
