import { memo, useCallback, useEffect, useMemo, useState, type ReactElement } from 'react';
import { ApiError, callTool, jsonObjectIn, type Tool } from '../api';
import { useActiveConnection } from '../activeConnection';
import GraphView from '../graph/GraphView';
import { setGraphCaller } from '../graph/graphApi';
import Badge from '../components/Badge';
import JsonTree from '../components/JsonTree';
import Markdown from '../components/Markdown';
import {
  buildMap,
  communityNodeId,
  godNodeId,
  INSIGHTS_ARGS,
  insightsFrom,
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
import { compact } from '../logModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useToast } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import CountUp from '../ui/CountUp';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/insight.css';
import '../styles/pages/architecture-graph.css';
import { VirtualItems } from '../ui/VirtualList';
import { UI_LOCALE } from '../locale.ts';

type Tab = 'map' | 'insights' | 'report';
type Selection = string | null;


/**
 * Map: the Command Center Graph page, restored (docs/specs/architecture-restore).
 * Insights: subsystems, the most connected symbols and surprising links.
 * Report: the Markdown architecture report.
 */
export function ArchitecturePage({ tools }: { tools: readonly Tool[] }) {
  const has = (name: string) => tools.some((t) => t.name === name);
  const hasGraph = has('ax_graph');
  const hasInsights = has('ax_insights');
  const hasReport = has('ax_report');
  const tabs = (['map', 'insights', 'report'] as const).filter((t) => (t === 'map' ? hasGraph : t === 'insights' ? hasInsights : hasReport));
  const [savedTab, setTab] = usePersistentState<Tab>('architecture:tab', 'map');
  const tab: Tab = tabs.includes(savedTab) ? savedTab : (tabs[0] ?? 'map');
  const showRaw = useModeAllows('hardcore');
  const nav = useNavigation();
  const toast = useToast();
  const connection = useActiveConnection();

  // The restored map calls ax_graph and ax_insights itself, outside the query
  // store: a graph slice is too large to keep in the store's saved snapshot.
  // The caller is set during render, not in an effect: the map's own effects
  // run before this page's and start loading at once.
  const graphCaller = useMemo(
    () => async (tool: string, args: Record<string, unknown>) => {
      try {
        const r = await callTool(connection.id, tool, args);
        if (r.isError) throw new Error(r.text.trim().slice(0, 600) || 'The call failed');
        return r.structuredContent ?? jsonObjectIn(r.text);
      } catch (e) {
        if (e instanceof ApiError && e.code === 'connection_changed') {
          connection.changed('Another window switched ax-admin to a different environment, so this page now shows that one. Nothing was run.');
        }
        throw e;
      }
    },
    [connection],
  );
  // Set during render so the map's first request already has it. It is not
  // cleared on unmount: only this page's map uses it, and under StrictMode the
  // map's effects re-run before this page's, so clearing cut the map off.
  setGraphCaller(graphCaller);

  const insightsQ = useQuery('ax_insights', hasInsights && tab === 'insights' ? INSIGHTS_ARGS : null, { maxAgeMs: 5 * 60_000 });
  const reportQ = useQuery('ax_report', hasReport && tab === 'report' ? REPORT_ARGS : null, { maxAgeMs: 5 * 60_000 });
  const insights = useMemo(() => (insightsQ.result && !insightsQ.result.isError ? insightsFrom(insightsQ.result.structuredContent, insightsQ.result.text) : null), [insightsQ.result]);
  const report = useMemo(() => (reportQ.result && !reportQ.result.isError ? reportFrom(reportQ.result.structuredContent, reportQ.result.text) : null), [reportQ.result]);

  const active = tab === 'report' ? reportQ : insightsQ;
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

  // Map, Insights and Report sit in the toolbar: the top bar is the page's only header.
  const viewSwitch =
    tabs.length > 1 ? (
      <Segmented label="View" value={tab} options={tabs} onChange={setTab} render={(v) => (v === 'map' ? 'Map' : v === 'insights' ? 'Insights' : 'Report')} />
    ) : null;

  return (
    <PageShell className={tab === 'map' ? 'page--fill arch-page arch-page--map' : 'page--wide arch-page'}>
      {tab !== 'map' && (
        <div className="arch-toolbar" role="toolbar" aria-label="Architecture view">
          {viewSwitch}
          <span className="arch-toolbar-hint">
            {tab === 'insights'
              ? 'Subsystems, the symbols everything runs through, and the links that cross the lines.'
              : 'The architecture report, written from the current index.'}
          </span>
          <button type="button" className="btn btn-secondary btn-sm arch-toolbar-end" onClick={() => void active.refetch()} disabled={active.loading || active.refreshing}>
            <Icon name="refresh" className={active.refreshing ? 'ex-spin' : ''} /> Refresh
          </button>
        </div>
      )}

      {tab === 'map' ? (
        hasGraph ? (
          <div className="arch-graph" data-testid="arch-graph">
            <GraphView key={connection.id} toolbarStart={viewSwitch} />
          </div>
        ) : (
          <PageCard title="Map">
            <PageEmpty title="This environment cannot draw the map">
              <span className="hint">Its ax has no ax_graph tool. Upgrade the ax that serves it.</span>
            </PageEmpty>
          </PageCard>
        )
      ) : tab === 'insights' ? (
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

      {showRaw && tab !== 'map' && active.result && (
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
        <div className="arch-side">
          <Detail map={map} selected={selected} godById={godById} communityById={communityById} insights={insights} onSelect={select} onOpen={onOpen} onAsk={onAsk} onClose={() => setSelected(null)} />
          <PageCard title="Communities" description={`${insights.numCommunities.toLocaleString(UI_LOCALE)} found${insights.numCommunities > insights.communities.length ? `; the ${insights.communities.length.toLocaleString(UI_LOCALE)} largest are listed` : ''}${map.hiddenCommunities ? `, ${map.hiddenCommunities.toLocaleString(UI_LOCALE)} of them not on the map` : ''}.`} className="arch-communities">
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
            {/* fixed-list: a few questions generated for this graph */}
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

function MemberChips({ names, onOpen }: { names: readonly string[]; onOpen: (name: string) => void }) {
  if (names.length === 0) return <span className="hint">No key members listed.</span>;
  return (
    <VirtualItems items={names} what="members">{(shown) => (<ul className="chip-list arch-members">
      {shown.map((m) => (
        <li key={m}><button type="button" className="chip chip--button mono" onClick={() => onOpen(m)} title={`Open ${m} on the Symbol page`}>{m}</button></li>
      ))}
    </ul>)}</VirtualItems>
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
        <VirtualItems items={link.links} what="links">{(shown) => (<ul className="arch-detail-edges">
          {shown.map((s, i) => (
            <li key={`${s.sourceId}-${s.targetId}-${i}`}>
              <button type="button" className="chip chip--button mono" onClick={() => onOpen(s.sourceName)}>{s.sourceName}</button>
              <Icon name="arrow-right" />
              <button type="button" className="chip chip--button mono" onClick={() => onOpen(s.targetName)}>{s.targetName}</button>
              <span className="hint arch-detail-edge-meta">{[s.kind, s.confidence, `${s.sourceModule} → ${s.targetModule}`].filter(Boolean).join(' · ')}</span>
            </li>
          ))}
        </ul>)}</VirtualItems>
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
      <VirtualItems items={links} what="links">{(shown) => (<ul className="arch-detail-edges">
        {shown.map((s, i) => {
          const other = s.sourceName === g.name ? { name: s.targetName, c: s.targetCommunity } : { name: s.sourceName, c: s.sourceCommunity };
          return (
            <li key={`${s.sourceId}-${s.targetId}-${i}`}>
              <button type="button" className="chip chip--button mono" onClick={() => onOpen(other.name)}>{other.name}</button>
              <span className="hint arch-detail-edge-meta">{[communityById.get(other.c)?.label, s.kind].filter(Boolean).join(' · ')}</span>
            </li>
          );
        })}
      </ul>)}</VirtualItems>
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
  close: ReactElement;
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
          <Badge icon="organization" label={`${c.size.toLocaleString(UI_LOCALE)} members`} />
          {links.length > 0 && <Badge icon="git-compare" label={`${links.length} surprising`} tone="warn" />}
        </div>
        <dl className="detail-meta">
          <dt>Size</dt><dd>#{rank.toLocaleString(UI_LOCALE)} of {insights.communities.length.toLocaleString(UI_LOCALE)} communities</dd>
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
            <VirtualItems items={gods} what="symbols">{(shown) => (<ul className="chip-list">
              {shown.map((g) => (
                <li key={g.id}><button type="button" className="chip chip--button mono" onClick={() => onSelect(g.id)}><Icon name="pulse" /> {g.label} <span className="hint">{g.weight}</span></button></li>
              ))}
            </ul>)}</VirtualItems>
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
            Show {Math.min(COMMUNITY_PAGE * 4, matching.length - shown.length).toLocaleString(UI_LOCALE)} more <span className="hint">of {(matching.length - shown.length).toLocaleString(UI_LOCALE)}</span>
          </button>
        </div>
      )}
    </>
  );
});

function GodRanking({ gods, selected, onSelect, onOpen }: { gods: readonly GodNode[]; selected: Selection; onSelect: (g: GodNode) => void; onOpen: (name: string) => void }) {
  const max = Math.max(1, ...gods.map((g) => g.degree));
  return (
    <VirtualItems items={gods} what="symbols">{(shown, first) => (<ol className="arch-rank">
      {shown.map((g, i) => (
        <li key={g.id} style={{ animationDelay: `${Math.min(i, 16) * 30}ms` }} className={selected === godNodeId(g.id) ? 'is-selected' : ''}>
          <span className="arch-rank-n num">{first + i + 1}</span>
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
    </ol>)}</VirtualItems>
  );
}
