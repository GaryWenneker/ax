import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from 'react';
import type { Tool } from '../api';
import Badge from '../components/Badge';
import JsonTree from '../components/JsonTree';
import Markdown from '../components/Markdown';
import {
  buildMap,
  communityNodeId,
  godNodeId,
  INSIGHTS_ARGS,
  insightsFrom,
  linkDistance,
  neighbourhood,
  REPORT_ARGS,
  reportFrom,
  type ArchitectureMap,
  type Community,
  type GodNode,
  type Insights,
  type MapLink,
  type MapNode,
} from '../architectureModel';
import { kindIcon, plainQuestion } from '../exploreModel';
import { blend, bounds, easeOutCubic, fitView, layout, seedPositions, zoomAt, type Point, type View } from '../forceLayout';
import { compact } from '../logModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useToast } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import CountUp from '../ui/CountUp';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/insight.css';

type Tab = 'map' | 'report';
type Selection = string | null;

const reducedMotion = () => typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
const ENTRANCE_MS = 1100;

/** Subsystems, the most connected symbols and surprising links, as a map and as a report. */
export function ArchitecturePage({ tools }: { tools: readonly Tool[] }) {
  const has = (name: string) => tools.some((t) => t.name === name);
  const hasInsights = has('ax_insights');
  const hasReport = has('ax_report');
  const [savedTab, setTab] = usePersistentState<Tab>('architecture:tab', 'map');
  const tab: Tab = !hasInsights ? 'report' : !hasReport ? 'map' : savedTab;
  const showRaw = useModeAllows('hardcore');
  const nav = useNavigation();
  const toast = useToast();

  const insightsQ = useQuery('ax_insights', hasInsights ? INSIGHTS_ARGS : null, { maxAgeMs: 5 * 60_000 });
  const reportQ = useQuery('ax_report', hasReport && tab === 'report' ? REPORT_ARGS : null, { maxAgeMs: 5 * 60_000 });
  const insights = useMemo(() => (insightsQ.result && !insightsQ.result.isError ? insightsFrom(insightsQ.result.structuredContent, insightsQ.result.text) : null), [insightsQ.result]);
  const report = useMemo(() => (reportQ.result && !reportQ.result.isError ? reportFrom(reportQ.result.structuredContent, reportQ.result.text) : null), [reportQ.result]);

  const active = tab === 'map' ? insightsQ : reportQ;
  const openSymbol = useCallback((name: string) => nav.go('code-symbol', name), [nav]);

  const copyReport = async () => {
    if (!report) return;
    try {
      await navigator.clipboard.writeText(report.markdown);
      toast('ok', 'Report copied as Markdown.');
    } catch {
      toast('err', 'The browser did not allow copying.');
    }
  };

  return (
    <PageShell className="page--wide arch-page">
      <PageHero
        eyebrow="Code"
        title="Architecture"
        subtitle="How the code base falls apart into subsystems, which symbols everything runs through, and which links cross the lines."
        actions={
          <div className="arch-hero-actions">
            {hasInsights && hasReport && (
              <Segmented label="View" value={tab} options={['map', 'report'] as const} onChange={setTab} render={(v) => (v === 'map' ? 'Map' : 'Report')} />
            )}
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => void active.refetch()} disabled={active.loading || active.refreshing}>
              <Icon name="refresh" className={active.refreshing ? 'ex-spin' : ''} /> Refresh
            </button>
          </div>
        }
      />

      {tab === 'map' ? (
        insightsQ.loading ? (
          <MapSkeleton />
        ) : !insights ? (
          <PageCard title="Map">
            <PageEmpty title="The architecture could not be read">
              <span className="hint">{insightsQ.result?.text.slice(0, 600) || insightsQ.error || 'No answer yet.'}</span>
            </PageEmpty>
          </PageCard>
        ) : (
          <InsightsView insights={insights} refreshing={insightsQ.refreshing} onOpen={openSymbol} onAsk={(q) => nav.go('code-explore', plainQuestion(q))} />
        )
      ) : (
        <PageCard
          title="Architecture report"
          description="Written by the environment from its current index."
          className="arch-report"
          actions={report ? <button type="button" className="btn btn-subtle btn-sm" onClick={() => void copyReport()}><Icon name="copy" /> Copy</button> : undefined}
        >
          {reportQ.loading ? <Skeleton lines={10} /> : !report || !report.markdown.trim() ? (
            <PageEmpty title="No report"><span className="hint">{reportQ.result?.text || reportQ.error || 'The environment sent no report.'}</span></PageEmpty>
          ) : (
            <div className="card-body arch-report-body">
              {report.truncated && <p className="ex-cut-note" role="note"><Icon name="info" /> Only the first part of the report arrived.</p>}
              <Markdown text={report.markdown} />
            </div>
          )}
        </PageCard>
      )}

      {showRaw && active.result && (
        <details className="admin-json ex-raw"><summary>Raw data</summary><JsonTree value={active.result.structuredContent ?? active.result.text} /></details>
      )}
    </PageShell>
  );
}

function MapSkeleton() {
  return (
    <div className="arch-layout" role="status" aria-label="Loading the architecture">
      <div className="card arch-map arch-map--loading">
        <div className="arch-loading-orbit" aria-hidden="true"><span /><span /><span /></div>
        <span className="hint">Finding the communities…</span>
      </div>
      <div className="arch-side"><div className="card"><Skeleton lines={8} /></div></div>
    </div>
  );
}

function InsightsView({ insights, refreshing, onOpen, onAsk }: { insights: Insights; refreshing: boolean; onOpen: (name: string) => void; onAsk: (q: string) => void }) {
  const map = useMemo(() => buildMap(insights), [insights]);
  const [selected, setSelected] = useState<Selection>(null);
  const [openCommunity, setOpenCommunity] = useState<number | null>(null);

  // A new answer may not have the old selection.
  useEffect(() => {
    if (selected && !map.nodes.some((n) => n.id === selected) && !map.links.some((l) => l.id === selected)) setSelected(null);
  }, [map, selected]);

  const select = useCallback((id: Selection) => {
    setSelected(id);
    const node = map.nodes.find((n) => n.id === id);
    if (node?.kind === 'community' && node.communityId !== null) setOpenCommunity(node.communityId);
  }, [map]);
  const godById = useMemo(() => new Map(insights.godNodes.map((g) => [godNodeId(g.id), g])), [insights]);
  const communityById = useMemo(() => new Map(insights.communities.map((c) => [c.id, c])), [insights]);
  const hueOf = useMemo(() => new Map(map.nodes.filter((n) => n.kind === 'community').map((n) => [n.communityId, n.hue])), [map]);
  const toggleCommunity = useCallback((id: number) => {
    setOpenCommunity((o) => (o === id ? null : id));
    if (hueOf.has(id)) setSelected(communityNodeId(id));
  }, [hueOf]);

  return (
    <>
      <div className="stat-strip arch-stats" aria-label="The graph in numbers">
        <span className="stat"><span className="stat-value num"><CountUp value={insights.numCommunities} /></span><span className="stat-label">communities</span></span>
        <span className="stat"><span className="stat-value num">{compact(insights.nodeCount)}</span><span className="stat-label">symbols</span></span>
        <span className="stat"><span className="stat-value num">{compact(insights.edgeCount)}</span><span className="stat-label">edges</span></span>
        {insights.modularity !== null && <span className="stat" title="How cleanly the graph splits into communities, 0 to 1"><span className="stat-value num">{insights.modularity.toFixed(2)}</span><span className="stat-label">modularity</span></span>}
        <span className="stat"><span className="stat-value num"><CountUp value={insights.surprising.length} /></span><span className="stat-label">surprising links</span></span>
        {refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>

      <div className="arch-layout">
        <ArchMap map={map} selected={selected} onSelect={select} />
        <div className="arch-side">
          <Detail map={map} selected={selected} godById={godById} communityById={communityById} insights={insights} onSelect={select} onOpen={onOpen} onAsk={onAsk} onClose={() => setSelected(null)} />
          <PageCard title="Communities" description={`${insights.numCommunities.toLocaleString()} found${insights.numCommunities > insights.communities.length ? `; the ${insights.communities.length.toLocaleString()} largest are listed` : ''}${map.hiddenCommunities ? `, ${map.hiddenCommunities.toLocaleString()} of them not on the map` : ''}.`} className="arch-communities">
            <CommunityList communities={insights.communities} hueOf={hueOf} open={openCommunity} onToggle={toggleCommunity} onOpen={onOpen} />
          </PageCard>
        </div>
      </div>

      <div className="arch-lower">
        <PageCard title="Most connected" description="God nodes: symbols with the most edges. Everything flows through them.">
          {insights.godNodes.length === 0 ? <PageEmpty title="None found" /> : <GodRanking gods={insights.godNodes} selected={selected} onSelect={(g) => select(godNodeId(g.id))} onOpen={onOpen} />}
        </PageCard>
        <PageCard title="Surprising links" description="Edges between communities that rarely talk to each other.">
          {insights.surprising.length === 0 ? <PageEmpty title="Nothing surprising" /> : (
            <ul className="arch-links">
              {insights.surprising.slice(0, 20).map((s, i) => {
                const [a, b] = s.sourceCommunity < s.targetCommunity ? [s.sourceCommunity, s.targetCommunity] : [s.targetCommunity, s.sourceCommunity];
                const id = `s:${a}-${b}`;
                const onMap = map.links.some((l) => l.id === id);
                const maxScore = insights.surprising[0]?.score || 1;
                return (
                  <li key={`${s.sourceId}-${s.targetId}-${i}`} style={{ animationDelay: `${Math.min(i, 12) * 30}ms` }}>
                    <button type="button" className="arch-link-row" aria-pressed={selected === id} disabled={!onMap} onClick={() => select(id)} title={onMap ? 'Show on the map' : 'Not on the map'}>
                      <span className="arch-link-names mono">
                        <span>{s.sourceName}</span>
                        <Icon name="arrow-right" />
                        <span>{s.targetName}</span>
                      </span>
                      <span className="arch-link-sub">
                        <span className="arch-dot" data-hue={hueOf.get(s.sourceCommunity) ?? -1} />{communityById.get(s.sourceCommunity)?.label ?? s.sourceModule}
                        <Icon name="arrow-both" />
                        <span className="arch-dot" data-hue={hueOf.get(s.targetCommunity) ?? -1} />{communityById.get(s.targetCommunity)?.label ?? s.targetModule}
                        <span className="arch-link-kind">{[s.kind, s.confidence].filter(Boolean).join(' · ')}</span>
                      </span>
                      <span className="arch-link-score" title={`Surprise ${s.score.toFixed(2)}`}><span style={{ width: `${Math.round((s.score / maxScore) * 100)}%` }} /></span>
                    </button>
                  </li>
                );
              })}
            </ul>
          )}
        </PageCard>
      </div>

      {insights.questions.length > 0 && (
        <PageCard title="Questions worth asking" description="Open one on the Explore page.">
          <ul className="chip-list arch-questions">
            {insights.questions.map((q, i) => (
              <li key={q} className="ex-suggest-item" style={{ animationDelay: `${i * 40}ms` }}>
                <button type="button" className="chip chip--button" onClick={() => onAsk(q)}><Icon name="compass" /> {plainQuestion(q)}</button>
              </li>
            ))}
          </ul>
        </PageCard>
      )}
    </>
  );
}

// ---------- The map ----------

function linkPath(a: Point, b: Point, curved: boolean): string {
  if (!curved) return `M${a.x},${a.y}L${b.x},${b.y}`;
  const mx = (a.x + b.x) / 2;
  const my = (a.y + b.y) / 2;
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  // A gentle bow, always to the same side, so parallel links stay apart.
  return `M${a.x},${a.y}Q${mx - dy * 0.14},${my + dx * 0.14} ${b.x},${b.y}`;
}

function ArchMap({ map, selected, onSelect }: { map: ArchitectureMap; selected: Selection; onSelect: (id: Selection) => void }) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  // Panning moves this group directly; React draws the map again only when the drag ends.
  const panRef = useRef<SVGGElement>(null);
  const [hovered, onHover] = useState<Selection>(null);
  const [size, setSize] = useState({ w: 800, h: 520 });
  const [view, setView] = useState<View | null>(null);
  const [t, setT] = useState(() => (reducedMotion() ? 1 : 0));
  const drag = useRef<{ x: number; y: number; view: View; moved: boolean; id: number } | null>(null);
  const [panning, setPanning] = useState(false);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return undefined;
    const ro = new ResizeObserver(([entry]) => {
      if (!entry) return;
      const w = Math.round(entry.contentRect.width);
      const h = Math.round(entry.contentRect.height);
      if (w > 0 && h > 0) setSize((s) => (s.w === w && s.h === h ? s : { w, h }));
    });
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const byId = useMemo(() => new Map(map.nodes.map((n) => [n.id, n])), [map]);
  const final = useMemo(
    () => layout(map.nodes, map.links.flatMap((l) => {
      const a = byId.get(l.source);
      const b = byId.get(l.target);
      return a && b ? [{ source: l.source, target: l.target, distance: linkDistance(l, a, b), strength: l.kind === 'member' ? 0.7 : 0.25 }] : [];
    }), { padding: 10 }),
    [map, byId],
  );
  const seed = useMemo(() => seedPositions(map.nodes, 3), [map]);
  const fitted = useMemo(() => fitView(bounds(map.nodes, final), size.w, size.h, 36), [map, final, size]);
  const fittedRef = useRef(fitted);
  fittedRef.current = fitted;
  const v = view ?? fitted;
  const viewRef = useRef(v);
  viewRef.current = v;
  // The drawn map now matches the view: drop the temporary pan offset.
  useLayoutEffect(() => { panRef.current?.removeAttribute('transform'); }, [v]);

  // Entrance: the circles bloom out from the middle to their places.
  useEffect(() => {
    setView(null);
    if (reducedMotion()) {
      setT(1);
      return undefined;
    }
    setT(0);
    let frame = 0;
    const start = performance.now();
    const step = (now: number) => {
      const p = Math.min(1, (now - start) / ENTRANCE_MS);
      setT(p);
      if (p < 1) frame = requestAnimationFrame(step);
    };
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [final]);

  const positions = useMemo(() => (t >= 1 ? final : blend(seed, final, easeOutCubic(t))), [t, seed, final]);
  const screen = useCallback((id: string): Point => {
    const p = positions.get(id) ?? { x: 0, y: 0 };
    return { x: p.x * v.k + v.x, y: p.y * v.k + v.y };
  }, [positions, v]);

  // Wheel zoom needs a non-passive listener to keep the page from scrolling.
  useEffect(() => {
    const svg = svgRef.current;
    if (!svg) return undefined;
    // Wheel steps are gathered and drawn at most once per frame.
    let pending: View | null = null;
    let frame = 0;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const rect = svg.getBoundingClientRect();
      const factor = Math.exp(-event.deltaY * (event.deltaMode === 1 ? 0.05 : 0.0015));
      pending = zoomAt(pending ?? viewRef.current, factor, event.clientX - rect.left, event.clientY - rect.top);
      if (!frame) {
        frame = requestAnimationFrame(() => {
          frame = 0;
          if (pending) setView(pending);
          pending = null;
        });
      }
    };
    svg.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      svg.removeEventListener('wheel', onWheel);
      cancelAnimationFrame(frame);
    };
  }, []);

  const zoomBy = (factor: number) => setView((old) => zoomAt(old ?? fitted, factor, size.w / 2, size.h / 2));

  const onPointerDown = (event: ReactPointerEvent<SVGSVGElement>) => {
    if (event.button !== 0) return;
    drag.current = { x: event.clientX, y: event.clientY, view: v, moved: false, id: event.pointerId };
  };
  const onPointerMove = (event: ReactPointerEvent<SVGSVGElement>) => {
    const d = drag.current;
    if (!d || d.id !== event.pointerId) return;
    const dx = event.clientX - d.x;
    const dy = event.clientY - d.y;
    if (!d.moved && Math.hypot(dx, dy) < 4) return;
    if (!d.moved) {
      d.moved = true;
      setPanning(true);
      onHover(null);
      svgRef.current?.setPointerCapture(event.pointerId);
    }
    panRef.current?.setAttribute('transform', `translate(${dx},${dy})`);
  };
  const onPointerUp = (event: ReactPointerEvent<SVGSVGElement>) => {
    const d = drag.current;
    drag.current = null;
    if (!d) return;
    if (d.moved) {
      setPanning(false);
      if (svgRef.current?.hasPointerCapture(event.pointerId)) svgRef.current.releasePointerCapture(event.pointerId);
      setView({ k: d.view.k, x: d.view.x + event.clientX - d.x, y: d.view.y + event.clientY - d.y });
      return;
    }
    // A click: on a node or link selects it, on empty space clears the selection.
    const target = (event.target as Element).closest('[data-id]');
    onSelect(target?.getAttribute('data-id') ?? null);
  };

  const focus = hovered ?? selected;
  const near = useMemo(() => neighbourhood(map, focus), [map, focus]);
  const tip = hovered ? byId.get(hovered) ?? null : null;
  const tipLink = hovered && !tip ? map.links.find((l) => l.id === hovered) ?? null : null;
  const tipPoint = tip ? screen(tip.id) : tipLink ? (() => { const a = screen(tipLink.source); const b = screen(tipLink.target); return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }; })() : null;
  const settled = t >= 1;

  const onKey = (event: ReactKeyboardEvent, id: string) => {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      onSelect(selected === id ? null : id);
    } else if (event.key === 'Escape') onSelect(null);
  };

  return (
    <section className="card arch-map" aria-label="Architecture map">
      <div className="card-head">
        <div className="card-head-text">
          <h2 className="card-title">Map</h2>
          <p className="card-desc">Circles are communities, sized by members; diamonds are the most connected symbols. Drag to pan, scroll to zoom.</p>
        </div>
        <div className="card-actions arch-zoom">
          <button type="button" className="icon-btn" aria-label="Zoom in" title="Zoom in" onClick={() => zoomBy(1.25)}><Icon name="zoom-in" /></button>
          <button type="button" className="icon-btn" aria-label="Zoom out" title="Zoom out" onClick={() => zoomBy(0.8)}><Icon name="zoom-out" /></button>
          <button type="button" className="icon-btn" aria-label="Fit the map" title="Fit the map" onClick={() => setView(null)} disabled={view === null}><Icon name="screen-full" /></button>
        </div>
      </div>
      <div className="arch-canvas" ref={wrapRef}>
        {map.nodes.length === 0 ? (
          <PageEmpty title="Nothing to draw"><span className="hint">The index has no communities yet.</span></PageEmpty>
        ) : (
          <svg
            ref={svgRef}
            className={`arch-svg${panning ? ' arch-svg--panning' : ''}${near ? ' arch-svg--focus' : ''}`}
            width={size.w}
            height={size.h}
            viewBox={`0 0 ${size.w} ${size.h}`}
            role="group"
            aria-label="Communities, god nodes and surprising links"
            onPointerDown={onPointerDown}
            onPointerMove={onPointerMove}
            onPointerUp={onPointerUp}
            onPointerCancel={() => { drag.current = null; setPanning(false); panRef.current?.removeAttribute('transform'); }}
          >
            <defs>
              <radialGradient id="arch-glow">
                <stop offset="0%" stopColor="var(--accent)" stopOpacity="0.10" />
                <stop offset="100%" stopColor="var(--accent)" stopOpacity="0" />
              </radialGradient>
            </defs>
            <g ref={panRef}>
            <circle cx={v.x} cy={v.y} r={Math.max(size.w, size.h) * 0.45 * v.k} fill="url(#arch-glow)" className="arch-halo" />
            <g className={`arch-links-layer${settled ? ' arch-links-layer--in' : ''}`}>
              {map.links.map((l) => {
                const a = screen(l.source);
                const b = screen(l.target);
                const on = near?.has(l.id) ?? false;
                const d = linkPath(a, b, l.kind === 'surprising');
                return (
                  <g key={l.id} className={`arch-edge arch-edge--${l.kind}${on ? ' is-on' : ''}${near && !on ? ' is-dim' : ''}${selected === l.id ? ' is-selected' : ''}`}>
                    <path d={d} className="arch-edge-line" style={{ strokeWidth: l.kind === 'surprising' ? 1.2 + Math.min(4, l.links.length) * 0.8 : 1 }} />
                    {l.kind === 'surprising' && (
                      <path
                        d={d}
                        className="arch-edge-hit"
                        data-id={l.id}
                        tabIndex={0}
                        role="button"
                        aria-label={`${l.links.length} surprising ${l.links.length === 1 ? 'link' : 'links'} between ${byId.get(l.source)?.label ?? ''} and ${byId.get(l.target)?.label ?? ''}`}
                        aria-pressed={selected === l.id}
                        onPointerEnter={() => onHover(l.id)}
                        onPointerLeave={() => onHover(null)}
                        onFocus={() => onHover(l.id)}
                        onBlur={() => onHover(null)}
                        onKeyDown={(e) => onKey(e, l.id)}
                      />
                    )}
                  </g>
                );
              })}
            </g>
            <g className="arch-nodes-layer">
              {map.nodes.map((n, i) => {
                const p = screen(n.id);
                const r = Math.max(3, n.r * v.k);
                const on = near?.has(n.id) ?? false;
                const showLabel = n.kind === 'community' ? r >= 13 || on || selected === n.id : on || v.k >= 1.1 || selected === n.id;
                return (
                  <g
                    key={n.id}
                    className={`arch-node arch-node--${n.kind}${on ? ' is-on' : ''}${near && !on ? ' is-dim' : ''}${selected === n.id ? ' is-selected' : ''}`}
                    data-hue={n.hue}
                    data-id={n.id}
                    transform={`translate(${p.x},${p.y})`}
                    tabIndex={0}
                    role="button"
                    aria-label={n.kind === 'community' ? `Community ${n.label}, ${n.weight} members` : `${n.label}, ${n.weight} edges`}
                    aria-pressed={selected === n.id}
                    onPointerEnter={() => onHover(n.id)}
                    onPointerLeave={() => onHover(null)}
                    onFocus={() => onHover(n.id)}
                    onBlur={() => onHover(null)}
                    onKeyDown={(e) => onKey(e, n.id)}
                  >
                    {selected === n.id && (
                      <g className="arch-orbit" aria-hidden="true">
                        <circle r={r + (n.kind === 'community' ? 9 : 8)} className="arch-orbit-ring" />
                      </g>
                    )}
                    <g className="arch-node-shape" style={{ animationDelay: `${Math.min(i, 30) * 22}ms` }}>
                      {n.kind === 'community' ? (
                        <>
                          <circle r={r + 5} className="arch-node-ring" />
                          <circle r={r} className="arch-node-body" />
                          {r >= 18 && <text className="arch-node-count num" dy="0.35em" textAnchor="middle">{compact(n.weight)}</text>}
                        </>
                      ) : (
                        <rect x={-r} y={-r} width={r * 2} height={r * 2} rx={2} transform="rotate(45)" className="arch-node-body" />
                      )}
                    </g>
                    {showLabel && (
                      <text className={`arch-node-label arch-node-label--${n.kind}`} y={r + (n.kind === 'community' ? 15 : 13)} textAnchor="middle">
                        {n.label.length > 26 ? `${n.label.slice(0, 25)}…` : n.label}
                      </text>
                    )}
                  </g>
                );
              })}
            </g>
            </g>
          </svg>
        )}
        {tipPoint && (tip || tipLink) && !panning && (
          <div className="arch-tip" style={{ left: tipPoint.x, top: tipPoint.y }} role="presentation">
            {tip ? (
              <>
                <span className="arch-tip-title">{tip.label}</span>
                <span className="arch-tip-sub">{tip.kind === 'community' ? `${tip.weight.toLocaleString()} members` : `${tip.weight.toLocaleString()} edges`}</span>
              </>
            ) : tipLink ? (
              <>
                <span className="arch-tip-title">{byId.get(tipLink.source)?.label} ↔ {byId.get(tipLink.target)?.label}</span>
                <span className="arch-tip-sub">{tipLink.links.length} surprising {tipLink.links.length === 1 ? 'link' : 'links'}</span>
              </>
            ) : null}
          </div>
        )}
      </div>
      <div className="arch-legend" aria-hidden="true">
        <span><span className="arch-legend-circle" /> community</span>
        <span><span className="arch-legend-diamond" /> god node</span>
        <span><span className="arch-legend-line arch-legend-line--surprising" /> surprising link</span>
        <span><span className="arch-legend-line" /> belongs to</span>
        <span className="arch-legend-zoom num">{Math.round(v.k * 100)}%</span>
      </div>
    </section>
  );
}

// ---------- Side panel ----------

function MemberChips({ names, onOpen }: { names: readonly string[]; onOpen: (name: string) => void }) {
  if (names.length === 0) return <span className="hint">No key members listed.</span>;
  return (
    <ul className="chip-list arch-members">
      {names.map((m) => (
        <li key={m}><button type="button" className="chip chip--button mono" onClick={() => onOpen(m)} title={`Open ${m} on the Symbol page`}>{m}</button></li>
      ))}
    </ul>
  );
}

function Detail({ map, selected, godById, communityById, insights, onSelect, onOpen, onAsk, onClose }: {
  map: ArchitectureMap;
  selected: Selection;
  godById: ReadonlyMap<string, GodNode>;
  communityById: ReadonlyMap<number, Community>;
  insights: Insights;
  onSelect: (id: Selection) => void;
  onOpen: (name: string) => void;
  onAsk: (question: string) => void;
  onClose: () => void;
}) {
  const node: MapNode | undefined = map.nodes.find((n) => n.id === selected);
  const link: MapLink | undefined = node ? undefined : map.links.find((l) => l.id === selected);
  if (!node && !link) {
    return (
      <div className="card arch-detail arch-detail--idle">
        <div className="detail-placeholder">
          <Icon name="type-hierarchy" />
          <span className="page-empty-title">Choose something on the map</span>
          <span className="hint">A community shows its key members, a god node its edges, a link the symbols it joins.</span>
        </div>
      </div>
    );
  }
  const close = <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>;

  if (link) {
    const a = map.nodes.find((n) => n.id === link.source);
    const b = map.nodes.find((n) => n.id === link.target);
    return (
      <section className="card detail-card arch-detail" key={link.id} aria-label="Surprising link">
        <div className="detail-head">
          <div className="detail-title-row">
            <h2 className="detail-title arch-detail-title">
              <span className="arch-dot" data-hue={a?.hue ?? -1} />{a?.label}
              <Icon name="arrow-both" />
              <span className="arch-dot" data-hue={b?.hue ?? -1} />{b?.label}
            </h2>
            {close}
          </div>
          <div className="detail-badges">
            <Badge icon="git-compare" label={`${link.links.length} ${link.links.length === 1 ? 'link' : 'links'}`} tone="warn" />
            <Badge icon="pulse" label={`surprise ${link.score.toFixed(2)}`} />
          </div>
          <div className="detail-actions">
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => onAsk(`Why does ${a?.label ?? 'one part'} depend on ${b?.label ?? 'the other'}?`)}><Icon name="compass" /> Ask why they are linked</button>
          </div>
        </div>
        <ul className="arch-detail-edges">
          {link.links.map((s, i) => (
            <li key={`${s.sourceId}-${s.targetId}-${i}`}>
              <button type="button" className="chip chip--button mono" onClick={() => onOpen(s.sourceName)}>{s.sourceName}</button>
              <Icon name="arrow-right" />
              <button type="button" className="chip chip--button mono" onClick={() => onOpen(s.targetName)}>{s.targetName}</button>
              <span className="hint arch-detail-edge-meta">{[s.kind, s.confidence, `${s.sourceModule} → ${s.targetModule}`].filter(Boolean).join(' · ')}</span>
            </li>
          ))}
        </ul>
      </section>
    );
  }

  if (node && node.kind === 'god') {
    const g = godById.get(node.id);
    if (!g) return null;
    const community = node.communityId !== null ? communityById.get(node.communityId) : undefined;
    const total = Math.max(1, g.inDegree + g.outDegree);
    return (
      <section className="card detail-card arch-detail" key={node.id} aria-label="God node">
        <div className="detail-head">
          <div className="detail-title-row">
            <h2 className="detail-title mono">{g.name}</h2>
            {close}
          </div>
          <div className="detail-badges">
            {g.kind && <Badge icon={kindIcon(g.kind)} label={g.kind.toLowerCase()} />}
            <Badge icon="pulse" label={`${g.degree} edges`} tone="info" />
          </div>
          <dl className="detail-meta">
            {g.qualifiedName !== g.name && <><dt>Name</dt><dd className="mono arch-wrap">{g.qualifiedName}</dd></>}
            {g.file && <><dt>File</dt><dd className="mono arch-wrap">{g.file}</dd></>}
            {community && (
              <><dt>Part of</dt><dd><button type="button" className="chip chip--button" onClick={() => onSelect(communityNodeId(community.id))}><span className="arch-dot" data-hue={node.hue} />{community.label}</button></dd></>
            )}
          </dl>
        </div>
        <div className="card-body">
          <div className="arch-degree" aria-label={`${g.inDegree} incoming, ${g.outDegree} outgoing`}>
            <span className="arch-degree-in" style={{ flexGrow: Math.max(g.inDegree / total, 0.001) }} />
            <span className="arch-degree-out" style={{ flexGrow: Math.max(g.outDegree / total, 0.001) }} />
          </div>
          <p className="hint arch-degree-legend"><span className="arch-key arch-key--in" /> {g.inDegree} in <span className="arch-key arch-key--out" /> {g.outDegree} out</p>
          <GodLinks g={g} insights={insights} communityById={communityById} onOpen={onOpen} />
          <div className="detail-actions">
            <button type="button" className="btn btn-sm arch-open" onClick={() => onOpen(g.qualifiedName)}><Icon name="symbol-class" /> Source, callers and impact</button>
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => onAsk(`How is ${g.name} used?`)}><Icon name="compass" /> Ask how it is used</button>
          </div>
        </div>
      </section>
    );
  }

  const c = node && node.communityId !== null ? communityById.get(node.communityId) : undefined;
  if (!node || !c) return null;
  return <CommunityDetail node={node} c={c} map={map} insights={insights} communityById={communityById} onSelect={onSelect} onOpen={onOpen} onAsk={onAsk} close={close} />;
}

/** Surprising links that start or end in this god node. */
function GodLinks({ g, insights, communityById, onOpen }: { g: GodNode; insights: Insights; communityById: ReadonlyMap<number, Community>; onOpen: (name: string) => void }) {
  const links = insights.surprising.filter((s) => s.sourceName === g.name || s.targetName === g.name || s.sourceId === g.id || s.targetId === g.id);
  if (links.length === 0) return null;
  return (
    <>
      <h3 className="arch-detail-sub">Surprising links ({links.length})</h3>
      <ul className="arch-detail-edges">
        {links.slice(0, 12).map((s, i) => {
          const other = s.sourceName === g.name ? { name: s.targetName, c: s.targetCommunity } : { name: s.sourceName, c: s.sourceCommunity };
          return (
            <li key={`${s.sourceId}-${s.targetId}-${i}`}>
              <button type="button" className="chip chip--button mono" onClick={() => onOpen(other.name)}>{other.name}</button>
              <span className="hint arch-detail-edge-meta">{[communityById.get(other.c)?.label, s.kind].filter(Boolean).join(' · ')}</span>
            </li>
          );
        })}
      </ul>
    </>
  );
}

function CommunityDetail({ node, c, map, insights, communityById, onSelect, onOpen, onAsk, close }: {
  node: MapNode;
  c: Community;
  map: ArchitectureMap;
  insights: Insights;
  communityById: ReadonlyMap<number, Community>;
  onSelect: (id: Selection) => void;
  onOpen: (name: string) => void;
  onAsk: (question: string) => void;
  close: JSX.Element;
}) {
  const links = insights.surprising.filter((s) => s.sourceCommunity === c.id || s.targetCommunity === c.id);
  const gods = map.nodes.filter((n) => n.kind === 'god' && n.communityId === c.id);
  const rank = insights.communities.filter((o) => o.size > c.size).length + 1;
  const share = insights.nodeCount > 0 ? (c.size / insights.nodeCount) * 100 : null;
  // Partner communities, by how many surprising links they share with this one.
  const partners = new Map<number, number>();
  for (const s of links) {
    const other = s.sourceCommunity === c.id ? s.targetCommunity : s.sourceCommunity;
    partners.set(other, (partners.get(other) ?? 0) + 1);
  }
  const partnerList = [...partners.entries()].sort((a, b) => b[1] - a[1]);
  return (
    <section className="card detail-card arch-detail" key={node.id} aria-label="Community">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title arch-detail-title"><span className="arch-dot arch-dot--lg" data-hue={node.hue} />{c.label}</h2>
          {close}
        </div>
        <div className="detail-badges">
          <Badge icon="organization" label={`${c.size.toLocaleString()} members`} />
          {links.length > 0 && <Badge icon="git-compare" label={`${links.length} surprising`} tone="warn" />}
        </div>
        <dl className="detail-meta">
          <dt>Size</dt><dd>#{rank.toLocaleString()} of {insights.communities.length.toLocaleString()} communities</dd>
          {share !== null && <><dt>Share</dt><dd>{share < 0.1 ? '< 0.1' : share.toFixed(1)}% of all symbols</dd></>}
          <dt>Id</dt><dd className="mono">{c.id}</dd>
        </dl>
      </div>
      <div className="card-body arch-detail-body">
        <h3 className="arch-detail-sub">Key members</h3>
        <MemberChips names={c.keyNodes} onOpen={onOpen} />
        {gods.length > 0 && (
          <>
            <h3 className="arch-detail-sub">Most connected here</h3>
            <ul className="chip-list">
              {gods.map((g) => (
                <li key={g.id}><button type="button" className="chip chip--button mono" onClick={() => onSelect(g.id)}><Icon name="pulse" /> {g.label} <span className="hint">{g.weight}</span></button></li>
              ))}
            </ul>
          </>
        )}
        {partnerList.length > 0 && (
          <>
            <h3 className="arch-detail-sub">Linked to</h3>
            <ul className="arch-partners">
              {partnerList.slice(0, 8).map(([id, count]) => {
                const other = communityById.get(id);
                const [lo, hi] = c.id < id ? [c.id, id] : [id, c.id];
                const linkId = `s:${lo}-${hi}`;
                const onMap = map.links.some((l) => l.id === linkId);
                return (
                  <li key={id}>
                    <button type="button" className="arch-partner" disabled={!onMap && !map.nodes.some((n) => n.id === communityNodeId(id))} onClick={() => onSelect(onMap ? linkId : communityNodeId(id))}>
                      <span className="arch-partner-name">{other?.label ?? `community ${id}`}</span>
                      <span className="hint num">{count} {count === 1 ? 'link' : 'links'}</span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </>
        )}
        <div className="detail-actions">
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => onAsk(`How does the ${c.label} part of the code work?`)}><Icon name="compass" /> Ask how it works</button>
        </div>
      </div>
    </section>
  );
}

const COMMUNITY_PAGE = 60;

/** Thousands of communities: the largest are listed first, more on request. */
const CommunityList = memo(function CommunityList({ communities, hueOf, open, onToggle, onOpen }: { communities: readonly Community[]; hueOf: ReadonlyMap<number | null, number>; open: number | null; onToggle: (id: number) => void; onOpen: (name: string) => void }) {
  const [filter, setFilter] = useState('');
  const [limit, setLimit] = useState(COMMUNITY_PAGE);
  const max = useMemo(() => communities.reduce((m, c) => Math.max(m, c.size), 1), [communities]);
  const f = filter.trim().toLowerCase();
  const matching = useMemo(() => (f ? communities.filter((c) => c.label.toLowerCase().includes(f) || c.keyNodes.some((k) => k.toLowerCase().includes(f))) : communities), [communities, f]);
  const shown = matching.slice(0, limit);
  return (
    <>
      {communities.length > 8 && (
        <div className="filter-stack">
          <div className="search-field">
            <Icon name="search" />
            <input type="search" className="search-input" aria-label="Filter communities" placeholder="Filter by name or member" value={filter} onChange={(e) => { setFilter(e.target.value); setLimit(COMMUNITY_PAGE); }} />
          </div>
        </div>
      )}
      {shown.length === 0 ? <PageEmpty title="No community matches" /> : (
        <ul className="arch-community-list">
          {shown.map((c, i) => {
            const expanded = open === c.id;
            const panel = `arch-community-${c.id}`;
            return (
              <li key={c.id} className={`arch-community${expanded ? ' is-open' : ''}`} style={{ animationDelay: `${Math.min(i, 14) * 25}ms` }}>
                <button type="button" className="arch-community-head" aria-expanded={expanded} aria-controls={panel} onClick={() => onToggle(c.id)}>
                  <span className="arch-dot" data-hue={hueOf.get(c.id) ?? -1} />
                  <span className="arch-community-name">{c.label}</span>
                  <span className="arch-community-bar"><span style={{ width: `${Math.max(3, Math.round((c.size / max) * 100))}%` }} /></span>
                  <span className="arch-community-size num">{compact(c.size)}</span>
                  <Icon name="chevron-down" className="arch-chevron" />
                </button>
                {expanded && (
                  <div className="arch-community-body" id={panel}>
                    <MemberChips names={c.keyNodes} onOpen={onOpen} />
                  </div>
                )}
              </li>
            );
          })}
        </ul>
      )}
      {matching.length > shown.length && (
        <div className="arch-more">
          <button type="button" className="btn btn-subtle btn-sm" onClick={() => setLimit((l) => l + COMMUNITY_PAGE * 4)}>
            Show {Math.min(COMMUNITY_PAGE * 4, matching.length - shown.length).toLocaleString()} more <span className="hint">of {(matching.length - shown.length).toLocaleString()}</span>
          </button>
        </div>
      )}
    </>
  );
});

function GodRanking({ gods, selected, onSelect, onOpen }: { gods: readonly GodNode[]; selected: Selection; onSelect: (g: GodNode) => void; onOpen: (name: string) => void }) {
  const max = Math.max(1, ...gods.map((g) => g.degree));
  return (
    <ol className="arch-rank">
      {gods.slice(0, 16).map((g, i) => (
        <li key={g.id} style={{ animationDelay: `${Math.min(i, 16) * 30}ms` }} className={selected === godNodeId(g.id) ? 'is-selected' : ''}>
          <span className="arch-rank-n num">{i + 1}</span>
          <button type="button" className="arch-rank-main" onClick={() => onSelect(g)} title={g.qualifiedName}>
            <span className="arch-rank-name mono">{g.name}</span>
            <span className="arch-rank-bar" aria-hidden="true">
              <span className="arch-rank-in" style={{ width: `${(g.inDegree / max) * 100}%` }} />
              <span className="arch-rank-out" style={{ width: `${(g.outDegree / max) * 100}%` }} />
            </span>
            <span className="arch-rank-num num">{g.degree}</span>
            <span className="sr-only">{g.inDegree} in, {g.outDegree} out</span>
          </button>
          <button type="button" className="icon-btn arch-rank-open" aria-label={`Open ${g.name} on the Symbol page`} title="Open the symbol" onClick={() => onOpen(g.qualifiedName)}>
            <Icon name="link-external" />
          </button>
        </li>
      ))}
    </ol>
  );
}
