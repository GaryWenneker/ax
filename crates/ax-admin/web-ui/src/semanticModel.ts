// How the answers of `ax_neural_model` read for the Semantic search section of Settings.

export interface SemanticModel {
  id: string;
  name: string;
  sizeBytes: number;
  languages: string;
  license: string;
  recommended: boolean;
  installed: boolean;
  active: boolean;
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
}

export interface Source {
  source: string;
  reachable: boolean;
  error: string | null;
}

export interface Reachability {
  reachable: boolean;
  sources: Source[];
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : 0);
const PHASES: readonly Phase[] = ['downloading', 'verifying', 'done', 'failed'];

/** `action=list`: the catalogue. `null` when it is not one. */
export function parseModels(raw: unknown): SemanticModel[] | null {
  if (!isRecord(raw) || !Array.isArray(raw.models)) return null;
  return raw.models.filter(isRecord).filter((m) => text(m.id) !== '').map((m) => ({
    id: text(m.id),
    name: text(m.name) || text(m.id),
    sizeBytes: num(m.sizeBytes),
    languages: text(m.languages),
    license: text(m.license),
    recommended: m.recommended === true,
    installed: m.installed === true,
    active: m.active === true,
  }));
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
  };
}

/** `action=progress`: the download of one model, or `null` when none ran. */
export function parseProgress(raw: unknown): Download | null {
  return isRecord(raw) ? parseDownload(raw.progress) : null;
}

/** `action=check`. */
export function parseCheck(raw: unknown): Reachability | null {
  if (!isRecord(raw) || !Array.isArray(raw.sources)) return null;
  const sources = raw.sources.filter(isRecord).map((s) => ({ source: text(s.source), reachable: s.reachable === true, error: text(s.error) || null }));
  return { reachable: sources.some((s) => s.reachable), sources };
}

const SOURCE_NAMES: Record<string, string> = { github: 'GitHub', huggingface: 'Hugging Face' };

/** "GitHub reachable" or "GitHub blocked: <error>", one per source. */
export function reachabilityLines(check: Reachability): string[] {
  return check.sources.map((s) => {
    const name = SOURCE_NAMES[s.source] ?? s.source;
    return s.reachable ? `${name} reachable` : `${name} blocked: ${s.error ?? 'no answer'}`;
  });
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

/** The model the primary button downloads: the recommended one, else the first. */
export function recommendedOf(models: readonly SemanticModel[]): SemanticModel | null {
  return models.find((m) => m.recommended) ?? models[0] ?? null;
}

/** Whether a download is still running, so the card keeps polling. */
export function running(d: Download | null): boolean {
  return d !== null && (d.phase === 'downloading' || d.phase === 'verifying');
}
