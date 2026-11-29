import { Fragment, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import JsonTree from '../components/JsonTree';
import { arrivedIds, compact, duration, logPageFrom, logStats, savedBy, type LogEntry } from '../logModel';
import { ago } from '../memoryModel';
import { useModeAllows, usePersistentState, useQuery, useStore } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import CountUp from '../ui/CountUp';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';

const LIMIT = 200;
/** How long a row that just arrived keeps its mark; the sweep in shell.css fits inside it. */
const ARRIVED_MS = 1800;
const NONE_ARRIVED: ReadonlySet<number> = new Set();

/** Every MCP call this environment handled for the project: what, when, how long, how big, what it saved. Never the content. */
export function LogsPage() {
  const showRaw = useModeAllows('hardcore');
  const store = useStore();
  const [draft, setDraft] = useState('');
  const [tool, setTool] = useState('');
  const [before, setBefore] = useState<number[]>([]);
  const [state, setState] = useState<'all' | 'errors' | 'saving'>('all');
  const [open, setOpen] = useState<number | null>(null);
  const [byToolOpen, setByToolOpen] = usePersistentState('logs:by-tool', false);
  const cursor = before[before.length - 1] ?? null;

  const args = useMemo(() => ({ limit: LIMIT, ...(tool ? { tool } : {}), ...(cursor === null ? {} : { before: cursor }) }), [tool, cursor]);
  const query = useQuery('ax_logs', args, { maxAgeMs: 10_000, ...(cursor === null ? { refreshMs: 15_000 } : {}) });
  const page = useMemo(() => logPageFrom(query.result?.structuredContent), [query.result]);
  const entries = useMemo(
    () => (page?.entries ?? []).filter((e) => (state === 'all' ? true : state === 'errors' ? !e.ok : savedBy(e) > 0)),
    [page, state],
  );
  const stats = useMemo(() => logStats(page?.entries ?? []), [page]);
  const maxMs = useMemo(() => Math.max(1, ...entries.map((e) => e.durationMs ?? 0)), [entries]);
  const maxCalls = Math.max(1, ...stats.tools.map((t) => t.calls));

  // A call that was not in the previous answer for this same list has arrived:
  // its row gets a mark for a moment. Another filter or page starts over.
  const list = `${tool}|${cursor ?? ''}`;
  const seen = useRef<{ list: string; ids: ReadonlySet<number> } | null>(null);
  const [arrived, setArrived] = useState(NONE_ARRIVED);
  useEffect(() => {
    if (!page) return undefined;
    const fresh = arrivedIds(seen.current?.list === list ? seen.current.ids : null, page.entries);
    seen.current = { list, ids: new Set(page.entries.map((e) => e.id)) };
    setArrived(fresh.size ? fresh : NONE_ARRIVED);
    if (!fresh.size) return undefined;
    const timer = window.setTimeout(() => setArrived(NONE_ARRIVED), ARRIVED_MS);
    return () => window.clearTimeout(timer);
  }, [page, list]);

  const apply = (next: string) => {
    setTool(next);
    setDraft(next);
    setBefore([]);
    setOpen(null);
    // Asking always shows the newest calls, also when a cached answer for this filter is still fresh.
    void store.fetch('ax_logs', { limit: LIMIT, ...(next ? { tool: next } : {}) }, { force: true }).catch(() => {});
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    apply(draft.trim());
  };

  return (
    <PageShell className="page--wide page--fill log-page">
      <PageHero eyebrow="Environment" title="Call log" subtitle="Every MCP call this environment handled for the project: what was called, when, how long it took, how big the answer was and what it saved. Never the content." />

      <div className="stat-strip" aria-label="Call log in numbers">
        <span className="stat"><span className="stat-value num"><CountUp value={stats.calls} /></span><span className="stat-label">{cursor === null ? 'latest calls' : 'calls on this page'}</span></span>
        <span className={`stat${stats.errors ? ' stat--danger' : ''}`}><span className="stat-value num">{stats.errors}</span><span className="stat-label">failed</span></span>
        <span className="stat"><span className="stat-value num">{duration(stats.avgMs)}</span><span className="stat-label">average</span></span>
        <span className="stat"><span className="stat-value num">{duration(stats.p95Ms)}</span><span className="stat-label">95% within</span></span>
        <span className="stat"><span className="stat-value num">{compact(stats.tokens)}</span><span className="stat-label">tokens sent</span></span>
        <span className="stat stat--ok" title="Compared with reading the files themselves"><span className="stat-value num">{compact(stats.saved)}</span><span className="stat-label">tokens saved</span></span>
        {query.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>

      <PageCard
        className="log-card"
        title="MCP call log"
        description={tool ? `The latest calls of ${tool}.` : 'The latest calls. Open a row to see everything about it.'}
        actions={
          <button type="button" className={`btn btn-secondary btn-sm log-bytool-toggle${byToolOpen ? ' is-on' : ''}`} aria-expanded={byToolOpen} aria-controls="log-bytool" onClick={() => setByToolOpen(!byToolOpen)}>
            <Icon name="list-tree" /> By tool <span className="hint num">{stats.tools.length}</span> <Icon name={byToolOpen ? 'chevron-up' : 'chevron-down'} />
          </button>
        }
        footer={
          <div className="admin-actions">
            <button type="button" className="btn btn-secondary btn-sm" disabled={before.length === 0} onClick={() => { setBefore([]); setOpen(null); }}>Newest</button>
            <button type="button" className="btn btn-secondary btn-sm" disabled={!page || page.nextBefore === null || query.loading} onClick={() => { if (page?.nextBefore != null) { setBefore((b) => [...b, page.nextBefore as number]); setOpen(null); } }}>Older</button>
          </div>
        }
      >
        <div className="filter-stack">
          <form className="filter-row" onSubmit={submit} role="search">
            <div className="search-field search-field--grow">
              <Icon name="search" />
              <input type="search" className="search-input" aria-label="Filter by tool" placeholder="Only this tool, for example ax_explore" value={draft} onChange={(e) => setDraft(e.target.value)} />
            </div>
            <button type="submit" className="btn btn-sm">Show</button>
            {tool && <button type="button" className="btn btn-subtle btn-sm" onClick={() => apply('')}>All tools</button>}
            <Segmented label="Result" value={state} options={['all', 'errors', 'saving'] as const} onChange={setState} render={(v) => (v === 'all' ? 'All calls' : v === 'errors' ? 'Only failed' : 'Only saving')} />
          </form>
        </div>

        {byToolOpen && (
          <div className="log-bytool" id="log-bytool">
            {stats.tools.length === 0 ? <p className="hint">Nothing yet.</p> : (
              <table className="log-tools">
                <thead>
                  <tr>
                    <th scope="col">Tool</th>
                    <th scope="col" className="num">Calls</th>
                    <th scope="col" className="num">Failed</th>
                    <th scope="col" className="num">Avg</th>
                    <th scope="col" className="num">Tokens sent</th>
                    <th scope="col" className="num">Saved</th>
                  </tr>
                </thead>
                <tbody>
                  {stats.tools.map((t) => (
                    <tr key={t.tool} className={tool === t.tool ? 'is-on' : ''}>
                      <td>
                        <button type="button" className="log-tools-name mono" onClick={() => apply(tool === t.tool ? '' : t.tool)} aria-pressed={tool === t.tool} title={tool === t.tool ? 'Show all tools' : `Show only ${t.tool}`}>
                          {t.tool}
                          <span className="log-tools-bar" aria-hidden="true"><span style={{ width: `${Math.round((t.calls / maxCalls) * 100)}%` }} /></span>
                        </button>
                      </td>
                      <td className="num">{t.calls}</td>
                      <td className={`num${t.errors ? ' danger-text' : ''}`}>{t.errors || '–'}</td>
                      <td className="num">{duration(t.avgMs)}</td>
                      <td className="num">{compact(t.tokens)}</td>
                      <td className="num ok-text">{t.saved ? compact(t.saved) : '–'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}
          </div>
        )}

        <div className="log-body" data-testid="call-log-body" aria-busy={query.loading || query.refreshing}>
          {query.loading ? <Skeleton lines={8} /> : !page ? (
            <PageEmpty title="The call log could not be read"><span className="hint">{query.result?.text || query.error}</span></PageEmpty>
          ) : entries.length === 0 ? (
            <PageEmpty title={state === 'errors' ? 'No failed calls here.' : state === 'saving' ? 'No call on this page saved tokens.' : 'No calls recorded'} />
          ) : (
            <div className={`log-scroll${query.refreshing ? ' log-list--stale' : ''}`}>
              <table className="log-table" data-testid="call-log">
                <thead>
                  <tr>
                    <th scope="col" className="log-c-state"><span className="sr-only">Result</span></th>
                    <th scope="col">Time</th>
                    <th scope="col">Tool</th>
                    <th scope="col">Transport</th>
                    <th scope="col" className="log-c-dur">Duration</th>
                    <th scope="col" className="num">Tokens</th>
                    <th scope="col" className="num">Chars</th>
                    <th scope="col" className="num">Saved</th>
                    <th scope="col" className="num">Files avoided</th>
                    <th scope="col" className="log-c-open"><span className="sr-only">Details</span></th>
                  </tr>
                </thead>
                <tbody>
                  {entries.map((e, index) => {
                    const isOpen = open === e.id;
                    const saved = savedBy(e);
                    return (
                      <Fragment key={e.id}>
                        <tr
                          className={`log-row${isOpen ? ' is-open' : ''}${e.ok ? '' : ' is-failed'}${arrived.has(e.id) ? ' is-arrived' : ''}`}
                          style={{ animationDelay: `${Math.min(index, 16) * 10}ms` }}
                          onClick={() => setOpen(isOpen ? null : e.id)}
                        >
                          <td className="log-c-state"><span className="log-dot" data-ok={e.ok} aria-label={e.ok ? 'ok' : 'failed'} /></td>
                          <td className="log-c-time mono" title={new Date(e.at).toLocaleString()}>{clock(e.at)} <span className="hint">{ago(e.at)}</span></td>
                          <td className="log-c-tool mono">
                            {e.tool}
                            {!e.ok && <span className="log-flag log-flag--err">failed</span>}
                            {e.replicaOrigin && <span className="log-flag" title={`Copied from ${e.replicaOrigin}`}>replica</span>}
                          </td>
                          <td className="hint">{e.transport || 'mcp'}</td>
                          <td className="log-c-dur">
                            <span className="log-duration" title={duration(e.durationMs)}>
                              <span className="log-bar"><span style={{ width: `${Math.max(3, Math.round(((e.durationMs ?? 0) / maxMs) * 100))}%` }} /></span>
                              <span className="mono">{duration(e.durationMs)}</span>
                            </span>
                          </td>
                          <td className="num">{compact(e.responseTokens)}</td>
                          <td className="num hint">{compact(e.responseChars)}</td>
                          <td className="num ok-text">{saved > 0 ? compact(saved) : <span className="hint">–</span>}</td>
                          <td className="num">{(e.counterfactualFiles ?? 0) > 0 ? e.counterfactualFiles : <span className="hint">–</span>}</td>
                          <td className="log-c-open">
                            <button
                              type="button"
                              className="icon-btn"
                              aria-expanded={isOpen}
                              aria-label={isOpen ? `Hide details of call ${e.id}` : `Show details of call ${e.id}`}
                              onClick={(ev) => { ev.stopPropagation(); setOpen(isOpen ? null : e.id); }}
                            >
                              <Icon name={isOpen ? 'chevron-up' : 'chevron-down'} />
                            </button>
                          </td>
                        </tr>
                        {isOpen && (
                          <tr className="log-detail-row">
                            <td colSpan={10}>
                              <CallDetail entry={e} showRaw={showRaw} onTool={() => apply(e.tool)} />
                            </td>
                          </tr>
                        )}
                      </Fragment>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </div>
      </PageCard>
    </PageShell>
  );
}

function CallDetail({ entry, showRaw, onTool }: { entry: LogEntry; showRaw: boolean; onTool: () => void }) {
  return (
    <div className="log-detail">
      <dl className="detail-meta log-detail-meta">
        <dt>Call</dt><dd className="mono">#{entry.id}</dd>
        <dt>When</dt><dd>{new Date(entry.at).toLocaleString()} ({ago(entry.at)})</dd>
        <dt>Result</dt><dd className={entry.ok ? 'ok-text' : 'danger-text'}>{entry.ok ? 'ok' : 'failed'}</dd>
        <dt>Duration</dt><dd>{duration(entry.durationMs)}</dd>
        <dt>Sent</dt><dd>{entry.responseTokens.toLocaleString()} tokens · {entry.responseChars.toLocaleString()} characters</dd>
        <dt>Transport</dt><dd>{entry.transport || 'mcp'}</dd>
        {entry.replicaOrigin && <><dt>From</dt><dd className="mono">{entry.replicaOrigin}</dd></>}
      </dl>
      <Savings entry={entry} />
      <div className="log-detail-actions">
        <button type="button" className="btn btn-subtle btn-sm" onClick={onTool}><Icon name="filter" /> Only {entry.tool}</button>
      </div>
      {showRaw && <details className="admin-json detail-raw"><summary>Raw data</summary><JsonTree value={entry} /></details>}
    </div>
  );
}

/** What this one answer saved compared with an agent reading the files itself. */
function Savings({ entry }: { entry: LogEntry }) {
  const saved = savedBy(entry);
  const without = entry.counterfactualTokens ?? (saved > 0 ? entry.responseTokens + saved : null);
  if (!entry.savingsEligible && saved === 0) {
    return <p className="hint log-savings-none">This kind of call does not replace file reads, so it counts no savings.</p>;
  }
  const share = without ? Math.round((saved / without) * 100) : null;
  return (
    <div className="log-savings">
      <div className="log-savings-bar" aria-hidden="true">
        <span className="log-savings-sent" style={{ flexGrow: Math.max(entry.responseTokens, 1) }} />
        <span className="log-savings-saved" style={{ flexGrow: Math.max(saved, 0.0001) }} />
      </div>
      <dl className="detail-meta">
        <dt>Saved</dt><dd className="ok-text">{saved.toLocaleString()} tokens{share !== null ? ` (${share}%)` : ''}</dd>
        {without !== null && <><dt>Without ax</dt><dd>{without.toLocaleString()} tokens to read the files</dd></>}
        {entry.counterfactualFiles !== null && <><dt>Files avoided</dt><dd>{entry.counterfactualFiles}{entry.counterfactualExactFiles !== null ? ` (${entry.counterfactualExactFiles} named exactly)` : ''}</dd></>}
      </dl>
    </div>
  );
}

/** "14:03:27" in local time. */
function clock(at: number): string {
  return new Date(at).toLocaleTimeString(undefined, { hour: '2-digit', minute: '2-digit', second: '2-digit' });
}
