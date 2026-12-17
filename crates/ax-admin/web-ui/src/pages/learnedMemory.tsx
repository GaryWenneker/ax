import { useCallback, useEffect, useState, type ReactNode } from 'react';
import type { Tool } from '../api';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { hasAdminAccess, hashFor, type PageId } from '../pages';
import Icon from '../ui/Icon';
import { PageCard, PageCardBody, PageEmpty, PageHero, PageLoading, PageShell, PageStack } from '../ui/Layout';
import { VirtualItems } from '../ui/VirtualList';
import {
  COMPONENT_STATE_LABEL, DISCOVERY_TOOL, KNOWLEDGE_STATUSES, KNOWLEDGE_TYPES, LEARNED_TOOL, LEARNED_VIEWS, PLAN_ARGS, SETTINGS_TOOL,
  cancelArgs, cancelState, componentsOf, conflictsOf, datasetDetailOf, datasetShowArgs, datasetsOf, evaluationsOf, feasibilityLabel,
  knowledgePageOf, learnedViewOf, listArgs, onOffLabel, overviewOf, planOf, planState, recordDetailOf, resolveArgs, resolveState,
  startArgs, startState, stateTone, trainingOf, words,
  type ButtonState, type ClaimLabel, type Component, type ConflictRow, type DatasetDetail, type DatasetRow, type Evaluations, type Fact,
  type Gate, type JobRow, type KnowledgePage, type LearnedViewId, type OnOff, type Overview, type RecordDetail, type TrainPlan,
  type TrainingStatus,
} from '../learnedMemoryModel';
import { Problem, useAccess } from './settingsAccess';
import '../styles/pages/settings.css';
import '../styles/pages/learnedMemory.css';

// The Learned memory pages (P13 decisions 3, 7 and 8). Every page reads
// `ax_learned_memory`; the Overview also reads `ax_capabilities` and, for an
// admin, `ax_settings`. What each answer means is in `learnedMemoryModel`.

const PAGE_OF_VIEW: Readonly<Record<LearnedViewId, PageId>> = {
  overview: 'learned-overview',
  knowledge: 'learned-knowledge',
  conflicts: 'learned-conflicts',
  datasets: 'learned-datasets',
  training: 'learned-training',
  evaluations: 'learned-evaluations',
};

interface Ask {
  title: string;
  message: string;
  label: string;
  run: () => void;
}

// ---- small parts ----

function StateBadge({ state, label }: { state: string; label?: string }) {
  const tone = stateTone(state);
  const icon = tone === 'ok' ? 'check' : tone === 'danger' ? 'error' : tone === 'warn' ? 'warning' : 'info';
  return <Badge icon={icon} label={label ?? words(state)} tone={tone} />;
}

function OnOffBadge({ value }: { value: OnOff }) {
  return <StateBadge state={value === true ? 'on' : value === false ? 'off' : 'unknown'} label={onOffLabel(value)} />;
}

/** "Derived (advisory)" or "Generated": never styled as verified evidence. */
function Claim({ label }: { label: ClaimLabel }) {
  return (
    <span className={`lm-claim lm-claim--${label.kind}`} title={label.about}>
      <Icon name={label.kind === 'derived' ? 'lightbulb' : 'sparkle'} />
      {label.text}
      <span className="sr-only">: {label.about}</span>
    </span>
  );
}

function Facts({ facts, label }: { facts: readonly Fact[]; label: string }) {
  if (facts.length === 0) return null;
  return (
    <dl className="lm-facts" aria-label={label}>
      {facts.map((fact) => (
        <div key={fact.label} className="lm-fact"><dt>{fact.label}</dt><dd>{fact.value}</dd></div>
      ))}
    </dl>
  );
}

/** A write control: disabled with its reason shown and tied to it for assistive technology. */
function WriteButton({ state, icon, busy, onClick, primary = false }: { state: ButtonState; icon: string; busy: boolean; onClick: () => void; primary?: boolean }) {
  const reasonId = `lm-why-${state.label.replace(/[^A-Za-z0-9]+/g, '-')}`;
  return (
    <span className="lm-write">
      <button
        type="button"
        className={`stg-btn${primary ? ' stg-btn--primary' : ''}`}
        disabled={state.disabled || busy}
        aria-describedby={state.reason ? reasonId : undefined}
        onClick={onClick}
      >
        <Icon name={icon} /> {state.label}
      </button>
      {state.reason && <span id={reasonId} className="lm-why">{state.reason}</span>}
    </span>
  );
}

function RecordLink({ id, onOpen }: { id: string; onOpen: (id: string) => void }) {
  return <button type="button" className="lm-link" onClick={() => onOpen(id)} aria-label={`Open record ${id}`}><code>{id}</code></button>;
}

function Scroll({ label, children }: { label: string; children: ReactNode }) {
  return <div className="lm-scroll" tabIndex={0} role="region" aria-label={label}>{children}</div>;
}

// ---- one record, with lineage ----

function RecordPanel({ id, onOpen, onClose }: { id: string; onOpen: (id: string) => void; onClose: () => void }) {
  const { call, busy, error } = useAccess(LEARNED_TOOL);
  const [detail, setDetail] = useState<RecordDetail | null>(null);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let live = true;
    setDetail(null);
    setLoaded(false);
    void call({ action: 'show', id }).then((answer) => {
      if (!live) return;
      setDetail(recordDetailOf(answer));
      setLoaded(true);
    });
    return () => { live = false; };
  }, [call, id]);

  const record = detail?.record;
  return (
    <PageCard
      title={`Record ${id}`}
      className="lm-detail"
      actions={<button type="button" className="stg-btn" onClick={onClose}><Icon name="close" /> Close</button>}
    >
      <PageCardBody>
        <Problem message={error} />
        {!loaded && busy && <PageLoading label="Reading the record…" />}
        {loaded && !record && !error && <PageEmpty title="This record is not readable here." />}
        {record && detail && (
          <>
            <div className="lm-row">
              <Claim label={record.label} />
              <StateBadge state={record.status} />
              <span className="lm-dim">{words(record.type)}</span>
            </div>
            {record.statement
              ? <blockquote className="lm-statement">{record.statement}</blockquote>
              : <p className="stg-panel-about">This record keeps no text{record.statusReason ? ` (${words(record.statusReason)})` : ''}.</p>}
            <Facts
              label="Record facts"
              facts={[
                { label: 'Source check', value: words(record.sourceCheck) },
                { label: 'Training eligible', value: record.trainingEligible === null ? '—' : record.trainingEligible ? 'yes' : 'no' },
                ...(record.createdAt ? [{ label: 'Created', value: record.createdAt }] : []),
                ...(record.validUntil ? [{ label: 'Valid until', value: record.validUntil }] : []),
              ]}
            />
            <h3 className="lm-sub">Lineage</h3>
            {detail.lineage.length === 0 ? (
              <p className="stg-panel-about">No lineage is readable for this caller.</p>
            ) : (
              <Scroll label={`Lineage of ${id}`}>
                <VirtualItems items={detail.lineage} what="source records">{(shown) => (<table className="stg-table">
                  <thead><tr><th scope="col">Source record</th><th scope="col">Revision</th><th scope="col">Observed</th></tr></thead>
                  <tbody>
                    {shown.map((row) => (
                      <tr key={`${row.source}-${row.revision ?? ''}`}>
                        <td><code>{row.source}</code></td>
                        <td><code>{row.revision ?? '—'}</code></td>
                        <td>{row.observedAt ?? '—'}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>)}</VirtualItems>
              </Scroll>
            )}
            {detail.conflicts.length > 0 && (
              <>
                <h3 className="lm-sub">Conflicts</h3>
                <VirtualItems items={detail.conflicts} what="conflicts">{(shown) => (<ul className="lm-list">
                  {shown.map((c) => (
                    <li key={c.id}>
                      <StateBadge state={c.state} /> <code>{c.id}</code> with{' '}
                      <RecordLink id={c.a === id ? c.b : c.a} onOpen={onOpen} />: {c.reason}
                    </li>
                  ))}
                </ul>)}</VirtualItems>
              </>
            )}
            {detail.nearDuplicates.length > 0 && (
              <>
                <h3 className="lm-sub">Near duplicates</h3>
                <VirtualItems items={detail.nearDuplicates} what="near duplicates">{(shown) => (<ul className="lm-list">
                  {shown.map((d) => (
                    <li key={d.other}>
                      <RecordLink id={d.other} onOpen={onOpen} />
                      {d.similarity !== null && <span className="lm-dim"> similarity {d.similarity.toFixed(2)}</span>}
                    </li>
                  ))}
                </ul>)}</VirtualItems>
              </>
            )}
          </>
        )}
      </PageCardBody>
    </PageCard>
  );
}

// ---- overview ----

function GateFact({ title, gate }: { title: string; gate: Gate }) {
  return (
    <div className="lm-gate">
      <span className="lm-gate-title">{title}</span>
      <OnOffBadge value={gate.enabled} />
      {gate.reason && <span className="lm-why">{gate.reason}</span>}
    </div>
  );
}

function ComponentsTable({ parts }: { parts: readonly Component[] }) {
  const built = parts.filter((p) => !p.deferred);
  const deferred = parts.filter((p) => p.deferred);
  // fixed-list: the optional parts of ax (eight built ones plus the deferred rows discovery names), a fixed set
  const rows = (list: readonly Component[]) => list.map((part) => (
    <tr key={part.id} data-state={part.state}>
      <th scope="row">{part.label}</th>
      <td><StateBadge state={part.state} label={COMPONENT_STATE_LABEL[part.state]} /></td>
      <td className="lm-wide">{part.detail ?? '—'}</td>
    </tr>
  ));
  return (
    <Scroll label="Components">
      <table className="stg-table" aria-label="Components and their state">
        <thead><tr><th scope="col">Part</th><th scope="col">State</th><th scope="col">Why</th></tr></thead>
        <tbody>{rows(built)}</tbody>
        {deferred.length > 0 && (
          <tbody aria-label="Deferred parts">
            <tr className="lm-group-head"><th scope="rowgroup" colSpan={3}>Deferred: not built, no page</th></tr>
            {rows(deferred)}
          </tbody>
        )}
      </table>
    </Scroll>
  );
}

function OverviewView({ tools, pages }: { tools: readonly Tool[]; pages: readonly PageId[] }) {
  const learned = useAccess(LEARNED_TOOL);
  // Discovery and settings are extra: an older server without them shows fewer states, never an error.
  const discovery = useAccess(DISCOVERY_TOOL);
  const settingsTool = useAccess(SETTINGS_TOOL);
  const offersSettings = tools.some((tool) => tool.name === SETTINGS_TOOL);
  const [overview, setOverview] = useState<Overview | null>(null);
  const [parts, setParts] = useState<Component[]>([]);

  const learnedCall = learned.call;
  const discoveryCall = discovery.call;
  const settingsCall = settingsTool.call;
  useEffect(() => {
    let live = true;
    setOverview(null);
    void Promise.all([
      learnedCall({ action: 'status' }),
      learnedCall({ action: 'hardware' }),
      discoveryCall({}),
      offersSettings ? settingsCall({}) : Promise.resolve(null),
    ]).then(([status, hardware, found, settings]) => {
      if (!live) return;
      setOverview(overviewOf(status, hardware, found, settings));
      setParts(componentsOf(found, settings));
    });
    return () => { live = false; };
  }, [learnedCall, discoveryCall, settingsCall, offersSettings]);

  const links = LEARNED_VIEWS.filter((v) => v.id !== 'overview' && pages.includes(PAGE_OF_VIEW[v.id]));

  return (
    <>
      <Problem message={learned.error} />
      {!overview && <PageLoading label={`Asking ${learned.environment}…`} />}
      {overview && (
        <>
          <PageCard title="State" description="As the server's own gate reads it.">
            <PageCardBody>
              <div className="lm-gates">
                <GateFact title="Learned memory" gate={overview.learned} />
                <GateFact title="Training" gate={overview.training} />
              </div>
              {overview.warnings.length > 0 && (
                <ul className="lm-list lm-warnings" aria-label="Warnings">
                  {/* fixed-list: the status, module and hardware warnings, a bounded set of checks without repeats */}
                  {overview.warnings.map((w) => <li key={w}><Icon name="warning" /> {w}</li>)}
                </ul>
              )}
            </PageCardBody>
          </PageCard>

          <PageCard title="Store">
            <PageCardBody>
              {overview.counts === null ? (
                <PageEmpty title={overview.note ?? 'There is no store for this project yet.'} />
              ) : (
                <>
                  <Facts
                    label="Store counts"
                    facts={[
                      ...overview.counts.map((c) => ({ label: words(c.status), value: c.count.toLocaleString('en-US') })),
                      ...(overview.trainingEligible === null ? [] : [{ label: 'Training eligible', value: String(overview.trainingEligible) }]),
                      ...(overview.openConflicts === null ? [] : [{ label: 'Open conflicts', value: String(overview.openConflicts) }]),
                      ...(overview.nearDuplicates === null ? [] : [{ label: 'Near duplicates', value: String(overview.nearDuplicates) }]),
                    ]}
                  />
                  {overview.hidden > 0 && <p className="stg-panel-about">{overview.hidden} records are hidden from this caller (owner-only). They are counted, never shown.</p>}
                  {overview.lastRun.length > 0 && (
                    <>
                      <h3 className="lm-sub">Last run</h3>
                      <Facts label="Last run" facts={overview.lastRun} />
                    </>
                  )}
                </>
              )}
            </PageCardBody>
          </PageCard>

          {overview.providers && (
            <PageCard title="Memory providers" description="The resolved memoryProviders setting. The layer also routes recall (non-learned).">
              <PageCardBody>
                <Facts
                  label="Memory providers"
                  facts={[
                    { label: 'Layer', value: onOffLabel(overview.providers.enabled) },
                    { label: 'Kinds', value: overview.providers.kinds.join(', ') || '—' },
                    { label: 'Order', value: overview.providers.order.join(' > ') || '—' },
                    ...(overview.providers.timeoutMs === null ? [] : [{ label: 'Timeout', value: `${overview.providers.timeoutMs} ms` }]),
                  ]}
                />
              </PageCardBody>
            </PageCard>
          )}

          <PageCard title="Components" description="Which optional parts are on, off, unavailable or deferred, from discovery and the module status.">
            <PageCardBody>
              {parts.length === 0 ? <PageEmpty title="The server did not describe its components." /> : <ComponentsTable parts={parts} />}
            </PageCardBody>
          </PageCard>

          {(overview.limits.length > 0 || overview.hardware.length > 0) && (
            <PageCard title="Limits and hardware">
              <PageCardBody>
                <Facts label="Limits" facts={overview.limits} />
                <Facts label="Hardware" facts={overview.hardware} />
              </PageCardBody>
            </PageCard>
          )}

          {links.length > 0 && (
            <nav className="lm-links" aria-label="Learned memory pages">
              {links.map((v) => <a key={v.id} className="stg-btn" href={hashFor(PAGE_OF_VIEW[v.id])}>{v.label}</a>)}
            </nav>
          )}
        </>
      )}
    </>
  );
}

// ---- knowledge ----

function KnowledgeView() {
  const { call, busy, error, environment } = useAccess(LEARNED_TOOL);
  const [status, setStatus] = useState('');
  const [type, setType] = useState('');
  const [cursors, setCursors] = useState<(string | null)[]>([null]);
  const [page, setPage] = useState<KnowledgePage | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const after = cursors[cursors.length - 1] ?? null;

  useEffect(() => {
    let live = true;
    setPage(null);
    void call(listArgs({ status, type, after })).then((answer) => {
      if (live) setPage(knowledgePageOf(answer));
    });
    return () => { live = false; };
  }, [call, status, type, after]);

  const refilter = (set: (v: string) => void) => (value: string) => { set(value); setCursors([null]); };

  return (
    <>
      <Problem message={error} />
      <PageCard title="Records" description="Every record is derived from source records and is advisory. Nothing here is verified evidence.">
        <PageCardBody>
          <div className="lm-filters">
            <label>
              Status
              <select className="stg-input" value={status} onChange={(e) => refilter(setStatus)(e.target.value)}>
                <option value="">Any</option>
                {KNOWLEDGE_STATUSES.map((s) => <option key={s} value={s}>{words(s)}</option>)}
              </select>
            </label>
            <label>
              Type
              <select className="stg-input" value={type} onChange={(e) => refilter(setType)(e.target.value)}>
                <option value="">Any</option>
                {KNOWLEDGE_TYPES.map((t) => <option key={t} value={t}>{words(t)}</option>)}
              </select>
            </label>
          </div>
          {!page && <PageLoading label={`Asking ${environment}…`} />}
          {page && page.records.length === 0 && <PageEmpty title="No records on this page." />}
          {page && page.records.length > 0 && (
            <Scroll label="Records list">
              <VirtualItems items={page.records} what="records">{(shown) => (<table className="stg-table">
                <thead>
                  <tr><th scope="col">Record</th><th scope="col">Kind</th><th scope="col">Type</th><th scope="col">Status</th><th scope="col">Sources</th><th scope="col">Statement</th></tr>
                </thead>
                <tbody>
                  {shown.map((r) => (
                    <tr key={r.id}>
                      <td><RecordLink id={r.id} onOpen={setOpen} /></td>
                      <td><Claim label={r.label} /></td>
                      <td>{words(r.type)}</td>
                      <td><StateBadge state={r.status} /></td>
                      <td>{r.sources.length}</td>
                      <td className="lm-wide">{r.statement ?? <span className="lm-dim">No text{r.statusReason ? ` (${words(r.statusReason)})` : ''}</span>}</td>
                    </tr>
                  ))}
                </tbody>
              </table>)}</VirtualItems>
            </Scroll>
          )}
          {page && page.hidden > 0 && <p className="stg-panel-about">{page.hidden} records on this stretch are hidden from this caller. They are counted, never shown.</p>}
          <div className="lm-pager">
            <button type="button" className="stg-btn" disabled={busy || cursors.length <= 1} onClick={() => setCursors((c) => c.slice(0, -1))}><Icon name="chevron-left" /> Previous</button>
            <span>Page {cursors.length}</span>
            <button type="button" className="stg-btn" disabled={busy || !page?.next} onClick={() => { const next = page?.next; if (next) setCursors((c) => [...c, next]); }}>Next <Icon name="chevron-right" /></button>
          </div>
        </PageCardBody>
      </PageCard>
      {open && <RecordPanel id={open} onOpen={setOpen} onClose={() => setOpen(null)} />}
    </>
  );
}

// ---- conflicts ----

const CONFLICT_FILTERS = ['open', 'resolved', 'all'] as const;

function ConflictsView({ admin }: { admin: boolean }) {
  const { call, busy, error, setError, environment } = useAccess(LEARNED_TOOL);
  const [filter, setFilter] = useState<(typeof CONFLICT_FILTERS)[number]>('open');
  const [rows, setRows] = useState<ConflictRow[] | null>(null);
  const [texts, setTexts] = useState<Record<string, string>>({});
  const [open, setOpen] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [done, setDone] = useState<string | null>(null);

  const load = useCallback(async () => {
    const answer = await call({ action: 'conflicts', ...(filter === 'all' ? {} : { state: filter }) });
    setRows(conflictsOf(answer));
  }, [call, filter]);

  useEffect(() => { setRows(null); void load(); }, [load]);

  const resolve = (row: ConflictRow) => {
    const text = texts[row.id] ?? '';
    setAsk({
      title: `Resolve ${row.id}`,
      message: `Record the resolution of ${row.id} and refresh the records it touches?`,
      label: 'Resolve',
      run: () => {
        void call(resolveArgs(row.id, text)).then(async (answer) => {
          if (answer === null) return;
          setDone(`${row.id} resolved.`);
          setTexts((t) => ({ ...t, [row.id]: '' }));
          await load();
        });
      },
    });
  };

  return (
    <>
      <Problem message={error} />
      {done && <div className="stg-banner" role="status"><Icon name="check" /><span>{done}</span></div>}
      <PageCard title="Conflicts">
        <PageCardBody>
          <div className="lm-filters" role="radiogroup" aria-label="Which conflicts">
            {CONFLICT_FILTERS.map((f) => (
              <button key={f} type="button" role="radio" aria-checked={filter === f} className={`stg-btn${filter === f ? ' stg-btn--primary' : ''}`} onClick={() => setFilter(f)}>{words(f)}</button>
            ))}
          </div>
          {!rows && <PageLoading label={`Asking ${environment}…`} />}
          {rows && rows.length === 0 && <PageEmpty title={filter === 'open' ? 'No open conflicts.' : 'No conflicts.'} />}
          {rows && rows.length > 0 && (
            <Scroll label="Conflicts list">
              <VirtualItems items={rows} what="conflicts">{(shown) => (<table className="stg-table">
                <thead>
                  <tr><th scope="col">Conflict</th><th scope="col">Records</th><th scope="col">Why</th><th scope="col">State</th><th scope="col">Resolution</th></tr>
                </thead>
                <tbody>
                  {shown.map((row) => {
                    const text = texts[row.id] ?? '';
                    const state = resolveState(row, admin, text);
                    return (
                      <tr key={row.id}>
                        <td><code>{row.id}</code><div className="lm-dim">{row.createdAt ?? ''}</div></td>
                        <td><RecordLink id={row.a} onOpen={setOpen} /> <RecordLink id={row.b} onOpen={setOpen} /></td>
                        <td className="lm-wide">{row.reason}</td>
                        <td><StateBadge state={row.state} /></td>
                        <td className="lm-wide">
                          {row.state === 'open' ? (
                            <div className="lm-resolve">
                              <input
                                className="stg-input"
                                value={text}
                                disabled={!admin}
                                aria-label={`Resolution of ${row.id}`}
                                placeholder="How it was resolved"
                                onChange={(e) => setTexts((t) => ({ ...t, [row.id]: e.target.value }))}
                              />
                              <WriteButton state={{ ...state, label: `Resolve ${row.id}` }} icon="check" busy={busy} onClick={() => resolve(row)} />
                            </div>
                          ) : (
                            <>{row.resolution ?? '—'}{row.resolvedAt && <div className="lm-dim">{row.resolvedAt}</div>}</>
                          )}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>)}</VirtualItems>
            </Scroll>
          )}
        </PageCardBody>
      </PageCard>
      {open && <RecordPanel id={open} onOpen={setOpen} onClose={() => setOpen(null)} />}
      {ask && (
        <ConfirmDialog
          title={ask.title}
          message={ask.message}
          confirmLabel={ask.label}
          onCancel={() => setAsk(null)}
          onConfirm={() => { const go = ask.run; setAsk(null); setError(null); go(); }}
        />
      )}
    </>
  );
}

// ---- datasets ----

function DatasetPanel({ version, onOpen, onClose }: { version: string; onOpen: (id: string) => void; onClose: () => void }) {
  const { call, busy, error } = useAccess(LEARNED_TOOL);
  const [detail, setDetail] = useState<DatasetDetail | null>(null);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let live = true;
    setDetail(null);
    setLoaded(false);
    void call(datasetShowArgs(version)).then((answer) => {
      if (!live) return;
      setDetail(datasetDetailOf(answer));
      setLoaded(true);
    });
    return () => { live = false; };
  }, [call, version]);

  return (
    <PageCard
      title={`Dataset ${version}`}
      className="lm-detail"
      actions={<button type="button" className="stg-btn" onClick={onClose}><Icon name="close" /> Close</button>}
    >
      <PageCardBody>
        <Problem message={error} />
        {!loaded && busy && <PageLoading label="Reading the dataset…" />}
        {loaded && !detail && !error && <PageEmpty title="This dataset is not readable here." />}
        {detail && (
          <>
            <div className="lm-row"><StateBadge state={detail.state} /></div>
            <h3 className="lm-sub">Manifest</h3>
            {detail.manifest.length > 0 ? <Facts label="Manifest" facts={detail.manifest} /> : <p className="stg-panel-about">{detail.manifestError ?? 'No manifest.'}</p>}
            <h3 className="lm-sub">Quality report</h3>
            {detail.quality.length > 0 ? <Facts label="Quality report" facts={detail.quality} /> : <p className="stg-panel-about">No build summary.</p>}
            <h3 className="lm-sub">Items</h3>
            <p className="stg-panel-about">Questions and answers here are generated from the evidence records named under each. They are not verified evidence.</p>
            {detail.items.length === 0 && <PageEmpty title={detail.itemsNote ?? 'No items are shown.'} />}
            <VirtualItems items={detail.items} what="items" estimate={140}>{(shown) => (<ul className="lm-items" aria-label={`Items of ${version}`}>
              {shown.map((item) => (
                <li key={item.id} className="lm-item">
                  <div className="lm-row">
                    <Claim label={item.label} />
                    <code>{item.id}</code>
                    <span className="lm-dim">{words(item.partition)} · {words(item.category)} · {words(item.answerKind)}</span>
                  </div>
                  <p className="lm-q"><strong>Question</strong> {item.question}</p>
                  <p className="lm-a"><strong>Generated answer</strong> {item.answer}</p>
                  <div className="lm-evidence" aria-label={`Evidence of ${item.id}`}>
                    <span className="lm-dim">Evidence:</span>
                    {item.evidence.length === 0 ? <span className="lm-dim">none</span> : item.evidence.map((id) => <RecordLink key={id} id={id} onOpen={onOpen} />)}
                  </div>
                </li>
              ))}
            </ul>)}</VirtualItems>
            {detail.withheld > 0 && <p className="stg-panel-about">{detail.withheld} items were withheld (outside this caller's access, or their evidence changed).</p>}
          </>
        )}
      </PageCardBody>
    </PageCard>
  );
}

function DatasetsView() {
  const { call, error, environment } = useAccess(LEARNED_TOOL);
  const [list, setList] = useState<{ datasets: DatasetRow[]; hidden: number } | null>(null);
  const [opened, setOpened] = useState<string | null>(null);
  const [record, setRecord] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    void call({ action: 'dataset_list' }).then((answer) => { if (live) setList(datasetsOf(answer)); });
    return () => { live = false; };
  }, [call]);

  return (
    <>
      <Problem message={error} />
      <PageCard title="Datasets" description="Generated from derived records. Open one for its manifest, quality report and items with their evidence.">
        <PageCardBody>
          {!list && <PageLoading label={`Asking ${environment}…`} />}
          {list && list.datasets.length === 0 && <PageEmpty title="No dataset is built." />}
          {list && list.datasets.length > 0 && (
            <Scroll label="Datasets list">
              <VirtualItems items={list.datasets} what="datasets">{(shown) => (<table className="stg-table">
                <thead><tr><th scope="col">Version</th><th scope="col">State</th><th scope="col">Items</th><th scope="col">Created</th><th scope="col">Revoked</th></tr></thead>
                <tbody>
                  {shown.map((d) => (
                    <tr key={d.version}>
                      <td><button type="button" className="lm-link" onClick={() => setOpened(d.version)} aria-label={`Open dataset ${d.version}`}><code>{d.version}</code></button></td>
                      <td><StateBadge state={d.state} /></td>
                      <td>{d.items ?? '—'}</td>
                      <td>{d.createdAt ?? '—'}</td>
                      <td>{d.revokedReason ? words(d.revokedReason) : '—'}</td>
                    </tr>
                  ))}
                </tbody>
              </table>)}</VirtualItems>
            </Scroll>
          )}
          {list && list.hidden > 0 && <p className="stg-panel-about">{list.hidden} datasets are outside this caller's access. They are counted, never listed.</p>}
        </PageCardBody>
      </PageCard>
      {opened && <DatasetPanel version={opened} onOpen={setRecord} onClose={() => setOpened(null)} />}
      {record && <RecordPanel id={record} onOpen={setRecord} onClose={() => setRecord(null)} />}
    </>
  );
}

// ---- training ----

function JobEvents({ job }: { job: string }) {
  const { call, error } = useAccess(LEARNED_TOOL);
  const [status, setStatus] = useState<TrainingStatus | null>(null);
  useEffect(() => {
    let live = true;
    setStatus(null);
    void call({ action: 'train_status', job }).then((answer) => { if (live) setStatus(trainingOf(answer)); });
    return () => { live = false; };
  }, [call, job]);
  const detail = status?.jobs[0];
  return (
    <div className="lm-events">
      <Problem message={error} />
      {!status && <PageLoading label="Reading the job…" />}
      {detail && (
        <Facts
          label={`Job ${job}`}
          facts={[
            ...(detail.dataset ? [{ label: 'Dataset', value: detail.dataset }] : []),
            ...(detail.model ? [{ label: 'Base model', value: detail.model }] : []),
            ...(detail.method ? [{ label: 'Method', value: detail.method }] : []),
            ...(detail.createdAt ? [{ label: 'Created', value: detail.createdAt }] : []),
            ...(detail.startedAt ? [{ label: 'Started', value: detail.startedAt }] : []),
            ...(detail.finishedAt ? [{ label: 'Finished', value: detail.finishedAt }] : []),
            ...detail.metrics,
          ]}
        />
      )}
      {status && status.events.length === 0 && <p className="stg-panel-about">No events.</p>}
      {status && status.events.length > 0 && (
        <Scroll label={`Events of ${job}`}>
          <VirtualItems items={status.events} what="events">{(shown) => (<table className="stg-table">
            <thead><tr><th scope="col">#</th><th scope="col">Event</th><th scope="col">Change</th><th scope="col">Attempt</th><th scope="col">When</th></tr></thead>
            <tbody>
              {shown.map((e) => (
                <tr key={e.seq}><td>{e.seq}</td><td>{e.kind}</td><td>{e.change ?? '—'}</td><td>{e.attempt ?? '—'}</td><td>{e.at ?? '—'}</td></tr>
              ))}
            </tbody>
          </table>)}</VirtualItems>
        </Scroll>
      )}
      {status && status.omitted > 0 && <p className="stg-panel-about">{status.omitted} older events are left out.</p>}
    </div>
  );
}

function Progress({ job }: { job: JobRow }) {
  if (job.percent === null) return <>{job.progress ?? '—'}</>;
  return (
    <div className="lm-progress-wrap">
      <div className="lm-progress" role="progressbar" aria-label={`Progress of ${job.id}`} aria-valuemin={0} aria-valuemax={100} aria-valuenow={job.percent}>
        <span style={{ width: `${job.percent}%` }} />
      </div>
      <span className="lm-dim">{job.progress} ({job.percent}%)</span>
    </div>
  );
}

function TrainingView({ admin }: { admin: boolean }) {
  const { call, busy, error, setError, environment } = useAccess(LEARNED_TOOL);
  const [status, setStatus] = useState<TrainingStatus | null>(null);
  const [plan, setPlan] = useState<TrainPlan | null>(null);
  const [open, setOpen] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [done, setDone] = useState<string | null>(null);

  const load = useCallback(async () => {
    const answer = await call({ action: 'train_status' });
    setStatus(trainingOf(answer));
  }, [call]);

  useEffect(() => { void load(); }, [load]);

  const gate: Gate = status?.gate ?? { enabled: null, reason: null };
  const planButton = planState(gate, admin);
  const startButton = startState(gate, admin, plan);

  const runPlan = () => {
    setDone(null);
    void call({ ...PLAN_ARGS }).then((answer) => { if (answer !== null) setPlan(planOf(answer)); });
  };
  const start = (ready: TrainPlan) => setAsk({
    title: 'Start training',
    message: `Start job ${ready.jobId} on ${ready.dataset ?? 'the newest dataset'} with ${ready.model ?? 'the configured base model'}? It runs on the server machine until it ends or is cancelled.`,
    label: 'Start',
    run: () => {
      void call(startArgs(ready)).then(async (answer) => {
        if (answer === null) return;
        setPlan(null);
        setDone(`Job ${ready.jobId} is queued.`);
        await load();
      });
    },
  });
  const cancel = (job: JobRow) => setAsk({
    title: `Cancel ${job.id}`,
    message: `Cancel job ${job.id}? The trainer gets its grace period, then it is stopped.`,
    label: 'Cancel job',
    run: () => {
      void call(cancelArgs(job.id)).then(async (answer) => {
        if (answer === null) return;
        setDone(`Job ${job.id} is being cancelled.`);
        await load();
      });
    },
  });

  return (
    <>
      <Problem message={error} />
      {done && <div className="stg-banner" role="status"><Icon name="check" /><span>{done}</span></div>}
      {!status && <PageLoading label={`Asking ${environment}…`} />}
      {status && (
        <>
          <PageCard title="Start a job" description="Plan first: the dry run shows what would run, and nothing starts. Start is offered only while the training gate is open.">
            <PageCardBody>
              <GateFact title="Training gate" gate={gate} />
              <div className="lm-actions">
                <WriteButton state={planButton} icon="checklist" busy={busy} onClick={runPlan} />
                <WriteButton state={startButton} icon="play" busy={busy} primary onClick={() => { if (plan) start(plan); }} />
              </div>
              {plan && (
                <div className="lm-plan" role="status" aria-label="Dry-run plan">
                  {plan.refused
                    ? <div className="stg-banner stg-banner--warn"><Icon name="warning" /><span>The plan was refused: {plan.refused}</span></div>
                    : <div className="stg-banner stg-banner--info"><Icon name="info" /><span>Dry run only. Nothing was started.</span></div>}
                  <Facts
                    label="Plan"
                    facts={[
                      { label: 'Job', value: plan.jobId },
                      ...(plan.dataset ? [{ label: 'Dataset', value: plan.dataset }] : []),
                      ...(plan.model ? [{ label: 'Base model', value: plan.model }] : []),
                      ...(plan.method ? [{ label: 'Method', value: plan.method }] : []),
                      ...(plan.existingState ? [{ label: 'Earlier job with this id', value: words(plan.existingState) }] : []),
                    ]}
                  />
                  {/* fixed-list: the warnings of one dry-run plan, a handful of checks */}
                  {plan.warnings.length > 0 && <ul className="lm-list lm-warnings">{plan.warnings.map((w) => <li key={w}><Icon name="warning" /> {w}</li>)}</ul>}
                </div>
              )}
              <p className="stg-panel-about">Scheduling is deferred (see the Overview); there is no schedule control.</p>
            </PageCardBody>
          </PageCard>

          <PageCard title="Jobs">
            <PageCardBody>
              {status.jobs.length === 0 ? <PageEmpty title="No training job yet." /> : (
                <Scroll label="Jobs list">
                  <VirtualItems items={status.jobs} what="jobs">{(shown) => (<table className="stg-table">
                    <thead>
                      <tr><th scope="col">Job</th><th scope="col">State</th><th scope="col">Progress</th><th scope="col">CPU</th><th scope="col">Wall</th><th scope="col">Checkpoint</th><th scope="col">Failure</th><th scope="col"><span className="sr-only">Actions</span></th></tr>
                    </thead>
                    <tbody>
                      {shown.map((job) => {
                        const cancelButton = cancelState(job, admin);
                        return (
                          <tr key={job.id}>
                            <td>
                              <button type="button" className="lm-link" aria-expanded={open === job.id} aria-label={`Events of job ${job.id}`} onClick={() => setOpen((o) => (o === job.id ? null : job.id))}><code>{job.id}</code></button>
                              {job.attempt !== null && <div className="lm-dim">attempt {job.attempt}</div>}
                            </td>
                            <td><StateBadge state={job.state} /></td>
                            <td><Progress job={job} /></td>
                            <td>{job.cpu ?? '—'}</td>
                            <td>{job.wall ?? '—'}</td>
                            <td>{job.checkpoint ?? '—'}</td>
                            <td>{job.failure ? <StateBadge state="failed" label={words(job.failure)} /> : '—'}</td>
                            <td>{cancelButton && <WriteButton state={cancelButton} icon="debug-stop" busy={busy} onClick={() => cancel(job)} />}</td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>)}</VirtualItems>
                </Scroll>
              )}
              <p className="stg-panel-about">Failures show their reason only; the trainer's own output is never shown here.</p>
            </PageCardBody>
          </PageCard>
          {open && (
            <PageCard title={`Job ${open}`} className="lm-detail" actions={<button type="button" className="stg-btn" onClick={() => setOpen(null)}><Icon name="close" /> Close</button>}>
              <PageCardBody><JobEvents job={open} /></PageCardBody>
            </PageCard>
          )}
        </>
      )}
      {ask && (
        <ConfirmDialog
          title={ask.title}
          message={ask.message}
          confirmLabel={ask.label}
          onCancel={() => setAsk(null)}
          onConfirm={() => { const go = ask.run; setAsk(null); setError(null); go(); }}
        />
      )}
    </>
  );
}

// ---- evaluations ----

function EvaluationsView() {
  const { call, error, environment } = useAccess(LEARNED_TOOL);
  const [result, setResult] = useState<Evaluations | null>(null);
  useEffect(() => {
    let live = true;
    void call({ action: 'feasibility' }).then((answer) => { if (live) setResult(evaluationsOf(answer)); });
    return () => { live = false; };
  }, [call]);

  return (
    <>
      <Problem message={error} />
      {!result && <PageLoading label={`Asking ${environment}…`} />}
      {result && (
        <>
          <PageCard title="Feasibility" description="Read only. No learned model exists, so the learned side is not measured; nothing here can be approved or activated.">
            <PageCardBody>
              <div className="lm-row">
                <StateBadge state={result.state ?? 'unknown'} label={feasibilityLabel(result.state)} />
                {result.reason && <span>{result.reason}</span>}
              </div>
              {result.state === null && result.note && <p className="stg-panel-about">{result.note}</p>}
              <Facts
                label="Feasibility record"
                facts={[
                  ...(result.decidedBy ? [{ label: 'Decided by', value: result.decidedBy }] : []),
                  ...(result.evaluatedAt ? [{ label: 'Evaluated', value: result.evaluatedAt }] : []),
                ]}
              />
              {result.baseline.length > 0 && (<><h3 className="lm-sub">Baseline (retrieval)</h3><Facts label="Baseline" facts={result.baseline} /></>)}
              {result.learned.length > 0 && (<><h3 className="lm-sub">Learned side</h3><Facts label="Learned side" facts={result.learned} /></>)}
            </PageCardBody>
          </PageCard>
          <PageCard title="Stored evaluations">
            <PageCardBody>
              {result.ids.length === 0 ? <PageEmpty title="No evaluation is stored." /> : (
                <VirtualItems items={result.ids} what="evaluations">{(shown) => (<ul className="lm-list" aria-label="Stored evaluations">
                  {shown.map((id) => <li key={id}><code>{id}</code></li>)}
                </ul>)}</VirtualItems>
              )}
            </PageCardBody>
          </PageCard>
        </>
      )}
    </>
  );
}

// ---- the page ----

export function LearnedMemoryPage({ view, tools, pages }: { view: LearnedViewId; tools: readonly Tool[]; pages: readonly PageId[] }) {
  const def = learnedViewOf(view);
  const title = def?.label ?? 'Learned memory';
  const admin = hasAdminAccess(tools);
  const [round, setRound] = useState(0);

  let body: ReactNode;
  switch (view) {
    case 'overview': body = <OverviewView tools={tools} pages={pages} />; break;
    case 'knowledge': body = <KnowledgeView />; break;
    case 'conflicts': body = <ConflictsView admin={admin} />; break;
    case 'datasets': body = <DatasetsView />; break;
    case 'training': body = <TrainingView admin={admin} />; break;
    case 'evaluations': body = <EvaluationsView />; break;
  }

  return (
    <PageShell className="lm">
      <PageHero
        eyebrow="Persistent Memory"
        title={title}
        {...(def ? { subtitle: def.about } : {})}
        actions={<button type="button" className="stg-btn" onClick={() => setRound((r) => r + 1)}><Icon name="refresh" /> Reload</button>}
      />
      <PageStack>
        {!admin && (view === 'conflicts' || view === 'training') && (
          <div className="stg-banner stg-banner--info" role="note"><Icon name="info" /><span>Read only: changes here need the admin grant.</span></div>
        )}
        <section aria-label={title} key={`${view}-${round}`} className="lm-body">{body}</section>
      </PageStack>
    </PageShell>
  );
}
