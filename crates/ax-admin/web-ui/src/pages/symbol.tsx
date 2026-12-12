import { useEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import type { Tool } from '../api';
import Badge from '../components/Badge';
import Tabs from '../components/Tabs';
import { baseName, isCodeKind, kindIcon, kindLabel, type SymbolHit } from '../searchModel';
import {
  asNeighbors, highlightSource, impactFrom, neighbourhood, nodeFrom, pickEntry, pushTrail, relatedFrom,
  type Impact, type Neighbor, type SourceView, type SymbolEntry,
} from '../symbolModel';
import { useNavigation, usePersistentState, useQuery, useToast } from '../store/hooks';
import CountUp from '../ui/CountUp';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { KindTile } from './search';
import '../styles/pages/code.css';
import Code from '../components/Code';
import { VirtualItems } from '../ui/VirtualList';

const VIEWS = [
  { tool: 'ax_node', label: 'Source' },
  { tool: 'ax_callers', label: 'Callers' },
  { tool: 'ax_callees', label: 'Callees' },
  { tool: 'ax_impact', label: 'Impact' },
] as const;
type ViewTool = (typeof VIEWS)[number]['tool'];

const FRESH = { maxAgeMs: 60_000 };

/** One symbol: where it is, its source, who calls it, what it calls and what a change would touch. */
export function SymbolPage({ tools }: { tools: readonly Tool[] }) {
  const nav = useNavigation();
  const symbol = nav.item?.trim() ?? '';
  const has = (name: string) => tools.some((t) => t.name === name);
  const views = VIEWS.filter((v) => has(v.tool));
  const [chosen, setChosen] = useState<ViewTool | null>(null);
  const active = views.find((v) => v.tool === chosen) ?? views[0];
  const [trail, setTrail] = usePersistentState<string[]>('symbol:trail', []);
  const [draft, setDraft] = useState(symbol);

  useEffect(() => {
    setDraft(symbol);
    if (symbol) setTrail((t) => pushTrail(t, symbol));
  }, [symbol, setTrail]);

  const hasNode = has('ax_node');
  const nodeQ = useQuery('ax_node', hasNode && symbol ? { name: symbol } : null, FRESH);
  const answer = useMemo(() => (nodeQ.result && !nodeQ.result.isError ? nodeFrom(nodeQ.result.structuredContent, nodeQ.result.text) : null), [nodeQ.result]);
  const entry = answer ? pickEntry(answer, symbol) : null;
  const exact = entry !== null && (entry.hit.qualifiedName === symbol || entry.hit.id === symbol);
  const others = answer ? answer.entries.filter((e) => e !== entry) : [];

  // Callers and callees load for their tab, or for the diagram when ax_node is not offered.
  const wantCallers = has('ax_callers') && symbol !== '' && (active?.tool === 'ax_callers' || !hasNode);
  const wantCallees = has('ax_callees') && symbol !== '' && (active?.tool === 'ax_callees' || !hasNode);
  const callersQ = useQuery('ax_callers', wantCallers ? { symbol } : null, FRESH);
  const calleesQ = useQuery('ax_callees', wantCallees ? { symbol } : null, FRESH);
  const impactQ = useQuery('ax_impact', has('ax_impact') && symbol && active?.tool === 'ax_impact' ? { symbol } : null, FRESH);
  const callers = useMemo(() => (callersQ.result ? relatedFrom(callersQ.result.structuredContent, callersQ.result.text, 'callers') : []), [callersQ.result]);
  const callees = useMemo(() => (calleesQ.result ? relatedFrom(calleesQ.result.structuredContent, calleesQ.result.text, 'callees') : []), [calleesQ.result]);
  const impact = useMemo(() => (impactQ.result ? impactFrom(impactQ.result.structuredContent, impactQ.result.text) : null), [impactQ.result]);

  const open = (name: string) => { if (name && name !== symbol) nav.setItem(name); };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const name = draft.trim();
    if (name) nav.setItem(name);
  };

  const neighbours = entry
    ? neighbourhood(entry.callers, entry.callees, { callers: entry.callerCount, callees: entry.calleeCount })
    : !hasNode && (callersQ.result || calleesQ.result)
      ? neighbourhood(asNeighbors(callers), asNeighbors(callees), { callers: callers.length, callees: callees.length })
      : null;
  const diagramLoading = hasNode ? nodeQ.loading : callersQ.loading || calleesQ.loading;
  const title = entry?.hit.name ?? (symbol ? symbol.split('::').pop() ?? symbol : '');

  if (!active) {
    return (
      <PageShell className="code-page">
        <PageHero eyebrow="Code Intelligence" title="Symbol" />
        <PageEmpty title="This connection offers no symbol tools." />
      </PageShell>
    );
  }

  return (
    <PageShell className="page--wide code-page">
      <PageHero
        eyebrow="Code Intelligence"
        title="Symbol"
        subtitle="Open one symbol: its source, who calls it, what it calls and what a change would touch."
        actions={
          <form className="code-open" role="search" aria-label="Open a symbol" onSubmit={submit}>
            <Icon name="symbol-class" />
            <input className="code-open-input mono" type="search" aria-label="Symbol name" placeholder="Symbol name, for example parse_config" value={draft} onChange={(e) => setDraft(e.target.value)} spellCheck={false} autoComplete="off" />
            <button type="submit" className="btn btn-sm" disabled={!draft.trim() || draft.trim() === symbol}>Open</button>
            <button type="button" className="btn btn-subtle btn-sm" onClick={() => nav.go('code-search')}><Icon name="search" /> Search</button>
          </form>
        }
      />

      {trail.length > 0 && <Trail trail={trail} current={symbol} onOpen={open} onClear={() => setTrail(symbol ? [symbol] : [])} />}

      {symbol && (
        <SymbolHeader
          key={symbol}
          symbol={symbol}
          title={title}
          entry={entry}
          exact={exact}
          others={others}
          loading={hasNode && nodeQ.loading}
          failed={hasNode && !nodeQ.loading && (nodeQ.result?.isError === true || (nodeQ.error !== null && !nodeQ.result))}
          failure={nodeQ.result?.text || nodeQ.error || ''}
          summary={answer?.blastRadius ?? ''}
          onOpen={open}
          onRetry={() => void nodeQ.refetch()}
        />
      )}

      <div className={`code-symbol-grid${symbol ? '' : ' code-symbol-grid--idle'}`}>
        <PageCard className="code-views">
          <Tabs name="node" label="View" tabs={views.map((v) => ({ id: v.tool, label: v.label }))} active={active.tool} onChange={(id) => setChosen(id as ViewTool)}>
            {!symbol ? (
              <div className="detail-placeholder code-idle-panel">
                <Icon name="symbol-class" />
                <p>Enter a symbol name above, or find one with Search.</p>
                <p className="hint">Choose a symbol in the diagram or a list to move through the code.</p>
              </div>
            ) : active.tool === 'ax_node' ? (
              nodeQ.loading ? <Skeleton lines={10} /> : entry?.source ? (
                <SourceViewer key={entry.hit.id} source={entry.source} language={entry.hit.language} file={entry.hit.file} />
              ) : (
                <PageEmpty title={entry ? 'No source stored for this symbol' : 'Nothing to show'}>
                  {nodeQ.result?.text && !entry && <Code className="code-fallback" language="markdown" text={nodeQ.result.text.trim()} />}
                </PageEmpty>
              )
            ) : active.tool === 'ax_callers' || active.tool === 'ax_callees' ? (
              <RelatedView
                key={`${active.tool}|${symbol}`}
                direction={active.tool === 'ax_callers' ? 'callers' : 'callees'}
                loading={(active.tool === 'ax_callers' ? callersQ : calleesQ).loading}
                result={(active.tool === 'ax_callers' ? callersQ : calleesQ).result}
                error={(active.tool === 'ax_callers' ? callersQ : calleesQ).error}
                hits={active.tool === 'ax_callers' ? callers : callees}
                onOpen={open}
              />
            ) : (
              <ImpactView key={symbol} loading={impactQ.loading} impact={impact} text={impactQ.result?.text ?? ''} error={impactQ.result?.isError ? impactQ.result.text : impactQ.error} onOpen={open} />
            )}
          </Tabs>
        </PageCard>

        {symbol && (has('ax_node') || has('ax_callers') || has('ax_callees')) && (
          <div className="code-side">
            <PageCard title="Neighbourhood" description="Direct callers on the left, callees on the right. Choose one to open it.">
              {diagramLoading ? <Skeleton lines={5} /> : neighbours ? (
                <NeighbourhoodDiagram
                  key={symbol}
                  center={title}
                  centerKind={entry?.hit.kind ?? 'symbol'}
                  data={neighbours}
                  onOpen={open}
                  onMore={(side) => {
                    const tool = side === 'callers' ? 'ax_callers' : 'ax_callees';
                    if (views.some((v) => v.tool === tool)) setChosen(tool);
                  }}
                />
              ) : <PageEmpty title="No call information" />}
            </PageCard>
          </div>
        )}
      </div>
    </PageShell>
  );
}

// ---------- Trail ----------

function Trail({ trail, current, onOpen, onClear }: { trail: readonly string[]; current: string; onOpen: (name: string) => void; onClear: () => void }) {
  return (
    <nav className="code-trail" aria-label="Visited symbols">
      <Icon name="history" />
      <ol>
        {/* fixed-list: the trail of symbols visited, kept short */}
        {trail.map((name, i) => (
          <li key={name} style={{ animationDelay: `${i * 30}ms` }}>
            {i > 0 && <Icon name="chevron-right" className="code-trail-sep" />}
            {name === current ? (
              <span className="code-trail-item code-trail-item--current mono" aria-current="page" title={name}>{name.split('::').pop()}</span>
            ) : (
              <button type="button" className="code-trail-item mono" title={name} onClick={() => onOpen(name)}>{name.split('::').pop()}</button>
            )}
          </li>
        ))}
      </ol>
      {trail.length > 1 && <button type="button" className="btn btn-subtle btn-sm" onClick={onClear}>Clear</button>}
    </nav>
  );
}

// ---------- Header ----------

function SymbolHeader({ symbol, title, entry, exact, others, loading, failed, failure, summary, onOpen, onRetry }: {
  symbol: string;
  title: string;
  entry: SymbolEntry | null;
  exact: boolean;
  others: readonly SymbolEntry[];
  loading: boolean;
  failed: boolean;
  failure: string;
  summary: string;
  onOpen: (name: string) => void;
  onRetry: () => void;
}) {
  const hit = entry?.hit ?? null;
  const lines = hit && hit.endLine >= hit.startLine && hit.startLine > 0 ? hit.endLine - hit.startLine + 1 : null;
  return (
    <PageCard className="code-head">
      <div className="code-head-main">
        <KindTile kind={hit?.kind ?? 'symbol'} size="lg" />
        <div className="code-head-text">
          <h2 className="code-head-name mono">{title}</h2>
          <span className="code-qualified mono" title={hit?.qualifiedName ?? symbol}>{hit?.qualifiedName ?? symbol}</span>
        </div>
        {hit && (
          <div className="code-head-figures" aria-label="Callers and callees">
            <span className="figure"><span className="figure-value num"><CountUp value={entry?.callerCount ?? 0} /></span><span className="figure-label">callers</span></span>
            <span className="figure"><span className="figure-value num"><CountUp value={entry?.calleeCount ?? 0} /></span><span className="figure-label">callees</span></span>
          </div>
        )}
      </div>
      {loading ? <Skeleton lines={2} /> : failed ? (
        <div className="card-body">
          <PageEmpty title="This symbol could not be loaded">
            <span className="hint">{failure}</span>
            <button type="button" className="btn btn-secondary btn-sm" onClick={onRetry}>Try again</button>
          </PageEmpty>
        </div>
      ) : hit ? (
        <div className="code-head-meta">
          <div className="detail-badges">
            <Badge icon={kindIcon(hit.kind)} label={kindLabel(hit.kind)} />
            {hit.language !== 'unknown' && <Badge icon="code" label={hit.language} />}
            <Badge icon="file-code" label={`${hit.file}:${hit.startLine}${hit.endLine > hit.startLine ? `–${hit.endLine}` : ''}`} />
            {lines !== null && <Badge icon="list-ordered" label={`${lines} ${lines === 1 ? 'line' : 'lines'}`} />}
            {!exact && <Badge icon="info" label="closest match" tone="info" />}
          </div>
          {entry?.signature && <Code className="code-snippet mono" text={entry.signature} language={hit.language} />}
          {summary && <p className="hint code-blast"><Icon name="pulse" /> {summary}</p>}
          {others.length > 0 && (
            <div className="code-others">
              <span className="hint">{exact ? 'Also matches' : 'Did you mean'}</span>
              <VirtualItems items={others} what="symbols">{(shown) => (<ul className="chip-list">
                {shown.map((o) => (
                  <li key={o.hit.id}>
                    <button type="button" className="chip chip--button mono" title={o.hit.qualifiedName} onClick={() => onOpen(o.hit.qualifiedName)}>
                      <Icon name={kindIcon(o.hit.kind)} /> {o.hit.name} <span className="hint">{baseName(o.hit.file)}</span>
                    </button>
                  </li>
                ))}
              </ul>)}</VirtualItems>
            </div>
          )}
        </div>
      ) : (
        <p className="card-body hint">No symbol matches “{symbol}”. Try Search to find the exact name.</p>
      )}
    </PageCard>
  );
}

// ---------- Source ----------

function SourceViewer({ source, language, file }: { source: SourceView; language: string; file: string }) {
  const toast = useToast();
  const tokens = useMemo(() => highlightSource(source.lines.map((l) => l.code), language), [source, language]);
  const width = String(source.lines[source.lines.length - 1]?.n ?? 0).length;
  const copy = () => {
    const text = source.lines.map((l) => l.code).join('\n');
    void navigator.clipboard?.writeText(text).then(
      () => toast('ok', 'The source is copied.'),
      () => toast('err', 'Copying is blocked in this browser.'),
    );
  };
  return (
    <div className="src">
      <div className="src-bar">
        <span className="src-file mono" title={file}><Icon name="file-code" /> {baseName(file)}</span>
        <span className="hint">{source.lines.length} lines{language !== 'unknown' ? ` · ${language}` : ''}</span>
        <button type="button" className="btn btn-subtle btn-sm" onClick={copy} disabled={source.lines.length === 0}><Icon name="copy" /> Copy</button>
      </div>
      {source.notes.map((note) => <p key={note} className="src-note" role="note"><Icon name="warning" /> {note}</p>)}
      <pre className="src-code" tabIndex={0} aria-label={`Source of ${baseName(file)}`} style={{ ['--gutter' as string]: `${Math.max(2, width)}ch` }}>
        {source.lines.map((line, i) => (
          <span key={line.n} className="src-line" style={{ animationDelay: `${Math.min(i, 30) * 8}ms` }}>
            <span className="src-num" aria-hidden="true">{line.n}</span>
            <code>{(tokens[i] ?? []).map((t, j) => (t.cls === 'plain' ? t.text : <span key={j} className={`tok-${t.cls}`}>{t.text}</span>))}{'\n'}</code>
          </span>
        ))}
      </pre>
      {source.truncated && <p className="src-note"><Icon name="fold" /> {source.truncated.replace(/;.*$/, '.')}</p>}
    </div>
  );
}

// ---------- Lists ----------

function useRoving(count: number) {
  const [at, setAt] = useState(0);
  const list = useRef<HTMLUListElement>(null);
  const focus = (index: number) => {
    const next = Math.max(0, Math.min(count - 1, index));
    setAt(next);
    list.current?.querySelector<HTMLElement>(`[data-index="${next}"]`)?.focus();
  };
  const onKey = (event: KeyboardEvent<HTMLElement>, index: number, choose: () => void) => {
    switch (event.key) {
      case 'ArrowDown': focus(index + 1); break;
      case 'ArrowUp': focus(index - 1); break;
      case 'Home': focus(0); break;
      case 'End': focus(count - 1); break;
      case 'Enter': case ' ': choose(); break;
      default: return;
    }
    event.preventDefault();
  };
  return { at, setAt, list, onKey };
}

function HitRows({ hits, label, onOpen }: { hits: readonly SymbolHit[]; label: string; onOpen: (name: string) => void }) {
  const { at, setAt, list, onKey } = useRoving(hits.length);
  return (
    <ul ref={list} className="policy-list code-hit-list" role="listbox" aria-label={label}>
      {hits.map((hit, index) => {
        const code = isCodeKind(hit.kind);
        return (
          <li
            key={`${hit.id}|${index}`}
            data-index={index}
            role="option"
            aria-selected={index === at}
            aria-disabled={!code}
            tabIndex={index === at ? 0 : -1}
            className={`policy-row code-hit${code ? '' : ' code-hit--static'}`}
            style={{ animationDelay: `${Math.min(index, 16) * 16}ms` }}
            onFocus={() => setAt(index)}
            onClick={() => { setAt(index); if (code) onOpen(hit.qualifiedName); }}
            onKeyDown={(e) => onKey(e, index, () => { if (code) onOpen(hit.qualifiedName); })}
          >
            <KindTile kind={hit.kind} />
            <span className="code-hit-main">
              <span className="code-hit-name mono">{hit.name}</span>
              <span className="code-hit-loc mono" title={hit.file}>{hit.file}:{hit.startLine}</span>
            </span>
            <span className="code-hit-badges"><Badge icon={kindIcon(hit.kind)} label={kindLabel(hit.kind)} /></span>
            {code && <Icon name="chevron-right" className="code-hit-go" />}
          </li>
        );
      })}
    </ul>
  );
}

function RelatedView({ direction, loading, result, error, hits, onOpen }: {
  direction: 'callers' | 'callees';
  loading: boolean;
  result: { text: string; isError: boolean } | null;
  error: string | null;
  hits: readonly SymbolHit[];
  onOpen: (name: string) => void;
}) {
  const files = useMemo(() => new Set(hits.map((h) => h.file)).size, [hits]);
  if (loading) return <Skeleton lines={6} />;
  if (result?.isError || (error && !result)) {
    return <PageEmpty title={`The ${direction} could not be loaded`}><span className="hint">{result?.text || error}</span></PageEmpty>;
  }
  if (hits.length === 0) {
    const missing = result && /^No symbol matching/m.test(result.text);
    return <PageEmpty title={missing ? 'No symbol with this name' : direction === 'callers' ? 'Nothing calls this symbol' : 'This symbol calls nothing indexed'} />;
  }
  return (
    <div className="code-related">
      <p className="hint code-related-sum">
        <strong className="num">{hits.length}</strong> {direction} in <strong className="num">{files}</strong> {files === 1 ? 'file' : 'files'}, up to three steps away.
      </p>
      <HitRows hits={hits} label={direction === 'callers' ? 'Callers' : 'Callees'} onOpen={onOpen} />
    </div>
  );
}

// ---------- Impact ----------

function ImpactView({ loading, impact, text, error, onOpen }: { loading: boolean; impact: Impact | null; text: string; error: string | null; onOpen: (name: string) => void }) {
  const [file, setFile] = useState<string | null>(null);
  if (loading) return <Skeleton lines={6} />;
  if (error) return <PageEmpty title="The impact could not be computed"><span className="hint">{error}</span></PageEmpty>;
  if (!impact) return null;
  if (impact.missing) return <PageEmpty title="No symbol with this name" />;
  if (impact.hits.length === 0) {
    return <PageEmpty title="Nothing else is affected">{text && <Code className="code-fallback" language="markdown" text={text.trim()} />}</PageEmpty>;
  }
  const max = Math.max(1, ...impact.files.map((f) => f.hits.length));
  const shown = file ? impact.files.filter((f) => f.file === file).flatMap((f) => f.hits) : impact.hits;
  return (
    <div className="code-impact">
      <div className="figures code-impact-figures">
        <span className="figure"><span className="figure-value num"><CountUp value={impact.nodeCount} /></span><span className="figure-label">symbols reached</span></span>
        <span className="figure"><span className="figure-value num"><CountUp value={impact.edgeCount} /></span><span className="figure-label">links</span></span>
        <span className="figure"><span className="figure-value num"><CountUp value={impact.files.length} /></span><span className="figure-label">files</span></span>
      </div>
      <p className="hint">What a change here could touch, up to three steps out. Choose a file to see only its symbols.</p>
      <VirtualItems items={impact.files} what="files">{(shown) => (<ul className="tool-bars code-impact-files">
        {shown.map((f, i) => (
          <li key={f.file} style={{ animationDelay: `${i * 30}ms` }}>
            <button type="button" className={`tool-bar${file === f.file ? ' tool-bar--on' : ''}`} aria-pressed={file === f.file} onClick={() => setFile(file === f.file ? null : f.file)} title={f.file}>
              <span className="tool-bar-name mono">{baseName(f.file)}</span>
              <span className="tool-bar-track"><span style={{ width: `${Math.round((f.hits.length / max) * 100)}%` }} /></span>
              <span className="tool-bar-num num">{f.hits.length}</span>
              <span className="tool-bar-meta mono">{f.file.split(/[\\/]/).slice(0, -1).join('/') || '/'}</span>
            </button>
          </li>
        ))}
      </ul>)}</VirtualItems>
      {impact.files.length > 12 && <p className="hint">And {impact.files.length - 12} more files.</p>}
      <HitRows key={file ?? ''} hits={shown} label="Affected symbols" onOpen={onOpen} />
    </div>
  );
}

// ---------- Neighbourhood diagram ----------

const W = 640;
const NODE_W = 168;
const NODE_H = 34;
const ROW = 46;
const CENTER_W = 176;

function clip(text: string, max = 20): string {
  return text.length > max ? `${text.slice(0, max - 1)}…` : text;
}

function NeighbourhoodDiagram({ center, centerKind, data, onOpen, onMore }: {
  center: string;
  centerKind: string;
  data: ReturnType<typeof neighbourhood>;
  onOpen: (name: string) => void;
  onMore: (side: 'callers' | 'callees') => void;
}) {
  type Slot = { kind: 'node'; n: Neighbor } | { kind: 'more'; count: number } | { kind: 'none' };
  const side = (list: readonly Neighbor[], more: number): Slot[] => {
    const slots: Slot[] = list.map((n) => ({ kind: 'node', n }));
    if (more > 0) slots.push({ kind: 'more', count: more });
    return slots.length ? slots : [{ kind: 'none' }];
  };
  const left = side(data.callers, data.moreCallers);
  const right = side(data.callees, data.moreCallees);
  const rows = Math.max(left.length, right.length, 3);
  const h = rows * ROW + 24;
  const cy = h / 2;
  const cx = (W - CENTER_W) / 2;
  const yOf = (i: number, n: number) => cy + (i - (n - 1) / 2) * ROW;
  const xL = 6;
  const xR = W - NODE_W - 6;

  const activate = (slot: Slot, dir: 'callers' | 'callees') => {
    if (slot.kind === 'node' && isCodeKind(slot.n.kind)) onOpen(slot.n.qualifiedName);
    else if (slot.kind === 'more') onMore(dir);
  };

  const renderSide = (slots: Slot[], dir: 'callers' | 'callees') => slots.map((slot, i) => {
    const y = yOf(i, slots.length);
    const x = dir === 'callers' ? xL : xR;
    const fromX = dir === 'callers' ? x + NODE_W : cx + CENTER_W;
    const toX = dir === 'callers' ? cx : x;
    const fromY = dir === 'callers' ? y : cy;
    const toY = dir === 'callers' ? cy : y;
    const mid = (fromX + toX) / 2;
    const path = `M${fromX},${fromY} C${mid},${fromY} ${mid},${toY} ${toX},${toY}`;
    const delay = 120 + i * 70;
    const clickable = slot.kind === 'more' || (slot.kind === 'node' && isCodeKind(slot.n.kind));
    const label = slot.kind === 'node' ? slot.n.name : slot.kind === 'more' ? `+${slot.count} more` : dir === 'callers' ? 'No callers' : 'No callees';
    const name = slot.kind === 'node'
      ? `Open ${dir === 'callers' ? 'caller' : 'callee'} ${slot.n.qualifiedName}`
      : slot.kind === 'more' ? `Show all ${dir}` : label;
    const weak = slot.kind === 'node' && (slot.n.confidence === 'ambiguous' || slot.n.edge === null);
    return (
      <g key={`${dir}-${i}`}>
        {slot.kind !== 'none' && (
          <>
            <path className={`nb-edge${weak ? ' nb-edge--weak' : ''}`} d={path} pathLength={1} style={{ animationDelay: `${delay}ms` }} />
            {!weak && <path className="nb-flow" d={path} style={{ animationDelay: `${delay + 600}ms` }} />}
          </>
        )}
        <g transform={`translate(${x},${y - NODE_H / 2})`}>
        <g
          className={`nb-node nb-node--${slot.kind}${clickable ? ' nb-node--link' : ''}`}
          style={{ animationDelay: `${delay}ms` }}
          {...(clickable ? {
            role: 'link',
            tabIndex: 0,
            'aria-label': name,
            onClick: () => activate(slot, dir),
            onKeyDown: (e: KeyboardEvent<SVGGElement>) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); activate(slot, dir); } },
          } : { 'aria-label': name, role: 'img' })}
        >
          <title>{slot.kind === 'node' ? `${slot.n.qualifiedName}\n${slot.n.file}:${slot.n.startLine}${slot.n.edge ? ` · ${slot.n.edge}${slot.n.confidence ? `, ${slot.n.confidence}` : ''}` : ''}` : label}</title>
          <rect className="nb-box" width={NODE_W} height={NODE_H} rx={7} />
          {slot.kind === 'node' && <circle className="nb-dot" data-kind={slot.n.kind} cx={14} cy={NODE_H / 2} r={4} />}
          <text className="nb-label" x={slot.kind === 'node' ? 26 : NODE_W / 2} y={NODE_H / 2 + 4} textAnchor={slot.kind === 'node' ? 'start' : 'middle'}>{clip(label)}</text>
        </g>
        </g>
      </g>
    );
  });

  return (
    <div className="nb">
      <svg className="nb-svg" viewBox={`0 0 ${W} ${h}`} role="group" aria-label={`Callers and callees of ${center}`}>
        <defs>
          <radialGradient id="nb-glow">
            <stop offset="0%" stopColor="var(--accent)" stopOpacity="0.28" />
            <stop offset="100%" stopColor="var(--accent)" stopOpacity="0" />
          </radialGradient>
        </defs>
        <text className="nb-heading" x={xL} y={14}>Callers</text>
        <text className="nb-heading" x={W - 6} y={14} textAnchor="end">Callees</text>
        {renderSide(left, 'callers')}
        {renderSide(right, 'callees')}
        <g transform={`translate(${cx},${cy - 22})`}>
        <g className="nb-center" role="img" aria-label={`${center}, ${kindLabel(centerKind)}`}>
          <ellipse className="nb-halo" cx={CENTER_W / 2} cy={22} rx={CENTER_W * 0.75} ry={46} fill="url(#nb-glow)" />
          <rect className="nb-center-box" width={CENTER_W} height={44} rx={10} />
          <text className="nb-center-kind" x={CENTER_W / 2} y={16} textAnchor="middle">{kindLabel(centerKind)}</text>
          <text className="nb-center-label" x={CENTER_W / 2} y={33} textAnchor="middle">{clip(center, 21)}</text>
        </g>
        </g>
      </svg>
      <p className="hint nb-legend"><span className="nb-key nb-key--solid" /> direct call <span className="nb-key nb-key--weak" /> indirect or uncertain</p>
    </div>
  );
}
