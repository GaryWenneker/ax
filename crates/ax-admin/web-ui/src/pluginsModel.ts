// What the Plugins section of Settings knows without React: how an
// `ax_plugins` answer reads, and what is asked before trust changes.

export interface PluginRow {
  name: string;
  /** The file extensions the plugin handles. */
  extensions: string[];
  /** "Program" or "WebAssembly". */
  kind: string;
  /** What it runs: the command with its arguments, or the module file. */
  runs: string;
  /** The machine allows this plugin to run. */
  trusted: boolean;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const KINDS: Record<string, string> = { process: 'Program', wasm: 'WebAssembly' };

/** Reads the answer into rows sorted by name. `null` when it is not one. */
export function parsePlugins(raw: unknown): PluginRow[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.plugins)) return null;
  return raw.plugins
    .filter(isRecord)
    .filter((p) => text(p.name))
    .map((p) => ({
      name: text(p.name),
      extensions: Array.isArray(p.extensions) ? p.extensions.filter((e): e is string => typeof e === 'string') : [],
      kind: KINDS[text(p.mode)] ?? 'Unknown kind',
      runs: text(p.runs),
      trusted: p.trusted === true,
    }))
    .sort((a, b) => a.name.localeCompare(b.name));
}

export function pluginsSummary(rows: readonly PluginRow[]): string {
  if (rows.length === 0) return 'This project has no plugins.';
  const trusted = rows.filter((row) => row.trusted).length;
  if (rows.length === 1) return `1 plugin, ${trusted === 1 ? 'trusted' : 'not trusted'} to run.`;
  return `${rows.length} plugins, ${trusted === 0 ? 'none' : trusted} trusted to run.`;
}

export interface Question {
  title: string;
  message: string;
  confirm: string;
}

/** The question before a plugin is trusted: it shows what will run. */
export function trustAsk(environment: string, row: PluginRow): Question {
  const what = row.kind === 'WebAssembly'
    ? 'The server will run this WebAssembly module for every matching file'
    : 'The server will start this program with its own rights for every matching file';
  return {
    title: `Let ${row.name} run on ${environment}?`,
    message: `${what}: ${row.runs || '(its manifest names no command)'}`,
    confirm: 'Trust',
  };
}

export function untrustAsk(environment: string, row: PluginRow): Question {
  return {
    title: `Stop trusting ${row.name}?`,
    message: `It no longer runs on ${environment}. Files it handled are not read by it at the next index run.`,
    confirm: 'Stop trusting',
  };
}

