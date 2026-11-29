// What the Plugins section of Settings knows without React: how an
// `ax_plugins` answer reads. The list is read-only.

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
