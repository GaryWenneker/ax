// How the answers of `ax_neural_model` read for the Local models section of Settings:
// embedding models (search by meaning) and answer models (write answers).

export type ModelKind = 'embedding' | 'generative';
export type Capability = 'search' | 'answers';

export interface SemanticModel {
  id: string;
  name: string;
  /** `embedding` finds by meaning and cannot write text; `generative` writes answers. */
  kind: ModelKind;
  capabilities: Capability[];
  /** Short plain text, such as "Fastest". Empty when the server does not say. */
  speed: string;
  sizeBytes: number;
  languages: string;
  license: string;
  recommended: boolean;
  installed: boolean;
  /** Embedding: semantic search uses it. Generative: ax uses it for answers. */
  active: boolean;
}

/** The catalogue with what the server says about answers. */
export interface Catalog {
  models: SemanticModel[];
  /** Whether this ax can run an answer model at all. */
  answerBuilt: boolean;
  answerModel: string | null;
  /** The answer model never replaces the agent in the IDE. */
  agentNote: string;
}

export interface AnswerState {
  state: 'on' | 'off';
  model: string | null;
  modelName: string | null;
  loaded: boolean;
  built: boolean;
}

export type Phase = 'downloading' | 'verifying' | 'done' | 'failed';

export interface Download {
  model: string;
  phase: Phase;
  bytes: number;
  total: number;
  error: string | null;
}

export interface SemanticStatus {
  state: 'off' | 'downloading' | 'on';
  model: string | null;
  modelName: string | null;
  embedderBuilt: boolean;
  installed: string[];
  downloads: Download[];
  note: string | null;
  /** The answer model, when the server reports it. */
  answer: AnswerState | null;
}

export interface Source {
  source: string;
  reachable: boolean;
  error: string | null;
  /** False for a fallback that was not asked because the source answered. */
  needed: boolean;
}

export interface Reachability {
  reachable: boolean;
  /** The source downloads come from: `github`, else `huggingface`, else none. */
  source: string | null;
  sources: Source[];
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : 0);
const PHASES: readonly Phase[] = ['downloading', 'verifying', 'done', 'failed'];

/** `action=list`: the catalogue. `null` when it is not one. */
export function parseModels(raw: unknown): SemanticModel[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.models)) return null;
  return raw.models.filter(isRecord).filter((m) => text(m.id) !== '').map((m) => {
    const kind: ModelKind = m.kind === 'generative' ? 'generative' : 'embedding';
    const caps = Array.isArray(m.capabilities) ? m.capabilities.filter((c): c is Capability => c === 'search' || c === 'answers') : [];
    return {
      id: text(m.id),
      name: text(m.name) || text(m.id),
      kind,
      capabilities: caps.length > 0 ? caps : [kind === 'generative' ? 'answers' : 'search'],
      speed: text(m.speed),
      sizeBytes: num(m.sizeBytes),
      languages: text(m.languages),
      license: text(m.license),
      recommended: m.recommended === true,
      installed: m.installed === true,
      active: m.active === true,
    };
  });
}

export const DEFAULT_AGENT_NOTE = 'The answer model never replaces the agent in your IDE (Copilot, Claude, Cursor, …). It only helps ax find and present information faster.';

/** `action=list` with its top-level fields. `null` when it is not one. */
export function parseCatalog(raw: unknown): Catalog | null {
  const models = parseModels(raw);
  if (!models || !isRecord(raw)) return null;
  return {
    models,
    answerBuilt: raw.answerBuilt === true,
    answerModel: text(raw.answerModel) || null,
    agentNote: text(raw.agentNote) || DEFAULT_AGENT_NOTE,
  };
}

/** The models of one kind, in catalogue order. */
/** The models of one group, the active one first, then the installed ones, then the rest (catalogue order kept). */
export function ofKind(models: readonly SemanticModel[], kind: ModelKind): SemanticModel[] {
  const rank = (m: SemanticModel) => (m.active ? 0 : m.installed ? 1 : 2);
  return models
    .map((m, i) => ({ m, i }))
    .filter(({ m }) => m.kind === kind)
    .sort((a, b) => rank(a.m) - rank(b.m) || a.i - b.i)
    .map(({ m }) => m);
}

/** What a model row shows: Active (in use), Installed (with an Activate button) or Available (download). */
export type ModelState = 'active' | 'installed' | 'available';

export function modelState(m: Pick<SemanticModel, 'active' | 'installed'>): ModelState {
  if (m.active && m.installed) return 'active';
  return m.installed ? 'installed' : 'available';
}

/** The catalogue after activating `id` in its group: it is the one active model there, the rest of that group not. */
export function activated(models: readonly SemanticModel[], id: string): SemanticModel[] {
  const kind = models.find((m) => m.id === id)?.kind;
  if (!kind) return [...models];
  return models.map((m) => (m.kind !== kind ? m : { ...m, active: m.id === id && m.installed }));
}

export const CAPABILITY_LABEL: Readonly<Record<Capability, string>> = { search: 'Search by meaning', answers: 'Writes answers' };

/** "123 MB · languages · speed · licence", leaving out what is unknown. */
export function factsLine(m: SemanticModel): string {
  return [megabytes(m.sizeBytes), m.languages, m.speed, m.license].filter((x) => x !== '').join(' · ');
}

/** The one-line state of answers. */
export function answerLine(answer: AnswerState | null, catalog: Catalog | null): string {
  if (catalog && !catalog.answerBuilt && !(answer?.built)) return 'This ax is built without answer models.';
  if (answer?.state === 'on') return `Answers on with ${answer.modelName ?? answer.model ?? 'a model'}${answer.loaded ? '' : ' (loads on first use)'}`;
  return 'Off: History answers are put together from what was found';
}

export function parseDownload(raw: unknown): Download | null {
  if (!isRecord(raw) || !PHASES.includes(raw.phase as Phase)) return null;
  return { model: text(raw.model), phase: raw.phase as Phase, bytes: num(raw.bytes), total: num(raw.total), error: text(raw.error) || null };
}

/** `action=status`. */
export function parseStatus(raw: unknown): SemanticStatus | null {
  if (!isRecord(raw) || typeof raw.state !== 'string') return null;
  const state = raw.state === 'on' || raw.state === 'downloading' ? raw.state : 'off';
  return {
    state,
    model: text(raw.model) || null,
    modelName: text(raw.modelName) || null,
    embedderBuilt: raw.embedderBuilt !== false,
    installed: Array.isArray(raw.installed) ? raw.installed.filter((x): x is string => typeof x === 'string') : [],
    downloads: Array.isArray(raw.downloads) ? raw.downloads.map(parseDownload).filter((d): d is Download => d !== null) : [],
    note: text(raw.note) || null,
    answer: parseAnswerState(raw.answer),
  };
}

function parseAnswerState(raw: unknown): AnswerState | null {
  if (!isRecord(raw)) return null;
  return {
    state: raw.state === 'on' ? 'on' : 'off',
    model: text(raw.model) || null,
    modelName: text(raw.modelName) || null,
    loaded: raw.loaded === true,
    built: raw.built !== false,
  };
}

/** `action=progress`: the download of one model, or `null` when none ran. */
export function parseProgress(raw: unknown): Download | null {
  return isRecord(raw) ? parseDownload(raw.progress) : null;
}

/** `action=check`. */
export function parseCheck(raw: unknown): Reachability | null {
  if (!isRecord(raw) || !Array.isArray(raw.sources)) return null;
  const sources = raw.sources.filter(isRecord).map((s) => ({ source: text(s.source), reachable: s.reachable === true, error: text(s.error) || null, needed: s.needed !== false }));
  const source = text(raw.source) || sources.find((s) => s.reachable)?.source || null;
  return { reachable: sources.some((s) => s.reachable), source, sources };
}

const SOURCE_NAMES: Record<string, string> = { github: 'GitHub', huggingface: 'Hugging Face' };

export interface ReachabilityLine {
  text: string;
  /** `ok`: the source in use; `muted`: a fallback nobody needs; `bad`: blocked and needed. */
  tone: 'ok' | 'muted' | 'bad';
}

/**
 * One line per source. GitHub (the release `models-1`) is the source; Hugging Face is
 * only a fallback, so when GitHub answers a blocked Hugging Face is no problem and shows
 * muted as "fallback, not needed".
 */
export function reachabilityParts(check: Reachability): ReachabilityLine[] {
  const githubOk = check.sources.some((s) => s.source === 'github' && s.reachable);
  return check.sources.map((s) => {
    const name = SOURCE_NAMES[s.source] ?? s.source;
    if (s.source === 'github') {
      return s.reachable ? { text: `${name} reachable · the source`, tone: 'ok' } : { text: `${name} blocked: ${s.error ?? 'no answer'}`, tone: 'bad' };
    }
    if (!s.needed || githubOk) return { text: `${name}: fallback, not needed`, tone: 'muted' };
    return s.reachable ? { text: `${name} reachable · used as fallback`, tone: 'ok' } : { text: `${name} blocked: ${s.error ?? 'no answer'}`, tone: 'bad' };
  });
}

/** The lines of `reachabilityParts` as plain text. */
export function reachabilityLines(check: Reachability): string[] {
  return reachabilityParts(check).map((l) => l.text);
}

export function percent(d: Download): number {
  if (d.phase === 'done') return 100;
  if (d.total <= 0) return 0;
  return Math.min(100, Math.floor((d.bytes * 100) / d.total));
}

export function megabytes(bytes: number): string {
  return `${Math.round(bytes / 1_000_000)} MB`;
}

/** The one-line state of the card. */
export function stateLine(status: SemanticStatus, download: Download | null): string {
  if (download && (download.phase === 'downloading' || download.phase === 'verifying')) {
    return download.phase === 'verifying' ? `Checking ${download.model}…` : `Downloading ${percent(download)}%`;
  }
  if (status.state === 'on') return `On with ${status.modelName ?? status.model ?? 'a model'}`;
  return 'Off: recall finds memories by their words only';
}

/** The model the primary button downloads: the recommended one, else the first (of a kind, when given). */
export function recommendedOf(models: readonly SemanticModel[], kind?: ModelKind): SemanticModel | null {
  const pool = kind ? models.filter((m) => m.kind === kind) : models;
  return pool.find((m) => m.recommended) ?? pool[0] ?? null;
}

/** Whether a download is still running, so the card keeps polling. */
export function running(d: Download | null): boolean {
  return d !== null && (d.phase === 'downloading' || d.phase === 'verifying');
}

export type PreflightMode = 'off' | 'mcp' | 'all';

/** How preflight uses the answer model: where it runs, and how long it waits before asking. */
export interface PreflightSetting {
  mode: PreflightMode;
  budgetMs: number;
}

export const PREFLIGHT_DEFAULT: PreflightSetting = { mode: 'all', budgetMs: 250 };
export const PREFLIGHT_MAX_MS = 7000;

export const PREFLIGHT_MODES: readonly { value: PreflightMode; label: string }[] = [
  { value: 'off', label: 'Off' },
  { value: 'mcp', label: 'MCP server only' },
  { value: 'all', label: 'MCP server and CLI' },
];

/** A wait in whole ms, kept within 0–7000; anything that is not a number is the default. */
export function clampBudget(value: unknown): number {
  const n = typeof value === 'number' ? value : typeof value === 'string' && value.trim() !== '' ? Number(value) : NaN;
  if (!Number.isFinite(n)) return PREFLIGHT_DEFAULT.budgetMs;
  return Math.min(PREFLIGHT_MAX_MS, Math.max(0, Math.round(n)));
}

/** `action=preflight`. `null` when it is not one (an older server). */
export function parsePreflight(raw: unknown): PreflightSetting | null {
  if (!isRecord(raw) || typeof raw.mode !== 'string') return null;
  const mode: PreflightMode = raw.mode === 'off' || raw.mode === 'mcp' ? raw.mode : 'all';
  return { mode, budgetMs: clampBudget(raw.budgetMs) };
}
