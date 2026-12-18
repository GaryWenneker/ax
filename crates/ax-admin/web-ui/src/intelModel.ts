// How `ax_artifact` and `ax_intel` answers read for the Artifacts and
// Project intelligence pages.

export interface ArtifactVersion {
  version: number;
  at: string;
  session: string;
  note: string;
  chars: number;
}

export interface Artifact {
  slug: string;
  title: string;
  kind: string;
  topic: string;
  session: string;
  created: string;
  updated: string;
  latest: number;
  versions: ArtifactVersion[];
}

export interface ArtifactPage {
  artifacts: Artifact[];
  total: number;
  nextOffset: number | null;
}

export interface TurnDigest {
  turnId: string;
  sessionId: string;
  sessionName: string;
  atMs: number;
  request: string;
  outcome: string;
  files: string[];
  commits: { hash: string; subject: string }[];
  summary: string;
  modelSummary: string;
}

export interface Proposal {
  id: string;
  kind: string;
  title: string;
  body: string;
  trigger: string;
  topic: string;
  turnId: string;
  sessionId: string;
  atMs: number;
  status: string;
  memoryId: string;
  origin: string;
}

export interface TopicSummary {
  topic: string;
  description: string;
  updated: string;
  hasNote: boolean;
  artifacts: number;
  pending: number;
}

export interface Overview {
  topics: TopicSummary[];
  counts: { topics: number; artifacts: number; turns: number; pending: number };
}

export interface TopicView {
  topic: string;
  note: { topic: string; description: string; updated: string; body: string } | null;
  memories: { id: string; kind: string; title: string }[];
  artifacts: Artifact[];
  turns: TurnDigest[];
  proposals: Proposal[];
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);
const list = (v: unknown): Record<string, unknown>[] => (Array.isArray(v) ? v.filter(isRecord) : []);

export function parseArtifact(raw: unknown): Artifact | null {
  if (!isRecord(raw) || !str(raw.slug)) return null;
  return {
    slug: str(raw.slug),
    title: str(raw.title),
    kind: str(raw.kind) || 'document',
    topic: str(raw.topic),
    session: str(raw.session),
    created: str(raw.created),
    updated: str(raw.updated),
    latest: num(raw.latest) || 1,
    versions: list(raw.versions).map((v) => ({ version: num(v.version), at: str(v.at), session: str(v.session), note: str(v.note), chars: num(v.chars) })),
  };
}

/** A `list` answer of `ax_artifact`. */
export function parseArtifactPage(raw: unknown): ArtifactPage | null {
  if (!isRecord(raw) || !Array.isArray(raw.artifacts)) return null;
  const artifacts = raw.artifacts.map(parseArtifact).filter((a): a is Artifact => a !== null);
  return { artifacts, total: num(raw.total), nextOffset: typeof raw.nextOffset === 'number' ? raw.nextOffset : null };
}

/** A file kept with an artifact version (screenshot, HTML, data). */
export interface ArtifactAttachment {
  name: string;
  size: number;
  mime: string;
  sha256: string;
}

function parseAttachment(raw: unknown): ArtifactAttachment | null {
  if (!isRecord(raw) || typeof raw.name !== 'string' || !raw.name) return null;
  return { name: raw.name, size: num(raw.size), mime: str(raw.mime), sha256: str(raw.sha256) };
}

/** "12 KB", "1.4 MB": a file size for people. */
export function fileSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

/** A `get` answer: the artifact, the version shown, its text and attachments. */
export function parseArtifactText(raw: unknown): { artifact: Artifact; version: number; body: string; attachments: ArtifactAttachment[] } | null {
  if (!isRecord(raw)) return null;
  const artifact = parseArtifact(raw.artifact);
  if (!artifact) return null;
  const attachments = list(raw.attachments).map(parseAttachment).filter((a): a is ArtifactAttachment => a !== null);
  return { artifact, version: num(raw.version) || artifact.latest, body: str(raw.body), attachments };
}

export function parseTurn(raw: Record<string, unknown>): TurnDigest {
  return {
    turnId: str(raw.turnId),
    sessionId: str(raw.sessionId),
    sessionName: str(raw.sessionName),
    atMs: num(raw.atMs),
    request: str(raw.request),
    outcome: str(raw.outcome),
    files: Array.isArray(raw.files) ? raw.files.filter((f): f is string => typeof f === 'string') : [],
    commits: list(raw.commits).map((c) => ({ hash: str(c.hash), subject: str(c.subject) })),
    summary: str(raw.summary),
    modelSummary: str(raw.modelSummary),
  };
}

export function parseProposal(raw: Record<string, unknown>): Proposal {
  return {
    id: str(raw.id),
    kind: str(raw.kind),
    title: str(raw.title),
    body: str(raw.body),
    trigger: str(raw.trigger),
    topic: str(raw.topic),
    turnId: str(raw.turnId),
    sessionId: str(raw.sessionId),
    atMs: num(raw.atMs),
    status: str(raw.status) || 'pending',
    memoryId: str(raw.memoryId),
    origin: str(raw.origin),
  };
}

export function parseProposals(raw: unknown): { proposals: Proposal[]; total: number } {
  if (!isRecord(raw)) return { proposals: [], total: 0 };
  const proposals = list(raw.proposals).map(parseProposal).filter((p) => p.id !== '');
  return { proposals, total: num(raw.total) || proposals.length };
}

export function parseTurns(raw: unknown): { turns: TurnDigest[]; total: number; nextOffset: number | null } {
  if (!isRecord(raw)) return { turns: [], total: 0, nextOffset: null };
  return { turns: list(raw.turns).map(parseTurn), total: num(raw.total), nextOffset: typeof raw.nextOffset === 'number' ? raw.nextOffset : null };
}

export function parseOverview(raw: unknown): Overview | null {
  if (!isRecord(raw) || !Array.isArray(raw.topics)) return null;
  const counts = isRecord(raw.counts) ? raw.counts : {};
  return {
    topics: list(raw.topics).map((t) => ({
      topic: str(t.topic),
      description: str(t.description),
      updated: str(t.updated),
      hasNote: t.hasNote === true,
      artifacts: num(t.artifacts),
      pending: num(t.pending),
    })).filter((t) => t.topic !== ''),
    counts: { topics: num(counts.topics), artifacts: num(counts.artifacts), turns: num(counts.turns), pending: num(counts.pending) },
  };
}

export function parseTopicView(raw: unknown): TopicView | null {
  if (!isRecord(raw) || !str(raw.topic)) return null;
  const note = isRecord(raw.note) ? { topic: str(raw.note.topic), description: str(raw.note.description), updated: str(raw.note.updated), body: str(raw.note.body) } : null;
  return {
    topic: str(raw.topic),
    note,
    memories: list(raw.memories).map((m) => ({ id: str(m.id), kind: str(m.kind), title: str(m.title) })),
    artifacts: list(raw.artifacts).map(parseArtifact).filter((a): a is Artifact => a !== null),
    turns: list(raw.turns).map(parseTurn),
    proposals: list(raw.proposals).map(parseProposal),
  };
}

/** The summary a turn shows: the model's when there is one. */
export function turnSummary(turn: TurnDigest): string {
  return turn.modelSummary || turn.summary || turn.request;
}

/** "2026-12-12 10:41" from an RFC 3339 time or milliseconds; empty when unknown. */
export function shortTime(value: string | number): string {
  const date = typeof value === 'number' ? (value > 0 ? new Date(value) : null) : value ? new Date(value) : null;
  if (!date || Number.isNaN(date.getTime())) return typeof value === 'string' ? value.slice(0, 16) : '';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

/** The versions to compare by default: the one before the shown version, and the shown one. */
export function defaultDiffPair(artifact: Artifact, shown: number): { from: number; to: number } | null {
  if (artifact.latest < 2) return null;
  const to = shown > 1 ? shown : 2;
  return { from: to - 1, to };
}

/** A file name for an exported version: `<slug>-v<n>.md`. */
export function exportName(slug: string, version: number): string {
  return `${slug.replace(/[^a-z0-9-]/gi, '-')}-v${version}.md`;
}

export const ARTIFACT_KINDS = ['plan', 'report', 'overview', 'spec', 'review', 'notes', 'document'] as const;
