import MobileControls from './MobileControls';
import { clickableRowProps } from './clickableRow';
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import {
  streamGraph,
  fetchGraph,
  fetchGraphAsOf,
  fetchRecentGraph,
  fetchInsights,
  fetchDomainGraph,
  fetchGraphExport,
  type GraphNode,
  type GraphEdge,
  type GraphStreamMeta,
  type GraphInsights,
  type DomainOverlay,
  type DomainOverlayNode,
} from './graphApi';
import NodeDetailPanel from './NodeDetail';
import GraphRail, { suggestedQuestionsFromGraph } from './GraphRail';
import { hollowWidth, isHollow, shapeFor, traceShape } from './nodeShapes';
import { FILE_KINDS, badgeInk, fileTypeOfNode, type FileType } from './fileTypes';
import FileTypeGlyph from './FileTypeGlyph';
import KindGlyph from './KindGlyph';
import { nameCommunities } from './communityNames';
import { Spinner } from './Spinner';
import { usePersistedNumber, usePersistedString } from './usePersistedState';
import { loadString, saveString } from './uiStorage';
import { domainDisplayEdges, layoutDomainGraph } from './domainLayout';
import DomainPopover from './DomainPopover';
import {
  forceCollide,
  forceLink,
  forceManyBody,
  forceSimulation,
  forceX,
  forceY,
  type Simulation,
  type SimulationLinkDatum,
} from 'd3-force';
import GraphSettingsPanel from './GraphSettingsPanel';
import { useTheme } from './useTheme';
import { themeById, ensureTextContrast, THEME_CHANGED } from './themes';
import { useLive } from './useLive';
import { edgeMarker, planSparks, sparkPhase } from './live';
import { ResizableBlade } from './BladeResize';
import { loadGraphSettings, saveGraphSettings, type GraphSettings } from './graphSettings';
import { filterGraph, groupColor } from './graphFilter';
import { buildNeighbors, highlightFor, selectionLook, type Highlight, type NeighborIndex } from './graphHover';
import { forceParams, seedCluster } from './graphForces';
import { LabelWidths, labelAlpha, labelPx, placeLabels, type LabelBox } from './graphLabels';
import SettingsSelect from './SettingsSelect';
import { AS_OF_COMMIT_MS, acceptsLiveMerge, asOfFromSlider, graphSource, sliderFromAsOf } from './graphAsOf';
import { exposeGraphNodes, markGraphSettled, screenNodes } from './graphProbe';
import { FrameGovernor, motionEdgeLimit, type MotionLevel } from './frameGovernor';
import { UI_LOCALE } from '../locale.ts';

interface SimNode extends GraphNode {
  x: number;
  y: number;
  vx: number;
  vy: number;
  index?: number;
  fx?: number | null;
  fy?: number | null;
}

type SimLink = SimulationLinkDatum<SimNode>;

interface SimEdge {
  source: number;
  target: number;
  kind: string;
  confidence?: string | undefined;
}

// Distinct, high-contrast palette; community id is mapped modulo length.
const COMMUNITY_COLORS = [
  '#3ee4b2', '#4ec9b0', '#c586c0', '#dcdcaa', '#ce9178', '#9cdcfe',
  '#d7ba7d', '#4fc1ff', '#b5cea8', '#f48771', '#c8c8c8', '#e2c08d',
  '#6a9955', '#d16969', '#808080', '#7ca4cb',
];
const communityPalettes = new Map<string, string[]>();

function colorFor(communityId: number): string {
  if (communityId < 0) return '#666';
  const theme = themeById(document.documentElement.dataset.axTheme ?? 'ax');
  let palette = communityPalettes.get(theme.id);
  if (!palette) {
    palette = COMMUNITY_COLORS.map((base) => theme.colorScheme === 'light' ? ensureTextContrast(base, theme.bgPanel, 3) : base);
    communityPalettes.set(theme.id, palette);
  }
  return palette[communityId % palette.length]!;
}

function dashFor(confidence?: string): number[] {
  switch (confidence) {
    case 'inferred':
      return [4, 3];
    case 'ambiguous':
      return [1, 3];
    default:
      return []; // extracted → solid
  }
}

const GRAPH_NODE_STEPS = [50, 100, 150, 200, 300, 400, 600] as const;
const DEFAULT_STEP_INDEX = 1; // 100 nodes

/** World-space radius from graph degree; zooming in scales it up. */
function nodeRadius(degree: number): number {
  return Math.min(2.5 + Math.sqrt(degree) * 0.6, 12);
}

/** Obsidian slider units are large; this maps them onto canvas pixels. */
const WORLD_UNIT = 0.3;

function visualRadius(n: { kind: string; degree: number }): number {
  if (n.kind === 'domain') return 12;
  if (n.kind === 'flow') return 8;
  if (n.kind === 'step') return 5.5;
  // File badges need room for their two- to four-letter label.
  if (FILE_KINDS.has(n.kind)) return Math.max(nodeRadius(n.degree), 6);
  return nodeRadius(n.degree);
}

function clusterRadius(n: number): number {
  return 4 * Math.sqrt(Math.max(1, n));
}

/** Theme colours and the motion preference the canvas draws with. */
type CanvasPalette = { accent: string; highlightInk: string; text: string; mono: string; reduceMotion: boolean };

const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)';

function readCanvasPalette(): CanvasPalette {
  const style = getComputedStyle(document.documentElement);
  return {
    accent: style.getPropertyValue('--accent').trim() || '#7c4dff',
    highlightInk: style.getPropertyValue('--text-hi').trim() || '#fff',
    text: style.getPropertyValue('--text').trim() || '#e6e6e6',
    // Canvas fonts cannot read CSS variables: resolve the stack here, or the
    // label font silently falls back and measured widths no longer match.
    mono: style.getPropertyValue('--font-mono').trim() || 'monospace',
    reduceMotion: window.matchMedia?.(REDUCED_MOTION_QUERY).matches ?? false,
  };
}

type GraphDetail = {
  maxIterations: number;
  maxEdgesDrawn: number;
  showLabels: boolean;
};

function detailForNodeLimit(limit: number): GraphDetail {
  if (limit <= 100) {
    return { maxIterations: 220, maxEdgesDrawn: 350, showLabels: true };
  }
  if (limit <= 150) {
    return { maxIterations: 280, maxEdgesDrawn: 500, showLabels: true };
  }
  if (limit <= 200) {
    return { maxIterations: 340, maxEdgesDrawn: 700, showLabels: true };
  }
  if (limit <= 300) {
    return { maxIterations: 420, maxEdgesDrawn: 1000, showLabels: false };
  }
  if (limit <= 400) {
    return { maxIterations: 500, maxEdgesDrawn: 1400, showLabels: false };
  }
  return { maxIterations: 600, maxEdgesDrawn: 2000, showLabels: false };
}

const DEFAULT_LIMIT = GRAPH_NODE_STEPS[DEFAULT_STEP_INDEX];

function useNarrowViewport(maxWidth = 768) {
  const [narrow, setNarrow] = useState(
    () => typeof window !== 'undefined' && window.matchMedia(`(max-width: ${maxWidth}px)`).matches,
  );
  useEffect(() => {
    const mq = window.matchMedia(`(max-width: ${maxWidth}px)`);
    const onChange = () => setNarrow(mq.matches);
    mq.addEventListener('change', onChange);
    return () => mq.removeEventListener('change', onChange);
  }, [maxWidth]);
  return narrow;
}

const MARKER_MS = 3000;
/** Overlap between live queries so a node written during a request is not missed. */
const LIVE_SINCE_SLACK_MS = 2000;

/**
 * The Command Center Graph page (crates/ax-web/web-ui/src/pages/Graph.tsx at
 * 6acb9d2b), restored as the Architecture map of the admin. Only the data
 * source changed: graphApi.ts serves the original calls from `ax_graph`.
 * See docs/specs/architecture-restore/SPEC.md before changing behaviour.
 */
export default function GraphView({ toolbarStart }: { toolbarStart?: ReactNode } = {}) {
  const theme = useTheme();
  useEffect(() => { requestDraw(); }, [theme.id]);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const simNodesRef = useRef<SimNode[]>([]);
  const simEdgesRef = useRef<SimEdge[]>([]);
  const idIndexRef = useRef<Map<string, number>>(new Map());
  const sparksRef = useRef<Map<string, number>>(new Map());
  const liveSinceRef = useRef(Date.now());
  const sparkRafRef = useRef<number | null>(null);
  const rafRef = useRef<number | null>(null);
  const runningRef = useRef(false);
  const iterationsRef = useRef(0);
  const settledRef = useRef(false);
  const abortRef = useRef<null | (() => void)>(null);
  /**
   * Bumped by every full load (live, as-of, domain) and on unmount. An async
   * load or live merge captures it before awaiting and drops its result when
   * it changed, so a slow old response cannot overwrite the current graph.
   */
  const loadGenRef = useRef(0);
  const transformRef = useRef({ scale: 1, offsetX: 0, offsetY: 0 });
  const draggingRef = useRef<{ node: SimNode | null; panning: boolean; lastX: number; lastY: number }>({
    node: null,
    panning: false,
    lastX: 0,
    lastY: 0,
  });
  const hoverRef = useRef<SimNode | null>(null);
  /** Domain view: the small card beside the clicked node; draw() keeps it pinned there. */
  const domainPopRef = useRef<HTMLDivElement | null>(null);
  /** Where a pan started, so a click on empty canvas can close the card. */
  const panStartRef = useRef<{ x: number; y: number } | null>(null);
  const pinchRef = useRef<{ active: boolean; dist: number; midX: number; midY: number }>({
    active: false,
    dist: 0,
    midX: 0,
    midY: 0,
  });
  const matchRef = useRef<Set<string> | null>(null);
  const hideNonMatchesRef = useRef(false);
  const detailRef = useRef<GraphDetail>(detailForNodeLimit(DEFAULT_LIMIT));
  // Paces the layout animation to the machine (see frameGovernor.ts).
  const governorRef = useRef(new FrameGovernor());
  const labelWidthsRef = useRef<LabelWidths | null>(null);
  const simRef = useRef<Simulation<SimNode, SimLink> | null>(null);
  const [settings, setSettings] = useState<GraphSettings>(() => loadGraphSettings());
  const settingsRef = useRef(settings);
  settingsRef.current = settings;
  const [settingsOpen, setSettingsOpen] = useState(false);
  useEffect(() => {
    if (!settingsOpen) return;
    const onDown = (e: PointerEvent) => {
      const target = e.target as Element | null;
      if (target?.closest('.graph-settings, .graph-settings-toggle')) return;
      setSettingsOpen(false);
    };
    document.addEventListener('pointerdown', onDown, true);
    return () => document.removeEventListener('pointerdown', onDown, true);
  }, [settingsOpen]);
  // The communities rail is open unless the viewer closed it.
  const [railState, setRailState] = usePersistedString('graph-rail', 'open');
  const railOpen = railState !== 'closed';
  const visibleRef = useRef<{ nodes: Set<number>; edges: Set<number> } | null>(null);
  const neighborsRef = useRef<NeighborIndex>([]);
  const highlightRef = useRef<Highlight>({ nodes: new Set(), edges: new Set() });

  const [stepIndex, setStepIndex] = usePersistedNumber(
    'graph-node-step',
    DEFAULT_STEP_INDEX,
    0,
    GRAPH_NODE_STEPS.length - 1,
  );
  const limit: number = GRAPH_NODE_STEPS[stepIndex] ?? DEFAULT_LIMIT;
  const [asOfMs, setAsOfMs] = useState<number | null>(null);
  /** The slider's position while it moves; the snapshot loads once it rests. */
  const [asOfDraft, setAsOfDraft] = useState<number | null>(null);
  useEffect(() => {
    if (asOfDraft === asOfMs) return;
    const t = setTimeout(() => setAsOfMs(asOfDraft), AS_OF_COMMIT_MS);
    return () => clearTimeout(t);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only a slider move commits
  }, [asOfDraft]);


  const [meta, setMeta] = useState<GraphStreamMeta | null>(null);
  const [system, setSystem] = useState(() => loadString('graph-system', ''));
  const [systems, setSystems] = useState<{ origin: string; node_count: number }[]>([]);
  const [loadedNodes, setLoadedNodes] = useState(0);
  const [edgeCount, setEdgeCount] = useState(0);
  const [legendNodes, setLegendNodes] = useState<GraphNode[]>([]);
  const [loading, setLoading] = useState(true);
  const [loadDone, setLoadDone] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<string | null>(null);
  const selectedRef = useRef(selected);
  selectedRef.current = selected;
  /** When the current selection was made; the ring pulses a few times from here. */
  const selectedAtRef = useRef(0);
  /** Read once per theme or motion change, not on every frame. */
  const paletteRef = useRef<CanvasPalette | null>(null);
  const [search, setSearch] = useState('');
  const [kindFilter, setKindFilter] = useState('');
  const [communityFilter, setCommunityFilter] = useState('');
  const [matchCount, setMatchCount] = useState<number | null>(null);
  const [exportFormat, setExportFormat] = useState('json');
  const [exportBusy, setExportBusy] = useState(false);
  const [exportErr, setExportErr] = useState<string | null>(null);
  const [exportSummary, setExportSummary] = useState<string | null>(null);
  const [exportCopied, setExportCopied] = useState(false);
  const isMobile = useNarrowViewport();
  const [viewMode, setViewMode] = useState<'structure' | 'domain'>('structure');
  const asOfSupported = viewMode !== 'domain' && system === '';
  const [insights, setInsights] = useState<GraphInsights | null>(null);
  const [domainOverlay, setDomainOverlay] = useState<DomainOverlay | null>(null);
  const [selectedDomain, setSelectedDomain] = useState<DomainOverlayNode | null>(null);
  // Mount or swap of the domain card: draw once so it is pinned beside its node.
  useEffect(() => { if (selectedDomain) requestDraw(); }, [selectedDomain]);
  const viewModeRef = useRef(viewMode);
  viewModeRef.current = viewMode;
  const [liveNotice, setLiveNotice] = useState<string | null>(null);

  const EXPORT_FORMATS = [
    { id: 'json', label: 'JSON' },
    { id: 'dot', label: 'DOT' },
    { id: 'graphml', label: 'GraphML' },
    { id: 'gexf', label: 'GEXF' },
    { id: 'cypher', label: 'Cypher' },
    { id: 'mermaid', label: 'Mermaid' },
    { id: 'plantuml', label: 'PlantUML' },
  ] as const;

  const textExportFormats = new Set(['mermaid', 'plantuml', 'cypher', 'dot']);

  async function fetchExportBlob(): Promise<{
    blob: Blob;
    text: string | null;
    filename: string;
    summary: string;
  }> {
    const res = await fetchGraphExport({ format: exportFormat, limit, ...(system ? { origin: system } : {}) });
    const summaryParts: string[] = [];
    summaryParts.push(`${res.nodes} nodes · ${res.edges} edges`);
    summaryParts.push(`density limit ${limit}`);
    if (res.truncated) summaryParts.push('truncated');
    if (kindFilter || communityFilter || search.trim()) {
      summaryParts.push('export is density slice (canvas filters not applied)');
    }
    const text = textExportFormats.has(exportFormat) ? res.content : null;
    return {
      blob: new Blob([res.content], { type: res.contentType }),
      text,
      filename: res.filename,
      summary: summaryParts.join(' · '),
    };
  }

  async function downloadExport() {
    setExportBusy(true);
    setExportErr(null);
    setExportCopied(false);
    try {
      const { blob, filename, summary } = await fetchExportBlob();
      setExportSummary(summary);
      const href = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = href;
      a.download = filename;
      a.click();
      URL.revokeObjectURL(href);
    } catch (e) {
      setExportErr(e instanceof Error ? e.message : 'Export failed');
    } finally {
      setExportBusy(false);
    }
  }

  async function copyExport() {
    setExportBusy(true);
    setExportErr(null);
    setExportCopied(false);
    try {
      const { text, summary } = await fetchExportBlob();
      if (text == null) throw new Error('Copy is only available for Mermaid, PlantUML, Cypher, and DOT');
      await navigator.clipboard.writeText(text);
      setExportSummary(summary);
      setExportCopied(true);
      window.setTimeout(() => setExportCopied(false), 2000);
    } catch (e) {
      setExportErr(e instanceof Error ? e.message : 'Copy failed');
    } finally {
      setExportBusy(false);
    }
  }

  useEffect(() => {
    detailRef.current = detailForNodeLimit(limit);
  }, [limit]);

  function resetGraphState() {
    if (rafRef.current != null) cancelAnimationFrame(rafRef.current);
    rafRef.current = null;
    runningRef.current = false;
    simRef.current?.stop();
    simRef.current = null;
    visibleRef.current = null;
    neighborsRef.current = [];
    highlightRef.current = { nodes: new Set(), edges: new Set() };
    iterationsRef.current = 0;
    settledRef.current = false;
    simNodesRef.current = [];
    simEdgesRef.current = [];
    idIndexRef.current = new Map();
    matchRef.current = null;
    hideNonMatchesRef.current = false;
    transformRef.current = { scale: 1, offsetX: 0, offsetY: 0 };
    hoverRef.current = null;
  }

  function addNodes(batch: GraphNode[]) {
    const wrap = wrapRef.current;
    const w = wrap?.clientWidth ?? 800;
    const h = wrap?.clientHeight ?? 600;
    const nodes = simNodesRef.current;
    const idIndex = idIndexRef.current;
    const fresh = batch.filter((n) => !idIndex.has(n.id));
    // Obsidian-style start: every node begins in one tight cluster at the
    // center and the simulation spreads it out.
    const total = nodes.length + fresh.length;
    const seeds = seedCluster(total, w / 2, h / 2, clusterRadius(total));
    for (const n of fresh) {
      const p = seeds[nodes.length]!;
      nodes.push({ ...n, x: p.x, y: p.y, vx: 0, vy: 0 });
      idIndex.set(n.id, nodes.length - 1);
    }
  }

  function addEdges(batch: GraphEdge[]) {
    const idIndex = idIndexRef.current;
    const edges = simEdgesRef.current;
    for (const e of batch) {
      const s = idIndex.get(e.source);
      const t = idIndex.get(e.target);
      if (s != null && t != null && s !== t) {
        edges.push({ source: s, target: t, kind: e.kind, confidence: e.confidence });
      }
    }
  }

  /** Load the local graph as it was at `at` (graph history). */
  function loadAsOf(at: number) {
    let cancelled = false;
    loadGenRef.current += 1;
    if (abortRef.current) abortRef.current();
    abortRef.current = null;
    resetGraphState();
    setMeta(null);
    setLegendNodes([]);
    setLoadedNodes(0);
    setEdgeCount(0);
    setLoadDone(false);
    setLoading(true);
    setError(null);
    fetchGraphAsOf(at, limit)
      .then((payload) => {
        if (cancelled) return;
        addNodes(payload.nodes);
        addEdges(payload.edges);
        setLoadedNodes(simNodesRef.current.length);
        setEdgeCount(simEdgesRef.current.length);
        setLegendNodes(payload.nodes);
        if (payload.systems) setSystems(payload.systems);
        setMeta({
          total_nodes: payload.total_nodes,
          truncated: payload.truncated,
          node_count: payload.nodes.length,
          edge_count: payload.edges.length,
          systems: payload.systems,
        });
        ensureSimulation();
        setLoadDone(true);
        setLoading(false);
      })
      .catch((e: Error) => {
        if (!cancelled) {
          setError(e.message);
          setLoading(false);
          setLoadDone(true);
        }
      });
    abortRef.current = () => {
      cancelled = true;
    };
  }

  function load(recompute = false) {
    if (graphSource({ asOfMs, viewMode, system }) !== 'live') return;
    liveSinceRef.current = Date.now() - LIVE_SINCE_SLACK_MS;
    if (abortRef.current) abortRef.current();
    loadGenRef.current += 1;
    resetGraphState();
    setMeta(null);
    setLegendNodes([]);
    setLoadedNodes(0);
    setEdgeCount(0);
    setLoadDone(false);
    setMatchCount(null);
    setLoading(true);
    setError(null);

    abortRef.current = streamGraph(
      { limit, recompute, origin: system },
      {
        onMeta: (m) => {
          setMeta(m);
          if (m.systems) setSystems(m.systems);
        },
        onNodes: (batch) => {
          addNodes(batch);
          setLoadedNodes(simNodesRef.current.length);
          setLegendNodes((prev) => prev.concat(batch));
          ensureSimulation();
        },
        onEdges: (batch) => {
          addEdges(batch);
          setEdgeCount(simEdgesRef.current.length);
          ensureSimulation();
        },
        onDone: () => {
          setLoading(false);
          setLoadDone(true);
          // Ensure at least one settle pass happens for tiny graphs that
          // finished before the loop noticed there was anything to do.
          ensureSimulation();
        },
        onError: (e) => {
          setLoading(false);
          setError(e.message || 'Failed to load the graph');
        },
      },
    );
  }

  /** Add nodes and edges that appeared on the server without resetting layout or camera. */
  async function mergeLive() {
    if (!acceptsLiveMerge({ asOfMs, viewMode: viewModeRef.current, system }) || loading) return;
    const requestedAt = Date.now();
    const gen = loadGenRef.current;
    let payload;
    try {
      const [top, recent] = await Promise.all([fetchGraph({ limit, origin: system }), fetchRecentGraph(liveSinceRef.current)]);
      const topIds = new Set(top.nodes.map((n) => n.id));
      payload = {
        nodes: top.nodes.concat(recent.nodes.filter((n) => !topIds.has(n.id))),
        edges: top.edges.concat(recent.edges),
      };
    } catch {
      return;
    }
    // A reload, a new system or limit, or a switch to another view started meanwhile.
    if (gen !== loadGenRef.current) return;
    liveSinceRef.current = requestedAt - LIVE_SINCE_SLACK_MS;
    const idIndex = idIndexRef.current;
    const added = payload.nodes.filter((n) => !idIndex.has(n.id));
    const nodes = simNodesRef.current;
    const edges = simEdgesRef.current;
    const pos = (id: string) => {
      const i = idIndex.get(id);
      return i == null ? null : nodes[i];
    };
    const { scale, offsetX, offsetY } = transformRef.current;
    const wrap = wrapRef.current;
    const viewCenter = {
      x: ((wrap?.clientWidth ?? 800) / 2 - offsetX) / scale,
      y: ((wrap?.clientHeight ?? 600) / 2 - offsetY) / scale,
    };
    for (const n of added) {
      const link = payload.edges.find((e) => (e.source === n.id && pos(e.target)) || (e.target === n.id && pos(e.source)));
      const anchor = link ? pos(link.source === n.id ? link.target : link.source)! : viewCenter;
      const jitter = () => (Math.random() - 0.5) * 60;
      nodes.push({ ...n, x: anchor.x + jitter(), y: anchor.y + jitter(), vx: 0, vy: 0 });
      idIndex.set(n.id, nodes.length - 1);
    }
    const known = new Set(edges.map((e) => `${e.source}>${e.target}>${e.kind}`));
    const newEdges = payload.edges.filter((e) => {
      const s = idIndex.get(e.source);
      const t = idIndex.get(e.target);
      const key = `${s}>${t}>${e.kind}`;
      if (s == null || t == null || known.has(key)) return false;
      known.add(key);
      return true;
    });
    if (!added.length && !newEdges.length) return;
    addEdges(newEdges);
    setLoadedNodes(nodes.length);
    setEdgeCount(edges.length);
    if (added.length) setLegendNodes((prev) => prev.concat(added));
    const { spark, summary } = planSparks(added.map((n) => n.id));
    const now = performance.now();
    for (const id of spark) sparksRef.current.set(id, now);
    if (summary != null) {
      setLiveNotice(`${summary} new nodes`);
      window.setTimeout(() => setLiveNotice(null), MARKER_MS);
    }
    ensureSimulation(0.25);
    runSparks();
  }

  function runSparks() {
    if (sparkRafRef.current != null || sparksRef.current.size === 0) return;
    const tick = () => {
      const now = performance.now();
      for (const [id, t0] of sparksRef.current) if (now - t0 > MARKER_MS) sparksRef.current.delete(id);
      requestDraw();
      sparkRafRef.current = sparksRef.current.size ? requestAnimationFrame(tick) : null;
    };
    sparkRafRef.current = requestAnimationFrame(tick);
  }

  useLive('graph', () => void mergeLive());

  useEffect(
    () => () => {
      if (sparkRafRef.current != null) cancelAnimationFrame(sparkRafRef.current);
    },
    [],
  );

  // `fromTop`: fit the width and start at the top, for a tall map (the
  // Domain view) whose labels would collide if all of it were squeezed in.
  function frameLaidOutGraph(fromTop = false) {
    const nodes = simNodesRef.current;
    const canvas = canvasRef.current;
    if (!nodes.length || !canvas) return;
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const n of nodes) {
      minX = Math.min(minX, n.x);
      maxX = Math.max(maxX, n.x);
      minY = Math.min(minY, n.y);
      maxY = Math.max(maxY, n.y);
    }
    const dpr = window.devicePixelRatio || 1;
    const w = canvas.width / dpr;
    const h = canvas.height / dpr;
    const gw = Math.max(120, maxX - minX + 160);
    const gh = Math.max(80, maxY - minY + 120);
    if (fromTop) {
      // Labels are drawn at a fixed screen size and the layout spaces them for
      // zoom 1, so the outline opens at zoom 1 from the top left; it pans.
      transformRef.current = { scale: 1, offsetX: 24 - minX, offsetY: 24 - minY };
      return;
    }
    const scale = Math.min(1.6, Math.max(0.35, Math.min(w / gw, h / gh)));
    transformRef.current = {
      scale,
      offsetX: w / 2 - ((minX + maxX) / 2) * scale,
      offsetY: h / 2 - ((minY + maxY) / 2) * scale,
    };
  }

  async function loadDomain() {
    if (abortRef.current) abortRef.current();
    abortRef.current = null;
    const gen = ++loadGenRef.current;
    resetGraphState();
    setMeta(null);
    setLegendNodes([]);
    setLoadedNodes(0);
    setEdgeCount(0);
    setLoadDone(false);
    setMatchCount(null);
    setSelected(null);
    setSelectedDomain(null);
    setLoading(true);
    setError(null);
    detailRef.current = { maxIterations: 0, maxEdgesDrawn: 4000, showLabels: true };
    try {
      const overlay = await fetchDomainGraph();
      // The user switched view or reloaded while the overlay was in flight.
      if (gen !== loadGenRef.current) return;
      setDomainOverlay(overlay);
      const laid = layoutDomainGraph(overlay);
      const wrap = wrapRef.current;
      const w = wrap?.clientWidth ?? 800;
      const h = wrap?.clientHeight ?? 600;
      const nodes: SimNode[] = laid.map((n) => ({
        id: n.id,
        name: n.name,
        kind: n.kind,
        file_path: '',
        community_id: n.community_id,
        community_label: n.kind,
        degree: n.kind === 'domain' ? 16 : n.kind === 'flow' ? 9 : 4,
        x: n.x || w / 2,
        y: n.y || h / 2,
        vx: 0,
        vy: 0,
      }));
      simNodesRef.current = nodes;
      const idIndex = new Map<string, number>();
      nodes.forEach((n, i) => idIndex.set(n.id, i));
      idIndexRef.current = idIndex;
      const edges: SimEdge[] = [];
      for (const e of domainDisplayEdges(overlay)) {
        const s = idIndex.get(e.source);
        const t = idIndex.get(e.target);
        if (s != null && t != null && s !== t) {
          edges.push({ source: s, target: t, kind: e.kind, confidence: 'extracted' });
        }
      }
      simEdgesRef.current = edges;
      setLegendNodes(nodes);
      setLoadedNodes(nodes.length);
      setEdgeCount(edges.length);
      setMeta({
        total_nodes: nodes.length,
        truncated: false,
        node_count: nodes.length,
        edge_count: edges.length,
      });
      settledRef.current = true;
      iterationsRef.current = 9999;
      frameLaidOutGraph(true);
      requestDraw();
      setLoadDone(true);
      setLoading(false);
    } catch (e) {
      if (gen !== loadGenRef.current) return;
      setError(e instanceof Error ? e.message : 'Failed to load domain overlay');
      setDomainOverlay({ version: 1, nodes: [], edges: [] });
      setLoading(false);
      setLoadDone(true);
    }
  }

  useEffect(() => {
    const source = graphSource({ asOfMs, viewMode, system });
    if (source === 'domain') {
      void loadDomain();
    } else {
      setSelectedDomain(null);
      if (source === 'as-of' && asOfMs != null) loadAsOf(asOfMs);
      else load();
    }
    return () => {
      if (abortRef.current) abortRef.current();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [limit, viewMode, system, asOfMs]);

  useEffect(() => {
    let cancelled = false;
    fetchInsights()
      .then((data) => {
        if (!cancelled) setInsights(data);
      })
      .catch(() => {
        /* share/readonly or empty index — onboard falls back to the loaded slice */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  // Communities named after where their code lives, largest first (communityNames.ts).
  const communityLegend = useMemo(
    () => nameCommunities(legendNodes).map((c) => ({ ...c, label: c.name, color: colorFor(c.id) })),
    [legendNodes, theme.id],
  );

  /** File types present among the file and doc nodes, for the legend. */
  const fileTypeOptions = useMemo(() => {
    const seen = new Map<string, FileType>();
    for (const n of legendNodes) {
      const ft = fileTypeOfNode(n);
      if (ft && !seen.has(ft.id)) seen.set(ft.id, ft);
    }
    return [...seen.values()].sort((a, b) => a.name.localeCompare(b.name));
  }, [legendNodes]);

  const kindOptions = useMemo(() => {
    return Array.from(new Set(legendNodes.map((n) => n.kind))).sort();
  }, [legendNodes]);

  const railCommunities = useMemo(() => {
    const totals = new Map((insights?.communities ?? []).map((c) => [c.communityId, c.size] as const));
    return communityLegend.map((c) => ({ ...c, total: totals.get(c.id) }));
  }, [insights, communityLegend]);

  const onboardGods = useMemo(() => {
    if (insights?.godNodes?.length) {
      return insights.godNodes.slice(0, 8).map((g) => ({
        id: g.nodeId,
        name: g.name,
        kind: g.kind,
        degree: g.degree,
      }));
    }
    return [...legendNodes]
      .filter((n) => n.kind !== 'doc' && n.kind !== 'domain' && n.kind !== 'flow' && n.kind !== 'step')
      .sort((a, b) => b.degree - a.degree)
      .slice(0, 8)
      .map((n) => ({ id: n.id, name: n.name, kind: n.kind, degree: n.degree }));
  }, [insights, legendNodes]);

  const onboardQuestions = useMemo(() => {
    if (insights?.suggestedQuestions?.length) return insights.suggestedQuestions;
    return suggestedQuestionsFromGraph(
      onboardGods.map((g) => g.name),
      railCommunities.map((c) => c.name),
    );
  }, [insights, onboardGods, railCommunities]);

  // Recenter the viewport on a single node without changing zoom too much.
  function centerOnNode(node: SimNode) {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const dpr = window.devicePixelRatio || 1;
    const w = canvas.width / dpr;
    const h = canvas.height / dpr;
    const scale = Math.max(1.2, Math.min(transformRef.current.scale, 3));
    transformRef.current = { scale, offsetX: w / 2 - node.x * scale, offsetY: h / 2 - node.y * scale };
  }

  function applySearch(term: string, kind: string, community: string) {
    const q = term.trim().toLowerCase();
    const nodes = simNodesRef.current;
    if (!q && !kind && !community) {
      matchRef.current = null;
      setMatchCount(null);
      requestDraw();
      return;
    }
    const communityId = community ? Number(community) : null;
    const matches = nodes.filter((n) => {
      const nameHit = !q || n.name.toLowerCase().includes(q) || n.id.toLowerCase().includes(q);
      const kindHit = !kind || n.kind === kind;
      const communityHit = communityId == null || n.community_id === communityId;
      return nameHit && kindHit && communityHit;
    });
    matchRef.current = new Set(matches.map((n) => n.id));
    hideNonMatchesRef.current = !!kind || !!community;
    setMatchCount(matches.length);
    if (matches.length === 1) {
      setSelected(matches[0]!.id);
      centerOnNode(matches[0]!);
    }
    requestDraw();
  }

  function worldRadius(n: SimNode): number {
    return visualRadius(n) * settingsRef.current.nodeSize;
  }

  // Visible set (settings filters) plus the neighbor index used for hover.
  const visibleEdgeListRef = useRef<number[]>([]);
  function applyFilters() {
    const nodes = simNodesRef.current;
    const edges = simEdgesRef.current;
    const r = filterGraph(nodes, edges, settingsRef.current);
    visibleRef.current = { nodes: r.nodes, edges: new Set(r.edges) };
    visibleEdgeListRef.current = r.edges;
    neighborsRef.current = buildNeighbors(nodes.length, r.edges.map((i) => edges[i]!));
    updateHighlight();
  }

  function updateHighlight() {
    const hovered = hoverRef.current;
    const idx = hovered ? idIndexRef.current.get(hovered.id) ?? null : null;
    const local = highlightFor(idx, neighborsRef.current);
    const list = visibleEdgeListRef.current;
    highlightRef.current = { nodes: local.nodes, edges: new Set([...local.edges].map((i) => list[i]!)) };
  }

  function setHover(hit: SimNode | null) {
    if (hit === hoverRef.current) return;
    hoverRef.current = hit;
    if (wrapRef.current) wrapRef.current.dataset.hover = hit?.name ?? '';
    updateHighlight();
    requestDraw();
  }

  // Start (or reheat) the d3-force simulation over the visible nodes.
  function ensureSimulation(alpha = 1) {
    if (viewModeRef.current === 'domain') {
      markGraphSettled(wrapRef.current, true);
      requestDraw();
      return;
    }
    const canvas = canvasRef.current;
    if (!canvas) return;
    applyFilters();
    const vis = visibleRef.current!;
    const all = simNodesRef.current;
    const edges = simEdgesRef.current;
    const simNodes = all.filter((_, i) => vis.nodes.has(i));
    const degree = new Map<SimNode, number>();
    const links: SimLink[] = [];
    for (const i of vis.edges) {
      const a = all[edges[i]!.source]!;
      const b = all[edges[i]!.target]!;
      degree.set(a, (degree.get(a) ?? 0) + 1);
      degree.set(b, (degree.get(b) ?? 0) + 1);
      links.push({ source: a, target: b });
    }
    const p = forceParams(settingsRef.current);
    const dpr = window.devicePixelRatio || 1;
    const cx = canvas.width / dpr / 2;
    const cy = canvas.height / dpr / 2;
    let sim = simRef.current;
    if (!sim) {
      sim = forceSimulation<SimNode, SimLink>().alphaDecay(0.0228).velocityDecay(0.4);
      sim.on('tick', onSimTick);
      // The last moving frame may have been drawn light; the rest is drawn in full.
      sim.on('end', () => {
        markGraphSettled(wrapRef.current, true);
        requestDraw();
      });
      simRef.current = sim;
    }
    const endDegree = (end: SimNode | string | number) => degree.get(end as SimNode) ?? 1;
    sim
      .nodes(simNodes)
      .force('charge', forceManyBody<SimNode>().strength(p.charge).distanceMax(900))
      .force(
        'link',
        forceLink<SimNode, SimLink>(links)
          .distance(p.linkDistance * WORLD_UNIT)
          .strength((l: SimLink) => p.linkStrength / Math.min(endDegree(l.source), endDegree(l.target))),
      )
      .force('x', forceX<SimNode>(cx).strength(p.center))
      .force('y', forceY<SimNode>(cy).strength(p.center))
      .force('collide', forceCollide<SimNode>((n: SimNode) => worldRadius(n) + 14).strength(0.9));
    markGraphSettled(wrapRef.current, false);
    governorRef.current.start();
    sim.alpha(Math.max(sim.alpha(), alpha)).restart();
  }

  // One animated frame of the layout. On a slow machine the governor adds
  // layout steps, so the map settles in about the same time as on a fast one,
  // and the frame is drawn lighter while the nodes move.
  function onSimTick() {
    const g = governorRef.current;
    const sim = simRef.current;
    g.frame(performance.now());
    const extra = g.extraTicks();
    if (sim && extra > 0) {
      const t = performance.now();
      sim.tick(extra);
      g.recordTicks(performance.now() - t, extra);
    }
    const t = performance.now();
    draw(g.level);
    g.recordDraw(performance.now() - t);
  }

  // Obsidian "Animate": collapse everything back into the start cluster.
  function animateFromCluster() {
    const canvas = canvasRef.current;
    const nodes = simNodesRef.current;
    if (!canvas || !nodes.length) return;
    const dpr = window.devicePixelRatio || 1;
    const seeds = seedCluster(nodes.length, canvas.width / dpr / 2, canvas.height / dpr / 2, clusterRadius(nodes.length));
    nodes.forEach((n, i) => {
      n.x = seeds[i]!.x;
      n.y = seeds[i]!.y;
      n.vx = 0;
      n.vy = 0;
    });
    ensureSimulation(1);
  }

  function dragNodeTo(node: SimNode, x: number, y: number) {
    node.x = x;
    node.y = y;
    if (viewModeRef.current === 'domain') {
      requestDraw();
      return;
    }
    node.fx = x;
    node.fy = y;
    simRef.current?.alphaTarget(0.3).restart();
  }

  function releaseDraggedNode(node: SimNode | null) {
    if (!node) return;
    node.fx = null;
    node.fy = null;
    simRef.current?.alphaTarget(0);
  }

  // Schedule a single redraw (used for hover/drag/pan/zoom once the layout is
  // settled and the animation loop has stopped).
  function requestDraw() {
    if (rafRef.current != null) return;
    rafRef.current = requestAnimationFrame(() => {
      rafRef.current = null;
      draw();
    });
  }

  /**
   * The selected node, in its own shape: a breathing accent halo, a glowing
   * outline just outside the node, a dashed outline turning clockwise and a
   * dotted outline further out turning counter-clockwise. On selection the
   * outer outlines close in from wide (the lock-on). Sizes are screen pixels,
   * whatever the zoom.
   */
  function drawSelection(
    ctx: CanvasRenderingContext2D,
    n: SimNode,
    scale: number,
    accent: string,
    ink: string,
    look: { lock: number; orbit: number; glow: number },
  ) {
    // A file with a known type is drawn as its page badge, not its kind shape.
    const shape = fileTypeOfNode(n) ? 'page' : shapeFor(n.kind);
    const r = worldRadius(n);
    // Half the shape's width in world units; the domain plate has a fixed size.
    const extent = shape === 'roundRect' ? 13 : r * 1.2;
    const outline = (gapPx: number, widthPx: number, dash: number[] | null, dashOffset = 0) => {
      const f = (extent + gapPx / scale) / extent;
      const unit = 1 / (scale * f);
      ctx.save();
      ctx.translate(n.x, n.y);
      ctx.scale(f, f);
      ctx.beginPath();
      traceShape(ctx, shape, 0, 0, r);
      ctx.lineWidth = widthPx * unit;
      ctx.lineJoin = 'round';
      ctx.lineCap = 'round';
      if (dash) {
        ctx.setLineDash(dash.map((d) => d * unit));
        ctx.lineDashOffset = dashOffset * unit;
      }
      ctx.stroke();
      ctx.restore();
    };
    // Halo: the node's shape, grown and filled with a breathing accent wash.
    {
      const f = (extent + (7 + look.glow * 3) / scale) / extent;
      ctx.save();
      ctx.translate(n.x, n.y);
      ctx.scale(f, f);
      ctx.beginPath();
      traceShape(ctx, shape, 0, 0, r);
      ctx.fillStyle = accent;
      ctx.globalAlpha = 0.14 + look.glow * 0.14;
      ctx.fill();
      ctx.restore();
    }
    ctx.strokeStyle = accent;
    // Inner outline with a strong breathing glow, stroked twice so it burns.
    ctx.save();
    ctx.shadowColor = accent;
    ctx.shadowBlur = 10 + look.glow * 24;
    outline(3.5, 2.5, null);
    ctx.globalAlpha = 0.6 + look.glow * 0.4;
    outline(3.5, 2.5, null);
    ctx.restore();
    // Middle outline: long dashes that turn clockwise.
    ctx.save();
    ctx.globalAlpha = 0.9 * (1 - look.lock * 0.6);
    ctx.shadowColor = accent;
    ctx.shadowBlur = 6;
    outline(10 + look.lock * 18, 2.5, [14, 9], -look.orbit * 23 * 8);
    ctx.restore();
    // Outer dotted outline in the highlight ink: dots of 3.5 px every 9 px,
    // turning counter-clockwise; it closes in from wide on selection.
    const period = 9;
    ctx.save();
    ctx.strokeStyle = ink;
    ctx.globalAlpha = 0.95 * (1 - look.lock * 0.7);
    outline(18 + look.lock * 34, 3.5, [0.01, period], look.orbit * period * 16);
    ctx.restore();
  }

  /**
   * A file or doc node: a page with a folded corner in its file type's colour,
   * with the type's short label (TS, RS, MD, …) once the badge is big enough
   * on screen to read it. Leaves the page path traced for the ring strokes.
   */
  function drawFileBadge(
    ctx: CanvasRenderingContext2D,
    n: SimNode,
    r: number,
    ft: FileType,
    hoverInk: string | null,
    scale: number,
    mono: string,
  ) {
    ctx.beginPath();
    traceShape(ctx, 'page', n.x, n.y, r);
    ctx.fillStyle = ft.color;
    ctx.fill();
    if (hoverInk) {
      ctx.lineWidth = 2 / scale;
      ctx.strokeStyle = hoverInk;
      ctx.stroke();
    }
    // The fold: a darker triangle in the top-right corner (matches 'page').
    const hw = r * 0.8;
    const hh = r * 1.05;
    const f = r * 0.55;
    const a = ctx.globalAlpha;
    ctx.beginPath();
    ctx.moveTo(n.x + hw - f, n.y - hh);
    ctx.lineTo(n.x + hw - f, n.y - hh + f);
    ctx.lineTo(n.x + hw, n.y - hh + f);
    ctx.closePath();
    ctx.fillStyle = '#000000';
    ctx.globalAlpha = a * 0.3;
    ctx.fill();
    ctx.globalAlpha = a;
    const chars = ft.label.length;
    const px = r * (chars <= 2 ? 0.78 : chars === 3 ? 0.6 : 0.47);
    if (px * scale < 5) return;
    ctx.font = `700 ${px}px ${mono}`;
    ctx.fillStyle = badgeInk(ft.color);
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(ft.label, n.x, n.y + r * 0.2);
    ctx.textAlign = 'start';
    ctx.textBaseline = 'alphabetic';
  }

  function drawArrow(ctx: CanvasRenderingContext2D, a: SimNode, b: SimNode, size: number) {
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    const len = Math.hypot(dx, dy) || 1;
    const ux = dx / len;
    const uy = dy / len;
    const tipX = b.x - ux * worldRadius(b);
    const tipY = b.y - uy * worldRadius(b);
    ctx.beginPath();
    ctx.moveTo(tipX, tipY);
    ctx.lineTo(tipX - ux * size - uy * size * 0.5, tipY - uy * size + ux * size * 0.5);
    ctx.lineTo(tipX - ux * size + uy * size * 0.5, tipY - uy * size - ux * size * 0.5);
    ctx.closePath();
    ctx.fill();
  }

  // Everything is drawn in world space, so zooming in makes nodes, links, and
  // labels bigger (Obsidian behavior).
  function draw(motion: MotionLevel = 0) {
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const dpr = window.devicePixelRatio || 1;
    const w = canvas.width / dpr;
    const h = canvas.height / dpr;
    const { scale, offsetX, offsetY } = transformRef.current;
    const s = settingsRef.current;
    const palette = (paletteRef.current ??= readCanvasPalette());
    const { accent, highlightInk, reduceMotion } = palette;

    ctx.save();
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, w, h);
    ctx.setTransform(dpr * scale, 0, 0, dpr * scale, dpr * offsetX, dpr * offsetY);

    const nodes = simNodesRef.current;
    const edges = simEdgesRef.current;
    const vis = viewModeRef.current === 'domain' ? null : visibleRef.current;
    const match = matchRef.current;
    const hideNonMatches = hideNonMatchesRef.current;
    const isMatch = (n: SimNode) => match == null || match.has(n.id);
    const hovering = hoverRef.current != null;
    const hi = highlightRef.current;
    const detail = detailRef.current;
    const edgeLimit = motionEdgeLimit(detail.maxEdgesDrawn, motion);
    const edgeStride = edges.length > edgeLimit ? Math.ceil(edges.length / edgeLimit) : 1;
    // Edges are gathered per style and stroked once per style: a few strokes a
    // frame instead of one per edge. Highlighted edges go last, on top.
    const EDGE = 'rgba(140,140,160,0.35)';
    const EDGE_DIM = 'rgba(140,140,160,0.06)';
    const labelWidths = (labelWidthsRef.current ??= new LabelWidths((text, px) => {
      ctx.save();
      ctx.font = `${px}px ${palette.mono}`;
      const w = ctx.measureText(text).width;
      ctx.restore();
      return w;
    }));
    const LABEL_PX = labelPx(scale);
    const batches = new Map<string, { color: string; dash: number[]; lines: number[]; arrows: SimNode[] }>();
    const arrows = s.arrows && motion < 2;
    for (let ei = 0; ei < edges.length; ei++) {
      if (vis && !vis.edges.has(ei)) continue;
      const e = edges[ei]!;
      const a = nodes[e.source];
      const b = nodes[e.target];
      if (!a || !b) continue;
      const highlight = hi.edges.has(ei);
      const aMatch = isMatch(a);
      const bMatch = isMatch(b);
      if (hideNonMatches && match != null && (!aMatch || !bMatch)) continue;
      const dimmed = (!hideNonMatches && match != null && !aMatch && !bMatch) || (hovering && !highlight);
      if (ei % edgeStride !== 0 && !highlight && match == null) continue;
      const color = highlight ? accent : dimmed ? EDGE_DIM : EDGE;
      // While nodes move, dashes are left out; they cost more than they show.
      const dash = motion > 0 && !highlight ? [] : dashFor(e.confidence);
      const key = `${highlight ? 2 : dimmed ? 0 : 1}|${dash.join(',')}`;
      let batch = batches.get(key);
      if (!batch) batches.set(key, (batch = { color, dash, lines: [], arrows: [] }));
      if (e.kind === 'contains_flow') {
        // Domain view outline: down the domain's spine, then across to the flow.
        batch.lines.push(a.x, a.y, a.x, b.y, a.x, b.y, b.x, b.y);
      } else if (e.kind === 'flow_step' && a.kind === 'flow') {
        // From the end of the flow's label, which sits on the same row.
        const from = a.x + worldRadius(a) + (14 + labelWidths.width(a.name, LABEL_PX)) / scale;
        batch.lines.push(Math.min(from, b.x - worldRadius(b)), a.y, b.x, b.y);
        batch.arrows.push(a, b);
      } else {
        batch.lines.push(a.x, a.y, b.x, b.y);
        if (arrows || e.kind === 'flow_step') batch.arrows.push(a, b);
      }
    }
    ctx.lineWidth = (s.linkThickness * 0.7) / scale;
    for (const key of [...batches.keys()].sort()) {
      const batch = batches.get(key)!;
      ctx.setLineDash(batch.dash);
      ctx.strokeStyle = batch.color;
      ctx.beginPath();
      const l = batch.lines;
      for (let i = 0; i < l.length; i += 4) {
        ctx.moveTo(l[i]!, l[i + 1]!);
        ctx.lineTo(l[i + 2]!, l[i + 3]!);
      }
      ctx.stroke();
      if (batch.arrows.length) {
        ctx.setLineDash([]);
        ctx.fillStyle = batch.color;
        for (let i = 0; i < batch.arrows.length; i += 2) drawArrow(ctx, batch.arrows[i]!, batch.arrows[i + 1]!, (5 * s.linkThickness) / scale);
      }
    }
    ctx.setLineDash([]);

    const fadeAlpha = labelAlpha(scale, s.textFadeThreshold);
    ctx.font = `10px ${palette.mono}`;
    const labels: (LabelBox & { n: SimNode; alpha: number })[] = [];
    for (let i = 0; i < nodes.length; i++) {
      if (vis && !vis.nodes.has(i)) continue;
      const n = nodes[i]!;
      const domainKind = n.kind === 'domain' || n.kind === 'flow' || n.kind === 'step';
      const r = worldRadius(n);
      const isDoc = n.kind === 'doc';
      const matched = isMatch(n);
      if (hideNonMatches && match != null && !matched) continue;
      const inHover = hi.nodes.has(i);
      const dimmed = (!hideNonMatches && match != null && !matched) || (hovering && !inHover);
      ctx.globalAlpha = dimmed ? 0.15 : 1;
      ctx.beginPath();
      const base = groupColor(n, s.groups) ?? (isDoc ? '#e0b341' : colorFor(n.community_id));
      const fill = n === hoverRef.current ? accent : base;
      const ft = fileTypeOfNode(n);
      if (ft) {
        drawFileBadge(ctx, n, r, ft, n === hoverRef.current ? accent : null, scale, palette.mono);
        traceShape(ctx, 'page', n.x, n.y, r);
      } else {
        const shape = shapeFor(n.kind);
        traceShape(ctx, shape, n.x, n.y, r);
        if (isHollow(shape)) {
          ctx.lineWidth = hollowWidth(r);
          ctx.strokeStyle = fill;
          ctx.stroke();
        } else {
          ctx.fillStyle = fill;
          ctx.fill();
        }
      }
      if (!dimmed && n.shared) {
        ctx.lineWidth = 2.5 / scale;
        ctx.strokeStyle = '#e0b341';
        ctx.stroke();
      }
      if (!dimmed && n.selected) {
        ctx.lineWidth = 2 / scale;
        ctx.strokeStyle = highlightInk;
        ctx.stroke();
      }
      if (!dimmed && n.id === selectedRef.current) {
        ctx.lineWidth = 1.5 / scale;
        ctx.strokeStyle = highlightInk;
        ctx.stroke();
      }
      const labelFocus =
        n === hoverRef.current || (hovering && inHover) || n.id === selectedRef.current || (match != null && matched);
      let alpha = labelFocus || domainKind || s.labels ? 1 : fadeAlpha;
      // While nodes move on a slow machine, only the labels in focus are drawn.
      if (motion > 0 && !labelFocus && !domainKind) alpha = 0;
      if (dimmed) alpha = labelFocus ? alpha : 0;
      if (alpha > 0.01) {
        // Domains and flows read as an outline: their label sits to the right.
        const beside = n.kind === 'domain' || n.kind === 'flow';
        const half = n.kind === 'domain' ? 13 : r * 1.2;
        const sx = beside ? (n.x + half) * scale + offsetX + 8 : n.x * scale + offsetX;
        // The selected node's label clears its selection rings.
        const ringGap = n.id === selectedRef.current ? 22 : 0;
        const sy = beside ? n.y * scale + offsetY - LABEL_PX * 0.62 : (n.y + r) * scale + offsetY + LABEL_PX * 0.2 + ringGap;
        if (sx > -200 && sx < w + 200 && sy > -20 && sy < h + 20) {
          const tw = labelWidths.width(n.name, LABEL_PX);
          labels.push({ n, alpha, x: beside ? sx : sx - tw / 2, y: sy, w: tw, h: LABEL_PX * 1.3, priority: (labelFocus ? 1e6 : 0) + n.degree });
        }
      }
    }

    const sel = selectedRef.current == null ? undefined : idIndexRef.current.get(selectedRef.current);
    const selNode = sel == null ? null : nodes[sel];
    if (selNode && (!vis || vis.nodes.has(sel!))) {
      drawSelection(ctx, selNode, scale, accent, highlightInk, selectionLook(performance.now() - selectedAtRef.current, reduceMotion));
    }

    const now = performance.now();
    for (const [id, t0] of sparksRef.current) {
      const i = idIndexRef.current.get(id);
      const phase = sparkPhase(now - t0);
      if (i == null || !phase || (vis && !vis.nodes.has(i))) continue;
      const n = nodes[i]!;
      const base = worldRadius(n);
      ctx.strokeStyle = accent;
      ctx.lineWidth = 2 / scale;
      for (const ring of reduceMotion ? phase.rings.slice(0, 1) : phase.rings) {
        ctx.globalAlpha = ring.alpha;
        ctx.beginPath();
        ctx.arc(n.x, n.y, base + (6 + (reduceMotion ? 0.3 : ring.grow) * 36) / scale, 0, Math.PI * 2);
        ctx.stroke();
      }
      if (phase.core > 0) {
        ctx.globalAlpha = phase.core * 0.85;
        ctx.fillStyle = accent;
        ctx.beginPath();
        ctx.arc(n.x, n.y, base + 2 / scale, 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.globalAlpha = 1;
    }

    // Labels in screen space at a fixed size; overlapping ones are skipped.
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.font = `${LABEL_PX}px ${palette.mono}`;
    ctx.textAlign = 'center';
    ctx.textBaseline = 'top';
    ctx.fillStyle = palette.text;
    for (const i of placeLabels(labels)) {
      const l = labels[i]!;
      ctx.globalAlpha = l.alpha;
      ctx.fillText(l.n.name, l.x + l.w / 2, l.y);
    }
    ctx.textBaseline = 'alphabetic';
    ctx.globalAlpha = 1;
    ctx.textAlign = 'start';

    for (const [id, t0] of sparksRef.current) {
      const i = idIndexRef.current.get(id);
      if (i == null || (vis && !vis.nodes.has(i))) continue;
      const m = edgeMarker(nodes[i]!.x * scale + offsetX, nodes[i]!.y * scale + offsetY, w, h, 14);
      if (!m) continue;
      const left = MARKER_MS - (now - t0);
      ctx.globalAlpha = Math.max(0, Math.min(1, left / 500));
      ctx.fillStyle = accent;
      ctx.save();
      ctx.translate(m.x, m.y);
      ctx.rotate(m.angle);
      ctx.beginPath();
      ctx.moveTo(8, 0);
      ctx.lineTo(-6, -6);
      ctx.lineTo(-6, 6);
      ctx.closePath();
      ctx.fill();
      ctx.restore();
    }
    ctx.globalAlpha = 1;
    ctx.restore();
    pinDomainPopover(w, h);
  }

  // The card follows its node through pans and zooms; it flips to the other
  // side when it would leave the map.
  function pinDomainPopover(w: number, h: number) {
    const el = domainPopRef.current;
    if (!el) return;
    const i = selectedRef.current == null ? undefined : idIndexRef.current.get(selectedRef.current);
    const n = i == null ? null : simNodesRef.current[i];
    if (!n) {
      el.style.visibility = 'hidden';
      return;
    }
    const { scale, offsetX, offsetY } = transformRef.current;
    const sx = n.x * scale + offsetX;
    const sy = n.y * scale + offsetY;
    const gap = 14;
    const cw = el.offsetWidth;
    const ch = el.offsetHeight;
    let left = sx + gap;
    if (left + cw > w - 8) left = sx - gap - cw;
    let top = sy + gap;
    if (top + ch > h - 8) top = sy - gap - ch;
    el.style.left = `${Math.max(8, Math.min(left, w - cw - 8))}px`;
    el.style.top = `${Math.max(8, Math.min(top, h - ch - 8))}px`;
    el.style.visibility = 'visible';
  }

  function closeDomainPopover() {
    setSelectedDomain(null);
    setSelected(null);
  }

  // Canvas sizing to device pixels.
  useEffect(() => {
    const canvas = canvasRef.current;
    const wrap = wrapRef.current;
    if (!canvas || !wrap) return;
    const resize = () => {
      const dpr = window.devicePixelRatio || 1;
      canvas.width = wrap.clientWidth * dpr;
      canvas.height = wrap.clientHeight * dpr;
      canvas.style.width = `${wrap.clientWidth}px`;
      canvas.style.height = `${wrap.clientHeight}px`;
      draw();
    };
    resize();
    const ro = new ResizeObserver(resize);
    ro.observe(wrap);
    return () => ro.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Re-read theme colours and the motion preference when either changes.
  useEffect(() => {
    const refresh = () => {
      paletteRef.current = null;
      requestDraw();
    };
    window.addEventListener(THEME_CHANGED, refresh);
    const mq = window.matchMedia?.(REDUCED_MOTION_QUERY);
    mq?.addEventListener('change', refresh);
    return () => {
      window.removeEventListener(THEME_CHANGED, refresh);
      mq?.removeEventListener('change', refresh);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Redraw while a node is selected: the selection keeps moving for as long as
  // it lasts. About 30 frames a second is smooth for the slow orbit and halves
  // the cost on a big map; under reduced motion it is drawn once and holds.
  useEffect(() => {
    selectedAtRef.current = performance.now();
    if (!selected || (paletteRef.current ??= readCanvasPalette()).reduceMotion) {
      requestDraw();
      return;
    }
    let raf = 0;
    let last = 0;
    const tick = (now: number) => {
      if (now - last >= 32) {
        last = now;
        requestDraw();
      }
      raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selected]);

  function showSelection() {
    const idx = selected == null ? undefined : idIndexRef.current.get(selected);
    const node = idx == null ? null : simNodesRef.current[idx];
    if (!node) return;
    centerOnNode(node);
    requestDraw();
  }

  useEffect(() => {
    exposeGraphNodes(wrapRef.current, () => {
      const canvas = canvasRef.current;
      if (!canvas) return [];
      const vis = viewModeRef.current === 'domain' ? null : visibleRef.current;
      return screenNodes(
        simNodesRef.current.map((n, i) => ({ n, i })),
        ({ n, i }) => (vis && !vis.nodes.has(i) ? null : { key: n.name, x: n.x, y: n.y }),
        transformRef.current,
        canvas.getBoundingClientRect(),
      );
    });
  }, []);

  useEffect(() => {
    saveGraphSettings(settings);
    ensureSimulation(0.3);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [settings]);

  // Re-run the search when the term, kind filter, or completed dataset changes.
  useEffect(() => {
    applySearch(search, kindFilter, communityFilter);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [search, kindFilter, communityFilter, loadDone]);

  useEffect(() => {
    return () => {
      if (rafRef.current != null) cancelAnimationFrame(rafRef.current);
      simRef.current?.stop();
      if (abortRef.current) abortRef.current();
      loadGenRef.current += 1;
    };
  }, []);

  function toWorld(clientX: number, clientY: number): { x: number; y: number } {
    const canvas = canvasRef.current!;
    const rect = canvas.getBoundingClientRect();
    const { scale, offsetX, offsetY } = transformRef.current;
    const px = clientX - rect.left;
    const py = clientY - rect.top;
    return { x: (px - offsetX) / scale, y: (py - offsetY) / scale };
  }

  function nodeAt(clientX: number, clientY: number, extraSlop = 0): SimNode | null {
    const { x, y } = toWorld(clientX, clientY);
    const nodes = simNodesRef.current;
    const match = matchRef.current;
    const hideNonMatches = hideNonMatchesRef.current;
    const { scale } = transformRef.current;
    const vis = viewModeRef.current === 'domain' ? null : visibleRef.current;
    for (let i = nodes.length - 1; i >= 0; i--) {
      const n = nodes[i]!;
      if (vis && !vis.nodes.has(i)) continue;
      if (hideNonMatches && match != null && !match.has(n.id)) continue;
      const r = worldRadius(n) + (2 + extraSlop) / scale;
      if ((n.x - x) ** 2 + (n.y - y) ** 2 <= r * r) return n;
    }
    return null;
  }

  function onPointerDown(ev: React.PointerEvent) {
    if (ev.button !== 0) return;
    ev.currentTarget.setPointerCapture(ev.pointerId);
    const touchSlop = ev.pointerType === 'touch' ? 12 : 0;
    const n = nodeAt(ev.clientX, ev.clientY, touchSlop);
    panStartRef.current = n ? null : { x: ev.clientX, y: ev.clientY };
    draggingRef.current = {
      node: n,
      panning: !n,
      lastX: ev.clientX,
      lastY: ev.clientY,
    };
  }

  function onPointerMove(ev: React.PointerEvent) {
    const drag = draggingRef.current;
    if (drag.node) {
      const { x, y } = toWorld(ev.clientX, ev.clientY);
      dragNodeTo(drag.node, x, y);
    } else if (drag.panning) {
      transformRef.current.offsetX += ev.clientX - drag.lastX;
      transformRef.current.offsetY += ev.clientY - drag.lastY;
      drag.lastX = ev.clientX;
      drag.lastY = ev.clientY;
      requestDraw();
    } else if (ev.pointerType === 'mouse') {
      setHover(nodeAt(ev.clientX, ev.clientY));
    }
  }

  function endPointerDrag(ev: React.PointerEvent) {
    const drag = draggingRef.current;
    releaseDraggedNode(drag.node);
    if (drag.node) {
      const moved = Math.abs(ev.clientX - drag.lastX) + Math.abs(ev.clientY - drag.lastY);
      if (moved < (ev.pointerType === 'touch' ? 16 : 8)) {
        setSelected(drag.node.id);
        if (viewModeRef.current === 'domain' && domainOverlay) {
          setSelectedDomain(domainOverlay.nodes.find((n) => n.id === drag.node!.id) ?? null);
        }
      }
    } else if (viewModeRef.current === 'domain' && panStartRef.current) {
      // A click on empty canvas, not a pan, closes the domain card.
      const start = panStartRef.current;
      if (Math.abs(ev.clientX - start.x) + Math.abs(ev.clientY - start.y) < 4) closeDomainPopover();
    }
    panStartRef.current = null;
    draggingRef.current = { node: null, panning: false, lastX: 0, lastY: 0 };
    if (ev.currentTarget.hasPointerCapture(ev.pointerId)) {
      ev.currentTarget.releasePointerCapture(ev.pointerId);
    }
    requestDraw();
  }

  function onWheel(ev: React.WheelEvent) {
    ev.preventDefault();
    const canvas = canvasRef.current!;
    const rect = canvas.getBoundingClientRect();
    const px = ev.clientX - rect.left;
    const py = ev.clientY - rect.top;
    const t = transformRef.current;
    const factor = ev.deltaY < 0 ? 1.1 : 1 / 1.1;
    const newScale = Math.min(10, Math.max(0.15, t.scale * factor));
    t.offsetX = px - ((px - t.offsetX) * newScale) / t.scale;
    t.offsetY = py - ((py - t.offsetY) * newScale) / t.scale;
    t.scale = newScale;
    requestDraw();
  }

  function onTouchStart(ev: React.TouchEvent) {
    if (ev.touches.length === 2) {
      ev.preventDefault();
      const [a, b] = [ev.touches[0]!, ev.touches[1]!];
      pinchRef.current = {
        active: true,
        dist: Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY),
        midX: (a.clientX + b.clientX) / 2,
        midY: (a.clientY + b.clientY) / 2,
      };
      draggingRef.current = { node: null, panning: false, lastX: 0, lastY: 0 };
    } else if (ev.touches.length === 1) {
      ev.preventDefault();
      const touch = ev.touches[0]!;
      const n = nodeAt(touch.clientX, touch.clientY, 16);
      draggingRef.current = { node: n, panning: !n, lastX: touch.clientX, lastY: touch.clientY };
    }
  }

  function onTouchMove(ev: React.TouchEvent) {
    if (ev.touches.length === 2 && pinchRef.current.active) {
      ev.preventDefault();
      const [a, b] = [ev.touches[0]!, ev.touches[1]!];
      const newDist = Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
      const midX = (a.clientX + b.clientX) / 2;
      const midY = (a.clientY + b.clientY) / 2;
      const canvas = canvasRef.current;
      if (!canvas) return;
      const rect = canvas.getBoundingClientRect();
      const px = midX - rect.left;
      const py = midY - rect.top;
      const t = transformRef.current;
      const factor = newDist / (pinchRef.current.dist || 1);
      const newScale = Math.min(10, Math.max(0.15, t.scale * factor));
      t.offsetX = px - ((px - t.offsetX) * newScale) / t.scale;
      t.offsetY = py - ((py - t.offsetY) * newScale) / t.scale;
      t.offsetX += midX - pinchRef.current.midX;
      t.offsetY += midY - pinchRef.current.midY;
      t.scale = newScale;
      pinchRef.current.dist = newDist;
      pinchRef.current.midX = midX;
      pinchRef.current.midY = midY;
      requestDraw();
    } else if (ev.touches.length === 1 && !pinchRef.current.active) {
      ev.preventDefault();
      const touch = ev.touches[0]!;
      const drag = draggingRef.current;
      if (drag.node) {
        const { x, y } = toWorld(touch.clientX, touch.clientY);
        dragNodeTo(drag.node, x, y);
      } else if (drag.panning) {
        transformRef.current.offsetX += touch.clientX - drag.lastX;
        transformRef.current.offsetY += touch.clientY - drag.lastY;
        drag.lastX = touch.clientX;
        drag.lastY = touch.clientY;
        requestDraw();
      }
    }
  }

  function onTouchEnd(ev: React.TouchEvent) {
    if (ev.touches.length < 2) {
      pinchRef.current.active = false;
    }
    if (ev.touches.length === 0) {
      const drag = draggingRef.current;
      releaseDraggedNode(drag.node);
      if (drag.node) {
        const touch = ev.changedTouches[0];
        if (touch) {
          const moved = Math.abs(touch.clientX - drag.lastX) + Math.abs(touch.clientY - drag.lastY);
          if (moved < 16) {
            setSelected(drag.node.id);
            if (viewModeRef.current === 'domain' && domainOverlay) {
              setSelectedDomain(domainOverlay.nodes.find((n) => n.id === drag.node!.id) ?? null);
            }
          }
        }
      }
      draggingRef.current = { node: null, panning: false, lastX: 0, lastY: 0 };
      requestDraw();
    }
  }

  const nodesShown = loadedNodes;
  const totalNodes = meta?.total_nodes ?? 0;
  const moreRef = useRef<HTMLDetailsElement>(null);
  useEffect(() => {
    // The More menu closes on a click outside it or on Escape, like a menu.
    const close = (e: Event) => {
      const el = moreRef.current;
      if (!el?.open) return;
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !el.contains(e.target as Node)) el.open = false;
    };
    document.addEventListener('pointerdown', close);
    document.addEventListener('keydown', close);
    return () => {
      document.removeEventListener('pointerdown', close);
      document.removeEventListener('keydown', close);
    };
  }, []);
  const loadingPct =
    meta && meta.node_count > 0 ? Math.round((loadedNodes / meta.node_count) * 100) : 0;

  return (
    <div className="graph-page">
      <div className="graph-toolbar">
        <div className="graph-toolbar-left">
          {toolbarStart ?? <strong>Graph</strong>}
          <div className="graph-mode-toggle" role="tablist" aria-label="Graph view">
            <button
              type="button"
              role="tab"
              aria-selected={viewMode === 'structure'}
              className={viewMode === 'structure' ? 'active' : ''}
              onClick={() => setViewMode('structure')}
            >
              Structure
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={viewMode === 'domain'}
              className={viewMode === 'domain' ? 'active' : ''}
              onClick={() => setViewMode('domain')}
            >
              Domain
            </button>
          </div>
          {systems.some((item) => item.origin) && (
            <label className="graph-limit">
              System:
              <SettingsSelect
                value={system}
                onChange={(e) => {
                  setSystem(e.target.value);
                  saveString('graph-system', e.target.value);
                }}
              >
                {systems.map((item) => (
                  <option key={item.origin || 'local'} value={item.origin}>
                    {item.origin ? item.origin : 'This system'} ({item.node_count})
                  </option>
                ))}
              </SettingsSelect>
            </label>
          )}
          {meta && (
            <span
              className="graph-meta"
              title={`${meta.truncated ? 'The best-connected nodes, up to the density limit.' : 'Every node.'}${meta.palette === 'project' ? ' Colour = project.' : ''}`}
            >
              {nodesShown.toLocaleString(UI_LOCALE)} of {totalNodes.toLocaleString(UI_LOCALE)} nodes · {edgeCount.toLocaleString(UI_LOCALE)} edges
            </span>
          )}
        </div>
        <MobileControls className="graph-toolbar-right" title="Graph controls">
          <input
            type="search"
            className="graph-search"
            placeholder="Search nodes…"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
          {viewMode === 'structure' && (
          <label className="graph-limit">
            Kind:
            <SettingsSelect value={kindFilter} onChange={(e) => setKindFilter(e.target.value)}>
              <option value="">all</option>
              {kindOptions.map((k) => (
                <option key={k} value={k}>{k}</option>
              ))}
            </SettingsSelect>
          </label>
          )}
          {isMobile && (
            <label className="graph-limit">
              {meta?.palette === 'project' ? 'Project:' : 'Community:'}
              <SettingsSelect value={communityFilter} onChange={(e) => setCommunityFilter(e.target.value)}>
                <option value="">all</option>
                {communityLegend.map((c) => (
                  <option key={c.id} value={c.id}>{c.label}</option>
                ))}
              </SettingsSelect>
            </label>
          )}
          {matchCount != null && (
            <span className="graph-meta">{matchCount} match{matchCount === 1 ? '' : 'es'}</span>
          )}
          {viewMode === 'structure' && (
          <label className="graph-density" title="Lower density loads fewer nodes and edges for smoother interaction">
            <span className="graph-density-label">Density</span>
            <input
              type="range"
              className="graph-density-slider"
              min={0}
              max={GRAPH_NODE_STEPS.length - 1}
              step={1}
              value={stepIndex}
              onChange={(e) => setStepIndex(Number(e.target.value))}
            />
            <span className="graph-density-value">{limit} nodes</span>
          </label>
          )}
          <details className="graph-more" ref={moreRef}>
            <summary className="btn-secondary" title="Time travel, export and recompute">More</summary>
            <div className="graph-more-panel">
          {viewMode === 'structure' && (
          <>
          <label
            className="graph-density"
            title={
              asOfSupported
                ? 'Show graph versions valid at this time (from graph history)'
                : 'Graph history covers this project only, in the structure view'
            }
          >
            <span className="graph-density-label">As of</span>
            <input
              type="range"
              className="graph-density-slider"
              min={0}
              max={100}
              step={1}
              disabled={!asOfSupported}
              value={sliderFromAsOf(asOfSupported ? asOfDraft : null, Date.now())}
              onChange={(e) => setAsOfDraft(asOfFromSlider(Number(e.target.value), Date.now()))}
            />
            <span className="graph-density-value">
              {!asOfSupported || asOfDraft == null ? 'now' : new Date(asOfDraft).toLocaleDateString(UI_LOCALE)}
            </span>
          </label>
          {stepIndex >= 5 && (
            <span className="graph-meta graph-density-hint">High density — browser may lag</span>
          )}
          <label
            className="graph-limit graph-export"
            title="Exports the density slice (top nodes by degree, same limit as the canvas). Kind/community/search filters are canvas-only. Full interactive HTML: ax export graph --format html"
          >
            Export:
            <SettingsSelect
              value={exportFormat}
              onChange={(e) => setExportFormat(e.target.value)}
              disabled={exportBusy}
            >
              {EXPORT_FORMATS.map((f) => (
                <option key={f.id} value={f.id}>
                  {f.label}
                </option>
              ))}
            </SettingsSelect>
          </label>
          {textExportFormats.has(exportFormat) && (
            <button
              type="button"
              className="btn-secondary"
              disabled={exportBusy || loading}
              onClick={() => void copyExport()}
              title="Copy export text to clipboard"
            >
              {exportCopied ? 'Copied' : 'Copy'}
            </button>
          )}
          <button
            type="button"
            className="btn-secondary"
            disabled={exportBusy || loading}
            onClick={() => void downloadExport()}
          >
            {exportBusy ? 'Exporting…' : 'Download'}
          </button>
          </>
          )}
          <button type="button" className="btn-secondary" onClick={() => (viewMode === 'domain' ? void loadDomain() : load(true))}>
            {viewMode === 'domain' ? 'Reload overlay' : 'Recompute communities'}
          </button>
            </div>
          </details>
        </MobileControls>
      </div>
      {(exportErr || exportSummary) && (
        <div
          className={`graph-export-err${exportErr ? '' : ' graph-export-summary'}`}
          role={exportErr ? 'alert' : 'status'}
        >
          {exportErr ?? exportSummary}
        </div>
      )}

      <div className="graph-body">
        {viewMode === 'structure' && !isMobile && railOpen && (
          <GraphRail
            communities={railCommunities}
            godNodes={onboardGods}
            questions={onboardQuestions}
            activeCommunity={communityFilter}
            activeNode={selected}
            palette={meta?.palette === 'project' ? 'project' : 'community'}
            kinds={kindOptions}
            onSelectCommunity={(id) => setCommunityFilter(id)}
            onFocusGod={(id) => {
              setSelected(id);
              const node = simNodesRef.current.find((n) => n.id === id);
              if (node) {
                centerOnNode(node);
                requestDraw();
              }
            }}
          />
        )}
        <div
          className="graph-canvas-wrap"
          ref={wrapRef}
          style={{ touchAction: 'none' }}
          onPointerDown={onPointerDown}
          onPointerMove={onPointerMove}
          onPointerUp={endPointerDrag}
          onPointerCancel={endPointerDrag}
          onWheel={onWheel}
          onTouchStart={onTouchStart}
          onTouchMove={onTouchMove}
          onTouchEnd={onTouchEnd}
        >
          <canvas ref={canvasRef} className="graph-canvas" />
          {liveNotice && (
            <div className="graph-live-notice live-new" role="status" data-chase={liveNotice}>
              {liveNotice}
            </div>
          )}
          {loading && (
            <div className="graph-overlay">
              <Spinner /> {viewMode === 'domain' ? 'Loading domain overlay…' : `Streaming graph… ${meta ? `${loadingPct}%` : ''}`}
            </div>
          )}
          {error && <div className="graph-overlay state-msg"><strong>Error</strong> {error}</div>}
          {!loading && !error && loadDone && loadedNodes === 0 && viewMode === 'structure' && (
            <div className="graph-overlay">No nodes — run <code>ax index</code> first.</div>
          )}
          {!loading && !error && loadDone && loadedNodes === 0 && viewMode === 'domain' && (
            <div className="graph-overlay graph-overlay-wide">
              No entry points found yet. ax builds this map from the call graph; run <code>ax index</code> first.
            </div>
          )}
          {viewMode === 'domain' && selectedDomain && (
            <DomainPopover
              ref={domainPopRef}
              node={selectedDomain}
              onClose={closeDomainPopover}
              onShowCode={(id, name) => {
                setSelectedDomain(null);
                setViewMode('structure');
                setSearch(name);
                setSelected(id);
              }}
            />
          )}
          {viewMode === 'structure' && (
            <div className="graph-canvas-tools" onPointerDown={(e) => e.stopPropagation()}>
              {!isMobile && (
                <button
                  type="button"
                  className={`btn-secondary${railOpen ? ' active' : ''}`}
                  aria-pressed={railOpen}
                  title={railOpen ? 'Hide the communities panel' : 'Show the communities panel'}
                  onClick={() => setRailState(railOpen ? 'closed' : 'open')}
                >
                  {railOpen ? 'Hide panel' : 'Communities'}
                </button>
              )}
              {selected && (
                <button type="button" className="btn-secondary" title="Center the graph on the selected node" onClick={showSelection}>
                  ◎ Show selection
                </button>
              )}
              <button
                type="button"
                className={`btn-secondary graph-settings-toggle${settingsOpen ? ' active' : ''}`}
                aria-label="Graph settings"
                aria-expanded={settingsOpen}
                onClick={() => setSettingsOpen((v) => !v)}
              >
                ⚙ Settings
              </button>
            </div>
          )}
          {viewMode === 'structure' && settingsOpen && (
            <GraphSettingsPanel
              settings={settings}
              onChange={setSettings}
              onAnimate={animateFromCluster}
              onClose={() => setSettingsOpen(false)}
            />
          )}
          {(viewMode === 'domain' || isMobile || !railOpen) && (
          <div className={`graph-legend${viewMode === 'structure' ? ' graph-legend--bottom' : ''}`}>
            <div className="graph-legend-title">{viewMode === 'domain' ? 'Domain kinds' : meta?.palette === 'project' ? 'Projects' : 'Communities'}</div>
            {viewMode === 'domain' ? (
              <>
                {(['domain', 'flow', 'step'] as const).map((k) => (
                  <div key={k} className="graph-legend-row"><KindGlyph kind={k} color={colorFor(0)} /> {k}</div>
                ))}
                {domainOverlay && loadedNodes > 0 && (
                  <div className="graph-domain-source" role="status">
                    {domainOverlay.generated ? (
                      <span title="Areas of the code, their entry points and what those call first, in call order. Updates with the index.">
                        <strong>Built by ax</strong> from the call graph
                      </span>
                    ) : (
                      <span><strong>Saved map</strong> · <code>.ax/domain-graph.json</code></span>
                    )}
                    {domainOverlay.note && <span className="graph-domain-note">{domainOverlay.note}</span>}
                  </div>
                )}
              </>
            ) : (
              communityLegend.map((c) => (
                <div
                  key={c.id}
                  className={`graph-legend-row${communityFilter === String(c.id) ? ' active' : ''}`}
                  style={{ cursor: 'pointer' }}
                  role="button"
                  aria-pressed={communityFilter === String(c.id)}
                  {...clickableRowProps(() => setCommunityFilter((prev) => (prev === String(c.id) ? '' : String(c.id))))}
                >
                  <span className="graph-legend-swatch" style={{ background: c.color }} />
                  <span className="graph-legend-label">{c.label}</span>
                </div>
              ))
            )}
            {viewMode === 'structure' && (
              <>
                <div className="graph-legend-title" style={{ marginTop: 8 }}>Edges</div>
                <div className="graph-legend-row"><span className="graph-legend-line solid" /> extracted</div>
                <div className="graph-legend-row"><span className="graph-legend-line dashed" /> inferred</div>
                <div className="graph-legend-row"><span className="graph-legend-line dotted" /> ambiguous</div>
                <div className="graph-legend-title" style={{ marginTop: 8 }}>Nodes</div>
                {kindOptions.map((k) => (
                  <div
                    key={k}
                    className={`graph-legend-row${kindFilter === k ? ' active' : ''}`}
                    style={{ cursor: 'pointer' }}
                    role="button"
                    aria-pressed={kindFilter === k}
                    {...clickableRowProps(() => setKindFilter((prev) => (prev === k ? '' : k)))}
                  >
                    <KindGlyph kind={k} color={k === 'doc' ? '#e0b341' : 'var(--text-dim)'} /> {k.replace('_', ' ')}
                  </div>
                ))}
                {fileTypeOptions.length > 0 && (
                  <>
                    <div className="graph-legend-title" style={{ marginTop: 8 }}>File types</div>
                    {fileTypeOptions.map((ft) => (
                      <div key={ft.id} className="graph-legend-row"><FileTypeGlyph type={ft} /> {ft.name}</div>
                    ))}
                  </>
                )}
                {meta?.palette === 'project' && (
                  <>
                    <div className="graph-legend-row">white ring · this workspace</div>
                    <div className="graph-legend-row">gold ring · shared hash</div>
                  </>
                )}
              </>
            )}
          </div>
          )}
        </div>

        {viewMode === 'structure' && selected && !selected.startsWith('g') && (
          <NodeDetailPanel
            nodeId={selected}
            variant={isMobile ? 'overlay' : 'blade'}
            onClose={() => setSelected(null)}
            onNavigate={(id) => setSelected(id)}
          />
        )}
        {viewMode === 'structure' && selected?.startsWith('g') && (() => {
          const idx = idIndexRef.current.get(selected);
          const node = idx == null ? null : simNodesRef.current[idx];
          if (!node) return null;
          const nodes = simNodesRef.current;
          const links = simEdgesRef.current
            .filter((e) => e.source === idx || e.target === idx)
            .map((e) => ({ node: nodes[e.source === idx ? e.target : e.source]!, kind: e.kind, out: e.source === idx }));
          const focus = (n: SimNode) => {
            setSelected(n.id);
            centerOnNode(n);
            requestDraw();
          };
          return (
            <ResizableBlade>
            <aside className="detail-panel detail-panel--blade" aria-label="Node">
              <div className="detail-header">
                <span className="detail-title">{node.name}</span>
                <button type="button" className="detail-close" onClick={() => setSelected(null)} aria-label="Close">
                  ×
                </button>
              </div>
              <div className="detail-body">
                <div className="detail-meta">
                  <div className="detail-kv"><span className="detail-key">Kind</span><span className="detail-val">{node.kind}</span></div>
                  {node.file_path && (
                    <div className="detail-kv"><span className="detail-key">File</span><span className="detail-val">{node.file_path}</span></div>
                  )}
                  {node.community_label && (
                    <div className="detail-kv"><span className="detail-key">Project</span><span className="detail-val">{node.community_label}</span></div>
                  )}
                  <div className="detail-kv"><span className="detail-key">Links</span><span className="detail-val">{node.degree}</span></div>
                </div>
                <div>
                  <div className="detail-section-title">Connections ({links.length} loaded)</div>
                  <div className="edge-list">
                    {links.map((l, i) => (
                      <button key={`${l.node.id}-${i}`} type="button" className="edge-item" onClick={() => focus(l.node)}>
                        <span className="edge-name">{l.out ? '→' : '←'} {l.node.name}</span>
                        <span className="edge-kind">{l.kind}</span>
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            </aside>
            </ResizableBlade>
          );
        })()}
      </div>
    </div>
  );
}
