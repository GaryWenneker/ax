import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import SharedPolicy from '../components/SharedPolicy';
import type { Tool } from '../api';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { agentMenu, linkOf } from '../contextMenuModel';
import Markdown from '../components/Markdown';
import {
  agentsFrom, countAgents, exportNote, filterAgents, hostCopyNote, PRIVATE_PREFIX,
  type AgentItem, type AgentStateFilter, type FoundAgent, type PrivateAgentItem, type UnmanagedAgent,
} from '../policyModel';
import { AGENT_PAGE_TABS, AGENT_TEXT, agentBody, agentSource, globalAgents, runTabsState, type AgentPageTab } from '../agentPageModel';
import { PAGES, hashFor, type PageId } from '../pages';
import { useNavigation, usePersistentState, useQuery, useStore, useToast } from '../store/hooks';
import { useFirstRow } from '../useFirstRow';
import { useOnce } from '../useOnce';
import { useContextMenu } from '../ui/ContextMenu';
import { Segmented, Switch } from '../ui/Controls';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { QueryView } from '../components/QueryView';
import { AgentRunTabs } from './agentTabs';
import { StructuredAgentEditor } from './agentEditor';
import { DuplicateDialog, TemplatesDialog } from './agentTemplates';
import Code from '../components/Code';
import { ImportAgentsDialog, type ImportChoice } from './agentImport';
import { VirtualItems } from '../ui/VirtualList';

const LIST_ARGS = {};
const STATES: readonly AgentStateFilter[] = ['all', 'enabled', 'disabled'];
const GLOBAL = 'global:';

function ExportBadge({ agent }: { agent: AgentItem }) {
  if (agent.exportState === 'conflict') return <Badge icon="warning" label="IDE file conflict" tone="warn" />;
  if (agent.exportState === 'written') return <Badge icon="pass" label="in the IDE folder" tone="ok" />;
  return null;
}

/** Agent definitions of the project: policy, managed like rules and skills. */
export function AgentsPage({ tools, pages }: { tools: readonly Tool[]; pages: readonly PageId[] }) {
  const nav = useNavigation();
  const store = useStore();
  const toast = useToast();
  const connection = useActiveConnection();
  const canList = tools.some((tool) => tool.name === 'ax_agents');
  const canManage = canList && tools.some((tool) => tool.name === 'ax_policy_manage');
  // SPEC-07 U6: the run tabs. The shell shows module pages only while the module is on, so no extra call.
  const orchTool = tools.some((tool) => tool.name === 'ax_orchestration');
  const orchOn = pages.some((id) => PAGES.find((page) => page.id === id)?.module === 'orchestration');
  const globals = useQuery('ax_orchestration', orchTool && orchOn ? { action: 'agents' } : null, { maxAgeMs: 20_000 });
  const globalList = useMemo(() => globalAgents(globals.result?.isError ? null : globals.result?.structuredContent), [globals.result]);
  const [fromTemplate, setFromTemplate] = useState(false);
  // The machine's default cost cap is copied into a new agent (SPEC-08 U6). `module` opens no database.
  const moduleRead = useQuery('ax_orchestration', orchTool ? { action: 'module' } : null, { maxAgeMs: 60_000 });
  const machine = useMemo(() => {
    const module = moduleRead.result && !moduleRead.result.isError ? (moduleRead.result.structuredContent as { module?: { machine?: { defaultMaxCostUsd?: unknown; defaultRuntime?: unknown } } } | null)?.module : null;
    const cost = module?.machine?.defaultMaxCostUsd;
    const runtime = module?.machine?.defaultRuntime;
    return { defaultMaxCostUsd: typeof cost === 'number' ? cost : null, defaultRuntime: typeof runtime === 'string' && runtime !== '' ? runtime : null };
  }, [moduleRead.result]);
  const defaultMaxCostUsd = machine.defaultMaxCostUsd;
  const [duplicating, setDuplicating] = useState<string | null>(null);
  const [switchingOff, setSwitchingOff] = useState<AgentItem | null>(null);
  const switchOnce = useOnce();
  const editBlocked = canList && !canManage ? 'Changing agents needs a key with the admin grant. This connection can read them.' : null;

  const list = useQuery('ax_agents', canList ? LIST_ARGS : null, { maxAgeMs: 20_000 });
  const { agents, privateAgents, unmanaged: unmanagedAll, found, problems } = useMemo(() => agentsFrom(list.result?.structuredContent), [list.result]);
  const listFailed = list.result?.isError === true;
  // The import dialog names every found file; the card below is for a server that does not look further than the IDE folder.
  const unmanaged = useMemo(() => unmanagedAll.filter((file) => !found.some((f) => f.path === file.path)), [unmanagedAll, found]);
  const importable = found.filter((file) => file.state !== 'unreadable').length;
  const [importOpen, setImportOpen] = useState(false);

  const [text, setText] = usePersistentState('agent:filter', '');
  const [state, setState] = usePersistentState<AgentStateFilter>('agent:state', 'all');
  const shownState = STATES.includes(state) ? state : 'all';
  // An agent switched here stays listed until the state filter changes.
  const [kept, setKept] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => { setKept(new Set()); }, [shownState]);
  const shown = useMemo(() => filterAgents(agents, text, shownState, kept), [agents, text, shownState, kept]);
  const counts = useMemo(() => countAgents(agents), [agents]);

  const selectedName = nav.item;
  const selected = agents.find((agent) => agent.name === selectedName) ?? null;
  const selectedGlobal = selectedName?.startsWith(GLOBAL) ? selectedName.slice(GLOBAL.length) : null;
  const selectedPrivate = selectedName?.startsWith(PRIVATE_PREFIX)
    ? privateAgents.find((agent) => `${PRIVATE_PREFIX}${agent.name}` === selectedName) ?? null
    : null;
  useFirstRow(shown.map((agent) => agent.name), list.result !== null && !list.loading && !list.refreshing, selectedName);
  const [editing, setEditing] = useState<{ agent: AgentItem | null } | null>(null);
  const [removing, setRemoving] = useState<AgentItem | null>(null);
  const [importing, setImporting] = useState<string | null>(null);

  const listRef = useRef<HTMLUListElement>(null);
  const move = (delta: number, from: string | null = selectedName) => {
    if (shown.length === 0) return;
    const at = shown.findIndex((agent) => agent.name === from);
    const next = shown[Math.max(0, Math.min(shown.length - 1, at + delta))];
    if (next) {
      nav.setItem(next.name);
      listRef.current?.querySelector<HTMLElement>(`[data-id="${CSS.escape(next.name)}"]`)?.focus();
    }
  };

  const manage = useCallback(async (args: Record<string, unknown>) => {
    const result = await callTool(connection.id, 'ax_policy_manage', { kind: 'agent', ...args });
    if (result.isError) throw new Error(result.text || 'The environment refused the change');
    return result;
  }, [connection.id]);

  /** What the server said about the IDE file after a change, when it is a conflict. */
  const conflictOf = (structured: unknown): string => {
    const note = exportNote(structured);
    return note.conflict ? note.text : '';
  };

  /** Switching off asks first (SPEC-07 U3): its schedules stop and the IDE file goes. */
  const request = (agent: AgentItem, enabled: boolean) => (enabled ? void toggle(agent, true) : setSwitchingOff(agent));

  const toggle = async (agent: AgentItem, enabled: boolean) => {
    setKept((old) => new Set(old).add(agent.name));
    const rollback = store.optimistic('ax_agents', LIST_ARGS, (result) => {
      const body = (result.structuredContent ?? {}) as Record<string, unknown>;
      const rows = Array.isArray(body.agents) ? (body.agents as Record<string, unknown>[]) : [];
      return { ...result, structuredContent: { ...body, agents: rows.map((row) => (row.name === agent.name ? { ...row, enabled } : row)) } };
    });
    try {
      const result = await manage({ action: 'set_enabled', id: agent.name, enabled });
      const note = exportNote(result.structuredContent);
      if (note.conflict) toast('err', `${agent.name} is ${enabled ? 'on' : 'off'}, but the IDE file was not changed: ${note.text}`);
      else toast('ok', `${agent.name} is ${enabled ? 'on' : 'off'}. ${note.text}`);
      store.invalidate(['ax_agents', 'ax_orchestration', 'ax_policy_manage']);
    } catch (e) {
      rollback();
      toast('err', e instanceof Error ? e.message : 'The change was refused');
    }
  };

  const remove = async (agent: AgentItem) => {
    setRemoving(null);
    try {
      const result = await manage({ action: 'delete', id: agent.name });
      const note = exportNote(result.structuredContent);
      const body = (result.structuredContent ?? {}) as Record<string, unknown>;
      const left = typeof body.policyFileLeft === 'string' ? body.policyFileLeft : '';
      // Every file Ax had to leave in place is named.
      const kept = [note.conflict ? `a file in the IDE folder was left: ${note.text}` : '', left].filter(Boolean);
      if (kept.length > 0) toast('err', `${agent.name} is deleted, but ${kept.join('; and ')}`);
      else toast('ok', `${agent.name} is deleted.`);
      if (selectedName === agent.name) nav.setItem(null);
      store.invalidate(['ax_agents']);
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The delete was refused');
    }
  };

  const bringIn = async (file: UnmanagedAgent) => {
    setImporting(file.name);
    try {
      await manage({ action: 'import', id: file.name });
      toast('ok', `${file.name} is imported. Ax manages ${file.path} from now on.`);
      store.invalidate(['ax_agents']);
      nav.setItem(file.name);
    } catch (e) {
      toast('err', `${file.name} was not imported: ${e instanceof Error ? e.message : 'the change was refused'}`);
    } finally {
      setImporting(null);
    }
  };

  const bringInFound = async (file: FoundAgent, choice: ImportChoice): Promise<boolean> => {
    try {
      const result = await manage({ action: 'import', source: file.source, path: file.path, ...choice });
      const id = String((result.structuredContent as { id?: unknown } | null)?.id ?? choice.name ?? file.name);
      const conflict = conflictOf(result.structuredContent);
      if (conflict) toast('err', `${id} is imported, but its IDE file was not written: ${conflict}`);
      else toast('ok', `${id} is imported from ${file.path}.`);
      store.invalidate(['ax_agents', 'ax_orchestration']);
      nav.setItem(id);
      return true;
    } catch (e) {
      toast('err', `${file.path} was not imported: ${e instanceof Error ? e.message : 'the change was refused'}`);
      return false;
    }
  };

  /** A personal agent lives in the home folder: its changes need the global policy right (T-015). */
  const changePrivate = async (agent: PrivateAgentItem, args: Record<string, unknown>, done: string) => {
    try {
      const result = await manage({ ...args, id: agent.name, scope: 'private_user' });
      const body = (result.structuredContent ?? {}) as { exports?: { state?: string; reason?: string }[] };
      const conflict = (body.exports ?? []).find((e) => e.state === 'conflict');
      if (conflict) toast('err', `${done}, but a host file was not changed: ${conflict.reason ?? 'a hand-written file is in the way'}`);
      else toast('ok', done);
      store.invalidate(['ax_agents']);
      return true;
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The change was refused');
      return false;
    }
  };

  const firstShown = shown[0]?.name;

  // The row's menu: right click, the Menu key or Shift+F10.
  const context = useContextMenu();
  const copy = async (what: string, read: () => Promise<string> | string) => {
    try {
      await navigator.clipboard.writeText(await read());
      toast('ok', `${what} is copied.`);
    } catch (e) {
      toast('err', `${what} was not copied: ${e instanceof Error && e.message ? e.message : 'the browser refused the clipboard'}`);
    }
  };
  const textOf = async (agent: AgentItem): Promise<string> => {
    const result = await callTool(connection.id, 'ax_agents', { name: agent.name });
    if (result.isError) throw new Error(result.text || 'the text could not be loaded');
    return agentBody(result.structuredContent);
  };
  const menuOf = (agent: AgentItem) => agentMenu({ enabled: agent.enabled, canManage, editBlocked, canDuplicate: orchTool && orchOn });
  const runMenu = (agent: AgentItem, id: string) => {
    switch (id) {
      case 'open': nav.setItem(agent.name); break;
      case 'edit': setEditing({ agent }); break;
      case 'toggle': request(agent, !agent.enabled); break;
      case 'duplicate': setDuplicating(agent.name); break;
      case 'copy-name': void copy('The name', () => agent.name); break;
      case 'copy-link': void copy('The link', () => linkOf(window.location.href, hashFor('shared-agents', agent.name))); break;
      case 'copy-text': void copy(`The text of ${agent.name}`, () => textOf(agent)); break;
      case 'delete': setRemoving(agent); break;
    }
  };
  return (
    <PageShell className="page--wide page--fill">
      <PageHero
        eyebrow="Shared Intelligence"
        title="Agents"
        subtitle="Agent definitions of this project, your personal agents and the machine's global agents. A project agent that is on is written to .claude/agents; a personal agent's GitHub Copilot file is generated from ax."
        actions={canManage || (orchTool && orchOn) ? (
          <>
            {orchTool && orchOn && <button type="button" className="btn btn-secondary" onClick={() => setFromTemplate(true)}><Icon name="library" /> From a template</button>}
            {canManage && (
              <button type="button" className="btn btn-secondary" onClick={() => { setImportOpen(true); void list.refetch(); }}>
                <Icon name="cloud-download" /> Import agents{importable > 0 ? ` (${importable})` : ''}
              </button>
            )}
            {canManage && <button type="button" className="btn" onClick={() => setEditing({ agent: null })}><Icon name="add" /> New agent</button>}
          </>
        ) : undefined}
      />

      {editBlocked && (
        <div className="settings-toast settings-toast--warn edit-note" role="note">
          <Icon name="info" /> <span>{editBlocked}</span>
        </div>
      )}
      <SharedPolicy kind="agent" tools={tools} />
      {/* An empty list is normal for agents: a failed refresh keeps the last answer and says so. */}
      {list.error !== null && list.result !== null && !listFailed && (
        <div className="settings-toast settings-toast--warn edit-note" role="note">
          <Icon name="warning" /> <span>The list could not be refreshed: {list.error}</span>
        </div>
      )}

      {canManage && importable > 0 && (
        <div className="settings-toast edit-note agent-found-note" role="note">
          <Icon name="info" />
          <span>{importable === 1 ? 'Ax found 1 agent file' : `Ax found ${importable} agent files`} on this computer that it does not manage yet.</span>
          <button type="button" className="btn btn-secondary btn-sm" onClick={() => setImportOpen(true)}>Show {importable === 1 ? 'it' : 'them'}</button>
        </div>
      )}

      {!canList ? (
        <PageCard>
          <PageEmpty title="Could not load the agents">
            <span>This needs an Ax version that lists agents. Restart the server on the newest version.</span>
          </PageEmpty>
        </PageCard>
      ) : (
        <>
          <div className="stat-strip" aria-label="Agents in numbers">
            <Stat label="total" value={counts.total} />
            <Stat label="on" value={counts.enabled} />
            <Stat label="off" value={counts.disabled} />
            <Stat label="IDE file conflicts" value={counts.conflicts} tone={counts.conflicts > 0 ? 'danger' : undefined} />
            {list.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
          </div>

          <div className="master-detail">
            <PageCard className="master">
              <div className="filter-stack">
                <div className="search-field">
                  <Icon name="search" />
                  <input
                    type="search"
                    className="search-input"
                    placeholder="Filter agents by name, model or tool"
                    aria-label="Filter agents"
                    value={text}
                    onChange={(e) => setText(e.target.value)}
                    onKeyDown={(e) => { if (e.key === 'ArrowDown') { e.preventDefault(); move(selectedName ? 1 : 0); } }}
                  />
                </div>
                <div className="filter-row">
                  <Segmented label="State" value={shownState} options={STATES} onChange={setState} render={(v) => (v === 'all' ? 'On & off' : v === 'enabled' ? 'On' : 'Off')} />
                </div>
              </div>

              {list.loading ? (
                <Skeleton lines={6} />
              ) : listFailed || (list.error !== null && list.result === null) ? (
                <PageEmpty title="Could not load the agents">
                  <span>{list.result?.text || list.error}</span>
                  <span>This needs an Ax version that lists agents.</span>
                  <button type="button" className="btn btn-secondary btn-sm" onClick={() => void list.refetch()}>Try again</button>
                </PageEmpty>
              ) : agents.length === 0 ? (
                <PageEmpty title="No agents yet">
                  <span>{canManage ? 'Make one with New agent, or bring in the agent files you already have with Import agents.' : 'This project has no agent definitions.'}</span>
                </PageEmpty>
              ) : shown.length === 0 ? (
                <PageEmpty title="No agents match these filters.">
                  <button type="button" className="btn btn-subtle btn-sm" onClick={() => { setText(''); setState('all'); }}>Clear filters</button>
                </PageEmpty>
              ) : (
                // A list of rows, each with an open button and, beside it, the switch: a switch inside a
                // listbox option is a control inside a control (axe nested-interactive, SPEC-07 row 10).
                <ul ref={listRef} className="policy-list" aria-label="Agents" key={shownState}>
                  {shown.map((agent, index) => {
                    const selected = agent.name === selectedName;
                    return (
                      <li
                        key={agent.name}
                        className={`policy-row${agent.enabled ? '' : ' policy-row--off'}${selected ? ' policy-row--selected' : ''}`}
                        style={{ animationDelay: `${Math.min(index, 14) * 16}ms` }}
                        onClick={(e) => { if (!(e.target as HTMLElement).closest('.policy-switch')) nav.setItem(agent.name); }}
                        onContextMenu={(e) => context.openAt(e, `Actions for ${agent.name}`, menuOf(agent), (id) => runMenu(agent, id))}
                      >
                        <button
                          type="button"
                          className="policy-row-open"
                          data-id={agent.name}
                          aria-current={selected ? 'true' : undefined}
                          aria-haspopup="menu"
                          tabIndex={selected || (!shown.some((s) => s.name === selectedName) && agent.name === firstShown) ? 0 : -1}
                          onClick={(e) => { e.stopPropagation(); nav.setItem(agent.name); }}
                          onKeyDown={(e) => {
                            if (context.openByKey(e, `Actions for ${agent.name}`, menuOf(agent), (id) => runMenu(agent, id))) return;
                            if (e.key === 'ArrowDown') { e.preventDefault(); move(1, agent.name); }
                            else if (e.key === 'ArrowUp') { e.preventDefault(); move(-1, agent.name); }
                          }}
                        >
                          <span className="policy-row-main">
                            <span className="policy-row-title mono">{agent.name}</span>
                            {agent.description && <span className="policy-row-sub">{agent.description}</span>}
                          </span>
                          <span className="policy-row-badges">
                            <Badge icon="folder" label="project" />
                            {agent.shadowedBy && <Badge icon="warning" label="shadowed by your personal agent" tone="warn" />}
                            {agent.model && <Badge icon="symbol-misc" label={agent.model} />}
                            <ExportBadge agent={agent} />
                          </span>
                        </button>
                        {canManage && (
                          <span className="policy-switch">
                            <Switch checked={agent.enabled} label={`${agent.name} ${agent.enabled ? 'on' : 'off'}`} onChange={(v) => request(agent, v)} />
                          </span>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )}
            </PageCard>

            <div className="detail">
              {selected ? (
                <Detail
                  key={selected.name}
                  agent={selected}
                  canManage={canManage}
                  onEdit={() => setEditing({ agent: selected })}
                  onDuplicate={orchTool && orchOn ? () => setDuplicating(selected.name) : null}
                  onRemove={() => setRemoving(selected)}
                  onToggle={(v) => request(selected, v)}
                  onClose={() => nav.setItem(null)}
                  orchTool={orchTool}
                  orchOn={orchOn}
                />
              ) : selectedPrivate ? (
                <PrivateDetail
                  key={selectedPrivate.name}
                  agent={selectedPrivate}
                  canManage={canManage}
                  onToggle={(enabled) => void changePrivate(selectedPrivate, { action: 'set_enabled', enabled }, `${selectedPrivate.name} is ${enabled ? 'on' : 'off'}.`)}
                  onRemove={() => void changePrivate(selectedPrivate, { action: 'delete' }, `${selectedPrivate.name} is deleted; its file is backed up.`).then((ok) => { if (ok) nav.setItem(null); })}
                  onClose={() => nav.setItem(null)}
                />
              ) : selectedGlobal ? (
                <GlobalDetail key={selectedGlobal} id={selectedGlobal} orchTool={orchTool} orchOn={orchOn} onClose={() => nav.setItem(null)} />
              ) : (
                <PageCard className="detail-empty">
                  <div className="detail-placeholder">
                    <Icon name="hubot" />
                    <p>Choose an agent to read it{canManage ? ', switch it off or change it' : ''}.</p>
                    <p className="hint"><kbd>↑</kbd> <kbd>↓</kbd> move · <kbd>⌘K</kbd> jump anywhere</p>
                  </div>
                </PageCard>
              )}
              {privateAgents.length > 0 && (
                <PageCard title="Personal agents" description="Yours only, in every project: ~/.ax/private_policy/agents. Never part of this project or its repository.">
                  <VirtualItems items={privateAgents} what="agents">{(shown) => (<ul className="policy-list" aria-label="Personal agents">
                    {shown.map((agent) => (
                      <li key={agent.name} className={`policy-row${agent.enabled ? '' : ' policy-row--off'}${selectedPrivate?.name === agent.name ? ' policy-row--selected' : ''}`}>
                        <button type="button" className="policy-row-main btn-reset" aria-current={selectedPrivate?.name === agent.name ? 'true' : undefined} onClick={() => nav.setItem(`${PRIVATE_PREFIX}${agent.name}`)}>
                          <span className="policy-row-title mono">{agent.name}</span>
                          {agent.description && <span className="policy-row-sub">{agent.description}</span>}
                        </button>
                        <span className="policy-row-badges">
                          <Badge icon="person" label="personal" />
                          {agent.shadows && <Badge icon="warning" label="shadows a project agent" tone="warn" />}
                          {!agent.enabled && <Badge icon="circle-slash" label="off" />}
                        </span>
                      </li>
                    ))}
                  </ul>)}</VirtualItems>
                </PageCard>
              )}
              {globalList.length > 0 && (
                <PageCard title="Global agents" description="Shared by every project on this machine. They are changed on the machine (ax agent …); from here they can be read and run.">
                  <VirtualItems items={globalList} what="agents">{(shown) => (<ul className="policy-list" aria-label="Global agents">
                    {shown.map((agent) => (
                      <li key={agent.id} className="policy-row">
                        <button type="button" className="policy-row-main btn-reset" onClick={() => nav.setItem(`${GLOBAL}${agent.id}`)}>
                          <span className="policy-row-title mono">{agent.id}</span>
                          <span className="policy-row-sub">{agent.name}{agent.version !== null ? `, v${agent.version}` : ''}</span>
                        </button>
                        <Badge icon="globe" label="global" />
                        <Badge icon={agent.status === 'enabled' ? 'pass' : 'circle-slash'} label={agent.status.replace(/_/g, ' ') || 'unknown'} tone={agent.status === 'enabled' ? 'ok' : undefined} />
                      </li>
                    ))}
                  </ul>)}</VirtualItems>
                </PageCard>
              )}
              {problems.length > 0 && (
                <PageCard title="Files Ax could not use" description="Ax leaves these as they are. An agent indexed from one of them earlier stays as it was until the file is fixed.">
                  <VirtualItems items={problems} what="files">{(shown) => (<ul className="policy-list" aria-label="Files Ax could not use">
                    {shown.map((problem) => (
                      <li key={problem.path} className="policy-row">
                        <span className="policy-row-main">
                          <span className="policy-row-title mono">{problem.path}</span>
                          <span className="policy-row-sub">{problem.reason}</span>
                        </span>
                        <Badge icon="warning" label="not used" tone="warn" />
                      </li>
                    ))}
                  </ul>)}</VirtualItems>
                </PageCard>
              )}
              {unmanaged.length > 0 && (
                <PageCard title="Found in the IDE folder" description="Files in .claude/agents that Ax does not manage. Import copies one into policy and makes Ax its owner; the file itself is not changed.">
                  <VirtualItems items={unmanaged} what="files">{(shown) => (<ul className="policy-list" aria-label="Files Ax does not manage">
                    {shown.map((file) => (
                      <li key={file.name} className="policy-row">
                        <span className="policy-row-main">
                          <span className="policy-row-title mono">{file.name}</span>
                          <span className="policy-row-sub mono">{file.path}</span>
                        </span>
                        {canManage && (
                          <button type="button" className="btn btn-secondary btn-sm" disabled={importing !== null} onClick={() => void bringIn(file)}>
                            {importing === file.name ? <span className="spinner" /> : <Icon name="cloud-download" />} Import
                          </button>
                        )}
                      </li>
                    ))}
                  </ul>)}</VirtualItems>
                </PageCard>
              )}
            </div>
          </div>
        </>
      )}

      {editing && (
        <StructuredAgentEditor
          name={editing.agent?.name ?? null}
          taken={agents.map((agent) => agent.name)}
          defaultMaxCostUsd={defaultMaxCostUsd}
          orchTool={orchTool}
          orchOn={orchOn}
          onClose={() => setEditing(null)}
          onSaved={(name, answer) => {
            setEditing(null);
            const conflict = conflictOf(answer);
            if (conflict) toast('err', `${name} is saved, but the IDE file was not changed: ${conflict}`);
            else toast('ok', `${name} is saved.`);
            store.invalidate(['ax_agents', 'ax_orchestration', 'ax_policy_manage']);
            nav.setItem(name);
          }}
          onRestored={(name, from, answer) => {
            setEditing(null);
            const version = answer && typeof answer === 'object' && 'version' in answer ? String((answer as { version: unknown }).version) : '?';
            toast('ok', `${name}: v${from} is restored as v${version}.`);
            store.invalidate(['ax_agents', 'ax_orchestration', 'ax_policy_manage']);
          }}
        />
      )}
      {switchingOff && (
        <ConfirmDialog
          title={`Switch ${switchingOff.name} off?`}
          message={`Its schedules stop starting runs until it is switched on again${switchingOff.exportState === 'written' ? `, and ${switchingOff.exportPath} is removed, so Claude Code no longer reads it` : ''}.`}
          confirmLabel="Switch off"
          onCancel={() => setSwitchingOff(null)}
          busy={switchOnce.busy}
          onConfirm={() => void switchOnce.run(async () => { await toggle(switchingOff, false); setSwitchingOff(null); })}
        />
      )}
      {importOpen && (
        <ImportAgentsDialog
          found={found}
          taken={agents.map((agent) => agent.name)}
          refreshing={list.refreshing || list.loading}
          onRefresh={() => void list.refetch()}
          onImport={bringInFound}
          onClose={() => setImportOpen(false)}
        />
      )}
      {fromTemplate && (
        <TemplatesDialog
          taken={agents.map((agent) => agent.name)}
          defaultRuntime={machine.defaultRuntime}
          onClose={() => setFromTemplate(false)}
          onInstalled={(id, customize) => {
            setFromTemplate(false);
            toast('ok', `${id} is installed, off.`);
            store.invalidate(['ax_agents', 'ax_orchestration', 'ax_policy_manage']);
            nav.setItem(id);
            // Customize: install, then open the new agent in the editor (SPEC-08 U7).
            if (customize) setEditing({ agent: { name: id } as AgentItem });
          }}
        />
      )}
      {duplicating && (
        <DuplicateDialog
          id={duplicating}
          taken={agents.map((agent) => agent.name)}
          onClose={() => setDuplicating(null)}
          onDuplicated={(newId) => {
            setDuplicating(null);
            toast('ok', `${newId} is a copy of ${duplicating}, off.`);
            store.invalidate(['ax_agents', 'ax_orchestration', 'ax_policy_manage']);
            nav.setItem(newId);
          }}
        />
      )}
      {context.menu}
      {removing && (
        <ConfirmDialog
          title={`Delete ${removing.name}?`}
          message={`The agent is removed from this project${removing.exportState === 'written' ? `, and so is ${removing.exportPath}` : ''}. This cannot be undone from here.`}
          confirmLabel="Delete"
          onCancel={() => setRemoving(null)}
          onConfirm={() => void remove(removing)}
        />
      )}
    </PageShell>
  );
}

function Stat({ label, value, tone }: { label: string; value: number; tone?: 'danger' | undefined }) {
  return (
    <span className={`stat${tone ? ` stat--${tone}` : ''}`}>
      <span className="stat-value num">{value}</span>
      <span className="stat-label">{label}</span>
    </span>
  );
}

function AgentTabs({ value, onChange }: { value: AgentPageTab; onChange: (tab: AgentPageTab) => void }) {
  return <Segmented label="Agent" value={value} options={AGENT_PAGE_TABS} onChange={onChange} />;
}

function Detail({ agent, canManage, onEdit, onDuplicate, onRemove, onToggle, onClose, orchTool, orchOn }: {
  agent: AgentItem;
  canManage: boolean;
  onEdit: () => void;
  /** Offered while the module is on: a copy is an orchestration action. */
  onDuplicate: (() => void) | null;
  onRemove: () => void;
  onToggle: (enabled: boolean) => void;
  onClose: () => void;
  orchTool: boolean;
  orchOn: boolean;
}) {
  const [tab, setTab] = useState<AgentPageTab>('Definition');
  const [source, setSource] = useState(false);
  const full = useQuery('ax_policy_manage', source && canManage ? { kind: 'agent', action: 'get', id: agent.name } : null);
  const item = (full.result?.structuredContent as { item?: { frontmatter?: unknown; body?: unknown } } | null | undefined)?.item;
  // The list has no bodies; one agent is loaded with its text.
  const one = useQuery('ax_agents', { name: agent.name }, { maxAgeMs: 60_000 });
  // A failed read is said with the server's words and Try again, never as "No text." (N15).
  const text = (shown: (body: string) => ReactNode) => (
    <QueryView query={one} what={`the text of ${agent.name}`} empty={<p className="hint">{agent.name} has no instructions yet{canManage ? '; Edit adds them' : ''}.</p>} lines={8} options={AGENT_TEXT}>
      {(data) => shown(agentBody(data))}
    </QueryView>
  );
  return (
    <PageCard className="detail-card">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title mono">{agent.name}</h2>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        {agent.description && <p className="hint">{agent.description}</p>}
        <div className="detail-badges">
          <Badge icon={agent.enabled ? 'pass' : 'circle-slash'} label={agent.enabled ? 'on' : 'off'} tone={agent.enabled ? 'ok' : undefined} />
          <Badge icon="folder" label={agent.scope} />
          {agent.model && <Badge icon="symbol-misc" label={agent.model} />}
          {agent.maxTurns !== null && <Badge icon="info" label={`max ${agent.maxTurns} turns`} />}
          <ExportBadge agent={agent} />
        </div>
        {agent.tools.length > 0 && (
          <dl className="detail-meta">
            <dt>Tools</dt><dd>{agent.tools.map((x) => <span key={x} className="chip mono">{x}</span>)}</dd>
          </dl>
        )}
        {agent.exportState === 'conflict' && (
          <p className="policy-readonly" role="note"><Icon name="warning" /> {agent.exportReason || `${agent.exportPath} is not managed by Ax.`}</p>
        )}
        {agent.exportState === 'written' && <p className="hint">Written to <span className="mono">{agent.exportPath}</span>.</p>}
        {agent.exportState === 'none' && agent.exportReason && <p className="hint">Not written to the IDE folder: {agent.exportReason}.</p>}
        {canManage && (
          <div className="detail-actions">
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => onToggle(!agent.enabled)}>
              <Icon name={agent.enabled ? 'circle-slash' : 'pass'} /> {agent.enabled ? 'Switch off' : 'Switch on'}
            </button>
            <button type="button" className="btn btn-secondary btn-sm" onClick={onEdit}><Icon name="edit" /> Edit</button>
            {onDuplicate && <button type="button" className="btn btn-secondary btn-sm" onClick={onDuplicate}><Icon name="copy" /> Duplicate</button>}
            <button type="button" className="btn btn-subtle--remove btn-sm" onClick={onRemove}><Icon name="trash" /> Delete</button>
          </div>
        )}
      </div>
      <div className="detail-body">
        <AgentTabs value={tab} onChange={setTab} />
        {/* Mounted on every tab: an open run settings draft stays when Definition is opened. */}
        <AgentRunTabs id={agent.name} tab={tab} tool={orchTool} module={orchOn} global={false} />
        {tab === 'Definition' && (
          <>
            <div className="orch-facts orch-facts--end">
              <button type="button" className="btn btn-secondary btn-sm" aria-pressed={source} onClick={() => setSource((v) => !v)}>{source ? 'Show text' : 'Show source'}</button>
            </div>
            {!source ? text((body) => <Markdown text={body} />)
              : !canManage ? <><p className="hint">The fields of the source need the admin grant, which this key does not have; this is its text.</p>{text((body) => <Code className="orch-log" aria-label="Source" text={body} language="yaml" />)}</>
                : (
                  <QueryView query={full} what={`the source of ${agent.name}`} empty="" lines={8}>
                    {() => <Code className="orch-log" aria-label="Source" text={agentSource(item?.frontmatter, typeof item?.body === 'string' ? item.body : '')} language="yaml" />}
                  </QueryView>
                )}
          </>
        )}
      </div>
    </PageCard>
  );
}

/** A personal agent (T-015): its text, its scope, the project agent it shadows and its host copies. */
function PrivateDetail({ agent, canManage, onToggle, onRemove, onClose }: {
  agent: PrivateAgentItem;
  canManage: boolean;
  onToggle: (enabled: boolean) => void;
  onRemove: () => void;
  onClose: () => void;
}) {
  const one = useQuery('ax_agents', { name: agent.name, scope: 'private_user' }, { maxAgeMs: 60_000 });
  return (
    <PageCard className="detail-card">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title mono">{agent.name}</h2>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        {agent.description && <p className="hint">{agent.description}</p>}
        <div className="detail-badges">
          <Badge icon={agent.enabled ? 'pass' : 'circle-slash'} label={agent.enabled ? 'on' : 'off'} tone={agent.enabled ? 'ok' : undefined} />
          <Badge icon="person" label="personal (private_user)" />
          {agent.model && <Badge icon="symbol-misc" label={agent.model} />}
        </div>
        <p className="hint">Kept in <span className="mono">{agent.path}</span>.</p>
        {agent.shadows && (
          <p className="policy-readonly" role="note"><Icon name="warning" /> This project has an agent with the same name. For you this personal agent wins; compare the two and keep one.</p>
        )}
        {agent.hostCopies.length === 0 && <p className="hint">No host copy: add <span className="mono">exportTo: [copilot]</span> to give GitHub Copilot one.</p>}
        {agent.hostCopies.map((copy) => {
          const note = hostCopyNote(copy);
          return note.tone === 'warn'
            ? <p key={copy.path} className="policy-readonly" role="note"><Icon name="warning" /> {note.text}</p>
            : <p key={copy.path} className="hint">{note.text}</p>;
        })}
        {canManage && (
          <div className="detail-actions">
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => onToggle(!agent.enabled)}>
              <Icon name={agent.enabled ? 'circle-slash' : 'pass'} /> {agent.enabled ? 'Switch off' : 'Switch on'}
            </button>
            <button type="button" className="btn btn-subtle--remove btn-sm" onClick={onRemove}><Icon name="trash" /> Delete</button>
          </div>
        )}
      </div>
      <div className="detail-body">
        <QueryView query={one} what={`the text of ${agent.name}`} empty={<p className="hint">{agent.name} has no instructions yet.</p>} lines={8} options={AGENT_TEXT}>
          {(data) => <Markdown text={agentBody(data)} />}
        </QueryView>
      </div>
    </PageCard>
  );
}

/** A global agent: what it is and its runs; no change from here (SPEC-05 X18). */
function GlobalDetail({ id, orchTool, orchOn, onClose }: { id: string; orchTool: boolean; orchOn: boolean; onClose: () => void }) {
  const [tab, setTab] = useState<AgentPageTab>('Definition');
  const query = useQuery('ax_orchestration', tab === 'Definition' && orchTool && orchOn ? { action: 'agent', id } : null);
  return (
    <PageCard className="detail-card">
      <div className="detail-head">
        <div className="detail-title-row">
          <h2 className="detail-title mono">{id}</h2>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        <div className="detail-badges"><Badge icon="globe" label="global" /></div>
        <p className="hint" role="note">Global agents are changed on the machine (ax agent …). From here they can be read and run.</p>
      </div>
      <div className="detail-body">
        <AgentTabs value={tab} onChange={setTab} />
        {/* A global agent lives in the orchestration store: without the tool or the module, every tab says why. */}
        {tab !== 'Definition' || runTabsState({ tool: orchTool, module: orchOn }) !== 'on' ? <AgentRunTabs id={id} tab={tab === 'Definition' ? 'Run' : tab} tool={orchTool} module={orchOn} global /> : (
          <QueryView query={query} what={`the definition of ${id}`} empty="" lines={8}>
            {(value) => {
              const definition = ((value ?? {}) as { agent?: { definition?: unknown } }).agent?.definition ?? null;
              return <Code className="orch-log" aria-label="Source" text={JSON.stringify(definition, null, 2)} language="json" />;
            }}
          </QueryView>
        )}
      </div>
    </PageCard>
  );
}

