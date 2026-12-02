// Adapter between the restored Architecture map (the Command Center Graph page,
// docs/specs/architecture-restore) and the remote MCP tools of this admin.
//
// The original page called `/api/graph/stream`, `/api/graph`, `/api/graph/as-of`,
// `/api/graph/recent`, `/api/insights`, `/api/domain-graph`, `/api/nodes/:id`,
// `/api/source` and `/api/graph/export` on the Command Center server. Those are
// served here by `ax_graph` (actions slice, as_of, recent, domain, node, export)
// and `ax_insights`. The shapes below are the original ones, so the page code
// stays as it was.

import type { DomainOverlay } from './domainLayout.ts';

export type { DomainKind, DomainEdgeKind, DomainOverlayNode, DomainOverlayEdge, DomainOverlay } from './domainLayout.ts';

export interface GraphNode {
  id: string;
  name: string;
  kind: string;
  file_path: string;
  community_id: number;
  community_label?: string | undefined;
  degree: number;
  shared?: boolean | undefined;
  selected?: boolean | undefined;
}

export interface GraphEdge {
  source: string;
  target: string;
  kind: string;
  confidence?: string | undefined;
}

export interface GraphPayload {
  nodes: GraphNode[];
  edges: GraphEdge[];
  total_nodes: number;
  truncated: boolean;
  systems?: { origin: string; node_count: number }[] | undefined;
}

export interface GraphStreamMeta {
  total_nodes: number;
  truncated: boolean;
  node_count: number;
  edge_count: number;
  palette?: string | null | undefined;
  systems?: { origin: string; node_count: number }[] | undefined;
}

export interface GraphStreamHandlers {
  onMeta?: (meta: GraphStreamMeta) => void | undefined;
  onNodes?: (nodes: GraphNode[]) => void | undefined;
  onEdges?: (edges: GraphEdge[]) => void | undefined;
  onDone?: () => void | undefined;
  onError?: (error: Error) => void | undefined;
}

export interface GodNode {
  nodeId: string;
  name: string;
  kind: string;
  inDegree: number;
  outDegree: number;
  degree: number;
}

export interface CommunitySummary {
  communityId: number;
  label: string;
  size: number;
  keyNodes: string[];
}

export interface SurprisingEdge {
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

export interface GraphInsights {
  nodeCount: number;
  edgeCount: number;
  numCommunities: number;
  modularity: number;
  godNodes: GodNode[];
  communities: CommunitySummary[];
  surprisingConnections: SurprisingEdge[];
  suggestedQuestions?: string[] | undefined;
}

export interface EdgeNode {
  id: string;
  kind: string;
  name: string;
  file_path: string;
  start_line: number;
  edge_kind: string;
  edge_confidence?: string | undefined;
}

export interface NodeDetailRow {
  id: string;
  kind: string;
  name: string;
  qualified_name: string;
  file_path: string;
  language: string;
  start_line: number;
  end_line: number;
  signature: string | null;
  docstring: string | null;
  visibility: string | null;
  is_exported: number;
  is_async: number;
}

export interface NodeDetail {
  node: NodeDetailRow;
  callers: EdgeNode[];
  callees: EdgeNode[];
}

export interface SourceLine {
  no: number;
  text: string;
}

export interface SourceSlice {
  path: string;
  from: number;
  to: number;
  total_lines: number;
  lines: SourceLine[];
}

export interface GraphExport {
  filename: string;
  contentType: string;
  nodes: number;
  edges: number;
  truncated: boolean;
  content: string;
}

/** One MCP tool call; returns the structured answer or throws with the tool's text. */
export type GraphCaller = (tool: string, args: Record<string, unknown>) => Promise<unknown>;

let caller: GraphCaller | null = null;

/** Set by the Architecture page from its connection; the functions below use it. */
export function setGraphCaller(next: GraphCaller | null): void {
  caller = next;
}

function call<T>(tool: string, args: Record<string, unknown>): Promise<T> {
  if (!caller) return Promise.reject(new Error('Not connected to an environment.'));
  return caller(tool, args) as Promise<T>;
}

/** Batches the Command Center stream sent; the page builds the graph up per batch. */
export const NODE_BATCH = 200;
export const EDGE_BATCH = 800;

/** Split one answer into the stream's events: meta, node batches, edge batches, done. */
export function streamEvents(payload: GraphPayload): (
  | { type: 'meta'; meta: GraphStreamMeta }
  | { type: 'nodes'; nodes: GraphNode[] }
  | { type: 'edges'; edges: GraphEdge[] }
  | { type: 'done' }
)[] {
  const out: ReturnType<typeof streamEvents> = [];
  out.push({
    type: 'meta',
    meta: {
      total_nodes: payload.total_nodes,
      truncated: payload.truncated,
      node_count: payload.nodes.length,
      edge_count: payload.edges.length,
      palette: null,
      ...(payload.systems ? { systems: payload.systems } : {}),
    },
  });
  for (let i = 0; i < payload.nodes.length; i += NODE_BATCH) out.push({ type: 'nodes', nodes: payload.nodes.slice(i, i + NODE_BATCH) });
  for (let i = 0; i < payload.edges.length; i += EDGE_BATCH) out.push({ type: 'edges', edges: payload.edges.slice(i, i + EDGE_BATCH) });
  out.push({ type: 'done' });
  return out;
}

/**
 * The original streamed the graph over SSE in batches so the canvas filled up
 * gradually. The MCP answer arrives whole; it is replayed in the same batches,
 * one per animation frame, so the build-up and the loading percentage look as
 * they did. Returns an abort function, like the original.
 */
export function streamGraph(params: { limit?: number; recompute?: boolean; origin?: string }, handlers: GraphStreamHandlers): () => void {
  let aborted = false;
  const args: Record<string, unknown> = { action: 'slice' };
  if (params.limit != null) args.limit = params.limit;
  if (params.recompute) args.recompute = true;
  if (params.origin) args.origin = params.origin;
  call<GraphPayload>('ax_graph', args)
    .then((payload) => {
      if (aborted) return;
      const events = streamEvents(payload);
      const step = () => {
        if (aborted) return;
        const ev = events.shift();
        if (!ev) return;
        if (ev.type === 'meta') handlers.onMeta?.(ev.meta);
        else if (ev.type === 'nodes') handlers.onNodes?.(ev.nodes);
        else if (ev.type === 'edges') handlers.onEdges?.(ev.edges);
        else handlers.onDone?.();
        if (events.length) requestAnimationFrame(step);
      };
      step();
    })
    .catch((e: unknown) => {
      if (!aborted) handlers.onError?.(e instanceof Error ? e : new Error(String(e)));
    });
  return () => {
    aborted = true;
  };
}

export function fetchGraph(params: { limit?: number; origin?: string }): Promise<GraphPayload> {
  return call<GraphPayload>('ax_graph', { action: 'slice', ...(params.limit != null ? { limit: params.limit } : {}), ...(params.origin ? { origin: params.origin } : {}) });
}

export function fetchGraphAsOf(at: number, limit: number): Promise<GraphPayload> {
  return call<GraphPayload>('ax_graph', { action: 'as_of', at, limit });
}

export function fetchRecentGraph(since: number): Promise<GraphPayload> {
  return call<GraphPayload>('ax_graph', { action: 'recent', since });
}

export function fetchInsights(): Promise<GraphInsights> {
  return call<GraphInsights>('ax_insights', { godLimit: 30, surprisingLimit: 30 });
}

export function fetchDomainGraph(): Promise<DomainOverlay> {
  return call<DomainOverlay>('ax_graph', { action: 'domain' });
}

/** Detail and source come in one answer; the source is kept for fetchSource. */
const sourceById = new Map<string, SourceSlice | { error: string }>();

export async function fetchNodeDetail(id: string): Promise<NodeDetail> {
  const d = await call<NodeDetail & { source?: SourceSlice | { error: string } }>('ax_graph', { action: 'node', id });
  if (d.source) sourceById.set(d.node.file_path + ':' + d.node.start_line, d.source);
  return { node: d.node, callers: d.callers ?? [], callees: d.callees ?? [] };
}

export async function fetchSource(params: { path: string; start?: number; end?: number }): Promise<SourceSlice> {
  const s = sourceById.get(params.path + ':' + (params.start ?? 1));
  if (!s) throw new Error('source not stored');
  if ('error' in s) throw new Error(s.error || 'source not stored');
  return s;
}

export function fetchGraphExport(params: { format: string; limit: number; origin?: string }): Promise<GraphExport> {
  return call<GraphExport>('ax_graph', { action: 'export', format: params.format, limit: params.limit, ...(params.origin ? { origin: params.origin } : {}) });
}
