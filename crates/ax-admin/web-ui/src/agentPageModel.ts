// The one Agents page (SPEC-07 U6): a policy agent's definition, and the run
// tabs that read `ax_orchestration`. With the module off the run tabs show
// the off panel and make no call (SPEC-02 B23, SPEC-07 C1).

export const AGENT_PAGE_TABS = ['Definition', 'Run', 'Schedules', 'History', 'Logs'] as const;
export type AgentPageTab = (typeof AGENT_PAGE_TABS)[number];

/** What the run tabs can show: the connection lacks the tool, the module is off, or both are there. */
export function runTabsState({ tool, module }: { tool: boolean; module: boolean }): 'no-grant' | 'off' | 'on' {
  if (!tool) return 'no-grant';
  return module ? 'on' : 'off';
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** The text of an agent from the `ax_agents {name}` answer; `''` when it has none. */
export function agentBody(data: unknown): string {
  return isRecord(data) && typeof data.body === 'string' ? data.body : '';
}

/**
 * How the Definition tab reads `ax_agents {name}` (fix batch RD-3, N15): a refusal or a call
 * without an answer is an error with the server's words, never "No text."; only an answer whose
 * text is blank is empty.
 */
export const AGENT_TEXT = { isEmpty: (data: unknown) => agentBody(data).trim() === '' };

function scalar(value: unknown): string {
  if (typeof value === 'string') {
    const plain = value !== ''
      && !/[:#\n\r"'\\]|^\s|\s$|^[-?[\]{},&*!|>%@`]/.test(value)
      && !/^(true|false|yes|no|on|off|null|~|[-+.]?\d)/i.test(value);
    return plain ? value : JSON.stringify(value);
  }
  return JSON.stringify(value ?? null);
}

/**
 * The definition as one text: its fields between `---` lines, then its text.
 * Lists and maps are written as JSON, which YAML reads as written.
 */
export function agentSource(frontmatter: unknown, body: string): string {
  if (!isRecord(frontmatter)) return body;
  const head = Object.entries(frontmatter)
    .filter(([, value]) => value !== undefined)
    .map(([key, value]) => `${key}: ${scalar(value)}`);
  return ['---', ...head, '---', '', body].join('\n');
}

export interface GlobalAgent {
  id: string;
  name: string;
  status: string;
  version: number | null;
}

/** The machine's global agents, from the `agents` action; project agents are policy files and listed by policy. */
export function globalAgents(raw: unknown): GlobalAgent[] {
  if (!isRecord(raw) || !Array.isArray(raw.agents)) return [];
  return raw.agents.filter(isRecord).filter((row) => row.scope === 'global').map((row) => ({
    id: String(row.id ?? ''),
    name: typeof row.name === 'string' && row.name ? row.name : String(row.id ?? ''),
    status: typeof row.status === 'string' ? row.status : '',
    version: typeof row.version === 'number' ? row.version : null,
  })).filter((row) => row.id !== '');
}
