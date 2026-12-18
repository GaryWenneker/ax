import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import type { Tool } from '../api';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { bulkMessage, confirmList, countOf, needing, runBulk, type BulkOutcome } from '../bulkModel';
import { copyName, linkOf, policyMenu } from '../contextMenuModel';
import Badge from '../components/Badge';
import BulkBar, { type BulkAction } from '../components/BulkBar';
import ConfirmDialog from '../components/ConfirmDialog';
import JsonTree from '../components/JsonTree';
import LinkDialog from '../components/LinkDialog';
import Markdown, { type MarkdownLinks } from '../components/Markdown';
import { inTurn, relateItems, resolveLink } from '../linkModel';
import { hashFor } from '../pages';
import { agentLine, howLine, policyUseFrom, useSummary, type PolicyUse } from '../policyStatsModel';
import {
  DEFAULT_SORT, NO_FILTER, countItems, isPending, isRejected, draftFrom, draftProblem, filterFrom, filterItems, groupLabel, groupOptions, groupsFrom, itemArgument, itemFrom,
  rulesFrom, scopeName, scopeReach, scopesOf, sectionsOf, skillsFrom, wideScopesFrom, withGroups,
  type Draft, type GroupBy, type Level, type PolicyFilter, type PolicyItem, type PolicyKind, type PolicySort, type SortKey, readOnlyReason
} from '../policyModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery, useStore, useToast } from '../store/hooks';
import { triState } from '../selectionModel';
import { useFirstRow } from '../useFirstRow';
import { useSelection } from '../useSelection';
import { useContextMenu } from '../ui/ContextMenu';
import { Checkbox, Segmented, Switch } from '../ui/Controls';
import { FormField, FormFooter, FormGrid, FormGroup, OptionRows, TagInput, ToggleRow, tagsFromText, tagsToText } from '../ui/Form';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { VirtualItems } from '../ui/VirtualList';
import TreeListToggle from '../components/TreeListToggle';
import SharedPolicy from '../components/SharedPolicy';

const LIST_ARGS = {};
const USE_ARGS = { quality: { items: true } };
const DESCRIBE = { action: 'describe' };
/** A link is written into the text of a project item; an item of another scope is not linked from here. */
const LINK_PROJECT_ONLY = 'A link can be made from a project rule or skill only.';
const LEVELS: readonly (Level | 'all')[] = ['all', 'CRITICAL', 'WARNING', 'INFO'];
const LEVEL_TONE: Record<Level, 'danger' | 'warn' | 'info'> = { CRITICAL: 'danger', WARNING: 'warn', INFO: 'info' };
const GROUP_BY_LABEL: Record<GroupBy, string> = { none: 'No grouping', group: 'Group', level: 'Level', scope: 'Scope' };
const SORT_LABEL: Record<SortKey, string> = { name: 'Name', level: 'Level', priority: 'Priority', scope: 'Scope' };

const TEXT: Record<PolicyKind, { title: string; one: string; about: string; listTool: string; empty: string }> = {
  rule: {
    title: 'Rules',
    one: 'rule',
    about: 'What every agent must follow in this project. Preflight hands the matching rules to the agent on every turn.',
    listTool: 'ax_rules',
    empty: 'No rules match these filters.',
  },
  skill: {
    title: 'Skills',
    one: 'skill',
    about: 'Named workflows an agent can load: how this team does releases, reviews, debugging and more.',
    listTool: 'ax_skill',
    empty: 'No skills match these filters.',
  },
};

function LevelBadge({ level }: { level: Level | null }) {
  if (!level) return null;
  return <Badge icon={level === 'CRITICAL' ? 'flame' : level === 'WARNING' ? 'warning' : 'info'} label={level.toLowerCase()} tone={LEVEL_TONE[level]} />;
}

/** Rules or skills of the project: list, detail, and (with the admin grant) changes. */
export function PolicyPage({ kind, tools }: { kind: PolicyKind; tools: readonly Tool[] }) {
  const t = TEXT[kind];
  const nav = useNavigation();
  const store = useStore();
  const toast = useToast();
  const connection = useActiveConnection();
  const canManage = tools.some((tool) => tool.name === 'ax_policy_manage');
  const proMode = useModeAllows('pro');
  const canEdit = proMode && canManage;
  // Why editing is not offered, so the controls never just go missing.
  const isAdmin = tools.some((tool) => tool.name === 'ax_logs' || tool.name === 'ax_sync');
  const editBlocked = !canManage
    ? isAdmin
      ? 'This server runs an older Ax that cannot change rules and skills yet. Restart it on the newest version (the bar at the top does that for a server on this computer).'
      : 'Changing rules and skills needs a key with the admin grant. This connection can read them.'
    : !proMode
      ? 'Novice mode shows rules and skills read-only, with on and off. Switch to Pro to edit, add and delete.'
      : null;
  const showRaw = useModeAllows('hardcore');
  // Whoever may change global policy may also change the rules and skills of the
  // other scopes here; the server says which (an older one says none).
  const hasGlobal = canManage && tools.some((tool) => tool.name === 'ax_global_policy');
  const capability = useQuery('ax_global_policy', hasGlobal ? DESCRIBE : null, { maxAgeMs: 60_000 });
  const wide = useMemo(() => (capability.result?.isError ? [] : wideScopesFrom(capability.result?.structuredContent)), [capability.result]);
  const lockOf = (item: PolicyItem) => readOnlyReason(item, wide);
  const context = useContextMenu();

  const list = useQuery(t.listTool, LIST_ARGS, { maxAgeMs: 20_000 });
  // How often preflight sent each item and turns used it (30 days); needs ax_logs.
  const hasLogs = tools.some((tool) => tool.name === 'ax_logs');
  const usage = useQuery('ax_logs', hasLogs ? USE_ARGS : null, { maxAgeMs: 60_000 });
  const use = useMemo(() => (usage.result?.isError ? null : policyUseFrom(usage.result?.structuredContent)), [usage.result]);
  // Groups come from the catalog the server sends with the list, resolved as the Command Center does.
  const catalog = useMemo(() => groupsFrom(list.result?.structuredContent), [list.result]);
  const items = useMemo(
    () => withGroups(kind === 'rule' ? rulesFrom(list.result?.structuredContent) : skillsFrom(list.result?.structuredContent), catalog),
    [kind, list.result, catalog],
  );
  const listFailed = list.result?.isError === true;

  // A text can name a rule or a skill, so links need both lists.
  const otherTool = kind === 'rule' ? 'ax_skill' : 'ax_rules';
  const hasOther = tools.some((tool) => tool.name === otherTool);
  const other = useQuery(otherTool, hasOther ? LIST_ARGS : null, { maxAgeMs: 20_000 });
  // Linking writes a name that must be unambiguous across both lists, so it waits for both.
  const otherFailed = hasOther && (other.result?.isError === true || (other.result === null && other.error !== null));
  const linkBlocked = listFailed || otherFailed
    ? `The list of ${listFailed ? t.title.toLowerCase() : kind === 'rule' ? 'skills' : 'rules'} could not be loaded, so a link cannot be made. Reload the page to try again.`
    : list.result === null || (hasOther && other.result === null)
      ? 'Waiting for the list of rules and skills'
      : null;
  const targets = useMemo(
    () => [...items, ...(kind === 'rule' ? skillsFrom(other.result?.structuredContent) : rulesFrom(other.result?.structuredContent))],
    [kind, items, other.result],
  );
  const links = useMemo<MarkdownLinks>(() => ({
    hrefFor: (target) => {
      const found = resolveLink(target, targets);
      return found ? hashFor(found.kind === 'rule' ? 'shared-rules' : 'shared-skills', found.id) : null;
    },
  }), [targets]);
  const previewLinks = useMemo<MarkdownLinks>(() => ({ ...links, newTab: true }), [links]);

  const [storedFilter, setFilter] = usePersistentState<PolicyFilter>(`${kind}:filter`, NO_FILTER);
  const filter = filterFrom(storedFilter);
  const [sort, setSort] = usePersistentState<PolicySort>(`${kind}:sort`, DEFAULT_SORT);
  const [storedGroupBy, setGroupBy] = usePersistentState<GroupBy>(`${kind}:groupBy`, 'group');
  const groupByOptions: readonly GroupBy[] = kind === 'rule' ? ['group', 'level', 'scope', 'none'] : ['group', 'scope', 'none'];
  const groupBy = groupByOptions.includes(storedGroupBy) ? storedGroupBy : 'group';
  // The Tree | List switch: List is "No grouping", Tree brings back the grouping last used.
  const [lastGroupBy, setLastGroupBy] = usePersistentState<GroupBy>(`${kind}:lastGroupBy`, 'group');
  const chooseGroupBy = (next: GroupBy) => { if (next !== 'none') setLastGroupBy(next); setGroupBy(next); };
  const sortOptions: readonly SortKey[] = kind === 'rule' ? ['name', 'level', 'priority', 'scope'] : ['name', 'priority', 'scope'];
  const [collapsed, setCollapsed] = usePersistentState<string[]>(`${kind}:collapsed`, []);
  // Items switched here stay listed until the state filter changes, so a row never vanishes under the hand.
  const [kept, setKept] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => { setKept(new Set()); }, [kind, filter.state, filter.review]);

  const filtered = useMemo(() => filterItems(items, filter, kept), [items, filter, kept]);
  const sections = useMemo(() => sectionsOf(filtered, groupBy, sort, catalog), [filtered, groupBy, sort, catalog]);
  const sectionKey = (id: string) => `${groupBy}:${id}`;
  const isCollapsed = (id: string) => groupBy !== 'none' && collapsed.includes(sectionKey(id));
  const toggleSection = (id: string) => {
    const key = sectionKey(id);
    setCollapsed((old) => (old.includes(key) ? old.filter((k) => k !== key) : [...old, key]));
  };
  // What the arrow keys walk through: the rows on screen, in screen order.
  const shown = sections.flatMap((section) => (isCollapsed(section.id) ? [] : section.items));
  const scopes = useMemo(() => scopesOf(items), [items]);
  const groups = useMemo(() => groupOptions(items, catalog), [items, catalog]);
  const counts = useMemo(() => countItems(items), [items]);

  const selectedId = nav.item;
  const selected = items.find((item) => item.id === selectedId) ?? null;
  // Arriving with nothing open shows the first row on screen.
  useFirstRow(shown.map((item) => item.id), list.result !== null && !list.loading && !list.refreshing, selectedId);
  const [editing, setEditing] = useState<{ item: PolicyItem | null; copyOf?: PolicyItem } | null>(null);
  const [removing, setRemoving] = useState<PolicyItem | null>(null);
  const [linking, setLinking] = useState<PolicyItem | null>(null);

  // Ticked rows for a bulk action: only rows on screen, never a read-only one.
  const rows = shown.map((item) => ({ id: item.id, selectable: lockOf(item) === null }));
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const focusRow = (id: string) => listRef.current?.querySelector<HTMLElement>(`[data-id="${CSS.escape(id)}"]`)?.focus();
  const picking = useSelection(canManage ? rows : [], progress !== null, selectedId, focusRow);
  const picked = shown.filter((item) => picking.selection.has(item.id));
  const [bulkRemoving, setBulkRemoving] = useState<PolicyItem[] | null>(null);

  // Arrow keys move through the list; the address follows the selection.
  const listRef = useRef<HTMLUListElement>(null);
  // `from` is the row the key was pressed on; the filter box moves from the open row.
  const move = (delta: number, from: string | null = selectedId) => {
    if (shown.length === 0) return;
    const at = shown.findIndex((item) => item.id === from);
    const next = shown[Math.max(0, Math.min(shown.length - 1, at + delta))];
    if (next) {
      nav.setItem(next.id);
      listRef.current?.querySelector<HTMLElement>(`[data-id="${CSS.escape(next.id)}"]`)?.focus();
    }
  };

  const manage = useCallback(async (args: Record<string, unknown>) => {
    const result = await callTool(connection.id, 'ax_policy_manage', args);
    if (result.isError) throw new Error(result.text || 'The environment refused the change');
    return result;
  }, [connection.id]);

  const toggle = async (item: PolicyItem, enabled: boolean) => {
    setKept((old) => new Set(old).add(item.id));
    const listKey = kind === 'rule' ? 'rules' : 'skills';
    const rollback = store.optimistic(t.listTool, LIST_ARGS, (result) => {
      const body = (result.structuredContent ?? {}) as Record<string, unknown>;
      const rows = Array.isArray(body[listKey]) ? (body[listKey] as Record<string, unknown>[]) : [];
      const idKey = kind === 'rule' ? 'id' : 'name';
      return { ...result, structuredContent: { ...body, [listKey]: rows.map((row) => (row[idKey] === item.id ? { ...row, enabled } : row)) } };
    });
    try {
      await manage({ action: 'set_enabled', kind, id: item.id, enabled });
      toast('ok', `${item.id} is ${enabled ? 'on' : 'off'}${item.scope === 'project' ? '' : ` for ${scopeReach(item.scope).split(',')[0]}`}. Agents see it on their next turn.`);
      store.invalidate(['ax_rules', 'ax_skill']);
    } catch (e) {
      rollback();
      toast('err', e instanceof Error ? e.message : 'The change was refused');
    }
  };

  // Approve or reject an item that waits for approval: a received one in the
  // review queue, or one whose own status says pending (F-007).
  const review = async (item: PolicyItem, decision: 'approve' | 'reject') => {
    setKept((old) => new Set(old).add(item.id));
    try {
      await manage({ action: decision, kind, id: item.id });
      toast('ok', decision === 'approve'
        ? `${item.id} is approved. Agents get it on their next turn.`
        : `${item.id} is rejected. It is kept, and agents do not get it.`);
      store.invalidate(['ax_rules', 'ax_skill']);
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The decision was refused');
    }
  };

  const remove = async (item: PolicyItem) => {
    setRemoving(null);
    try {
      await manage({ action: 'delete', kind, id: item.id });
      toast('ok', `${item.id} is deleted.`);
      if (selectedId === item.id) nav.setItem(null);
      store.invalidate(['ax_rules', 'ax_skill']);
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The delete was refused');
    }
  };

  // One toast and one refetch for the whole run; rows that failed stay ticked.
  const finishBulk = (outcome: BulkOutcome<PolicyItem>, text: { all: (n: number) => string; verb: string }) => {
    setProgress(null);
    const message = bulkMessage(outcome.done.length, outcome.failed.map((f) => ({ label: f.item.id, error: f.error })), text);
    toast(message.tone, message.text);
    picking.keep(outcome.failed.map((f) => f.item.id));
    store.invalidate(['ax_rules', 'ax_skill']);
  };

  const bulkToggle = async (enabled: boolean) => {
    const todo = needing(picked, enabled);
    setKept((old) => new Set([...old, ...todo.map((item) => item.id)]));
    setProgress({ done: 0, total: todo.length });
    const outcome = await runBulk(todo, (item) => manage({ action: 'set_enabled', kind, id: item.id, enabled }), (done, total) => setProgress({ done, total }));
    finishBulk(outcome, {
      all: (n) => `${countOf(n, t.one)} ${n === 1 ? 'is' : 'are'} ${enabled ? 'on' : 'off'}. Agents see it on their next turn.`,
      verb: `switched ${enabled ? 'on' : 'off'}`,
    });
  };

  const bulkRemove = async (list: readonly PolicyItem[]) => {
    setBulkRemoving(null);
    setProgress({ done: 0, total: list.length });
    const outcome = await runBulk(list, (item) => manage({ action: 'delete', kind, id: item.id }), (done, total) => setProgress({ done, total }));
    if (outcome.done.some((item) => item.id === selectedId)) nav.setItem(null);
    finishBulk(outcome, { all: (n) => `${countOf(n, t.one)} ${n === 1 ? 'is' : 'are'} deleted.`, verb: 'deleted' });
  };

  const bulkActions: BulkAction[] = [
    { id: 'on', label: 'Switch on', icon: 'pass', blocked: needing(picked, true).length === 0 ? 'Everything selected is already on' : undefined, onRun: () => void bulkToggle(true) },
    { id: 'off', label: 'Switch off', icon: 'circle-slash', blocked: needing(picked, false).length === 0 ? 'Everything selected is already off' : undefined, onRun: () => void bulkToggle(false) },
    ...(canEdit ? [{ id: 'delete', label: 'Delete', icon: 'trash', danger: true, onRun: () => setBulkRemoving(picked) }] : []),
  ];

  // The dialog closes on the pick; the page links the two and always says how it went.
  const link = async (from: PolicyItem, to: PolicyItem) => {
    setLinking(null);
    try {
      // Links wait their turn, on this page and the other one alike.
      const outcome = await inTurn(() => relateItems(manage, from, to, targets));
      if (outcome.kind === 'both') toast('ok', `${from.id} and ${to.id} are linked.`);
      else if (outcome.kind === 'one') toast('ok', `${from.id} links to ${to.id}. ${to.id} is read-only, so it has no link back.`);
      else toast('err', `${from.id} links to ${to.id}, but ${to.id} was not changed: ${outcome.error}`);
    } catch (e) {
      toast('err', `${from.id} was not linked to ${to.id}: ${e instanceof Error ? e.message : 'the change was refused'}`);
    }
    store.invalidate(['ax_rules', 'ax_skill', 'ax_policy_manage']);
  };

  const copy = async (what: string, read: () => Promise<string> | string) => {
    try {
      await navigator.clipboard.writeText(await read());
      toast('ok', `${what} is copied.`);
    } catch (e) {
      toast('err', `${what} was not copied: ${e instanceof Error && e.message ? e.message : 'the browser refused the clipboard'}`);
    }
  };
  const textOf = async (item: PolicyItem): Promise<string> => {
    if (item.kind === 'rule' && item.body !== null) return item.body;
    if (canManage) {
      // The stored text: `ax_skill` answers a second read in a session with a note, not the text.
      const got = await manage({ action: 'get', kind: item.kind, id: item.id });
      const body = ((got.structuredContent as { item?: { body?: unknown } } | undefined)?.item ?? {}).body;
      if (typeof body === 'string') return body;
    }
    const result = await callTool(connection.id, 'ax_skill', { name: item.id });
    if (result.isError) throw new Error(result.text || 'the text could not be loaded');
    if ((result.structuredContent as { unchanged?: unknown } | undefined)?.unchanged === true) throw new Error('the server sends this text once per session; select it in the open skill instead');
    return result.text;
  };
  const menuOf = (item: PolicyItem) => policyMenu({
    one: t.one,
    enabled: item.enabled,
    canManage,
    editBlocked,
    readOnly: lockOf(item),
    linkBlocked: item.scope === 'project' ? linkBlocked : LINK_PROJECT_ONLY,
    picked: picking.selection.has(item.id),
    busy: progress !== null,
  });
  const runMenu = (item: PolicyItem, id: string) => {
    switch (id) {
      case 'open': nav.setItem(item.id); break;
      case 'edit': setEditing({ item }); break;
      case 'toggle': void toggle(item, !item.enabled); break;
      case 'duplicate': setEditing({ item: null, copyOf: item }); break;
      case 'link': setLinking(item); break;
      case 'select': picking.pick(item.id, false); break;
      case 'copy-name': void copy('The name', () => item.id); break;
      case 'copy-link': void copy('The link', () => linkOf(window.location.href, hashFor(kind === 'rule' ? 'shared-rules' : 'shared-skills', item.id))); break;
      case 'copy-text': void copy(`The text of ${item.id}`, () => textOf(item)); break;
      case 'delete': setRemoving(item); break;
    }
  };
  const menuLabel = (item: PolicyItem) => `Actions for ${item.id}`;

  const firstShownId = shown[0]?.id;
  const renderRow = (item: PolicyItem, index: number) => (
    <li
      key={item.id}
      data-id={item.id}
      aria-haspopup="menu"
      onContextMenu={(e) => context.openAt(e, menuLabel(item), menuOf(item), (id) => runMenu(item, id))}
      role="option"
      aria-selected={item.id === selectedId}
      tabIndex={item.id === selectedId || (!shown.some((s) => s.id === selectedId) && item.id === firstShownId) ? 0 : -1}
      className={`policy-row${item.enabled ? '' : ' policy-row--off'}${picking.selection.has(item.id) ? ' policy-row--picked' : ''}`}
      style={{ animationDelay: `${Math.min(index, 14) * 16}ms` }}
      onClick={(e) => { if (!picking.onRowClick(e, item.id)) nav.setItem(item.id); }}
      onMouseDown={picking.onRowMouseDown}
      onKeyDown={(e) => {
        // The Menu key and Shift+F10 open the row's menu, as a right click does.
        if (e.target === e.currentTarget && context.openByKey(e, menuLabel(item), menuOf(item), (id) => runMenu(item, id))) return;
        // Space ticks the row and Shift+Arrow stretches the selection, where rows can be ticked.
        if (picking.onRowKey(e, item.id)) return;
        // Enter and Space on the tick box or the switch belong to that control; they do not open the row.
        if ((e.key === 'Enter' || e.key === ' ') && e.target !== e.currentTarget) return;
        if (e.key === 'ArrowDown') { e.preventDefault(); move(1, item.id); }
        else if (e.key === 'ArrowUp') { e.preventDefault(); move(-1, item.id); }
        else if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); nav.setItem(item.id); }
      }}
    >
      {canManage && (
        <Checkbox
          state={picking.selection.has(item.id)}
          label={`Select ${item.id}`}
          title={lockOf(item) ?? undefined}
          disabled={progress !== null || lockOf(item) !== null}
          onChange={(shift) => picking.pick(item.id, shift)}
        />
      )}
      <span className="policy-row-main">
        <span className="policy-row-title mono">{item.id}</span>
        {item.description && <span className="policy-row-sub">{item.description}</span>}
      </span>
      <span className="policy-row-badges">
        <LevelBadge level={item.level} />
        {isPending(item) && <Badge icon="clock" label="pending" tone="warn" />}
        {isRejected(item) && <Badge icon="circle-slash" label="rejected" tone="muted" />}
        {item.alwaysApply && <Badge icon="pin" label="always" />}
      </span>
      {canManage && (
        <span className="policy-switch" title={lockOf(item) ?? undefined}>
          <Switch checked={item.enabled} disabled={lockOf(item) !== null} label={`${item.id} ${item.enabled ? 'on' : 'off'}`} onChange={(v) => void toggle(item, v)} />
        </span>
      )}
    </li>
  );

  return (
    <PageShell className="page--wide page--fill">
      <PageHero
        eyebrow="Shared Intelligence"
        title={t.title}
        subtitle={t.about}
        actions={canEdit ? <button type="button" className="btn" onClick={() => setEditing({ item: null })}><Icon name="add" /> New {t.one}</button> : undefined}
      />

      {editBlocked && (
        <div className="settings-toast settings-toast--warn edit-note" role="note">
          <Icon name="info" /> <span>{editBlocked}</span>
        </div>
      )}

      <div className="stat-strip" aria-label={`${t.title} in numbers`}>
        <Stat label="total" value={counts.total} />
        <Stat label="on" value={counts.enabled} />
        <Stat label="off" value={counts.disabled} />
        {kind === 'rule' && <Stat label="critical" value={counts.critical} tone="danger" />}
        {counts.pending > 0 && <Stat label="pending approval" value={counts.pending} />}
        <Stat label="always applied" value={counts.always} />
        {list.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>

      <SharedPolicy kind={kind} tools={tools} />

      <div className="master-detail">
        <PageCard className="master">
          <div className="filter-stack">
            <div className="search-field">
              <Icon name="search" />
              <input
                type="search"
                className="search-input"
                placeholder={`Filter ${t.title.toLowerCase()} by name, tag or trigger`}
                aria-label={`Filter ${t.title.toLowerCase()}`}
                value={filter.text}
                onChange={(e) => setFilter({ ...filter, text: e.target.value })}
                onKeyDown={(e) => { if (e.key === 'ArrowDown') { e.preventDefault(); move(selectedId ? 1 : 0); } }}
              />
            </div>
            <div className="filter-row">
              {kind === 'rule' && <Segmented label="Level" value={filter.level} options={LEVELS} onChange={(level) => setFilter({ ...filter, level })} render={(v) => (v === 'all' ? 'All levels' : v.toLowerCase())} />}
              <Segmented label="State" value={filter.state} options={['all', 'enabled', 'disabled'] as const} onChange={(state) => setFilter({ ...filter, state })} render={(v) => (v === 'all' ? 'On & off' : v === 'enabled' ? 'On' : 'Off')} />
              <Segmented label="Review" value={filter.review} options={['all', 'pending'] as const} onChange={(review) => setFilter({ ...filter, review })} render={(v) => (v === 'all' ? 'Any status' : `Pending (${counts.pending})`)} />
              {scopes.length > 1 && (
                <select className="settings-input select-compact" aria-label="Scope" value={filter.scope} onChange={(e) => setFilter({ ...filter, scope: e.target.value })}>
                  <option value="all">All scopes</option>
                  {scopes.map((s) => <option key={s} value={s}>{s}</option>)}
                </select>
              )}
              {(groups.length > 1 || filter.group !== 'all') && (
                <select className="settings-input select-compact" aria-label="Group" value={filter.group} onChange={(e) => setFilter({ ...filter, group: e.target.value })}>
                  <option value="all">All groups</option>
                  {groups.map((g) => <option key={g.id} value={g.id}>{g.label} ({g.count})</option>)}
                  {filter.group !== 'all' && !groups.some((g) => g.id === filter.group) && <option value={filter.group}>{filter.group} (0)</option>}
                </select>
              )}
            </div>
            <div className="filter-row policy-arrange">
              <TreeListToggle
                mode={groupBy === 'none' ? 'list' : 'tree'}
                onMode={(m) => chooseGroupBy(m === 'list' ? 'none' : (lastGroupBy !== 'none' && groupByOptions.includes(lastGroupBy) ? lastGroupBy : 'group'))}
                label={kind === 'rule' ? 'Rules' : 'Skills'}
              />
              <label className="policy-arrange-field">
                <span>Group by</span>
                <select className="settings-input select-compact" value={groupBy} onChange={(e) => chooseGroupBy(e.target.value as GroupBy)}>
                  {groupByOptions.map((g) => <option key={g} value={g}>{GROUP_BY_LABEL[g]}</option>)}
                </select>
              </label>
              <label className="policy-arrange-field">
                <span>Sort by</span>
                <select className="settings-input select-compact" value={sortOptions.includes(sort.key) ? sort.key : 'name'} onChange={(e) => setSort({ ...sort, key: e.target.value as SortKey })}>
                  {sortOptions.map((k) => <option key={k} value={k}>{SORT_LABEL[k]}</option>)}
                </select>
              </label>
              <button
                type="button"
                className="icon-btn policy-sort-dir"
                aria-label={sort.dir === 'asc' ? 'Sort ascending, click for descending' : 'Sort descending, click for ascending'}
                title={sort.dir === 'asc' ? 'Ascending' : 'Descending'}
                onClick={() => setSort({ ...sort, dir: sort.dir === 'asc' ? 'desc' : 'asc' })}
              >
                <Icon name={sort.dir === 'asc' ? 'arrow-up' : 'arrow-down'} />
              </button>
              {groupBy !== 'none' && sections.length > 1 && (
                <button
                  type="button"
                  className="btn btn-subtle btn-sm policy-collapse-all"
                  onClick={() => {
                    const keys = sections.map((section) => sectionKey(section.id));
                    const allClosed = keys.every((k) => collapsed.includes(k));
                    setCollapsed((old) => (allClosed ? old.filter((k) => !keys.includes(k)) : [...new Set([...old, ...keys])]));
                  }}
                >
                  {sections.every((section) => isCollapsed(section.id)) ? 'Expand all' : 'Collapse all'}
                </button>
              )}
            </div>
          </div>

          {list.loading ? (
            <Skeleton lines={6} />
          ) : listFailed || (list.error && items.length === 0) ? (
            <PageEmpty title={`Could not load the ${t.title.toLowerCase()}`}>
              <span>{list.result?.text || list.error}</span>
              {kind === 'skill' && <span>This needs an Ax version that lists skills.</span>}
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => void list.refetch()}>Try again</button>
            </PageEmpty>
          ) : filtered.length === 0 ? (
            // Empty only when the filters leave nothing: collapsed sections keep their headers.
            <PageEmpty title={t.empty}>
              <button type="button" className="btn btn-subtle btn-sm" onClick={() => setFilter(NO_FILTER)}>Clear filters</button>
            </PageEmpty>
          ) : (
            <>
            {canManage && (
              <BulkBar
                what={t.title.toLowerCase()}
                count={picking.selection.size}
                state={picking.state}
                progress={progress}
                actions={bulkActions}
                onToggleAll={() => picking.flip()}
                onClear={picking.clear}
              />
            )}
            <ul
              ref={listRef}
              className={`policy-list${groupBy === 'none' ? '' : ' policy-list--grouped'}`}
              role="listbox"
              aria-label={t.title}
              key={`${filter.level}|${filter.state}|${filter.scope}|${filter.group}|${groupBy}`}
              onKeyDown={picking.onKeyDown}
            >
              {groupBy === 'none'
                ? sections[0]?.items.map((item, index) => renderRow(item, index))
                : sections.map((section) => {
                  const closed = isCollapsed(section.id);
                  const off = section.items.filter((item) => !item.enabled).length;
                  const headId = `policy-section-${kind}-${groupBy}-${section.id}`;
                  const sectionRows = closed ? [] : rows.filter((row) => section.items.some((item) => item.id === row.id));
                  const sectionState = triState(picking.selection, sectionRows);
                  return (
                    <li key={section.id} role="presentation" className="policy-section">
                      <div className="policy-section-bar">
                      {canManage && (
                        <Checkbox
                          state={sectionState === 'all' ? true : sectionState === 'some' ? 'mixed' : false}
                          label={`Select all in ${section.label}`}
                          title={closed ? 'Open the section to select its rows' : undefined}
                          disabled={progress !== null || !sectionRows.some((row) => row.selectable)}
                          onChange={() => picking.flip(sectionRows)}
                        />
                      )}
                      <button
                        type="button"
                        id={headId}
                        className="policy-section-head"
                        aria-expanded={!closed}
                        onClick={() => toggleSection(section.id)}
                      >
                        <Icon name={closed ? 'chevron-right' : 'chevron-down'} />
                        <span className="policy-section-label">{section.label}</span>
                        <span className="policy-section-count num">
                          {section.items.length}{off > 0 ? ` · ${off} off` : ''}
                        </span>
                      </button>
                      </div>
                      {!closed && (
                        <ul role="group" aria-labelledby={headId} className="policy-section-items">
                          {section.items.map((item, index) => renderRow(item, index))}
                        </ul>
                      )}
                    </li>
                  );
                })}
            </ul>
            </>
          )}
        </PageCard>

        <div className="detail">
          {selected ? (
            <Detail
              key={selected.id}
              item={selected}
              groupName={selected.group ? groupLabel(selected.group, catalog) : ''}
              canEdit={canEdit}
              canManage={canManage}
              locked={lockOf(selected)}
              showRaw={showRaw}
              links={links}
              linkBlocked={linkBlocked}
              use={use}
              onEdit={() => setEditing({ item: selected })}
              onLink={() => setLinking(selected)}
              onRemove={() => setRemoving(selected)}
              onToggle={(v) => void toggle(selected, v)}
              onReview={(decision) => void review(selected, decision)}
              onClose={() => nav.setItem(null)}
            />
          ) : (
            <PageCard className="detail-empty">
              <div className="detail-placeholder">
                <Icon name={kind === 'rule' ? 'law' : 'book'} />
                <p>Choose a {t.one} to read it{canEdit ? ', switch it off or change it' : ''}.</p>
                <p className="hint"><kbd>↑</kbd> <kbd>↓</kbd> move · <kbd>⌘K</kbd> jump anywhere</p>
                <p className="hint">Right click a row, or press <kbd>Shift</kbd> <kbd>F10</kbd> on it, for its actions.</p>
                {canManage && <p className="hint"><kbd>Space</kbd> select · <kbd>Shift</kbd> <kbd>↑</kbd> <kbd>↓</kbd> extend · <kbd>⌘</kbd>/<kbd>Ctrl</kbd> click or <kbd>Shift</kbd> click a row</p>}
              </div>
            </PageCard>
          )}
          {kind === 'rule' && <MatchTester />}
        </div>
      </div>

      {editing && (
        <EditDialog
          kind={kind}
          item={editing.item}
          copyOf={editing.copyOf ?? null}
          taken={items.map((item) => item.id)}
          scopes={wide}
          onClose={() => setEditing(null)}
          onSaved={(id) => {
            setEditing(null);
            toast('ok', `${id} is saved. Agents get it on their next turn.`);
            store.invalidate(['ax_rules', 'ax_skill', 'ax_policy_manage']);
            nav.setItem(id);
          }}
          manage={manage}
          links={previewLinks}
        />
      )}
      {linking && (
        <LinkDialog
          item={linking}
          targets={targets}
          manage={manage}
          onClose={() => setLinking(null)}
          onPick={(to) => void link(linking, to)}
        />
      )}
      {bulkRemoving && (
        <ConfirmDialog
          title={`Delete ${countOf(bulkRemoving.length, t.one)}?`}
          message={`${confirmList(bulkRemoving.map((item) => item.id))}. ${bulkRemoving.length === 1 ? `The ${t.one} is` : `These ${t.one}s are`} removed for every agent${bulkRemoving.some((item) => item.scope !== 'project') ? `; ${confirmList(bulkRemoving.filter((item) => item.scope !== 'project').map((item) => item.id))} also outside this project, in ${[...new Set(bulkRemoving.filter((item) => item.scope !== 'project').map((item) => scopeName(item.scope)))].join(' and ')} scope` : ' of this project'}. This cannot be undone from here.`}
          confirmLabel={`Delete ${countOf(bulkRemoving.length, t.one)}`}
          onCancel={() => setBulkRemoving(null)}
          onConfirm={() => void bulkRemove(bulkRemoving)}
        />
      )}
      {context.menu}
      {removing && (
        <ConfirmDialog
          title={`Delete ${removing.id}?`}
          message={removing.scope === 'project'
            ? `The ${t.one} is removed from this project for every agent. This cannot be undone from here.`
            : `This ${t.one} is in ${scopeName(removing.scope)} scope: it applies to ${scopeReach(removing.scope)}. It is removed there for every agent. This cannot be undone from here.`}
          confirmLabel="Delete"
          onCancel={() => setRemoving(null)}
          onConfirm={() => void remove(removing)}
        />
      )}
    </PageShell>
  );
}

function Stat({ label, value, tone }: { label: string; value: number; tone?: 'danger' }) {
  return (
    <span className={`stat${tone ? ` stat--${tone}` : ''}`}>
      <span className="stat-value num">{value}</span>
      <span className="stat-label">{label}</span>
    </span>
  );
}

function Detail({ item, groupName, canEdit, canManage, locked, showRaw, links, linkBlocked, use, onEdit, onLink, onRemove, onToggle, onReview, onClose }: {
  item: PolicyItem;
  groupName: string;
  canEdit: boolean;
  canManage: boolean;
  /** Why this item cannot be changed from here, or null. */
  locked: string | null;
  showRaw: boolean;
  links: MarkdownLinks;
  /** Why a link cannot be made right now (a list is loading or failed), or null. */
  linkBlocked: string | null;
  /** Preflight use of every rule and skill over 30 days, or null when it could not be read. */
  use: PolicyUse | null;
  onEdit: () => void;
  onLink: () => void;
  onRemove: () => void;
  onToggle: (enabled: boolean) => void;
  onReview: (decision: 'approve' | 'reject') => void;
  onClose: () => void;
}) {
  const mine = use?.byId.get(item.id.toLowerCase());
  // Skills load their text separately; rules come with it.
  const skill = useQuery('ax_skill', item.kind === 'skill' ? { name: item.id } : null, { maxAgeMs: 60_000 });
  const body = item.kind === 'rule' ? item.body ?? '' : skill.result && !skill.result.isError ? skill.result.text : '';
  return (
    <PageCard className="detail-card">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title mono">{item.id}</h2>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        <div className="detail-badges">
          <LevelBadge level={item.level} />
          <Badge icon={item.enabled ? 'pass' : 'circle-slash'} label={item.enabled ? 'on' : 'off'} tone={item.enabled ? 'ok' : undefined} />
          {isPending(item) && <Badge icon="clock" label="pending approval" tone="warn" />}
          {isRejected(item) && <Badge icon="circle-slash" label="rejected" tone="muted" />}
          {item.alwaysApply && <Badge icon="pin" label="always applied" />}
          <Badge icon="folder" label={item.scope} />
          {groupName && <Badge icon="list-tree" label={groupName} />}
          <Badge icon="arrow-up" label={`priority ${item.priority}`} />
        </div>
        {(item.triggers.length > 0 || item.tags.length > 0 || item.globs.length > 0) && (
          <dl className="detail-meta">
            {item.triggers.length > 0 && <><dt>Triggers</dt><dd>{item.triggers.map((x) => <span key={x} className="chip">{x}</span>)}</dd></>}
            {item.globs.length > 0 && <><dt>Files</dt><dd>{item.globs.map((x) => <span key={x} className="chip mono">{x}</span>)}</dd></>}
            {item.tags.length > 0 && <><dt>Tags</dt><dd>{item.tags.map((x) => <span key={x} className="chip">{x}</span>)}</dd></>}
          </dl>
        )}
        {canManage && locked ? (
          <p className="policy-readonly" role="note"><Icon name="lock" /> {locked}</p>
        ) : (
          <>
          {canManage && item.scope !== 'project' && (
            <p className="policy-readonly policy-wide" role="note"><Icon name="globe" /> {scopeName(item.scope)} scope: a change here applies to {scopeReach(item.scope)}.</p>
          )}
          {isPending(item) && (
            <p className="policy-readonly" role="note"><Icon name="clock" /> Waits for approval: agents do not get this {item.kind} until it is approved.</p>
          )}
          <div className="detail-actions">
            {canManage && isPending(item) && (
              <>
                <button type="button" className="btn btn-sm" onClick={() => onReview('approve')}><Icon name="pass" /> Approve</button>
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => onReview('reject')}><Icon name="circle-slash" /> Reject</button>
              </>
            )}
            {canManage && (
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => onToggle(!item.enabled)}>
                <Icon name={item.enabled ? 'circle-slash' : 'pass'} /> {item.enabled ? 'Switch off' : 'Switch on'}
              </button>
            )}
            {canEdit && <button type="button" className="btn btn-secondary btn-sm" onClick={onEdit}><Icon name="edit" /> Edit</button>}
            {canEdit && item.scope === 'project' && <button type="button" className="btn btn-secondary btn-sm" disabled={linkBlocked !== null} title={linkBlocked ?? undefined} onClick={onLink}><Icon name="link" /> Link</button>}
            {canEdit && <button type="button" className="btn btn-subtle--remove btn-sm" onClick={onRemove}><Icon name="trash" /> Delete</button>}
          </div>
          </>
        )}
      </div>
      {use && (
        <section className="policy-use" aria-label="Use in preflight, last 30 days">
          <h3 className="policy-use-title">Use in preflight · 30 days</h3>
          <p className="policy-use-line">{useSummary(mine, use.calls)}</p>
          {mine && (agentLine(mine) || howLine(mine)) && (
            <dl className="detail-meta">
              {agentLine(mine) && <><dt>Agents</dt><dd>{agentLine(mine)}</dd></>}
              {howLine(mine) && <><dt>How</dt><dd>{howLine(mine)}</dd></>}
            </dl>
          )}
        </section>
      )}
      <div className="detail-body">
        {item.kind === 'skill' && skill.loading ? <Skeleton lines={8} /> : body ? <Markdown text={body} links={links} /> : <p className="hint">No text.</p>}
      </div>
      {showRaw && (
        <details className="admin-json detail-raw">
          <summary>Raw data</summary>
          <JsonTree value={item.kind === 'skill' ? skill.result?.structuredContent ?? item : item} />
        </details>
      )}
    </PageCard>
  );
}

function MatchTester() {
  const [prompt, setPrompt] = usePersistentState('rule:match', '');
  const [asked, setAsked] = useState<string | null>(null);
  const match = useQuery('ax_rules', asked ? { prompt: asked } : null, { maxAgeMs: 60_000 });
  const matched = asked ? rulesFrom(match.result?.structuredContent) : [];
  const nav = useNavigation();
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (prompt.trim()) setAsked(prompt.trim());
  };
  return (
    <PageCard title="Which rules would an agent get?" description="Type a request as an agent would receive it.">
      <form className="match-form" onSubmit={submit} role="search">
        <div className="search-field match-field">
          <Icon name="sparkle" />
          <input className="search-input" value={prompt} onChange={(e) => setPrompt(e.target.value)} placeholder="Fix the login bug in the payment service" aria-label="Request to match" />
          <button type="submit" className="match-go" disabled={!prompt.trim() || match.loading} aria-label="Match">
            {match.loading ? <span className="spinner" /> : <>Match <Icon name="arrow-right" /></>}
          </button>
        </div>
      </form>
      {asked && (
        <div className="match-result">
          {match.loading ? <Skeleton lines={2} /> : matched.length === 0 ? <p className="hint">No rules match this request.</p> : (
            <VirtualItems items={matched} what="rules">{(shown) => (<ul className="chip-list">
              {shown.map((rule) => (
                <li key={rule.id}><button type="button" className="chip chip--button match-chip" onClick={() => nav.setItem(rule.id)} title={rule.level ? rule.level.toLowerCase() : undefined}><span className={`match-dot match-dot--${rule.level ? LEVEL_TONE[rule.level] : 'none'}`} aria-label={rule.level ? rule.level.toLowerCase() : 'no level'} /> {rule.id}</button></li>
              ))}
            </ul>)}</VirtualItems>
          )}
        </div>
      )}
    </PageCard>
  );
}

function EditDialog({ kind, item, copyOf, taken, scopes, onClose, onSaved, manage, links }: {
  kind: PolicyKind;
  item: PolicyItem | null;
  /** A new item that starts as a copy of this one. */
  copyOf: PolicyItem | null;
  /** The ids in use, for the name of a copy. */
  taken: readonly string[];
  /** The scopes besides the project this connection may write to. */
  scopes: readonly string[];
  onClose: () => void;
  onSaved: (id: string) => void;
  manage: (args: Record<string, unknown>) => Promise<{ structuredContent: unknown }>;
  links: MarkdownLinks;
}) {
  const source = item ?? copyOf;
  const [draft, setDraft] = useState<Draft | null>(source ? null : draftFrom(null, kind === 'rule' ? '# New rule\n\nWhat agents must do, and why.\n' : '# New skill\n\n## When to use\n\n## Steps\n\n1. \n'));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // An existing item stays in its scope; a new one, a copy included, starts in the project.
  const [scope, setScope] = useState(item?.scope ?? 'project');
  const [asking, setAsking] = useState(false);

  // An existing item is loaded in full (text and every field) before editing or copying.
  useEffect(() => {
    if (!source) return;
    let live = true;
    const named = (d: Draft): Draft => (item ? d : { ...d, id: copyName(source.id, taken) });
    void manage({ action: 'get', kind, id: source.id }).then(
      (result) => {
        if (!live) return;
        const got = (result.structuredContent ?? {}) as Record<string, unknown>;
        const full = (got.item ?? {}) as Record<string, unknown>;
        const front = (full.frontmatter ?? {}) as Record<string, unknown>;
        const parsed = itemFrom(kind, { ...front, body: full.body }) ?? source;
        setDraft(named(draftFrom(parsed, typeof full.body === 'string' ? full.body : source.body ?? '')));
      },
      (e: unknown) => { if (live) { setError(e instanceof Error ? e.message : 'Could not load it'); setDraft(named(draftFrom(source, source.body ?? ''))); } },
    );
    return () => { live = false; };
    // `taken` names the copy once, when it is loaded.
  }, [item, copyOf, kind, manage]);

  const set = (patch: Partial<Draft>) => { setDraft((d) => (d ? { ...d, ...patch } : d)); setError(null); };
  const send = async () => {
    if (!draft) return;
    setAsking(false);
    setBusy(true);
    try {
      await manage({ action: 'save', kind, item: itemArgument(kind, draft, scope) });
      onSaved(draft.id.trim());
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Saving failed');
    } finally {
      setBusy(false);
    }
  };
  const save = (event: FormEvent) => {
    event.preventDefault();
    if (!draft) return;
    const problem = draftProblem(kind, draft);
    if (problem) { setError(problem); return; }
    if (item && draft.id.trim() !== item.id) { setError('Renaming is not supported here. Create a new one and delete the old one.'); return; }
    if (!item && taken.includes(draft.id.trim())) { setError(`${draft.id.trim()} exists already. Choose another ${kind === 'rule' ? 'id' : 'name'}, or edit that one.`); return; }
    // A change outside the project reaches other projects: it is asked first.
    if (scope !== 'project') { setAsking(true); return; }
    void send();
  };

  const one = kind === 'rule' ? 'rule' : 'skill';
  return (
    <Dialog
      variant="drawer"
      title={item ? `Edit ${item.id}` : copyOf ? `Copy of ${copyOf.id}` : `New ${one}`}
      subtitle={scope === 'project' ? 'Project scope. Agents get the change on their next turn.' : `${scopeName(scope)} scope: it applies to ${scopeReach(scope)}. Agents get the change on their next turn.`}
      onClose={onClose}
      footer={<FormFooter problem={error} problemRole="alert" busy={busy} disabled={!draft} onCancel={onClose} form="policy-editor" />}
    >
      {!draft ? <Skeleton lines={10} /> : (
        <form id="policy-editor" className="drawer-editor" onSubmit={(e) => void save(e)} noValidate>
          <section className="form-section" aria-label="Settings">
            <FormGrid cols={3}>
              <FormField id="edit-id" label={kind === 'rule' ? 'Id' : 'Name'} help={item ? 'It is also the file name, so it cannot change.' : 'Lower-case letters, digits and hyphens. It becomes the file name.'}>
                <input id="edit-id" className="settings-input settings-input--mono" value={draft.id} disabled={item !== null} aria-describedby="edit-id-help" onChange={(e) => set({ id: e.target.value })} autoFocus={!item} />
              </FormField>
              {kind === 'rule' ? (
                <FormGroup label="Level" help="Critical rules block a write that breaks them; the others advise.">
                  <Segmented label="Level" value={draft.level} options={['CRITICAL', 'WARNING', 'INFO'] as const} onChange={(level) => set({ level })} render={(v) => v.toLowerCase()} />
                </FormGroup>
              ) : (
                <FormField id="edit-desc" label="Description" help="When an agent should use this skill.">
                  <input id="edit-desc" className="settings-input" value={draft.description} aria-describedby="edit-desc-help" onChange={(e) => set({ description: e.target.value })} />
                </FormField>
              )}
              {(item ? item.scope !== 'project' : scopes.length > 0) && (
                <FormField id="edit-scope" label="Scope" help={item ? 'A stored item keeps its scope.' : 'Where it is stored, and how far it reaches.'}>
                  <select id="edit-scope" className="settings-input" value={scope} disabled={item !== null} aria-describedby="edit-scope-help" onChange={(e) => { setScope(e.target.value); setError(null); }}>
                    {(item ? [item.scope] : ['project', ...scopes]).map((s) => <option key={s} value={s}>{scopeName(s)}</option>)}
                  </select>
                </FormField>
              )}
              <FormField id="edit-priority" label="Priority" help="0 to 100. A higher one comes first when several match.">
                <input id="edit-priority" className="settings-input num" inputMode="numeric" value={draft.priority} aria-describedby="edit-priority-help" onChange={(e) => set({ priority: e.target.value })} />
              </FormField>
              <FormField id="edit-triggers" label="Triggers" help="Words in a prompt that bring this in.">
                <TagInput id="edit-triggers" itemName="trigger" placeholder="Type and press Enter or comma" aria-describedby="edit-triggers-help" values={tagsFromText(draft.triggers)} onChange={(values) => set({ triggers: tagsToText(values) })} />
              </FormField>
              <FormField id="edit-globs" label="Files" help="Paths it applies to, such as **/*.tsx.">
                <TagInput id="edit-globs" mono itemName="path" placeholder="**/*.tsx" aria-describedby="edit-globs-help" values={tagsFromText(draft.globs)} onChange={(values) => set({ globs: tagsToText(values) })} />
              </FormField>
              <FormField id="edit-tags" label="Tags" help="For finding and grouping.">
                <TagInput id="edit-tags" itemName="tag" placeholder="Type and press Enter or comma" aria-describedby="edit-tags-help" values={tagsFromText(draft.tags)} onChange={(values) => set({ tags: tagsToText(values) })} />
              </FormField>
            </FormGrid>
            <OptionRows>
              <ToggleRow label="Always applied" description="Given to every agent on every turn, whatever the prompt or the files." checked={draft.alwaysApply} onChange={(alwaysApply) => set({ alwaysApply })} />
              <ToggleRow label="On" description="Off: kept, and not given to agents." checked={draft.enabled} onChange={(enabled) => set({ enabled })} />
            </OptionRows>
          </section>
          <section className="drawer-body" aria-label="Text">
            <div className="drawer-pane">
              <label htmlFor="edit-body" className="drawer-pane-label">Text <span className="admin-field-hint">Markdown</span></label>
              <textarea id="edit-body" className="drawer-textarea" value={draft.body} onChange={(e) => set({ body: e.target.value })} spellCheck />
            </div>
            <div className="drawer-pane drawer-preview" aria-label="Preview">
              <span className="drawer-pane-label">Preview</span>
              <div className="drawer-preview-body"><Markdown text={draft.body} links={links} /></div>
            </div>
          </section>
        </form>
      )}
      {asking && draft && (
        <ConfirmDialog
          title={`${item ? 'Save' : 'Create'} ${draft.id.trim()} in ${scopeName(scope)} scope?`}
          message={`It applies to ${scopeReach(scope)}, not to this project alone. Agents there get ${item ? 'the new text' : 'it'} on their next turn.`}
          confirmLabel={item ? 'Save' : 'Create'}
          onCancel={() => setAsking(false)}
          onConfirm={() => void send()}
        />
      )}
    </Dialog>
  );
}
