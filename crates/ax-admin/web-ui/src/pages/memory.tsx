import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';
import type { Tool } from '../api';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { QueryCard } from '../components/cards';
import ConfirmDialog from '../components/ConfirmDialog';
import JsonTree from '../components/JsonTree';
import Markdown from '../components/Markdown';
import {
  ago, DEFAULT_FILTER, emptyTitle, filterFrom, formatCount, kindAfterScopeChange, kindCountsFrom, kindInfo, kindOptions, lastSeen, memoryOf,
  memoryPageFrom, oneLine, sessionDetailFrom, sessionListFrom, statLabel, tierLabel, toolLabel, turnDuration,
  type Memory, type MemoryScope, type SessionSummary, type SessionTurn, sessionTitle } from '../memoryModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useStore, useToast } from '../store/hooks';
import { Segmented, Switch } from '../ui/Controls';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { MemoryPage, SessionsPage } from './knowledge';

const PAGE = 50;
const SCOPES: readonly MemoryScope[] = ['kept', 'automatic', 'all'];
const SCOPE_LABEL: Record<MemoryScope, string> = { kept: 'Kept', automatic: 'Automatic', all: 'Everything' };
const kindIcon = (kind: string) => kindInfo(kind).icon;

/** A question asked on the Overview, handed over once. */
function takeQuestion(): string {
  try {
    const q = window.sessionStorage.getItem('ax-admin:recall-query') ?? '';
    window.sessionStorage.removeItem('ax-admin:recall-query');
    return q;
  } catch {
    return '';
  }
}

function useDebounced<T>(value: T, ms: number): T {
  const [settled, setSettled] = useState(value);
  useEffect(() => {
    const timer = window.setTimeout(() => setSettled(value), ms);
    return () => window.clearTimeout(timer);
  }, [value, ms]);
  return settled;
}


// ====================================================================
// Vault
// ====================================================================

export function VaultPage({ tools }: { tools: readonly Tool[] }) {
  if (!tools.some((t) => t.name === 'ax_memory_manage')) return <MemoryPage tools={tools} />;
  return <Vault tools={tools} />;
}

function Vault({ tools }: { tools: readonly Tool[] }) {
  const nav = useNavigation();
  const store = useStore();
  const toast = useToast();
  const connection = useActiveConnection();
  const canWrite = tools.some((t) => t.name === 'ax_remember');
  const canEdit = useModeAllows('pro') && canWrite;
  const showRaw = useModeAllows('hardcore');
  const isAdmin = tools.some((t) => t.name === 'ax_sessions');

  // Stored by an earlier build without a scope, so it is read field by field.
  const [stored, setFilter] = usePersistentState<unknown>('memory:filter', DEFAULT_FILTER);
  const filter = useMemo(() => filterFrom(stored), [stored]);
  // A question from the Overview becomes the filter, also while this page is kept open.
  useEffect(() => {
    const apply = () => { const q = takeQuestion(); if (q) setFilter((f: unknown) => ({ ...filterFrom(f), text: q })); };
    apply();
    window.addEventListener('hashchange', apply);
    return () => window.removeEventListener('hashchange', apply);
  }, [setFilter]);
  const text = useDebounced(filter.text.trim(), 300);
  const [pages, setPages] = useState(1);
  useEffect(() => setPages(1), [text, filter.kind, filter.state, filter.scope]);

  const baseArgs = useMemo(() => ({
    action: 'list',
    limit: PAGE,
    ...(text ? { text } : {}),
    ...(filter.kind !== 'all' ? { kind: filter.kind } : {}),
    ...(filter.state !== 'all' ? { enabled: filter.state === 'enabled' } : {}),
    ...(filter.scope !== 'all' ? { scope: filter.scope } : {}),
  }), [text, filter.kind, filter.state, filter.scope]);
  const first = useQuery('ax_memory_manage', { ...baseArgs, offset: 0 }, { maxAgeMs: 20_000 });
  const firstPage = useMemo(() => memoryPageFrom(first.result?.structuredContent), [first.result]);
  const kinds = useMemo(
    () => kindOptions(kindCountsFrom(first.result?.structuredContent), firstPage.memories.map((m) => m.kind), filter.kind),
    [first.result, firstPage, filter.kind],
  );

  const manage = useCallback(async (args: Record<string, unknown>) => {
    const result = await callTool(connection.id, 'ax_memory_manage', args);
    if (result.isError) throw new Error(result.text || 'The environment refused the change');
    return result;
  }, [connection.id]);
  const refresh = () => store.invalidate(['ax_memory_manage', 'ax_recall']);

  const toggle = async (memory: Memory, enabled: boolean) => {
    try {
      await manage({ action: 'set_enabled', id: memory.id, enabled });
      toast('ok', `“${memory.title}” is ${enabled ? 'on' : 'off'}. ${enabled ? 'Agents can recall it again.' : 'Agents no longer recall it.'}`);
      refresh();
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The change was refused');
    }
  };

  const [editing, setEditing] = useState<Memory | 'new' | null>(null);
  const [forgetting, setForgetting] = useState<Memory | null>(null);
  const forget = async (memory: Memory) => {
    setForgetting(null);
    try {
      await manage({ action: 'forget', id: memory.id });
      toast('ok', `“${memory.title}” is forgotten.`);
      if (nav.item === memory.id) nav.setItem(null);
      refresh();
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'Forgetting failed');
    }
  };

  return (
    <PageShell className="page--wide page--fill">
      <PageHero
        eyebrow="Persistent Memory"
        title="Vault"
        subtitle="Decisions, fixes, conventions and lessons this team's agents have kept. No agent starts from zero again."
        actions={canWrite ? <button type="button" className="btn" onClick={() => setEditing('new')}><Icon name="add" /> Add memory</button> : undefined}
      />
      <div className="stat-strip">
        <span className="stat"><span className="stat-value num">{first.result ? formatCount(firstPage.total) : '–'}</span><span className="stat-label">{statLabel(filter)}</span></span>
        {first.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>

      <div className="master-detail">
        <PageCard className="master">
          <div className="filter-stack">
            <div className="search-field">
              <Icon name="search" />
              <input type="search" className="search-input" placeholder="Filter by words in the title, text or tags" aria-label="Filter memories" value={filter.text} onChange={(e) => setFilter({ ...filter, text: e.target.value })} />
            </div>
            <div className="filter-row">
              <select className="settings-input select-compact" aria-label="Kind" value={filter.kind} onChange={(e) => setFilter({ ...filter, kind: e.target.value })}>
                {kinds.map((k) => <option key={k.kind} value={k.kind}>{k.label}</option>)}
              </select>
              <Segmented label="Scope" value={filter.scope} options={SCOPES} onChange={(scope) => setFilter({ ...filter, scope, kind: kindAfterScopeChange(filter.kind, scope) })} render={(v) => SCOPE_LABEL[v]} />
              <Segmented label="State" value={filter.state} options={['all', 'enabled', 'disabled'] as const} onChange={(state) => setFilter({ ...filter, state })} render={(v) => (v === 'all' ? 'On & off' : v === 'enabled' ? 'On' : 'Off')} />
            </div>
          </div>
          {first.loading ? <Skeleton lines={7} /> : first.result?.isError || (first.error && !first.result) ? (
            <PageEmpty title="Could not load the memories"><span>{first.result?.text || first.error}</span></PageEmpty>
          ) : firstPage.memories.length === 0 ? (
            <PageEmpty title={emptyTitle(filter.scope, text)}>
              {text ? <span className="hint">Try fewer words, or ask by meaning on the right.</span>
                : filter.scope === 'automatic' ? <span className="hint">ax writes these by itself while agents work: turns, graph changes and file changes.</span>
                : <span className="hint">Agents add them with ax_remember; you can add one with Add memory.</span>}
            </PageEmpty>
          ) : (
            <ul className="policy-list" role="listbox" aria-label="Memories" key={`${text}|${filter.kind}|${filter.state}|${filter.scope}`}>
              {Array.from({ length: pages }, (_, i) => (
                <MemoryChunk key={i} args={{ ...baseArgs, offset: i * PAGE }} selected={nav.item} onSelect={(id) => nav.setItem(id)} canToggle={canWrite} onToggle={toggle} />
              ))}
              {pages * PAGE < firstPage.total && (
                <li className="list-more"><button type="button" className="btn btn-secondary btn-sm" onClick={() => setPages((p) => p + 1)}>Show {Math.min(PAGE, firstPage.total - pages * PAGE)} more</button></li>
              )}
            </ul>
          )}
        </PageCard>

        <div className="detail">
          {nav.item ? (
            <MemoryDetail
              key={nav.item}
              id={nav.item}
              canEdit={canEdit}
              canToggle={canWrite}
              showRaw={showRaw}
              isAdmin={isAdmin}
              onEdit={(m) => setEditing(m)}
              onForget={(m) => setForgetting(m)}
              onToggle={(m, v) => void toggle(m, v)}
              onClose={() => nav.setItem(null)}
            />
          ) : (
            <PageCard className="detail-empty">
              <div className="detail-placeholder">
                <Icon name="database" />
                <p>Choose a memory to read it{canEdit ? ', correct it or switch it off' : ''}.</p>
              </div>
            </PageCard>
          )}
          {tools.some((t) => t.name === 'ax_recall') && (
            <QueryCard title="Ask by meaning" description="Finds memories that answer a question, also when the words differ." tool="ax_recall" argument="query" placeholder="Why did we choose SQLite?" idle="Ask the memory a question" />
          )}
        </div>
      </div>

      {editing && (
        <MemoryEditor
          memory={editing === 'new' ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={(id, message) => { setEditing(null); toast('ok', message); refresh(); if (id) nav.setItem(id); }}
          manage={manage}
        />
      )}
      {forgetting && (
        <ConfirmDialog
          title={`Forget “${forgetting.title}”?`}
          message="The memory is removed from this project for every agent. This cannot be undone from here; switching it off keeps it without agents seeing it."
          confirmLabel="Forget"
          onCancel={() => setForgetting(null)}
          onConfirm={() => void forget(forgetting)}
        />
      )}
    </PageShell>
  );
}

function MemoryChunk({ args, selected, onSelect, canToggle, onToggle }: {
  args: Record<string, unknown>;
  selected: string | null;
  onSelect: (id: string) => void;
  canToggle: boolean;
  onToggle: (m: Memory, enabled: boolean) => Promise<void>;
}) {
  const query = useQuery('ax_memory_manage', args, { maxAgeMs: 20_000 });
  const { memories } = useMemo(() => memoryPageFrom(query.result?.structuredContent), [query.result]);
  if (query.loading) return <li><Skeleton lines={3} /></li>;
  return (
    <>
      {memories.map((m, index) => {
        const kind = kindInfo(m.kind);
        const summary = oneLine(m.summary);
        return (
        <li
          key={m.id}
          role="option"
          aria-selected={m.id === selected}
          tabIndex={m.id === selected ? 0 : -1}
          className={`policy-row memory-row${m.enabled ? '' : ' policy-row--off'}`}
          style={{ animationDelay: `${Math.min(index, 14) * 16}ms` }}
          onClick={() => onSelect(m.id)}
          onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onSelect(m.id); } }}
        >
          <span className={`memory-kind memory-kind--${kind.tone}`} role="img" aria-label={kind.label} title={kind.label}><Icon name={kind.icon} /></span>
          <span className="policy-row-main">
            <span className="policy-row-title">{oneLine(m.title)}</span>
            <span className="policy-row-sub"><span className="memory-kind-label">{kind.label}</span>{summary && <> · {summary}</>}</span>
          </span>
          <span className="memory-age">{ago(m.updatedAt)}</span>
          {canToggle && <Switch checked={m.enabled} label={`${m.title} ${m.enabled ? 'on' : 'off'}`} onChange={(v) => void onToggle(m, v)} />}
        </li>
        );
      })}
    </>
  );
}

function MemoryDetail({ id, canEdit, canToggle, showRaw, isAdmin, onEdit, onForget, onToggle, onClose }: {
  id: string;
  canEdit: boolean;
  canToggle: boolean;
  showRaw: boolean;
  isAdmin: boolean;
  onEdit: (m: Memory) => void;
  onForget: (m: Memory) => void;
  onToggle: (m: Memory, enabled: boolean) => void;
  onClose: () => void;
}) {
  const nav = useNavigation();
  const query = useQuery('ax_memory_manage', { action: 'get', id }, { maxAgeMs: 20_000 });
  const memory = memoryOf(query.result?.structuredContent);
  if (query.loading) return <PageCard className="detail-card"><Skeleton lines={8} /></PageCard>;
  if (!memory) {
    return (
      <PageCard className="detail-card">
        <PageEmpty title="This memory is not there (any more).">
          <span className="hint">{query.result?.text}</span>
          <button type="button" className="btn btn-secondary btn-sm" onClick={onClose}>Close</button>
        </PageEmpty>
      </PageCard>
    );
  }
  return (
    <PageCard className="detail-card">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title">{memory.title}</h2>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        <div className="detail-badges">
          <Badge icon={kindIcon(memory.kind)} label={kindInfo(memory.kind).label} />
          <Badge icon={memory.enabled ? 'pass' : 'circle-slash'} label={memory.enabled ? 'on' : 'off'} tone={memory.enabled ? 'ok' : undefined} />
          {memory.tier && <Badge icon="layers" label={tierLabel(memory.tier)} />}
          {memory.confidence !== null && <Badge icon="graph-line" label={`${Math.round(memory.confidence * 100)}% confident`} />}
          {memory.source && <Badge icon="source-control" label={memory.source} />}
        </div>
        <dl className="detail-meta">
          {memory.tags.length > 0 && <><dt>Tags</dt><dd>{memory.tags.map((t) => <span key={t} className="chip">{t}</span>)}</dd></>}
          {memory.files.length > 0 && <><dt>Files</dt><dd>{memory.files.map((f) => <span key={f} className="chip mono">{f}</span>)}</dd></>}
          {memory.updatedAt && <><dt>Updated</dt><dd className="hint">{new Date(memory.updatedAt).toLocaleString()}</dd></>}
          {memory.sessionId && (
            <>
              <dt>Session</dt>
              <dd>{isAdmin
                ? <button type="button" className="chip chip--button mono" onClick={() => nav.go('memory-sessions', memory.sessionId)}>{memory.sessionId}</button>
                : <span className="chip mono">{memory.sessionId}</span>}</dd>
            </>
          )}
        </dl>
        <div className="detail-actions">
          {canToggle && <button type="button" className="btn btn-secondary btn-sm" onClick={() => onToggle(memory, !memory.enabled)}><Icon name={memory.enabled ? 'circle-slash' : 'pass'} /> {memory.enabled ? 'Switch off' : 'Switch on'}</button>}
          {canEdit && <button type="button" className="btn btn-secondary btn-sm" onClick={() => onEdit(memory)}><Icon name="edit" /> Edit</button>}
          {canEdit && <button type="button" className="btn btn-subtle--remove btn-sm" onClick={() => onForget(memory)}><Icon name="trash" /> Forget</button>}
        </div>
      </div>
      <div className="detail-body">{memory.body ? <Markdown text={memory.body} /> : <p className="hint">No text.</p>}</div>
      {showRaw && <details className="admin-json detail-raw"><summary>Raw data</summary><JsonTree value={query.result?.structuredContent} /></details>}
    </PageCard>
  );
}

function MemoryEditor({ memory, onClose, onSaved, manage }: {
  memory: Memory | null;
  onClose: () => void;
  onSaved: (id: string | null, message: string) => void;
  manage: (args: Record<string, unknown>) => Promise<{ structuredContent: unknown }>;
}) {
  const connection = useActiveConnection();
  const full = useQuery('ax_memory_manage', memory ? { action: 'get', id: memory.id } : null);
  const loaded = memory ? memoryOf(full.result?.structuredContent) : null;
  const [draft, setDraft] = useState<{ title: string; kind: string; tags: string; body: string } | null>(memory ? null : { title: '', kind: 'decision', tags: '', body: '' });
  useEffect(() => {
    if (loaded && !draft) setDraft({ title: loaded.title, kind: loaded.kind, tags: loaded.tags.join(', '), body: loaded.body ?? '' });
  }, [loaded, draft]);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!draft) return;
    if (!draft.title.trim() || !draft.body.trim()) { setError('A memory needs a title and a text.'); return; }
    const tags = draft.tags.split(',').map((t) => t.trim()).filter(Boolean);
    setBusy(true);
    setError(null);
    try {
      if (memory) {
        await manage({ action: 'update', id: memory.id, title: draft.title.trim(), body: draft.body, kind: draft.kind, tags });
        onSaved(memory.id, `“${draft.title.trim()}” is updated.`);
      } else {
        const result = await callTool(connection.id, 'ax_remember', { title: draft.title.trim(), body: draft.body, kind: draft.kind, tags });
        if (result.isError) throw new Error(result.text || 'The environment did not store it');
        const id = (result.structuredContent as { id?: unknown } | null)?.id;
        onSaved(typeof id === 'string' ? id : null, `“${draft.title.trim()}” is remembered. Agents can recall it from now on.`);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Saving failed');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog variant="drawer" title={memory ? 'Edit memory' : 'Add memory'} subtitle="Everything an agent recalls in this project." onClose={onClose}>
      {!draft ? <Skeleton lines={6} /> : (
        <form className="admin-form edit-form drawer-editor" onSubmit={(e) => void save(e)} noValidate>
          {error && <div className="settings-toast settings-toast--err" role="alert">{error}</div>}
          <div className="admin-field">
            <label htmlFor="mem-title">Title</label>
            <input id="mem-title" className="settings-input" value={draft.title} onChange={(e) => setDraft({ ...draft, title: e.target.value })} autoFocus placeholder="We use SQLite for the local index" />
          </div>
          <div className="edit-grid">
            <div className="admin-field">
              <span className="admin-field-label">Kind</span>
              <Segmented label="Kind" value={draft.kind} options={['decision', 'fix', 'convention', 'note']} onChange={(kind) => setDraft({ ...draft, kind })} />
            </div>
            <div className="admin-field">
              <label htmlFor="mem-tags">Tags</label>
              <input id="mem-tags" className="settings-input" value={draft.tags} onChange={(e) => setDraft({ ...draft, tags: e.target.value })} placeholder="database, storage" />
            </div>
          </div>
          <div className="admin-field">
            <label htmlFor="mem-body">Text <span className="admin-field-hint">(Markdown: what, why, and what to do)</span></label>
            <textarea id="mem-body" className="drawer-textarea" value={draft.body} onChange={(e) => setDraft({ ...draft, body: e.target.value })} />
          </div>
          <div className="admin-actions admin-actions--end">
            <button type="button" className="btn btn-subtle" onClick={onClose}>Cancel</button>
            <button type="submit" className="btn" disabled={busy}>{busy ? 'Saving…' : memory ? 'Save' : 'Remember'}</button>
          </div>
        </form>
      )}
    </Dialog>
  );
}

// ====================================================================
// Sessions
// ====================================================================

const SESSIONS_ARGS = { action: 'list', limit: 50, offset: 0 };

export function AgentSessionsPage({ tools }: { tools: readonly Tool[] }) {
  if (!tools.some((t) => t.name === 'ax_sessions')) return <SessionsPage tools={tools} />;
  return <AgentSessions />;
}

function AgentSessions() {
  const nav = useNavigation();
  const list = useQuery('ax_sessions', SESSIONS_ARGS, { maxAgeMs: 15_000, refreshMs: 30_000 });
  const { total, activeToday, sessions } = useMemo(() => sessionListFrom(list.result?.structuredContent), [list.result]);
  const [text, setText] = usePersistentState('sessions:text', '');
  const shown = useMemo(() => {
    const words = text.toLowerCase().split(/\s+/).filter(Boolean);
    return sessions.filter((s) => words.every((w) => `${s.objective} ${s.agent} ${s.model} ${s.id}`.toLowerCase().includes(w)));
  }, [sessions, text]);
  const today = activeToday ?? sessions.filter((s) => (lastSeen(s) ?? 0) > Date.now() - 86_400_000).length;

  return (
    <PageShell className="page--wide page--fill">
      <PageHero eyebrow="Persistent Memory" title="Sessions" subtitle="What every agent working on this project is doing: its objective, decisions, open questions and the memories it left behind." />
      <div className="stat-strip">
        <span className="stat"><span className="stat-value num">{list.result ? total : '–'}</span><span className="stat-label">sessions</span></span>
        <span className="stat"><span className="stat-value num">{list.result ? today : '–'}</span><span className="stat-label">active today</span></span>
        {list.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>
      <div className="master-detail">
        <PageCard className="master">
          <div className="filter-stack">
            <div className="search-field">
              <Icon name="search" />
              <input type="search" className="search-input" placeholder="Filter by objective, agent or model" aria-label="Filter sessions" value={text} onChange={(e) => setText(e.target.value)} />
            </div>
          </div>
          {list.loading ? <Skeleton lines={7} /> : list.result?.isError || (list.error && !list.result) ? (
            <PageEmpty title="Could not load the sessions"><span>{list.result?.text || list.error}</span></PageEmpty>
          ) : shown.length === 0 ? (
            <PageEmpty title={text ? 'No session matches.' : 'No agent sessions yet.'}><span className="hint">A session appears once an agent keeps working context with ax_session.</span></PageEmpty>
          ) : (
            <ul className="policy-list" role="listbox" aria-label="Sessions">
              {shown.map((s, index) => (
                <SessionRow key={s.id} session={s} index={index} selected={nav.item === s.id} onSelect={() => nav.setItem(s.id)} />
              ))}
            </ul>
          )}
        </PageCard>
        <div className="detail">
          {nav.item ? <SessionDetailCard key={nav.item} id={nav.item} onClose={() => nav.setItem(null)} /> : (
            <PageCard className="detail-empty">
              <div className="detail-placeholder">
                <Icon name="comment-discussion" />
                <p>Choose a session to see what the agent was doing and what it left behind.</p>
              </div>
            </PageCard>
          )}
        </div>
      </div>
    </PageShell>
  );
}

function SessionRow({ session, index, selected, onSelect }: { session: SessionSummary; index: number; selected: boolean; onSelect: () => void }) {
  const seen = lastSeen(session);
  const live = seen !== null && seen > Date.now() - 15 * 60_000;
  return (
    <li
      role="option"
      aria-selected={selected}
      tabIndex={selected ? 0 : -1}
      className="policy-row session-row"
      style={{ animationDelay: `${Math.min(index, 14) * 16}ms` }}
      onClick={onSelect}
      onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onSelect(); } }}
    >
      <span className={`session-dot${live ? ' session-dot--live' : ''}`} title={live ? 'active in the last 15 minutes' : undefined} />
      <span className="policy-row-main">
        <span className="policy-row-title">{session.objective || <span className="hint">{sessionTitle(session)}</span>}</span>
        <span className="policy-row-sub">{[session.agent, session.model, ago(seen)].filter(Boolean).join(' · ') || session.id}</span>
      </span>
      <span className="policy-row-badges">
        {session.counts.decisions > 0 && <Badge icon="milestone" label={`${session.counts.decisions}`} />}
        {session.counts.openQuestions > 0 && <Badge icon="question" label={`${session.counts.openQuestions}`} tone="warn" />}
        {(session.turns ?? 0) > 0 && <Badge icon="comment-discussion" label={`${session.turns}`} />}
        {session.memories > 0 && <Badge icon="database" label={`${session.memories}`} tone="ok" />}
      </span>
    </li>
  );
}

function Section({ title, icon, items, mono }: { title: string; icon: string; items: string[]; mono?: boolean }) {
  if (items.length === 0) return null;
  return (
    <section className="session-section">
      <h3 className="session-section-title"><Icon name={icon} /> {title} <span className="hint">{items.length}</span></h3>
      <ul className={`session-items${mono ? ' mono' : ''}`}>
        {items.map((item, i) => <li key={`${i}:${item}`}>{item}</li>)}
      </ul>
    </section>
  );
}

const TURNS_SHOWN = 12;
const TURN_CHIPS = 5;

/** Clock time for today, date and time otherwise. */
function turnTime(ms: number | null): string {
  if (ms === null) return '';
  const date = new Date(ms);
  const today = new Date().toDateString() === date.toDateString();
  return today
    ? date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' })
    : date.toLocaleString([], { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
}

function TurnsSection({ turns, onMemory }: { turns: SessionTurn[]; onMemory: (id: string) => void }) {
  const [open, setOpen] = useState<string | null>(null);
  const [all, setAll] = useState(false);
  if (turns.length === 0) return null;
  const shown = all ? turns : turns.slice(0, TURNS_SHOWN);
  return (
    <section className="session-section">
      <h3 className="session-section-title"><Icon name="comment-discussion" /> Turns <span className="hint">{turns.length}</span></h3>
      <ol className="turn-timeline" aria-label="Turns, newest first">
        {shown.map((turn) => {
          const expanded = open === turn.id;
          const duration = turnDuration(turn);
          const extra = turn.tools.length - TURN_CHIPS;
          return (
            <li key={turn.id} className={`turn${turn.status === 'active' ? ' turn--active' : ''}`}>
              <span className="turn-rail" aria-hidden="true"><span className="turn-node" /></span>
              <div className="turn-content">
                <button type="button" className="turn-head" aria-expanded={expanded} onClick={() => setOpen(expanded ? null : turn.id)}>
                  <span className="turn-meta">
                    <span className="num">{turnTime(turn.startedAt)}</span>
                    {duration && <span className="num">{duration}</span>}
                    {turn.status === 'active' && <Badge icon="pulse" label="active" tone="ok" />}
                    <Icon name={expanded ? 'chevron-up' : 'chevron-down'} className="turn-caret" />
                  </span>
                  <span className={`turn-title${turn.summary ? '' : ' hint'}`}>
                    {turn.summary || `Turn ${turn.number ?? ''} · ${turn.calls} ${turn.calls === 1 ? 'call' : 'calls'}`.trim()}
                  </span>
                </button>
                {!expanded && (turn.tools.length > 0 || turn.memories.length > 0) && (
                  <ul className="chip-list turn-chips">
                    {turn.tools.slice(0, TURN_CHIPS).map((t) => (
                      <li key={t.tool}><span className="chip mono" title={t.tool}>{toolLabel(t.tool)}{t.count > 1 && <span className="turn-count num">×{t.count}</span>}</span></li>
                    ))}
                    {extra > 0 && <li><span className="chip hint">+{extra} more</span></li>}
                    {turn.memories.length > 0 && <li><Badge icon="database" label={`${turn.memories.length} ${turn.memories.length === 1 ? 'memory' : 'memories'}`} tone="ok" /></li>}
                  </ul>
                )}
                {expanded && (
                  <div className="turn-detail">
                    <dl className="turn-facts">
                      <dt>Started</dt><dd className="num">{turn.startedAt ? new Date(turn.startedAt).toLocaleString() : '–'}</dd>
                      <dt>Ended</dt><dd className="num">{turn.endedAt ? new Date(turn.endedAt).toLocaleString() : turn.status === 'active' ? 'still running' : '–'}</dd>
                      <dt>Calls</dt><dd className="num">{turn.calls}</dd>
                    </dl>
                    {turn.tools.length > 0 && (
                      <ul className="calm-list turn-tools">
                        {turn.tools.map((t) => (
                          <li key={t.tool}><span className="mono">{t.tool}</span><span className="num hint">{t.count}</span></li>
                        ))}
                      </ul>
                    )}
                    {turn.memories.length > 0 && (
                      <ul className="chip-list">
                        {turn.memories.map((m) => (
                          <li key={m.id}><button type="button" className="chip chip--button" onClick={() => onMemory(m.id)}><Icon name={kindIcon(m.kind)} /> {m.title}</button></li>
                        ))}
                      </ul>
                    )}
                  </div>
                )}
              </div>
            </li>
          );
        })}
      </ol>
      {turns.length > TURNS_SHOWN && (
        <button type="button" className="btn btn-subtle turn-more" onClick={() => setAll(!all)}>
          {all ? 'Show fewer' : `Show all ${turns.length} turns`}
        </button>
      )}
    </section>
  );
}

function SessionDetailCard({ id, onClose }: { id: string; onClose: () => void }) {
  const nav = useNavigation();
  const showRaw = useModeAllows('hardcore');
  const query = useQuery('ax_sessions', { action: 'get', id }, { maxAgeMs: 15_000 });
  const detail = sessionDetailFrom(query.result?.structuredContent);
  if (query.loading) return <PageCard className="detail-card"><Skeleton lines={8} /></PageCard>;
  if (!detail) {
    return <PageCard className="detail-card"><PageEmpty title="This session is not there (any more)."><span className="hint">{query.result?.text}</span></PageEmpty></PageCard>;
  }
  const { session, memories, calls, turns } = detail;
  const empty = !session.objective && session.decisions.length + session.openQuestions.length + session.facts.length + session.files.length + session.symbols.length === 0;
  return (
    <PageCard className="detail-card">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title">{session.objective || 'No objective set'}</h2>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        <div className="detail-badges">
          {session.agent && <Badge icon="hubot" label={session.agent} />}
          {session.model && <Badge icon="sparkle" label={session.model} />}
          {session.updatedAt && <Badge icon="history" label={ago(session.updatedAt)} />}
          <span className="chip mono">{session.id}</span>
        </div>
      </div>
      <div className="detail-body session-body">
        {empty && <p className="hint">The agent kept no working context in this session.</p>}
        <Section title="Decisions" icon="milestone" items={session.decisions} />
        <Section title="Open questions" icon="question" items={session.openQuestions} />
        <Section title="Facts" icon="info" items={session.facts} />
        <Section title="Files" icon="file" items={session.files} mono />
        <Section title="Symbols" icon="symbol-method" items={session.symbols} mono />
        <TurnsSection turns={turns} onMemory={(memoryId) => nav.go('memory-vault', memoryId)} />
        {memories.length > 0 && (
          <section className="session-section">
            <h3 className="session-section-title"><Icon name="database" /> Memories left behind <span className="hint">{memories.length}</span></h3>
            <ul className="chip-list">
              {memories.map((m) => <li key={m.id}><button type="button" className="chip chip--button" onClick={() => nav.go('memory-vault', m.id)}><Icon name={kindIcon(m.kind)} /> {m.title}</button></li>)}
            </ul>
          </section>
        )}
        {calls.length > 0 && (
          <section className="session-section">
            <h3 className="session-section-title"><Icon name="pulse" /> Recent calls <span className="hint">{calls.length}</span></h3>
            <ul className="calm-list log-list">
              {calls.map((c, i) => (
                <li key={`${i}:${c.tool}`} className="log-row">
                  <span className="log-dot" data-ok={c.ok} aria-hidden="true" />
                  <span className="log-main"><span className="log-tool mono">{c.tool}</span><span className="log-sub">{[ago(c.at), c.durationMs === null ? '' : `${c.durationMs} ms`].filter(Boolean).join(' · ')}</span></span>
                </li>
              ))}
            </ul>
          </section>
        )}
      </div>
      {showRaw && <details className="admin-json detail-raw"><summary>Raw data</summary><JsonTree value={query.result?.structuredContent} /></details>}
    </PageCard>
  );
}
