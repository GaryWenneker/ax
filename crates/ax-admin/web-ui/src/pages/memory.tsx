import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import type { Tool } from '../api';
import { callTool } from '../api';
import { VirtualItems } from '../ui/VirtualList';
import { PlaceholderBar, placeholderWidth, RangeError, useRangeSource, useVirtualWindow, virtualAttrs } from '../ui/VirtualList';
import { rangeOf } from '../virtualModel';
import { useActiveConnection } from '../activeConnection';
import { bulkMessage, confirmList, countOf, needing, runBulk, type BulkOutcome } from '../bulkModel';
import Badge from '../components/Badge';
import SessionLink from '../components/SessionLink';
import Code from '../components/Code';
import BulkBar, { type BulkAction } from '../components/BulkBar';
import { QueryCard } from '../components/cards';
import ConfirmDialog from '../components/ConfirmDialog';
import JsonTree from '../components/JsonTree';
import Markdown from '../components/Markdown';
import ChangedFileTree from '../components/ChangedFileTree';
import { MemoryCommit } from '../components/CommitView';
import TurnMemoryView, { EnvelopeChip } from '../components/TurnMemoryView';
import { ProseRefs } from '../projectRepo';
import { isCommitMemory, parseCommitMemory } from '../commitModel';
import ContextBreakdown from '../components/ContextBreakdown';
import {
  ago, contextBreakdown, DEFAULT_FILTER, emptyTitle, filterFrom, formatCount, kindAfterScopeChange, kindCountsFrom, kindInfo,
  kindOptions, lastSeen, memoryOf, memoryPageFrom, memoryTokensFrom, oneLine, sessionDetailFrom, sessionListFrom, statLabel,
  tierLabel, toolLabel, turnDuration, type Memory, type MemoryScope, type SessionSummary, type SessionTurn,
  sessionTitle, statusTone, tokenLabel, type SessionContext, type SessionStatus } from '../memoryModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useStore, useToast } from '../store/hooks';
import type { PageId } from '../pages';
import { SESSIONS_LIST_ARGS, callsOfSession, takeVaultSession } from '../sessionLinkModel';
import { compact, duration, logPageFrom, savedBy } from '../logModel';
import { useFirstRow } from '../useFirstRow';
import { useSessionLinks, type SessionLinks } from '../useSessionLinks';
import { useSelection, type SelectionControl } from '../useSelection';
import { Checkbox, Segmented, Switch } from '../ui/Controls';
import { FormField, FormFooter, FormGrid, FormGroup, TagInput, tagsFromText, tagsToText } from '../ui/Form';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { MemoryPage, SessionsPage } from './knowledge';
import { CleanupCard } from './memoryCleanup';
import { SemanticHint } from './settingsSemantic';
import { UI_LOCALE } from '../locale.ts';

const PAGE = 100;
/** The height of one memory's row, before it is measured. */
const MEMORY_ROW_PX = 54;
const SCOPES: readonly MemoryScope[] = ['kept', 'automatic', 'all'];
const SCOPE_LABEL: Record<MemoryScope, string> = { kept: 'Kept', automatic: 'Automatic', all: 'Everything' };
const kindIcon = (kind: string) => kindInfo(kind).icon;
const NO_MEMORIES: readonly Memory[] = [];
/** A memory's files, in the Vault's words: no chat, and a file opens on the Files page. */
const VAULT_FILE_LABELS = { heading: 'Files', open: 'Open in Files', changed: '', notIncluded: 'Not named by this memory' } as const;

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

/** The session the Sessions page or the Call log asked the Vault to show, once. */
function takeSession(): string {
  try {
    return takeVaultSession(window.sessionStorage);
  } catch {
    return '';
  }
}

// ====================================================================
// Vault
// ====================================================================

export function VaultPage({ tools, pages }: { tools: readonly Tool[]; pages: readonly PageId[] }) {
  if (!tools.some((t) => t.name === 'ax_memory_manage')) return <MemoryPage tools={tools} />;
  return <Vault tools={tools} pages={pages} />;
}

function Vault({ tools, pages: shown }: { tools: readonly Tool[]; pages: readonly PageId[] }) {
  const nav = useNavigation();
  const links = useSessionLinks(shown);
  const store = useStore();
  const toast = useToast();
  const connection = useActiveConnection();
  const canWrite = tools.some((t) => t.name === 'ax_remember');
  const canEdit = useModeAllows('pro') && canWrite;
  const showRaw = useModeAllows('hardcore');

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
  const session = filter.session ?? '';
  const baseArgs = useMemo(() => ({
    action: 'list',
    limit: PAGE,
    ...(text ? { text } : {}),
    ...(filter.kind !== 'all' ? { kind: filter.kind } : {}),
    ...(filter.state !== 'all' ? { enabled: filter.state === 'enabled' } : {}),
    ...(filter.scope !== 'all' ? { scope: filter.scope } : {}),
    ...(session ? { fromSession: session } : {}),
  }), [text, filter.kind, filter.state, filter.scope, session]);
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
  // Every memory that matches is one virtual list: the scrollbar spans them all from the start and
  // only the window in view is read (offset and limit), cached by page.
  const listKey = JSON.stringify(baseArgs);
  const seed = useMemo(() => (first.result && !first.result.isError ? { key: listKey, rows: firstPage.memories, total: firstPage.total } : null), [first.result, firstPage, listKey]);
  const source = useRangeSource<Memory>({
    key: listKey,
    pageSize: PAGE,
    seed,
    enabled: first.result !== null && !first.result.isError,
    load: async (offset, limit) => {
      const result = await callTool(connection.id, 'ax_memory_manage', { ...baseArgs, limit, offset });
      if (result.isError) throw new Error(result.text || 'The environment refused the call');
      const page = memoryPageFrom(result.structuredContent);
      return { rows: page.memories, total: page.total };
    },
  });
  const count = source.total ?? 0;
  const win = useVirtualWindow({ count, estimate: MEMORY_ROW_PX, measure: 'rows', onRange: source.request, resetKey: listKey });
  const reloadList = source.reload;
  const refresh = () => { store.invalidate(['ax_memory_manage', 'ax_recall']); reloadList(); };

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

  // The rows read so far, in list order: what a selection can hold and the arrow keys walk.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const held = useMemo(() => source.loaded(), [source.version, source.key]);
  const onScreen = useMemo(() => held.map((r) => r.row), [held]);
  const rows = useMemo(() => onScreen.map((m) => ({ id: m.id, selectable: true })), [onScreen]);
  // The list does not refresh by itself. Coming back to the page asks for it again, so the first
  // memory that opens is the newest one and not the top of the list as it was on the last visit.
  const refetchFirst = first.refetch;
  const cameBack = useRef(false);
  useEffect(() => {
    if (nav.active && cameBack.current) void refetchFirst();
    if (nav.active) cameBack.current = true;
  }, [nav.active, refetchFirst]);
  // Arriving with nothing open shows the first memory of the first page, once that page is fresh.
  // The page then follows the newest memory until the user opens one or closes the detail.
  const firstRow = useFirstRow(useMemo(() => firstPage.memories.map((m) => m.id), [firstPage]), first.result !== null && !first.loading && !first.refreshing, nav.item, undefined, { follow: true });
  // Another session shows its own memories: the open memory closes and the first of the new list opens.
  const refollow = firstRow.refollow;
  const setItem = nav.setItem;
  const scope = useCallback((next: string) => {
    refollow();
    setFilter((f: unknown) => ({ ...filterFrom(f), session: next }));
    setItem(null);
  }, [refollow, setFilter, setItem]);
  // A session handed over by the Sessions page or the Call log becomes the filter, also while this page is kept open.
  useEffect(() => {
    const apply = () => {
      const handed = takeSession();
      if (!handed) return;
      refollow();
      setFilter((f: unknown) => ({ ...filterFrom(f), session: handed }));
    };
    apply();
    window.addEventListener('hashchange', apply);
    window.addEventListener('ax-admin:vault-session', apply);
    return () => {
      window.removeEventListener('hashchange', apply);
      window.removeEventListener('ax-admin:vault-session', apply);
    };
  }, [refollow, setFilter]);
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  // A row off screen is scrolled into view first, then focused once it is drawn.
  const focusRow = (id: string) => {
    const at = held.find((r) => r.row.id === id);
    if (at) win.scrollToIndex(at.index);
    const focus = () => win.scroller?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`)?.focus();
    focus();
    window.requestAnimationFrame(() => window.requestAnimationFrame(focus));
  };
  const picking = useSelection(canWrite ? rows : [], progress !== null, nav.item, focusRow);
  // Arrow keys walk the whole list, read or not; the address follows, as on Rules and Skills.
  const move = (from: string, delta: number) => {
    const at = held.find((r) => r.row.id === from)?.index ?? -1;
    if (at < 0) return;
    const target = Math.max(0, Math.min(count - 1, at + delta));
    win.scrollToIndex(target);
    const next = source.row(target);
    if (!next) return;
    firstRow.stop();
    nav.setItem(next.id);
    focusRow(next.id);
  };
  const picked = onScreen.filter((m) => picking.selection.has(m.id));
  const [bulkForgetting, setBulkForgetting] = useState<Memory[] | null>(null);

  // One toast and one refetch for the whole run; rows that failed stay ticked.
  const finishBulk = (outcome: BulkOutcome<Memory>, words: { all: (n: number) => string; verb: string }) => {
    setProgress(null);
    const message = bulkMessage(outcome.done.length, outcome.failed.map((f) => ({ label: `“${f.item.title}”`, error: f.error })), words);
    toast(message.tone, message.text);
    picking.keep(outcome.failed.map((f) => f.item.id));
    refresh();
  };
  const bulkToggle = async (enabled: boolean) => {
    const todo = needing(picked, enabled);
    setProgress({ done: 0, total: todo.length });
    const outcome = await runBulk(todo, (m) => manage({ action: 'set_enabled', id: m.id, enabled }), (done, total) => setProgress({ done, total }));
    finishBulk(outcome, {
      all: (n) => `${countOf(n, 'memory', 'memories')} ${n === 1 ? 'is' : 'are'} ${enabled ? 'on' : 'off'}. ${enabled ? `Agents can recall ${n === 1 ? 'it' : 'them'} again.` : `Agents no longer recall ${n === 1 ? 'it' : 'them'}.`}`,
      verb: `switched ${enabled ? 'on' : 'off'}`,
    });
  };
  const bulkForget = async (list: readonly Memory[]) => {
    setBulkForgetting(null);
    setProgress({ done: 0, total: list.length });
    const outcome = await runBulk(list, (m) => manage({ action: 'forget', id: m.id }), (done, total) => setProgress({ done, total }));
    if (outcome.done.some((m) => m.id === nav.item)) nav.setItem(null);
    finishBulk(outcome, { all: (n) => `${countOf(n, 'memory', 'memories')} ${n === 1 ? 'is' : 'are'} forgotten.`, verb: 'forgotten' });
  };
  const bulkActions: BulkAction[] = [
    { id: 'on', label: 'Switch on', icon: 'pass', blocked: needing(picked, true).length === 0 ? 'Everything selected is already on' : undefined, onRun: () => void bulkToggle(true) },
    { id: 'off', label: 'Switch off', icon: 'circle-slash', blocked: needing(picked, false).length === 0 ? 'Everything selected is already off' : undefined, onRun: () => void bulkToggle(false) },
    ...(canEdit ? [{ id: 'forget', label: 'Forget', icon: 'trash', danger: true, onRun: () => setBulkForgetting(picked) }] : []),
  ];

  return (
    <PageShell className="page--wide page--fill">
      <PageHero
        eyebrow="Persistent Memory"
        title="Vault"
        subtitle="Decisions, fixes, conventions and lessons this team's agents have kept. No agent starts from zero again."
        actions={canWrite ? <button type="button" className="btn" onClick={() => setEditing('new')}><Icon name="add" /> Add memory</button> : undefined}
      />
      <div className="stat-strip">
        <span className="stat"><span className="stat-value num">{first.result ? formatCount(firstPage.total) : '–'}</span><span className="stat-label">{session ? 'from this session' : statLabel(filter)}</span></span>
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
            {session && (
              <div className="filter-row log-scope" data-testid="vault-session">
                <span className="chip log-scope-chip" title={session}>
                  <SessionLink id={session} className="log-scope-name" />
                  <button type="button" className="log-scope-clear" aria-label="Show the memories of every session" onClick={() => scope('')}><Icon name="close" /></button>
                </span>
                {links.canSession && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toSession(session)}>Open session <Icon name="arrow-right" /></button>}
                {links.canLog && <button type="button" className="btn btn-subtle btn-sm" onClick={() => links.toLog(session)}>Its calls <Icon name="arrow-right" /></button>}
              </div>
            )}
          </div>
          {first.loading ? <Skeleton lines={7} /> : first.result?.isError || (first.error && !first.result) ? (
            <PageEmpty title="Could not load the memories"><span>{first.result?.text || first.error}</span></PageEmpty>
          ) : firstPage.memories.length === 0 ? (
            <PageEmpty title={session && !text ? 'This session left no memories that match.' : emptyTitle(filter.scope, text)}>
              {text ? <span className="hint">Try fewer words, or ask by meaning on the right.</span>
                : session ? <button type="button" className="btn btn-secondary btn-sm" onClick={() => scope('')}>Show every session</button>
                : filter.scope === 'automatic' ? <span className="hint">ax writes these by itself while agents work: turns, graph changes and file changes.</span>
                : <span className="hint">Agents add them with ax_remember; you can add one with Add memory.</span>}
            </PageEmpty>
          ) : (
            <>
            {canWrite && (
              <BulkBar
                what="memories"
                count={picking.selection.size}
                state={picking.state}
                progress={progress}
                actions={bulkActions}
                onToggleAll={() => picking.flip()}
                onClear={picking.clear}
              />
            )}
            <ul ref={win.scrollerRef as (el: HTMLUListElement | null) => void} className="policy-list vlist" role="listbox" aria-label="Memories" onKeyDown={picking.onKeyDown} {...virtualAttrs(source, win)}>
              <li ref={win.topRef} className="vlist-spacer" role="presentation" style={{ height: win.before }} />
              {/* virtual-list: only the rows in view of every memory that matches */}
              {rangeOf(win.start, win.end).map((index) => {
                const m = source.row(index);
                if (!m) return <li key={`p${index}`} data-vindex={index} className="policy-row policy-row--placeholder" role="presentation" aria-busy="true" style={{ height: win.rowPx, boxSizing: 'border-box' }}><PlaceholderBar width={placeholderWidth(index)} /><PlaceholderBar width={placeholderWidth(index + 3) - 20} /></li>;
                return <MemoryRow key={m.id} m={m} index={index} count={count} selected={nav.item} onSelect={(id) => { firstRow.stop(); nav.setItem(id); }} canToggle={canWrite} onToggle={toggle} onMove={move} reachable={!onScreen.some((x) => x.id === nav.item)} picking={canWrite ? picking : null} busy={progress !== null} session={session} sessionName={links.label} onSession={scope} />;
              })}
              <li className="vlist-spacer" role="presentation" style={{ height: win.after }} />
            </ul>
            <RangeError source={source} what="memories" />
            </>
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
              links={links}
              scoped={session}
              onSession={scope}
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
          {tools.some((t) => t.name === 'ax_memory_manage') && (
            <CleanupCard
              canForget={canWrite}
              onOpen={(id) => nav.setItem(id)}
              onForget={async (s) => {
                try {
                  await manage({ action: 'forget', id: s.id });
                  toast('ok', `“${s.title}” is forgotten.`);
                  if (nav.item === s.id) nav.setItem(null);
                  refresh();
                } catch (e) {
                  toast('err', e instanceof Error ? e.message : 'Forgetting failed');
                }
              }}
            />
          )}
          {tools.some((t) => t.name === 'ax_recall') && <SemanticHint tools={tools} />}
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
      {bulkForgetting && (
        <ConfirmDialog
          title={`Forget ${countOf(bulkForgetting.length, 'memory', 'memories')}?`}
          message={`${confirmList(bulkForgetting.map((m) => `“${m.title}”`))}. ${bulkForgetting.length === 1 ? 'The memory is' : 'These memories are'} removed from this project for every agent. This cannot be undone from here; switching ${bulkForgetting.length === 1 ? 'it' : 'them'} off keeps ${bulkForgetting.length === 1 ? 'it' : 'them'} without agents seeing ${bulkForgetting.length === 1 ? 'it' : 'them'}.`}
          confirmLabel={`Forget ${countOf(bulkForgetting.length, 'memory', 'memories')}`}
          onCancel={() => setBulkForgetting(null)}
          onConfirm={() => void bulkForget(bulkForgetting)}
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

function MemoryRow({ m, index, count, selected, onSelect, canToggle, onToggle, onMove, reachable, picking, busy, session, sessionName, onSession }: {
  m: Memory;
  /** The row's place in the whole list, from 0. */
  index: number;
  /** Rows in the whole list. */
  count: number;
  /** The session the list is filtered on; empty for none. */
  session: string;
  sessionName: (session: string) => string;
  /** Show only the memories of this session. */
  onSession: (session: string) => void;
  /** Arrow Up or Down on a row: open the row before or after it. */
  onMove: (from: string, delta: number) => void;
  /** No row of the list is open, so the first row takes the Tab stop. */
  reachable: boolean;
  /** The list's selection, or null when rows cannot be ticked. */
  picking: SelectionControl | null;
  /** A bulk action runs. */
  busy: boolean;
  selected: string | null;
  onSelect: (id: string) => void;
  canToggle: boolean;
  onToggle: (m: Memory, enabled: boolean) => Promise<void>;
}) {
  const kind = kindInfo(m.kind);
  const summary = oneLine(m.summary);
  return (
    <li
      data-id={m.id}
      data-vindex={index}
      role="option"
      aria-setsize={count}
      aria-posinset={index + 1}
      aria-selected={m.id === selected}
      tabIndex={m.id === selected || (reachable && index === 0) ? 0 : -1}
      className={`policy-row memory-row${m.enabled ? '' : ' policy-row--off'}${picking?.selection.has(m.id) ? ' policy-row--picked' : ''}`}
      onClick={(e) => { if (!picking?.onRowClick(e, m.id)) onSelect(m.id); }}
      onMouseDown={picking?.onRowMouseDown}
      onKeyDown={(e) => {
        // Space ticks the row and Shift+Arrow stretches the selection, where rows can be ticked.
        if (picking?.onRowKey(e, m.id)) return;
        // A key on the tick box or the switch belongs to that control.
        if (e.target !== e.currentTarget) return;
        if (e.key === 'ArrowDown') { e.preventDefault(); onMove(m.id, 1); }
        else if (e.key === 'ArrowUp') { e.preventDefault(); onMove(m.id, -1); }
        else if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onSelect(m.id); }
      }}
    >
      {picking && <Checkbox state={picking.selection.has(m.id)} label={`Select ${m.title}`} disabled={busy} onChange={(shift) => picking.pick(m.id, shift)} />}
      <span className={`memory-kind memory-kind--${kind.tone}`} role="img" aria-label={kind.label} title={kind.label}><Icon name={kind.icon} /></span>
      <span className="policy-row-main">
        <span className="policy-row-title">{oneLine(m.title)}</span>
        <span className="policy-row-sub"><span className="memory-kind-label">{kind.label}</span>{summary && <> · {summary}</>}</span>
      </span>
      {m.sessionId && m.sessionId !== session && (
        <button
          type="button"
          className="icon-btn memory-session"
          aria-label={`Only the memories of the session ${sessionName(m.sessionId)}`}
          title={`From the session “${sessionName(m.sessionId)}”. Show only its memories.`}
          onClick={(e) => { e.stopPropagation(); onSession(m.sessionId as string); }}
        >
          <Icon name="comment-discussion" />
        </button>
      )}
      <span className="memory-age">{ago(m.updatedAt)}</span>
      {canToggle && <Switch checked={m.enabled} label={`${m.title} ${m.enabled ? 'on' : 'off'}`} onChange={(v) => void onToggle(m, v)} />}
    </li>
  );
}

function MemoryDetail({ id, canEdit, canToggle, showRaw, links, scoped, onSession, onEdit, onForget, onToggle, onClose }: {
  id: string;
  canEdit: boolean;
  canToggle: boolean;
  showRaw: boolean;
  links: SessionLinks;
  /** The session the list is filtered on; empty for none. */
  scoped: string;
  /** Show only the memories of this session. */
  onSession: (session: string) => void;
  onEdit: (m: Memory) => void;
  onForget: (m: Memory) => void;
  onToggle: (m: Memory, enabled: boolean) => void;
  onClose: () => void;
}) {
  const query = useQuery('ax_memory_manage', { action: 'get', id }, { maxAgeMs: 20_000 });
  const nav = useNavigation();
  const memory = memoryOf(query.result?.structuredContent);
  const tokens = memoryTokensFrom(query.result?.structuredContent);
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
  const commit = memory.body && isCommitMemory(memory.body) ? parseCommitMemory(memory.title, memory.body, memory.updatedAt ?? null) : null;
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
          {memory.files.length > 0 && !commit && <><dt>Files</dt><dd className="memory-files"><ChangedFileTree stateKey={`memory:${memory.id}`} view="vault-memory" labels={VAULT_FILE_LABELS} files={memory.files.map((path) => ({ path, memoryId: memory.id }))} onOpen={(f) => nav.go('code-files', f.path)} /></dd></>}
          {memory.updatedAt && <><dt>Updated</dt><dd className="hint">{new Date(memory.updatedAt).toLocaleString(UI_LOCALE)}</dd></>}
          {memory.sessionId && (
            <>
              <dt>Session</dt>
              <dd className="memory-session-links">
                <SessionLink id={memory.sessionId} className="chip" onOpen={links.canSession ? () => links.toSession(memory.sessionId as string) : null} />
                {memory.sessionId !== scoped && <button type="button" className="chip chip--button" onClick={() => onSession(memory.sessionId as string)}><Icon name="database" /> Its other memories</button>}
                {links.canLog && <button type="button" className="chip chip--button" onClick={() => links.toLog(memory.sessionId as string)}><Icon name="output" /> Its calls</button>}
              </dd>
            </>
          )}
        </dl>
        <div className="detail-actions">
          {canToggle && <button type="button" className="btn btn-secondary btn-sm" onClick={() => onToggle(memory, !memory.enabled)}><Icon name={memory.enabled ? 'circle-slash' : 'pass'} /> {memory.enabled ? 'Switch off' : 'Switch on'}</button>}
          {canEdit && <button type="button" className="btn btn-secondary btn-sm" onClick={() => onEdit(memory)}><Icon name="edit" /> Edit</button>}
          {canEdit && <button type="button" className="btn btn-subtle--remove btn-sm" onClick={() => onForget(memory)}><Icon name="trash" /> Forget</button>}
        </div>
      </div>
      <div className="detail-body">{commit ? <MemoryCommit stored={commit} />
        : memory.body && memory.kind === 'turn' ? <TurnMemoryView body={memory.body} renderChat={(chat, turn) => <span className="tb-chip tb-chip--link"><SessionLink id={chat} max={40} />{turn !== null && <span className="hint">turn {turn}</span>}</span>} />
          : memory.body ? <Markdown text={memory.body} /> : <p className="hint">No text.</p>}</div>
      {tokens && (
        <div className="memory-tokens">
          <ContextBreakdown
            breakdown={tokens}
            title="Context per recall"
            icon="layers"
            count="this memory"
            totalHint="tokens it puts into an agent's context each time it is recalled"
          />
        </div>
      )}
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
    <Dialog variant="drawer" title={memory ? 'Edit memory' : 'Add memory'} subtitle="Everything an agent recalls in this project." onClose={onClose}
      footer={<FormFooter problem={error} problemRole="alert" busy={busy} disabled={!draft} onCancel={onClose} form="memory-editor" saveLabel={memory ? 'Save' : 'Remember'} />}>
      {!draft ? <Skeleton lines={6} /> : (
        <form id="memory-editor" className="edit-form drawer-editor" onSubmit={(e) => void save(e)} noValidate>
          <FormGrid>
            <FormField id="mem-title" label="Title" help="One sentence that says what was decided, fixed or agreed." wide>
              <input id="mem-title" className="settings-input" value={draft.title} aria-describedby="mem-title-help" onChange={(e) => setDraft({ ...draft, title: e.target.value })} autoFocus placeholder="We use SQLite for the local index" />
            </FormField>
            <FormGroup label="Kind" help="A decision, a fix and a convention are recalled before a note.">
              <Segmented label="Kind" value={draft.kind} options={['decision', 'fix', 'convention', 'note']} onChange={(kind) => setDraft({ ...draft, kind })} />
            </FormGroup>
            <FormField id="mem-tags" label="Tags" help="Agents and people find the memory by these.">
              <TagInput id="mem-tags" itemName="tag" placeholder="database, storage" aria-describedby="mem-tags-help" values={tagsFromText(draft.tags)} onChange={(values) => setDraft({ ...draft, tags: tagsToText(values) })} />
            </FormField>
          </FormGrid>
          <div className="drawer-pane form-fill">
            <label htmlFor="mem-body" className="form-label">Text</label>
            <textarea id="mem-body" className="drawer-textarea" value={draft.body} aria-describedby="mem-body-help" onChange={(e) => setDraft({ ...draft, body: e.target.value })} />
            <p className="form-help" id="mem-body-help">Markdown: what, why, and what to do.</p>
          </div>
        </form>
      )}
    </Dialog>
  );
}

// ====================================================================
// Sessions
// ====================================================================

const SESSIONS_ARGS = SESSIONS_LIST_ARGS;
/** How many of a session's calls its detail shows; the Call log has the rest. */
const SESSION_CALLS = 50;
/** The height of one session's row, before it is measured. */
const SESSION_ROW_PX = 58;

export function AgentSessionsPage({ tools, pages }: { tools: readonly Tool[]; pages: readonly PageId[] }) {
  if (!tools.some((t) => t.name === 'ax_sessions')) return <SessionsPage tools={tools} />;
  return <AgentSessions pages={pages} canLogs={tools.some((t) => t.name === 'ax_logs')} />;
}

function AgentSessions({ pages, canLogs }: { pages: readonly PageId[]; canLogs: boolean }) {
  const nav = useNavigation();
  const links = useSessionLinks(pages, { titles: false });
  const [text, setText] = usePersistentState('sessions:text', '');
  const [status, setStatus] = usePersistentState<'' | SessionStatus>('sessions:status', '');
  const words = useDebounced(text.trim(), 300);
  // The server filters and counts: the list is one virtual list over every session that matches.
  const args = useMemo(() => ({ ...SESSIONS_ARGS, ...(words ? { text: words } : {}), ...(status ? { status } : {}) }), [words, status]);
  const list = useQuery('ax_sessions', args, { maxAgeMs: 15_000, refreshMs: 30_000 });
  const { total, activeToday, sessions: newest } = useMemo(() => sessionListFrom(list.result?.structuredContent), [list.result]);
  const connection = useActiveConnection();
  const listKey = JSON.stringify(args);
  const seed = useMemo(() => (list.result && !list.result.isError ? { key: listKey, rows: newest, total } : null), [list.result, newest, total, listKey]);
  const source = useRangeSource<SessionSummary>({
    key: listKey,
    pageSize: SESSIONS_ARGS.limit,
    seed,
    enabled: list.result !== null && !list.result.isError,
    load: async (offset, limit) => {
      const result = await callTool(connection.id, 'ax_sessions', { ...args, limit, offset });
      if (result.isError) throw new Error(result.text || 'The environment refused the call');
      const page = sessionListFrom(result.structuredContent);
      return { rows: page.sessions, total: page.total };
    },
  });
  const count = source.total ?? 0;
  const win = useVirtualWindow({ count, estimate: SESSION_ROW_PX, measure: 'rows', onRange: source.request, resetKey: listKey });
  const sessions = newest;
  const attention = sessions.filter((s) => s.warnings.length > 0).length;
  // Arriving with nothing open shows the first session.
  useFirstRow(useMemo(() => newest.map((s) => s.id), [newest]), list.result !== null && !list.loading && !list.refreshing, nav.item);
  const today = activeToday ?? sessions.filter((s) => (lastSeen(s) ?? 0) > Date.now() - 86_400_000).length;

  return (
    <PageShell className="page--wide page--fill">
      <PageHero eyebrow="Persistent Memory" title="Sessions" subtitle="What every agent working on this project is doing: its objective, decisions, open questions and the memories it left behind." />
      <div className="stat-strip">
        <span className="stat"><span className="stat-value num">{list.result ? total : '–'}</span><span className="stat-label">{words || status ? 'sessions match' : 'sessions'}</span></span>
        <span className="stat"><span className="stat-value num">{list.result ? today : '–'}</span><span className="stat-label">active today</span></span>
        {attention > 0 && <span className="stat"><span className="stat-value num">{attention}</span><span className="stat-label">need attention</span></span>}
        {list.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>
      <div className="master-detail">
        <PageCard className="master">
          <div className="filter-stack">
            <div className="search-field">
              <Icon name="search" />
              <input type="search" className="search-input" placeholder="Filter by title, objective, agent or source" aria-label="Filter sessions" value={text} onChange={(e) => setText(e.target.value)} />
            </div>
            <select className="settings-input select-compact" aria-label="Session status" value={status} onChange={(e) => setStatus(e.target.value as '' | SessionStatus)}>
              <option value="">All statuses</option>
              <option value="active">Active</option>
              <option value="completed">Completed</option>
              <option value="interrupted">Interrupted</option>
              <option value="abandoned">Abandoned</option>
            </select>
          </div>
          {list.loading ? <Skeleton lines={7} /> : list.result?.isError || (list.error && !list.result) ? (
            <PageEmpty title="Could not load the sessions"><span>{list.result?.text || list.error}</span></PageEmpty>
          ) : count === 0 ? (
            <PageEmpty title={text || status ? 'No session matches.' : 'No agent sessions yet.'}><span className="hint">A session appears as soon as it starts: ax session start, ax turn begin or an agent's first ax call.</span></PageEmpty>
          ) : (
            <>
            <ul ref={win.scrollerRef as (el: HTMLUListElement | null) => void} className="policy-list vlist" role="listbox" aria-label="Sessions" {...virtualAttrs(source, win)}>
              <li ref={win.topRef} className="vlist-spacer" role="presentation" style={{ height: win.before }} />
              {/* virtual-list: only the rows in view of every session that matches */}
              {rangeOf(win.start, win.end).map((index) => {
                const s = source.row(index);
                if (!s) return <li key={`p${index}`} data-vindex={index} className="policy-row policy-row--placeholder" role="presentation" aria-busy="true" style={{ height: win.rowPx, boxSizing: 'border-box' }}><PlaceholderBar width={placeholderWidth(index)} /><PlaceholderBar width={placeholderWidth(index + 5) - 20} /></li>;
                return <SessionRow key={s.id} session={s} index={index} count={count} selected={nav.item === s.id} onSelect={() => nav.setItem(s.id)} />;
              })}
              <li className="vlist-spacer" role="presentation" style={{ height: win.after }} />
            </ul>
            <RangeError source={source} what="sessions" />
            </>
          )}
        </PageCard>
        <div className="detail">
          {nav.item ? <SessionDetailCard key={nav.item} id={nav.item} links={links} canLogs={canLogs} onClose={() => nav.setItem(null)} /> : (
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

function SessionRow({ session, index, count, selected, onSelect }: { session: SessionSummary; index: number; count: number; selected: boolean; onSelect: () => void }) {
  const seen = lastSeen(session);
  const live = seen !== null && seen > Date.now() - 15 * 60_000;
  return (
    <li
      role="option"
      data-vindex={index}
      aria-setsize={count}
      aria-posinset={index + 1}
      aria-selected={selected}
      tabIndex={selected || (index === 0) ? 0 : -1}
      className="policy-row session-row"
      onClick={onSelect}
      onKeyDown={(e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); onSelect(); } }}
    >
      <span className={`session-dot${live ? ' session-dot--live' : ''}`} title={live ? 'active in the last 15 minutes' : undefined} />
      <span className="policy-row-main">
        <span className="policy-row-title">{session.objective || session.title || <span className="hint">{sessionTitle(session)}</span>}</span>
        <span className="policy-row-sub">{[session.agent, session.source, session.model, ago(seen)].filter(Boolean).join(' · ') || session.id}</span>
      </span>
      <span className="policy-row-badges">
        {session.status && session.status !== 'active' && <Badge icon={STATUS_ICON[session.status]} label={session.status} tone={statusTone(session.status)} />}
        {session.warnings.length > 0 && <span title={session.warnings.join('\n')}><Badge icon="warning" label={`${session.warnings.length}`} tone="warn" /></span>}
        {session.counts.decisions > 0 && <Badge icon="milestone" label={`${session.counts.decisions}`} />}
        {session.counts.openQuestions > 0 && <Badge icon="question" label={`${session.counts.openQuestions}`} tone="warn" />}
        {(session.turns ?? 0) > 0 && <Badge icon="comment-discussion" label={`${session.turns}`} />}
        {session.memories > 0 && <Badge icon="database" label={`${session.memories}`} tone="ok" />}
        {session.contextTokens !== null && <span title={CONTEXT_TITLE}><Badge icon="symbol-misc" label={tokenLabel(session.contextTokens)} /></span>}
      </span>
    </li>
  );
}

function Section({ title, icon, items, mono }: { title: string; icon: string; items: string[]; mono?: boolean }) {
  if (items.length === 0) return null;
  return (
    <section className="session-section">
      <h3 className="session-section-title"><Icon name={icon} /> {title} <span className="hint">{items.length}</span></h3>
      <VirtualItems items={items} what="items">{(shown) => (<ul className={`session-items${mono ? ' mono' : ''}`}>
        {shown.map((item, i) => <li key={`${i}:${item}`}>{mono ? item : <ProseRefs text={item} />}</li>)}
      </ul>)}</VirtualItems>
    </section>
  );
}

const CONTEXT_TITLE = 'Tokens ax put into the context';

const STATUS_ICON: Record<SessionStatus, string> = { active: 'pulse', completed: 'check', interrupted: 'debug-pause', abandoned: 'circle-slash' };

/** What ax put into the session's context: a total, one stacked bar and a row per part. */
function ContextSection({ context }: { context: SessionContext }) {
  return (
    <ContextBreakdown
      breakdown={contextBreakdown(context)}
      title="Context from ax"
      count={`${context.calls} ${context.calls === 1 ? 'call' : 'calls'}`}
      totalHint="tokens put into the agent's context"
      note={context.shortenedCalls > 0 ? `${context.shortenedCalls === 1 ? '1 reply was shortened' : `${context.shortenedCalls} replies were shortened`}; the full size is counted.` : undefined}
    />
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
    ? date.toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit' })
    : date.toLocaleString(UI_LOCALE, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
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
            <li key={turn.id} className={`turn${turn.status === 'active' ? ' turn--active' : ''}${turn.status === 'failed' ? ' turn--failed' : ''}`}>
              <span className="turn-rail" aria-hidden="true"><span className="turn-node" /></span>
              <div className="turn-content">
                <button type="button" className="turn-head" aria-expanded={expanded} onClick={() => setOpen(expanded ? null : turn.id)}>
                  <span className="turn-meta">
                    <span className="num">{turnTime(turn.startedAt)}</span>
                    {duration && <span className="num">{duration}</span>}
                    {turn.contextTokens !== null && <span title={CONTEXT_TITLE}><Badge icon="symbol-misc" label={tokenLabel(turn.contextTokens)} /></span>}
                    {turn.status === 'active' && <Badge icon="pulse" label="active" tone="ok" />}
                    {turn.status === 'failed' && <Badge icon="error" label="failed" tone="danger" />}
                    <Icon name={expanded ? 'chevron-up' : 'chevron-down'} className="turn-caret" />
                  </span>
                  <span className={`turn-title${turn.summary && turn.summary !== `${turn.envelope} message` ? '' : ' hint'}`}>
                    {turn.envelope && <EnvelopeChip kind={turn.envelope} />}
                    {/* A row that kept only the envelope's tag says so with the chip alone. */}
                    {(turn.summary && turn.summary !== `${turn.envelope} message` ? turn.summary : '') || `Turn ${turn.number ?? ''} · ${turn.calls} ${turn.calls === 1 ? 'call' : 'calls'}`.trim()}
                  </span>
                </button>
                {!expanded && (turn.tools.length > 0 || turn.memories.length > 0) && (
                  <ul className="chip-list turn-chips">
                    {/* fixed-list: a preview of a closed turn; opening it shows every tool */}
                    {turn.tools.slice(0, TURN_CHIPS).map((t) => (
                      <li key={t.tool}><span className="chip mono" title={t.tool}>{toolLabel(t.tool)}{t.count > 1 && <span className="turn-count num">×{t.count}</span>}</span></li>
                    ))}
                    {extra > 0 && <li><span className="chip hint">+{extra} more</span></li>}
                    {turn.memories.length > 0 && <li><Badge icon="database" label={`${turn.memories.length} ${turn.memories.length === 1 ? 'memory' : 'memories'}`} tone="ok" /></li>}
                  </ul>
                )}
                {expanded && (
                  <div className="turn-detail">
                    {turn.raw && <details className="tb-raw" data-testid="turn-raw"><summary>Raw</summary><Code text={turn.raw} language="xml" /></details>}
                    <dl className="turn-facts">
                      <dt>Started</dt><dd className="num">{turn.startedAt ? new Date(turn.startedAt).toLocaleString(UI_LOCALE) : '–'}</dd>
                      <dt>Ended</dt><dd className="num">{turn.endedAt ? new Date(turn.endedAt).toLocaleString(UI_LOCALE) : turn.status === 'active' ? 'still running' : '–'}</dd>
                      <dt>Calls</dt><dd className="num">{turn.calls}</dd>
                    </dl>
                    {turn.tools.length > 0 && (
                      <VirtualItems items={turn.tools} what="tools">{(shown) => (<ul className="calm-list turn-tools">
                        {shown.map((t) => (
                          <li key={t.tool}><span className="mono">{t.tool}</span><span className="num hint">{t.count}</span></li>
                        ))}
                      </ul>)}</VirtualItems>
                    )}
                    {turn.memories.length > 0 && (
                      <VirtualItems items={turn.memories} what="memories">{(shown) => (<ul className="chip-list">
                        {shown.map((m) => (
                          <li key={m.id}><button type="button" className="chip chip--button" onClick={() => onMemory(m.id)}><Icon name={kindIcon(m.kind)} /> {m.title}</button></li>
                        ))}
                      </ul>)}</VirtualItems>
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

/** "14:03:27" today, date and time otherwise. */
function callTime(at: number): string {
  const date = new Date(at);
  return new Date().toDateString() === date.toDateString()
    ? date.toLocaleTimeString(UI_LOCALE, { hour: '2-digit', minute: '2-digit', second: '2-digit' })
    : date.toLocaleString(UI_LOCALE, { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' });
}

function SessionDetailCard({ id, links, canLogs, onClose }: { id: string; links: SessionLinks; canLogs: boolean; onClose: () => void }) {
  const showRaw = useModeAllows('hardcore');
  const query = useQuery('ax_sessions', { action: 'get', id }, { maxAgeMs: 15_000 });
  // The session's own rows of the call log: the same rows the Call log shows, newest first.
  const log = useQuery('ax_logs', canLogs ? { limit: SESSION_CALLS, fromSession: id } : null, { maxAgeMs: 15_000 });
  const logPage = useMemo(() => logPageFrom(log.result?.structuredContent), [log.result]);
  const logged = useMemo(() => callsOfSession(logPage?.entries ?? [], id), [logPage, id]);
  const detail = sessionDetailFrom(query.result?.structuredContent);
  if (query.loading) return <PageCard className="detail-card"><Skeleton lines={8} /></PageCard>;
  if (!detail) {
    return (
      <PageCard className="detail-card">
        <PageEmpty title="This session is not there (any more).">
          <span className="hint">{query.result?.text}</span>
          {(links.canVault || (links.canLog && logged.length > 0)) && (
            <div className="detail-actions">
              {links.canVault && <button type="button" className="btn btn-secondary btn-sm" onClick={() => links.toVault(id)}><Icon name="database" /> Its memories</button>}
              {links.canLog && logged.length > 0 && <button type="button" className="btn btn-secondary btn-sm" onClick={() => links.toLog(id)}><Icon name="output" /> Its calls</button>}
            </div>
          )}
        </PageEmpty>
      </PageCard>
    );
  }
  const { session, memories, calls, turns, context } = detail;
  const empty = !session.objective && session.decisions.length + session.openQuestions.length + session.facts.length + session.files.length + session.symbols.length === 0;
  return (
    <PageCard className="detail-card">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title">{session.objective || session.title || 'No objective set'}</h2>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        <div className="detail-badges">
          {session.status && <Badge icon={STATUS_ICON[session.status]} label={session.status} tone={statusTone(session.status)} />}
          {session.source && <Badge icon="terminal" label={session.source} />}
          {session.agent && <Badge icon="hubot" label={session.agent} />}
          {session.model && <Badge icon="sparkle" label={session.model} />}
          {session.updatedAt && <Badge icon="history" label={ago(session.updatedAt)} />}
          <span className="chip mono">{session.id}</span>
        </div>
        {(session.createdAt || session.completedAt || session.parentSessionId || session.specIds.length + session.planIds.length > 0) && (
          <dl className="turn-facts">
            {session.createdAt && <><dt>Started</dt><dd className="num">{new Date(session.createdAt).toLocaleString(UI_LOCALE)}</dd></>}
            {session.completedAt && <><dt>Completed</dt><dd className="num">{new Date(session.completedAt).toLocaleString(UI_LOCALE)}</dd></>}
            {session.parentSessionId && <><dt>Parent</dt><dd><SessionLink id={session.parentSessionId} className="chip" onOpen={() => links.toSession(session.parentSessionId)} /></dd></>}
            {session.specIds.length > 0 && <><dt>Spec</dt><dd className="mono">{session.specIds.join(', ')}</dd></>}
            {session.planIds.length > 0 && <><dt>Plan</dt><dd className="mono">{session.planIds.join(', ')}</dd></>}
          </dl>
        )}
        {session.warnings.length > 0 && (
          <ul className="calm-list session-warnings" role="status">
            {/* fixed-list: the warnings of one session */}
            {session.warnings.map((w) => <li key={w}><Badge icon="warning" label="check" tone="warn" /> {w}</li>)}
          </ul>
        )}
        {((links.canLog && logged.length > 0) || (links.canVault && memories.length > 0)) && (
          <div className="detail-actions">
            {links.canLog && logged.length > 0 && <button type="button" className="btn btn-secondary btn-sm" onClick={() => links.toLog(id)}><Icon name="output" /> Call log</button>}
            {links.canVault && memories.length > 0 && <button type="button" className="btn btn-secondary btn-sm" onClick={() => links.toVault(id)}><Icon name="database" /> Memories in the Vault</button>}
          </div>
        )}
      </div>
      <div className="detail-body session-body">
        {context && <ContextSection context={context} />}
        {empty && <p className="hint">{turns.length > 0 ? 'The agent kept no working notes; its turns are below.' : 'The agent kept no working context in this session.'}</p>}
        <Section title="Decisions" icon="milestone" items={session.decisions} />
        <Section title="Open questions" icon="question" items={session.openQuestions} />
        <Section title="Facts" icon="info" items={session.facts} />
        <Section title="Files" icon="file" items={session.files} mono />
        <Section title="Symbols" icon="symbol-method" items={session.symbols} mono />
        <TurnsSection turns={turns} onMemory={(memoryId) => links.toMemory(memoryId)} />
        {memories.length > 0 && (
          <section className="session-section">
            <h3 className="session-section-title">
              <Icon name="database" /> Memories left behind <span className="hint">{memories.length}</span>
              {links.canVault && <button type="button" className="btn btn-subtle btn-sm session-section-link" onClick={() => links.toVault(id)}>Show in the Vault <Icon name="arrow-right" /></button>}
            </h3>
            <VirtualItems items={memories} what="memories">{(shown) => (<ul className="chip-list">
              {shown.map((m) => <li key={m.id}><button type="button" className="chip chip--button" onClick={() => links.toMemory(m.id)}><Icon name={kindIcon(m.kind)} /> {m.title}</button></li>)}
            </ul>)}</VirtualItems>
          </section>
        )}
        {logged.length > 0 ? (
          <section className="session-section" data-testid="session-call-log">
            <h3 className="session-section-title">
              <Icon name="output" /> Call log <span className="hint">{logged.length === SESSION_CALLS && logPage?.nextBefore != null ? `latest ${logged.length}` : logged.length}</span>
              {links.canLog && <button type="button" className="btn btn-subtle btn-sm session-section-link" onClick={() => links.toLog(id)}>Open in the Call log <Icon name="arrow-right" /></button>}
            </h3>
            <VirtualItems items={logged} what="calls">{(shown) => (<table className="session-calls">
              <thead>
                <tr>
                  <th scope="col"><span className="sr-only">Result</span></th>
                  <th scope="col">Time</th>
                  <th scope="col">Tool</th>
                  <th scope="col" className="num">Duration</th>
                  <th scope="col" className="num">Tokens</th>
                  <th scope="col" className="num">Saved</th>
                </tr>
              </thead>
              <tbody>
                {shown.map((c) => {
                  const saved = savedBy(c);
                  return (
                    <tr key={c.id} className={c.ok ? '' : 'is-failed'}>
                      <td><span className="log-dot" data-ok={c.ok} aria-label={c.ok ? 'ok' : 'failed'} /></td>
                      <td className="mono hint" title={new Date(c.at).toLocaleString(UI_LOCALE)}>{callTime(c.at)}</td>
                      <td className="mono">{c.tool}</td>
                      <td className="num">{duration(c.durationMs)}</td>
                      <td className="num">{compact(c.responseTokens)}</td>
                      <td className="num ok-text">{saved > 0 ? compact(saved) : <span className="hint">–</span>}</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>)}</VirtualItems>
          </section>
        ) : calls.length > 0 && (
          <section className="session-section">
            <h3 className="session-section-title"><Icon name="pulse" /> Recent calls <span className="hint">{calls.length}</span></h3>
            <VirtualItems items={calls} what="calls">{(shown) => (<ul className="calm-list log-list">
              {shown.map((c, i) => (
                <li key={`${i}:${c.tool}`} className="log-row">
                  <span className="log-dot" data-ok={c.ok} aria-hidden="true" />
                  <span className="log-main"><span className="log-tool mono">{c.tool}</span><span className="log-sub">{[ago(c.at), c.durationMs === null ? '' : `${c.durationMs} ms`].filter(Boolean).join(' · ')}</span></span>
                </li>
              ))}
            </ul>)}</VirtualItems>
          </section>
        )}
      </div>
      {showRaw && <details className="admin-json detail-raw"><summary>Raw data</summary><JsonTree value={query.result?.structuredContent} /></details>}
    </PageCard>
  );
}
