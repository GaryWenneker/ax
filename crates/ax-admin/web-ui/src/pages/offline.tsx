import { useEffect, useMemo, useState, type ReactNode } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import CopyBlock from '../components/CopyBlock';
import JsonTree from '../components/JsonTree';
import {
  EMPTY_FILTER, EVENT_TYPES, FILTER_FIELDS, FOLDERS, HEALTH_TEXT, RECEIPT_STATUSES, SETTINGS, UNKNOWN,
  actionLine, activeFilters, age, applyCommand, checkNumber, clientTotal, diagnostics, filterArgs, health, isDestructive,
  listingLine, parseAudit, parseClients, parseFindings, parseInspection, parseListing, parseSettings, parseStatus,
  reasonText, settingsPatch, shown, storageShare,
  type EventFilter, type EventRow, type Folder, type OfflineStatus, type SettingDef,
} from '../offlineModel';
import { bytes } from '../statsModel';
import { useQuery, useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton, Unknown } from '../ui/Layout';
import { Problem, useAccess } from './settingsAccess';
import '../styles/pages/environment.css';
import '../styles/pages/settings.css';
import { VirtualItems } from '../ui/VirtualList';
import { UI_LOCALE } from '../locale.ts';

const STATUS_ARGS = { action: 'status' };
const REFRESH_MS = 15_000;

/** "2026-12-03T10:00:00Z" as local text, with UNKNOWN for nothing. */
function when(iso: string | null, none = UNKNOWN): string {
  if (!iso) return none;
  const t = Date.parse(iso);
  return Number.isNaN(t) ? iso : new Date(t).toLocaleString(UI_LOCALE);
}

function Stat({ value, label, tone, why }: { value: string; label: string; tone?: 'danger' | 'ok' | 'warn' | undefined; why?: string | undefined }) {
  // A value that is not known is a dash with the reason in its tooltip, never a shouted word in a figure.
  const unknown = value === UNKNOWN;
  return (
    <span className={`stat${tone && !unknown ? ` stat--${tone}` : ''}`}>
      <span className="stat-value num">{unknown ? <Unknown why={why ?? `${label}: ${UNKNOWN.toLowerCase()}`} /> : value}</span>
      <span className="stat-label">{label}</span>
    </span>
  );
}

function Meta({ items }: { items: readonly [string, ReactNode][] }) {
  return (
    <dl className="detail-meta offline-meta">
      {items.map(([k, v]) => (
        <div key={k} className="offline-meta-row"><dt>{k}</dt><dd>{v}</dd></div>
      ))}
    </dl>
  );
}

// ---------- Dashboard (G.2) ----------

function Dashboard({ status }: { status: OfflineStatus }) {
  const state = HEALTH_TEXT[health(status)];
  const c = status.counts;
  const share = storageShare(status);
  const sync = status.sync;
  const t = status.triggers;
  const failing = (sync?.consecutiveFailures ?? 0) > 0;
  return (
    <>
      <PageCard
        title="State"
        description={state.line}
        actions={<Badge icon={state.icon} label={state.label} tone={state.tone} />}
      >
        <div className="card-body">
          <div className="stat-strip" aria-label="Offline events in numbers">
            <Stat value={shown(c?.pending ?? null)} label="pending" />
            <Stat value={shown(c?.processing ?? null)} label="processing" />
            <Stat value={shown(c?.conflicts ?? null)} label="conflicts" tone={(c?.conflicts ?? 0) > 0 ? 'warn' : undefined} />
            <Stat value={shown(c?.rejected ?? null)} label="rejected" tone={(c?.rejected ?? 0) > 0 ? 'danger' : undefined} />
            <Stat value={shown(c?.synced ?? null)} label="synced" tone="ok" />
            <Stat value={age(status.oldestPendingAgeSeconds)} label="oldest pending" why={status.counts?.pending === 0 ? 'Nothing is pending' : undefined} />
          </div>
          {status.available && (
            <div className="offline-storage" aria-label="Storage">
              <span className="offline-storage-bar" aria-hidden="true">
                <span style={{ width: `${Math.round((share ?? 0) * 100)}%` }} className={share !== null && share > 0.8 ? 'offline-storage-fill--warn' : ''} />
              </span>
              <span className="hint">
                {bytes(status.storageBytes)} of {bytes(status.storageLimitBytes)} used
                {(c?.pendingIncomplete ?? 0) > 0 && ` · ${shown(c?.pendingIncomplete ?? null)} pending still being written`}
                {(c?.ignored ?? 0) > 0 && ` · ${shown(c?.ignored ?? null)} unknown files ignored`}
              </span>
            </div>
          )}
          <Meta items={[
            ['Transport', <>MCP connected (this page) · CLI <Unknown why="This page cannot check the CLI: run ax offline status on the machine" /></>],
            ['Project', status.databaseProject ?? UNKNOWN],
            ['Spool', status.spool ?? 'not created'],
            ['Snapshot', status.snapshot?.present === false ? 'none yet' : status.snapshot?.ageSeconds !== null && status.snapshot ? `${age(status.snapshot.ageSeconds)} old${status.snapshot.stale ? ' (stale)' : ''}` : UNKNOWN],
          ]} />
          {status.warnings.map((w) => (
            <div key={w} className="stg-banner stg-banner--warn" role="note"><Icon name="warning" /><span>{w}</span></div>
          ))}
          {status.error && !status.available && <p className="hint">{status.error}</p>}
        </div>
      </PageCard>

      <PageCard title="Imports" description="When ax last read the spool, and what starts it.">
        <div className="card-body">
          {!sync || sync.lastAttemptAt === null ? (
            <p className="hint">No import has run on this server yet.</p>
          ) : (
            <>
              <div className="stat-strip">
                <Stat value={sync.lastOutcome ?? UNKNOWN} label="last outcome" tone={failing ? 'danger' : 'ok'} />
                <Stat value={sync.lastDurationMs === null ? UNKNOWN : `${sync.lastDurationMs} ms`} label="duration" />
                <Stat value={shown(sync.runs)} label="runs" />
                <Stat value={shown(sync.failures)} label="failed" tone={(sync.failures ?? 0) > 0 ? 'warn' : undefined} />
              </div>
              <Meta items={[
                ['Last try', `${when(sync.lastAttemptAt)} (${sync.lastTrigger ?? UNKNOWN})`],
                ['Last success', when(sync.lastSuccessAt, 'never')],
                ['Imported', `${shown(sync.lastAccepted)} in the last run`],
              ]} />
              {failing && (
                <div className="stg-banner stg-banner--error" role="alert">
                  <Icon name="error" />
                  <span>Failed {shown(sync.consecutiveFailures)} times in a row: {sync.lastError ?? UNKNOWN}. Events stay pending; nothing is lost.</span>
                </div>
              )}
            </>
          )}
          {t && (
            <div className="offline-triggers" aria-label="Triggers">
              <Badge icon={t.autoSync ? 'sync' : 'circle-slash'} label={t.autoSync ? 'automatic' : 'manual only'} tone={t.autoSync ? 'ok' : 'warn'} />
              <Badge icon="debug-start" label={`startup ${t.startup ? 'on' : 'off'}`} />
              <Badge icon="play" label={`preflight ${t.preflight ? 'on' : 'off'}`} />
              <Badge icon="plug" label={`reconnect ${t.reconnect ? 'on' : 'off'}`} />
              <Badge icon="history" label={t.periodicSeconds ? `every ${age(t.periodicSeconds)}` : 'periodic off'} />
            </div>
          )}
        </div>
      </PageCard>
    </>
  );
}

// ---------- Controls (G.4) ----------

type Ask = { title: string; message: string; confirm: string; args: Record<string, unknown> } | null;

function Controls({ onChanged, exporting }: { onChanged: () => void; exporting: () => void }) {
  const { call, busy, error } = useAccess('ax_offline');
  const toast = useToast();
  const [ask, setAsk] = useState<Ask>(null);
  const [last, setLast] = useState<string | null>(null);

  const run = async (args: Record<string, unknown>) => {
    const action = String(args.action);
    const answer = await call(args);
    if (answer === null) return;
    const line = actionLine(action, answer);
    setLast(line);
    toast('ok', line);
    onChanged();
  };

  const prune = async () => {
    const answer = await call({ action: 'prune', dryRun: true });
    if (answer === null) return;
    const line = actionLine('prune', answer);
    if (line.startsWith('0 ')) {
      toast('ok', 'Nothing past retention to delete.');
      return;
    }
    setAsk({ title: 'Delete acknowledged events?', message: `${line} Only events ax confirmed it imported are deleted; their receipts stay.`, confirm: 'Delete', args: { action: 'prune' } });
  };

  return (
    <PageCard title="Recovery" description="The same engine as ax offline on the server. Every action is recorded; nothing pending is deleted.">
      <div className="card-body">
        <Problem message={error} />
        <div className="admin-actions">
          <button type="button" className="btn" disabled={busy} onClick={() => setAsk({ title: 'Import pending events now?', message: 'ax imports what waits in pending/ into this project. Conflicts and destructive changes still wait for a person.', confirm: 'Import now', args: { action: 'sync' } })}>
            <Icon name="sync" /> Sync now
          </button>
          <button type="button" className="btn btn-subtle" disabled={busy} onClick={() => void run({ action: 'validate' })}>
            <Icon name="checklist" /> Validate
          </button>
          <button type="button" className="btn btn-subtle" disabled={busy} onClick={() => void prune()}>
            <Icon name="trash" /> Prune acknowledged
          </button>
          <button type="button" className="btn btn-subtle" disabled={busy} onClick={exporting}>
            <Icon name="desktop-download" /> Export diagnostics
          </button>
          {busy && <span className="stat-refresh"><span className="spinner" /> working</span>}
        </div>
        {last && <p className="hint offline-last" role="status">{last}</p>}
      </div>
      {ask && (
        <ConfirmDialog
          title={ask.title}
          message={ask.message}
          confirmLabel={ask.confirm}
          onCancel={() => setAsk(null)}
          onConfirm={() => { const args = ask.args; setAsk(null); void run(args); }}
        />
      )}
    </PageCard>
  );
}

// ---------- Events and one event (G.3, G.5) ----------

function FilterFields({ filter, onChange }: { filter: EventFilter; onChange: (f: EventFilter) => void }) {
  return (
    <div className="offline-filters" role="group" aria-label="Filter events">
      {FILTER_FIELDS.map(({ key, label }) => (
        <label key={key} className="admin-field offline-filter">
          <span className="admin-field-label">{label}</span>
          {key === 'eventType' || key === 'receiptStatus' ? (
            <select aria-label={label} className="settings-input select-compact" value={filter[key]} onChange={(e) => onChange({ ...filter, [key]: e.target.value })}>
              <option value="">any</option>
              {(key === 'eventType' ? EVENT_TYPES : RECEIPT_STATUSES).map((v) => <option key={v} value={v}>{v}</option>)}
            </select>
          ) : (
            <input aria-label={label} className="settings-input" value={filter[key]} placeholder="any" onChange={(e) => onChange({ ...filter, [key]: e.target.value })} />
          )}
        </label>
      ))}
      {activeFilters(filter) > 0 && (
        <button type="button" className="btn btn-subtle offline-filter-clear" onClick={() => onChange(EMPTY_FILTER)}>
          <Icon name="clear-all" /> Clear
        </button>
      )}
    </div>
  );
}

function EventDetail({ id, onChanged, onClose }: { id: string; onChanged: () => void; onClose: () => void }) {
  const query = useQuery('ax_offline', { action: 'inspect', eventId: id }, { maxAgeMs: 5_000 });
  const { call, busy, error } = useAccess('ax_offline');
  const toast = useToast();
  const [note, setNote] = useState('');
  const [ask, setAsk] = useState<Ask>(null);
  const e = parseInspection(query.result?.structuredContent);

  const run = async (args: Record<string, unknown>) => {
    const answer = await call(args);
    if (answer === null) return;
    toast('ok', actionLine(String(args.action), answer));
    onChanged();
    void query.refetch();
  };

  if (query.loading) return <Skeleton lines={4} />;
  if (query.error || query.result?.isError) return <div className="card-body"><Problem message={query.error ?? query.result?.text ?? 'Not found'} /></div>;
  if (!e) return <div className="card-body"><PageEmpty title="This event is gone">It was imported, pruned or moved since the list was read.</PageEmpty></div>;

  const type = typeof e.envelope?.event_type === 'string' ? e.envelope.event_type : null;
  const source = e.envelope?.source && typeof e.envelope.source === 'object' ? (e.envelope.source as Record<string, unknown>) : {};
  const refs = e.envelope?.references && typeof e.envelope.references === 'object' ? (e.envelope.references as Record<string, unknown>) : {};
  const str = (v: unknown) => (typeof v === 'string' && v ? v : '–');
  const decidable = e.folder === 'conflicts' || e.folder === 'rejected';
  return (
    <div className="card-body offline-detail" aria-label={`Event ${e.eventId}`}>
      <div className="offline-detail-head">
        <span className="mono">{e.eventId}</span>
        <Badge icon="folder" label={e.folder} tone={e.folder === 'conflicts' ? 'warn' : e.folder === 'rejected' ? 'danger' : undefined} />
        <button type="button" className="btn btn-subtle" onClick={onClose} aria-label="Close the event"><Icon name="close" /></button>
      </div>
      <Problem message={error} />
      {e.reason && <div className="stg-banner stg-banner--warn" role="note"><Icon name="info" /><span><strong>{e.reason.code}</strong>: {reasonText(e.reason.code)}{e.reason.detail ? ` ${e.reason.detail}` : ''}</span></div>}
      <Meta items={[
        ['Type', type ?? 'unreadable'],
        ['Agent', str(source.agent)],
        ['Session', str(e.envelope?.session_id)],
        ['Turn', str(e.envelope?.turn_id)],
        ['Spec', str(refs.spec_id)],
        ['Plan', `${str(refs.plan_id)} · step ${str(refs.step_id)}`],
        ['Stream', `${str(e.envelope?.stream_id)} #${typeof e.envelope?.sequence === 'number' ? e.envelope.sequence : '?'}`],
        ['Created', when(typeof e.envelope?.created_at === 'string' ? e.envelope.created_at : null)],
        ['Size', bytes(e.sizeBytes)],
        ['Hash', <span key="h" className="mono offline-hash">{e.contentHash ?? UNKNOWN}</span>],
      ]} />
      <h3 className="offline-sub">Payload</h3>
      {e.payloadWithheld
        ? <p className="hint"><Icon name="lock" /> Withheld: {reasonText(e.payloadWithheld)} Keys: {e.payloadKeys.join(', ') || 'none'}.</p>
        : <JsonTree value={e.payload} />}
      <h3 className="offline-sub">Receipt</h3>
      {e.receipt ? <JsonTree value={e.receipt} /> : <p className="hint">No receipt yet: ax has not decided about this event.</p>}

      {decidable && (
        <div className="offline-decide">
          <label className="admin-field">
            <span className="admin-field-label">Note for the audit trail</span>
            <input className="settings-input" value={note} maxLength={500} onChange={(ev) => setNote(ev.target.value)} placeholder="Why" />
          </label>
          <div className="admin-actions">
            <button type="button" className="btn" disabled={busy} onClick={() => void run({ action: 'resolve', eventId: e.eventId, resolution: 'retry', ...(note.trim() ? { note: note.trim() } : {}) })}>
              <Icon name="debug-restart" /> Retry
            </button>
            {e.folder === 'conflicts' && (
              <button type="button" className="btn btn-subtle" disabled={busy} onClick={() => setAsk({
                title: 'Dismiss this event?',
                message: 'ax stays as it is and the event moves to rejected/. The file is kept and the decision is recorded.',
                confirm: 'Dismiss',
                args: { action: 'resolve', eventId: e.eventId, resolution: 'dismiss', ...(note.trim() ? { note: note.trim() } : {}) },
              })}>
                <Icon name="circle-slash" /> Dismiss
              </button>
            )}
          </div>
          {e.folder === 'conflicts' && isDestructive(type) && (
            <div className="offline-apply">
              <p className="hint"><Icon name="shield" /> Applying a delete is a person's decision on the server machine, never from a browser or an agent:</p>
              <CopyBlock label="Apply this delete" value={applyCommand(e.eventId)} shell />
            </div>
          )}
        </div>
      )}
      {ask && (
        <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.confirm} onCancel={() => setAsk(null)}
          onConfirm={() => { const args = ask.args; setAsk(null); void run(args); }} />
      )}
    </div>
  );
}

function Events({ status, onChanged }: { status: OfflineStatus; onChanged: () => void }) {
  const [folder, setFolder] = useState<Folder>(() => ((status.counts?.conflicts ?? 0) > 0 ? 'conflicts' : 'pending'));
  const [filter, setFilter] = useState<EventFilter>(EMPTY_FILTER);
  const [selected, setSelected] = useState<string | null>(null);
  const filterArg = filterArgs(filter);
  const args = useMemo(() => ({ action: 'list', folder, limit: 200, ...(filterArg ? { filter: filterArg } : {}) }), [folder, JSON.stringify(filterArg)]); // eslint-disable-line react-hooks/exhaustive-deps
  const query = useQuery('ax_offline', args, { refreshMs: REFRESH_MS });
  const listing = parseListing(query.result?.structuredContent);
  const counts = status.counts;
  const countOf = (f: Folder): number | null => (counts ? counts[f] : null);
  const changed = () => { void query.refetch(); onChanged(); };

  return (
    <PageCard title="Events" description="Metadata only. Payloads are read one event at a time, and never when they hold a credential.">
      <div className="card-body">
        <div className="admin-tabs" role="tablist" aria-label="Folder">
          {FOLDERS.map((f) => (
            <button key={f} type="button" role="tab" className="admin-tab" aria-selected={f === folder} onClick={() => { setFolder(f); setSelected(null); }}>
              {f} <span className="num hint">{shown(countOf(f))}</span>
            </button>
          ))}
        </div>
        <FilterFields filter={filter} onChange={(f) => { setFilter(f); setSelected(null); }} />
        {query.loading && <Skeleton lines={4} />}
        <Problem message={query.error ?? (query.result?.isError ? query.result.text : null)} />
        {listing && (
          <>
            <p className="hint" role="status">{listingLine(listing, filterArg !== null)}{query.refreshing ? ' · refreshing' : ''}</p>
            {listing.events.length === 0 ? (
              <PageEmpty title={filterArg ? 'No event matches' : `Nothing in ${folder}/`} />
            ) : (
              <div className="admin-table-wrap">
                <VirtualItems items={listing.events} what="events">{(shown) => (<table className="admin-table offline-table">
                  <thead>
                    <tr><th>Event</th><th>Type</th><th>Agent</th><th>Session</th><th>Plan / step</th><th>Status</th><th>Reason</th><th className="num">Age</th></tr>
                  </thead>
                  <tbody>
                    {shown.map((e: EventRow) => (
                      <tr
                        key={e.eventId}
                        className={`offline-row${selected === e.eventId ? ' offline-row--selected' : ''}`}
                        aria-selected={selected === e.eventId}
                        tabIndex={0}
                        onClick={() => setSelected(e.eventId)}
                        onKeyDown={(ev) => { if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); setSelected(e.eventId); } }}
                      >
                        <td className="mono" title={e.eventId}>{e.eventId.slice(0, 13)}…</td>
                        <td>{e.eventType ?? 'unreadable'}</td>
                        <td>{e.agent ?? '–'}</td>
                        <td className="mono">{e.sessionId ?? '–'}</td>
                        <td>{e.planId ? `${e.planId}${e.stepId ? ` / ${e.stepId}` : ''}` : '–'}</td>
                        <td>{e.receiptStatus ?? '–'}</td>
                        <td title={reasonText(e.reason)}>{e.reason ?? ''}</td>
                        <td className="num">{age(e.ageSeconds)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>)}</VirtualItems>
              </div>
            )}
          </>
        )}
      </div>
      {selected && <EventDetail id={selected} onChanged={changed} onClose={() => setSelected(null)} />}
    </PageCard>
  );
}

// ---------- Conflicts audit and doctor (G.5) ----------

function AuditAndDoctor({ version }: { version: number }) {
  const conflicts = useQuery('ax_offline', { action: 'conflicts', limit: 1 }, { refreshMs: REFRESH_MS });
  const doctor = useQuery('ax_offline', { action: 'doctor' }, { refreshMs: REFRESH_MS * 4 });
  // A retry, dismissal or sync elsewhere on the page shows here at once.
  useEffect(() => {
    if (version === 0) return;
    void conflicts.refetch();
    void doctor.refetch();
  }, [version]); // eslint-disable-line react-hooks/exhaustive-deps
  const audit = parseAudit(conflicts.result?.structuredContent);
  const findings = parseFindings(doctor.result?.structuredContent);
  return (
    <>
      <PageCard title="Decisions" description="Every retry, dismissal and authorized delete, newest last (.ax/offline/resolutions.jsonl).">
        <div className="card-body">
          {audit.length === 0 ? <p className="hint">No decisions recorded yet.</p> : (
            <VirtualItems items={audit.slice().reverse()} what="decisions">{(shown, first) => (<ul className="calm-list offline-audit">
              {shown.map((a, i) => (
                <li key={`${a.eventId}-${first + i}`} className="offline-audit-row">
                  <Badge icon={a.action === 'apply' ? 'shield' : a.action === 'dismiss' ? 'circle-slash' : 'debug-restart'} label={a.action} tone={a.action === 'apply' ? 'warn' : undefined} />
                  <span className="mono">{a.eventId.slice(0, 13)}…</span>
                  <span className="hint">{a.from ?? '?'} → {a.to ?? '?'} · {a.actor ?? UNKNOWN} · {when(a.at)}</span>
                  {a.note && <span className="offline-audit-note">{a.note}</span>}
                </li>
              ))}
            </ul>)}</VirtualItems>
          )}
        </div>
      </PageCard>
      <PageCard title="Doctor" description="Problems with the spool and what to do about them.">
        <div className="card-body">
          {doctor.loading && <Skeleton lines={2} />}
          <VirtualItems items={findings} what="findings">{(shown) => (<ul className="calm-list">
            {shown.map((f) => (
              <li key={`${f.code}-${f.detail}`} className="offline-audit-row">
                <Badge icon={f.level === 'error' ? 'error' : f.level === 'warn' ? 'warning' : 'info'} label={f.code} tone={f.level === 'error' ? 'danger' : f.level === 'warn' ? 'warn' : 'info'} />
                <span>{f.detail}</span>
              </li>
            ))}
          </ul>)}</VirtualItems>
        </div>
      </PageCard>
    </>
  );
}

// ---------- Remote clients (G.6) ----------

function Clients() {
  const query = useQuery('ax_offline', { action: 'clients' }, { refreshMs: REFRESH_MS * 2 });
  const clients = parseClients(query.result?.structuredContent);
  return (
    <PageCard title="Clients" description="Machines that uploaded offline events to this project. The server cannot see a client's files: every number is what that client last reported.">
      <div className="card-body">
        {query.loading && <Skeleton lines={2} />}
        <Problem message={query.error ?? (query.result?.isError ? query.result.text : null)} />
        {clients && (
          <>
            <div className="stat-strip">
              <Stat value={String(clients.length)} label="clients reported" />
              <Stat value={shown(clientTotal(clients, 'pending'))} label="pending, last known" />
              <Stat value={shown(clientTotal(clients, 'conflicts'))} label="conflicts, last known" />
            </div>
            <p className="hint"><Icon name="question" /> A client that never uploaded is not listed: its state is {UNKNOWN}, not empty.</p>
            {clients.length > 0 && (
              <div className="admin-table-wrap">
                <VirtualItems items={clients} what="clients">{(clientRows) => (<table className="admin-table">
                  <thead><tr><th>Client</th><th>State</th><th>Reported</th><th className="num">Pending</th><th className="num">Conflicts</th><th className="num">Rejected</th><th className="num">Oldest pending</th><th className="num">Uploads</th></tr></thead>
                  <tbody>
                    {clientRows.map((c) => (
                      <tr key={c.clientId}>
                        <td><span className="mono">{c.clientId}</span>{c.label && <span className="hint"> {c.label}</span>}</td>
                        <td><Badge icon={c.state === 'RECENT' ? 'pass' : 'history'} label={c.state} tone={c.state === 'RECENT' ? 'ok' : 'info'} /></td>
                        <td title={when(c.reportedAt)}>{age(c.ageSeconds)} ago</td>
                        <td className="num">{shown(c.pending)}</td>
                        <td className="num">{shown(c.conflicts)}</td>
                        <td className="num">{shown(c.rejected)}</td>
                        <td className="num">{age(c.oldestPendingAgeSeconds)}</td>
                        <td className="num">{shown(c.uploads)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>)}</VirtualItems>
              </div>
            )}
          </>
        )}
      </div>
    </PageCard>
  );
}

// ---------- Settings (G.7) ----------

function SettingRow({ def, value, fromUser, onChange, error }: { def: SettingDef; value: unknown; fromUser: boolean; onChange: (v: unknown) => void; error: string | null }) {
  const id = `offline-setting-${def.key}`;
  return (
    <div className="admin-field offline-setting">
      {def.kind.type === 'bool' ? (
        <label htmlFor={id} className="offline-setting-bool">
          <input id={id} type="checkbox" checked={value === true} onChange={(e) => onChange(e.target.checked)} />
          <span>{def.label}</span>
        </label>
      ) : (
        <>
          <label htmlFor={id}>{def.label}{def.kind.unit ? ` (${def.kind.unit})` : ''}</label>
          <input id={id} className="settings-input" inputMode="numeric" value={typeof value === 'number' || typeof value === 'string' ? String(value) : ''} aria-invalid={error !== null} onChange={(e) => onChange(e.target.value)} />
        </>
      )}
      <span className="admin-field-hint">{error ?? def.hint}{fromUser ? ' Also set in the user file ~/.ax/config.json.' : ''}</span>
    </div>
  );
}

function Settings({ onChanged }: { onChanged: () => void }) {
  const query = useQuery('ax_offline', { action: 'settings' });
  const { call, busy, error } = useAccess('ax_offline');
  const toast = useToast();
  const settings = parseSettings(query.result?.structuredContent);
  const [draft, setDraft] = useState<Record<string, unknown>>({});

  if (query.loading) return <PageCard title="Settings"><Skeleton lines={5} /></PageCard>;
  if (!settings) return <PageCard title="Settings"><div className="card-body"><Problem message={query.error ?? (query.result?.isError ? query.result.text : 'This server does not offer offline settings.')} /></div></PageCard>;

  const valueOf = (key: string) => (key in draft ? draft[key] : settings.effective[key]);
  const errors: Record<string, string> = {};
  const typed: Record<string, unknown> = {};
  for (const def of SETTINGS) {
    if (!(def.key in draft)) continue;
    const v = draft[def.key];
    if (def.kind.type === 'number' && typeof v === 'string') {
      const checked = checkNumber(def, v);
      if ('error' in checked) errors[def.key] = checked.error; else typed[def.key] = checked.value;
    } else typed[def.key] = v;
  }
  const patch = settingsPatch(settings.effective, typed);
  const dirty = Object.keys(patch).length > 0;
  const invalid = Object.keys(errors).length > 0;

  const save = async () => {
    const answer = await call({ action: 'configure', values: patch });
    if (answer === null) return;
    toast('ok', 'Offline settings saved in the project file.');
    setDraft({});
    void query.refetch();
    onChanged();
  };

  const groups: readonly [SettingDef['group'], string][] = [['import', 'Import'], ['retention', 'Retention'], ['limits', 'Limits']];
  return (
    <PageCard
      title="Settings"
      description={`The "offline" section of ${settings.projectFile ?? 'ax.json'}. Security wins: off anywhere is off, and the smaller limit applies.`}
      actions={
        <div className="admin-actions">
          {dirty && <button type="button" className="btn btn-subtle" onClick={() => setDraft({})}>Undo</button>}
          <button type="button" className="btn" disabled={!dirty || invalid || busy} onClick={() => void save()}><Icon name="save" /> Save</button>
        </div>
      }
    >
      <div className="card-body">
        <Problem message={error} />
        {settings.warnings.map((w) => <div key={w} className="stg-banner stg-banner--warn" role="note"><Icon name="warning" /><span>{w}</span></div>)}
        <div className="offline-settings">
          {groups.map(([group, label]) => (
            <fieldset key={group} className="admin-fieldset offline-settings-group">
              <legend className="offline-sub">{label}</legend>
              {/* fixed-list: the settings of one group, defined in the code */}
              {SETTINGS.filter((d) => d.group === group).map((def) => (
                <SettingRow key={def.key} def={def} value={valueOf(def.key)} fromUser={settings.userKeys.includes(def.key)}
                  error={errors[def.key] ?? null} onChange={(v) => setDraft((d) => ({ ...d, [def.key]: v }))} />
              ))}
            </fieldset>
          ))}
        </div>
      </div>
    </PageCard>
  );
}

// ---------- The page ----------

export function OfflinePage() {
  const status = useQuery('ax_offline', STATUS_ARGS, { refreshMs: REFRESH_MS });
  const toast = useToast();
  const { call } = useAccess('ax_offline');
  const parsed = parseStatus(status.result?.structuredContent);
  const [version, setVersion] = useState(0);
  const refresh = () => { void status.refetch(); setVersion((v) => v + 1); };

  const exportDiagnostics = async () => {
    const [doctor, conflicts, clients, settings] = await Promise.all([
      call({ action: 'doctor' }), call({ action: 'conflicts', limit: 100 }), call({ action: 'clients' }), call({ action: 'settings' }),
    ]);
    const file = diagnostics({ status: status.result?.structuredContent ?? null, doctor, conflicts, clients, settings }, new Date());
    const blob = new Blob([JSON.stringify(file, null, 2) + '\n'], { type: 'application/json' });
    const link = document.createElement('a');
    link.href = URL.createObjectURL(blob);
    link.download = 'ax-offline-diagnostics.json';
    link.click();
    URL.revokeObjectURL(link.href);
    toast('ok', 'Diagnostics saved. Payloads and credentials are left out.');
  };

  return (
    <PageShell className="page--wide offline-page">
      <PageHero
        eyebrow="Persistent Memory"
        title="Offline & recovery"
        subtitle="Memory an agent wrote while ax could not be reached waits in .ax/offline until ax imports it. Here you see what waits, why, and decide what a person has to decide."
        actions={<button type="button" className="btn btn-subtle" onClick={refresh} disabled={status.refreshing}><Icon name="refresh" /> Refresh</button>}
      />
      {status.loading && <PageCard><Skeleton lines={5} /></PageCard>}
      {(status.error || status.result?.isError) && (
        <PageCard><div className="card-body"><Problem message={status.error ?? status.result?.text ?? null} /></div></PageCard>
      )}
      {parsed && (
        <>
          <Dashboard status={parsed} />
          <Controls onChanged={refresh} exporting={() => void exportDiagnostics()} />
          {parsed.available && <Events status={parsed} onChanged={refresh} />}
          {parsed.available && <AuditAndDoctor version={version} />}
          <Clients />
          <Settings onChanged={refresh} />
        </>
      )}
    </PageShell>
  );
}
