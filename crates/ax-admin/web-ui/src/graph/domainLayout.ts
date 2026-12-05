export type DomainKind = 'domain' | 'flow' | 'step';
export type DomainEdgeKind = 'contains_flow' | 'flow_step' | 'cross_domain';

export interface DomainOverlayNode {
  id: string;
  kind: DomainKind;
  name: string;
  summary?: string | undefined;
  codeNodeIds?: string[] | undefined;
}

export interface DomainOverlayEdge {
  source: string;
  target: string;
  kind: DomainEdgeKind;
  order?: number | undefined;
}

export interface DomainOverlay {
  version: number;
  nodes: DomainOverlayNode[];
  edges: DomainOverlayEdge[];
  /** ax built this map from the index; no saved file was used. */
  generated?: boolean | undefined;
  /** Why a saved file was not used. */
  note?: string | undefined;
}

export interface LaidOutDomainNode extends DomainOverlayNode {
  x: number;
  y: number;
  community_id: number;
}

export function emptyDomainOverlay(): DomainOverlay {
  return { version: 1, nodes: [], edges: [] };
}

/** Tree on the left (domain, its flows indented below it), steps in columns to the right. */
const DOMAIN_X = 40;
const FLOW_X = 72;
const ROW = 40;
/** Space between two domain blocks. */
const BLOCK_GAP = 20;
const COL_GAP = 36;
const MIN_COL = 110;

/** Width of a label in map units at zoom 1 (11 px monospace). */
export function domainLabelWidth(name: string): number {
  return name.length * 6.7;
}

/**
 * Place the map as an outline: each domain on its own row, its flows on the
 * rows below it, and a flow's steps on the flow's row, left to right in order.
 * Step columns are as wide as their longest label, so labels never overlap.
 */
export function layoutDomainGraph(graph: DomainOverlay, labelWidth: (name: string) => number = domainLabelWidth): LaidOutDomainNode[] {
  const { flowsOf, stepsOf } = index(graph);
  const domains = graph.nodes.filter((n) => n.kind === 'domain');

  // Columns: the steps start right of the longest flow label.
  let flowLabel = 0;
  const colWidth: number[] = [];
  for (const domain of domains) {
    for (const flow of flowsOf.get(domain.id) ?? []) {
      flowLabel = Math.max(flowLabel, labelWidth(flow.name));
      (stepsOf.get(flow.id) ?? []).forEach((step, si) => {
        colWidth[si] = Math.max(colWidth[si] ?? MIN_COL, labelWidth(step.name) + COL_GAP);
      });
    }
  }
  const stepStart = FLOW_X + 16 + flowLabel + 48;
  const colX: number[] = [];
  let cx = stepStart;
  colWidth.forEach((w, i) => {
    colX[i] = cx + w / 2;
    cx += w;
  });

  const placed = new Set<string>();
  const out: LaidOutDomainNode[] = [];
  let y = 40;
  domains.forEach((domain, di) => {
    out.push({ ...domain, x: DOMAIN_X, y, community_id: di });
    placed.add(domain.id);
    y += ROW;
    for (const flow of flowsOf.get(domain.id) ?? []) {
      out.push({ ...flow, x: FLOW_X, y, community_id: di });
      placed.add(flow.id);
      (stepsOf.get(flow.id) ?? []).forEach((step, si) => {
        out.push({
          id: step.id,
          kind: step.kind,
          name: step.name,
          summary: step.summary,
          codeNodeIds: step.codeNodeIds,
          x: colX[si]!,
          y,
          community_id: di,
        });
        placed.add(step.id);
      });
      y += ROW;
    }
    y += BLOCK_GAP;
  });

  for (const node of graph.nodes) {
    if (placed.has(node.id)) continue;
    const x = node.kind === 'domain' ? DOMAIN_X : node.kind === 'flow' ? FLOW_X : stepStart;
    out.push({ ...node, x, y, community_id: Math.max(0, domains.length) });
    y += ROW;
  }
  return out;
}

/**
 * The edges the map draws: a domain to each of its flows, and a flow's steps
 * as a chain (flow → first step → second step …), the order they run in.
 * Cross-domain links are left out: on the outline they would be lines along
 * the left edge that cross every block.
 */
export function domainDisplayEdges(graph: DomainOverlay): DomainOverlayEdge[] {
  const { flowsOf, stepsOf } = index(graph);
  const out: DomainOverlayEdge[] = [];
  for (const [domain, flows] of flowsOf) {
    for (const flow of flows) out.push({ source: domain, target: flow.id, kind: 'contains_flow' });
  }
  for (const [flow, steps] of stepsOf) {
    let prev = flow;
    steps.forEach((step, i) => {
      out.push({ source: prev, target: step.id, kind: 'flow_step', order: i + 1 });
      prev = step.id;
    });
  }
  return out;
}

function index(graph: DomainOverlay) {
  const byId = new Map(graph.nodes.map((n) => [n.id, n]));
  const flowsOf = new Map<string, DomainOverlayNode[]>();
  const stepsOf = new Map<string, Array<DomainOverlayNode & { order: number }>>();
  for (const e of graph.edges) {
    const src = byId.get(e.source);
    const tgt = byId.get(e.target);
    if (!src || !tgt) continue;
    if (e.kind === 'contains_flow' && src.kind === 'domain' && tgt.kind === 'flow') {
      const list = flowsOf.get(src.id) ?? [];
      list.push(tgt);
      flowsOf.set(src.id, list);
    } else if (e.kind === 'flow_step' && src.kind === 'flow' && tgt.kind === 'step') {
      const list = stepsOf.get(src.id) ?? [];
      list.push({ ...tgt, order: e.order ?? 0 });
      stepsOf.set(src.id, list);
    }
  }
  for (const list of stepsOf.values()) list.sort((a, b) => a.order - b.order);
  return { flowsOf, stepsOf };
}
