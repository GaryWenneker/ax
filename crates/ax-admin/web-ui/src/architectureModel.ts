// `ax_insights` and `ax_report` as the Architecture page shows them.
// ax_insights sends GraphInsights (camelCase) plus suggestedQuestions as
// structured content; its text is the same JSON. ax_report sends Markdown text.

import { splitCacheFooter } from './exploreModel.ts';

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});
const num = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) ? v : null);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const list = (v: unknown): unknown[] => (Array.isArray(v) ? v : []);

/** The arguments every caller of ax_insights uses, so the cached answer is shared. */
// Only the largest communities: a big code base has thousands, and the full list is a very large answer.
export const INSIGHTS_ARGS: Record<string, unknown> = { godLimit: 24, surprisingLimit: 40, communityLimit: 400 };
export const REPORT_ARGS: Record<string, unknown> = {};

export interface Community {
  id: number;
  label: string;
  size: number;
  keyNodes: string[];
}

export interface GodNode {
  id: string;
  name: string;
  qualifiedName: string;
  file: string;
  kind: string;
  inDegree: number;
  outDegree: number;
  degree: number;
}

export interface SurprisingLink {
  sourceId: string;
  targetId: string;
  sourceName: string;
  targetName: string;
  kind: string;
  confidence: string;
  sourceCommunity: number;
  targetCommunity: number;
  sourceModule: string;
  targetModule: string;
  score: number;
}

export interface Insights {
  nodeCount: number;
  edgeCount: number;
  numCommunities: number;
  modularity: number | null;
  godNodes: GodNode[];
  communities: Community[];
  surprising: SurprisingLink[];
  questions: string[];
}

function communityFrom(v: unknown): Community | null {
  const f = fields(v);
  const id = num(f.communityId);
  if (id === null) return null;
  return {
    id,
    label: str(f.label) || `Community ${id}`,
    size: num(f.size) ?? 0,
    keyNodes: list(f.keyNodes).filter((k): k is string => typeof k === 'string' && k.length > 0),
  };
}

function godFrom(v: unknown): GodNode | null {
  const f = fields(v);
  const name = str(f.name) || str(f.qualifiedName);
  if (!name) return null;
  const inDegree = num(f.inDegree) ?? 0;
  const outDegree = num(f.outDegree) ?? 0;
  return {
    id: str(f.nodeId) || name,
    name,
    qualifiedName: str(f.qualifiedName) || name,
    file: str(f.filePath),
    kind: str(f.kind),
    inDegree,
    outDegree,
    degree: num(f.degree) ?? inDegree + outDegree,
  };
}

function surprisingFrom(v: unknown): SurprisingLink | null {
  const f = fields(v);
  const s = num(f.sourceCommunity);
  const t = num(f.targetCommunity);
  if (s === null || t === null) return null;
  return {
    sourceId: str(f.sourceId),
    targetId: str(f.targetId),
    sourceName: str(f.sourceName) || str(f.sourceId),
    targetName: str(f.targetName) || str(f.targetId),
    kind: str(f.kind),
    confidence: str(f.confidence),
    sourceCommunity: s,
    targetCommunity: t,
    sourceModule: str(f.sourceModule),
    targetModule: str(f.targetModule),
    score: num(f.score) ?? 0,
  };
}

const notNull = <T>(v: T | null): v is T => v !== null;

/** Structured content first; the text is the same JSON when structured content is missing. */
export function insightsFrom(structured: unknown, text: string): Insights | null {
  let f = fields(structured);
  if (!('communities' in f) && !('godNodes' in f)) {
    try {
      f = fields(JSON.parse(splitCacheFooter(text).body));
    } catch {
      return null;
    }
    if (!('communities' in f) && !('godNodes' in f)) return null;
  }
  const communities = list(f.communities).map(communityFrom).filter(notNull).sort((a, b) => b.size - a.size || a.id - b.id);
  const godNodes = list(f.godNodes).map(godFrom).filter(notNull).sort((a, b) => b.degree - a.degree);
  const surprising = list(f.surprisingConnections).map(surprisingFrom).filter(notNull).sort((a, b) => b.score - a.score);
  return {
    nodeCount: num(f.nodeCount) ?? 0,
    edgeCount: num(f.edgeCount) ?? 0,
    numCommunities: num(f.numCommunities) ?? communities.length,
    modularity: num(f.modularity),
    godNodes,
    communities,
    surprising,
    questions: list(f.suggestedQuestions).filter((q): q is string => typeof q === 'string' && q.trim().length > 0),
  };
}

/** The report Markdown, without a context-cache footer. */
export function reportFrom(structured: unknown, text: string): { markdown: string; truncated: boolean } {
  const md = str(fields(structured).markdown);
  if (md) return { markdown: md, truncated: false };
  const { body, truncated } = splitCacheFooter(text);
  return { markdown: body, truncated };
}

// ---------- The map ----------

export interface MapNode {
  id: string;
  kind: 'community' | 'god';
  label: string;
  r: number;
  /** Colour slot 0..7, by community. */
  hue: number;
  communityId: number | null;
  /** Member count (community) or degree (god node). */
  weight: number;
}

export interface MapLink {
  id: string;
  kind: 'surprising' | 'member';
  source: string;
  target: string;
  /** Surprising links between the two communities. */
  links: SurprisingLink[];
  score: number;
}

export interface ArchitectureMap {
  nodes: MapNode[];
  links: MapLink[];
  /** Communities left out to keep the map readable. */
  hiddenCommunities: number;
}

export const HUES = 8;
export const communityNodeId = (id: number) => `c:${id}`;
export const godNodeId = (id: string) => `g:${id}`;

const lastSegment = (q: string) => q.split(/::|\.|#|\//).filter(Boolean).pop() ?? q;

/** The community a god node belongs to: named among its key members, else an end of a surprising link. */
export function communityOf(god: GodNode, communities: readonly Community[], surprising: readonly SurprisingLink[]): number | null {
  const names = new Set([god.name, god.qualifiedName, lastSegment(god.qualifiedName)]);
  const named = communities.find((c) => c.keyNodes.some((k) => names.has(k) || names.has(lastSegment(k))));
  if (named) return named.id;
  const link = surprising.find((s) => s.sourceId === god.id || s.targetId === god.id);
  if (!link) return null;
  return link.sourceId === god.id ? link.sourceCommunity : link.targetCommunity;
}

/**
 * Communities (sized by members) and god nodes (sized by degree) as circles;
 * surprising links folded per community pair, and a thin link from each god
 * node to its community.
 */
export function buildMap(ins: Insights, opts: { maxCommunities?: number; maxGods?: number } = {}): ArchitectureMap {
  const maxCommunities = opts.maxCommunities ?? 36;
  const maxGods = opts.maxGods ?? 16;
  const linked = new Set(ins.surprising.flatMap((s) => [s.sourceCommunity, s.targetCommunity]));
  // The largest communities, then those that a surprising link needs, within a hard cap.
  const chosen = ins.communities.slice(0, maxCommunities);
  for (const c of ins.communities.slice(maxCommunities)) {
    if (chosen.length >= maxCommunities + 12) break;
    if (linked.has(c.id)) chosen.push(c);
  }
  const shown = new Set(chosen.map((c) => c.id));
  const hueOf = new Map(chosen.map((c, i) => [c.id, i % HUES]));
  const maxSize = Math.max(1, ...chosen.map((c) => c.size));
  const nodes: MapNode[] = chosen.map((c) => ({
    id: communityNodeId(c.id),
    kind: 'community',
    label: c.label,
    r: 12 + 30 * Math.sqrt(c.size / maxSize),
    hue: hueOf.get(c.id) ?? 0,
    communityId: c.id,
    weight: c.size,
  }));

  const links: MapLink[] = [];
  const pairs = new Map<string, MapLink>();
  for (const s of ins.surprising) {
    if (s.sourceCommunity === s.targetCommunity || !shown.has(s.sourceCommunity) || !shown.has(s.targetCommunity)) continue;
    const [a, b] = s.sourceCommunity < s.targetCommunity ? [s.sourceCommunity, s.targetCommunity] : [s.targetCommunity, s.sourceCommunity];
    const id = `s:${a}-${b}`;
    let link = pairs.get(id);
    if (!link) {
      link = { id, kind: 'surprising', source: communityNodeId(a), target: communityNodeId(b), links: [], score: 0 };
      pairs.set(id, link);
      links.push(link);
    }
    link.links.push(s);
    link.score = Math.max(link.score, s.score);
  }

  const gods = ins.godNodes.slice(0, maxGods);
  const maxDegree = Math.max(1, ...gods.map((g) => g.degree));
  for (const g of gods) {
    const community = communityOf(g, ins.communities, ins.surprising);
    const id = godNodeId(g.id);
    nodes.push({
      id,
      kind: 'god',
      label: g.name,
      r: 5 + 9 * Math.sqrt(g.degree / maxDegree),
      hue: community !== null ? hueOf.get(community) ?? 0 : 0,
      communityId: community,
      weight: g.degree,
    });
    if (community !== null && shown.has(community)) {
      links.push({ id: `m:${g.id}`, kind: 'member', source: id, target: communityNodeId(community), links: [], score: 0 });
    }
  }
  return { nodes, links, hiddenCommunities: Math.max(0, ins.communities.length - chosen.length) };
}

/** Ids of a node and everything one link away from it, or of a link's two ends. */
export function neighbourhood(map: ArchitectureMap, id: string | null): Set<string> | null {
  if (!id) return null;
  const link = map.links.find((l) => l.id === id);
  if (link) return new Set([link.id, link.source, link.target]);
  if (!map.nodes.some((n) => n.id === id)) return null;
  const out = new Set([id]);
  for (const l of map.links) {
    if (l.source === id || l.target === id) {
      out.add(l.id);
      out.add(l.source);
      out.add(l.target);
    }
  }
  return out;
}

/** Rest length of a map link for the layout. */
export function linkDistance(link: MapLink, a: MapNode, b: MapNode): number {
  return link.kind === 'member' ? a.r + b.r + 14 : a.r + b.r + 70;
}
