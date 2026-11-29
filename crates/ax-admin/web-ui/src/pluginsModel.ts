// What the Plugins section of Settings knows without React: how an
// `ax_plugins` answer reads, and what trusting a plugin asks first.

export interface PluginRow {
  name: string;
  /** The file extensions the plugin handles. */
  extensions: string[];
  /** "Program" or "WebAssembly". */
  kind: string;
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

/** What trusting or untrusting a plugin asks before it is done. */
export function trustAsk(row: PluginRow, environment: string): { title: string; message: string; label: string } {
  if (row.trusted) {
    return {
      title: `Stop trusting ${row.name}?`,
      message: `${row.name} no longer runs on ${environment}. Its file types get no symbols from the next index on.`,
      label: 'Stop trusting',
    };
  }
  const what = row.kind === 'Program' ? 'a program' : row.kind === 'WebAssembly' ? 'a WebAssembly module' : 'code';
  return {
    title: `Trust ${row.name} to run?`,
    message: `${row.name} is ${what} in the project folder on the machine behind ${environment}. Trusting it lets Ax run it there during every index, with the files it has right now. This page cannot show what it runs: check the plugin folder in the project first. If its files change later, it has to be trusted again.`,
    label: 'Trust plugin',
  };
}
