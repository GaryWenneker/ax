import { useCallback, useEffect, useMemo, useRef, useState, type FormEvent } from 'react';
import type { Tool } from '../api';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import Markdown from '../components/Markdown';
import {
  agentArgument, agentDraftFrom, agentDraftProblem, agentsFrom, countAgents, exportNote, filterAgents,
  type AgentDraft, type AgentItem, type AgentStateFilter, type UnmanagedAgent,
} from '../policyModel';
import { AGENT_PAGE_TABS, agentSource, globalAgents, runTabsState, type AgentPageTab } from '../agentPageModel';
import { PAGES, type PageId } from '../pages';
import { useNavigation, usePersistentState, useQuery, useStore, useToast } from '../store/hooks';
import { useFirstRow } from '../useFirstRow';
import { useOnce } from '../useOnce';
import { Segmented, Switch } from '../ui/Controls';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { QueryView } from '../components/QueryView';
import { AgentRunTabs } from './agentTabs';
import { AgentEditor } from './orchestrationEditors';

const LIST_ARGS = {};
const STATES: readonly AgentStateFilter[] = ['all', 'enabled', 'disabled'];
const GLOBAL = 'global:';
const NEW_BODY = 'You are ...\n\n## When you are used\n\n## What you do\n\n1. \n';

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
  const [switchingOff, setSwitchingOff] = useState<AgentItem | null>(null);
  const switchOnce = useOnce();
  const editBlocked = canList && !canManage ? 'Changing agents needs a key with the admin grant. This connection can read them.' : null;

  const list = useQuery('ax_agents', canList ? LIST_ARGS : null, { maxAgeMs: 20_000 });
  const { agents, unmanaged, problems } = useMemo(() => agentsFrom(list.result?.structuredContent), [list.result]);
  const listFailed = list.result?.isError === true;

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

  const firstShown = shown[0]?.name;
  return (
    <PageShell className="page--wide page--fill">
      <PageHero
        eyebrow="Shared Intelligence"
        title="Agents"
        subtitle="Agent definitions of this project. An agent that is on is written to .claude/agents, where Claude Code reads it."
        actions={canManage || (orchTool && orchOn) ? (
          <>
            {orchTool && orchOn && <button type="button" className="btn btn-secondary" onClick={() => setFromTemplate(true)}><Icon name="library" /> From a template</button>}
            {canManage && <button type="button" className="btn" onClick={() => setEditing({ agent: null })}><Icon name="add" /> New agent</button>}
          </>
        ) : undefined}
      />

      {editBlocked && (
        <div className="settings-toast settings-toast--warn edit-note" role="note">
          <Icon name="info" /> <span>{editBlocked}</span>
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
              ) : listFailed || (list.error && agents.length === 0) ? (
                <PageEmpty title="Could not load the agents">
                  <span>{list.result?.text || list.error}</span>
                  <span>This needs an Ax version that lists agents.</span>
                  <button type="button" className="btn btn-secondary btn-sm" onClick={() => void list.refetch()}>Try again</button>
                </PageEmpty>
              ) : agents.length === 0 ? (
                <PageEmpty title="No agents yet">
                  <span>{canManage ? 'Make one with New agent, or import a file found in the IDE folder.' : 'This project has no agent definitions.'}</span>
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
                      >
                        <button
                          type="button"
                          className="policy-row-open"
                          data-id={agent.name}
                          aria-current={selected ? 'true' : undefined}
                          tabIndex={selected || (!shown.some((s) => s.name === selectedName) && agent.name === firstShown) ? 0 : -1}
                          onClick={(e) => { e.stopPropagation(); nav.setItem(agent.name); }}
                          onKeyDown={(e) => {
                            if (e.key === 'ArrowDown') { e.preventDefault(); move(1, agent.name); }
                            else if (e.key === 'ArrowUp') { e.preventDefault(); move(-1, agent.name); }
                          }}
                        >
                          <span className="policy-row-main">
                            <span className="policy-row-title mono">{agent.name}</span>
                            {agent.description && <span className="policy-row-sub">{agent.description}</span>}
                          </span>
                          <span className="policy-row-badges">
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
                  onRemove={() => setRemoving(selected)}
                  onToggle={(v) => request(selected, v)}
                  onClose={() => nav.setItem(null)}
                  orchTool={orchTool}
                  orchOn={orchOn}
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
              {globalList.length > 0 && (
                <PageCard title="Global agents" description="Shared by every project on this machine. They are changed on the machine (ax agent …); from here they can be read and run.">
                  <ul className="policy-list" aria-label="Global agents">
                    {globalList.map((agent) => (
                      <li key={agent.id} className="policy-row">
                        <button type="button" className="policy-row-main btn-reset" aria-label={`Open global agent ${agent.id}`} onClick={() => nav.setItem(`${GLOBAL}${agent.id}`)}>
                          <span className="policy-row-title mono">{agent.id}</span>
                          <span className="policy-row-sub">{agent.name}{agent.version !== null ? `, v${agent.version}` : ''}</span>
                        </button>
                        <Badge icon={agent.status === 'enabled' ? 'pass' : 'circle-slash'} label={agent.status.replace(/_/g, ' ') || 'unknown'} tone={agent.status === 'enabled' ? 'ok' : undefined} />
                      </li>
                    ))}
                  </ul>
                </PageCard>
              )}
              {problems.length > 0 && (
                <PageCard title="Files Ax could not use" description="Ax leaves these as they are. An agent indexed from one of them earlier stays as it was until the file is fixed.">
                  <ul className="policy-list" aria-label="Files Ax could not use">
                    {problems.map((problem) => (
                      <li key={problem.path} className="policy-row">
                        <span className="policy-row-main">
                          <span className="policy-row-title mono">{problem.path}</span>
                          <span className="policy-row-sub">{problem.reason}</span>
                        </span>
                        <Badge icon="warning" label="not used" tone="warn" />
                      </li>
                    ))}
                  </ul>
                </PageCard>
              )}
              {unmanaged.length > 0 && (
                <PageCard title="Found in the IDE folder" description="Files in .claude/agents that Ax does not manage. Import copies one into policy and makes Ax its owner; the file itself is not changed.">
                  <ul className="policy-list" aria-label="Files Ax does not manage">
                    {unmanaged.map((file) => (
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
                  </ul>
                </PageCard>
              )}
            </div>
          </div>
        </>
      )}

      {editing && (
        <EditDialog
          agent={editing.agent}
          taken={agents.map((agent) => agent.name)}
          onClose={() => setEditing(null)}
          onSaved={(name, conflict) => {
            setEditing(null);
            if (conflict) toast('err', `${name} is saved, but the IDE file was not changed: ${conflict}`);
            else toast('ok', `${name} is saved.`);
            store.invalidate(['ax_agents']);
            nav.setItem(name);
          }}
          manage={manage}
          conflictOf={conflictOf}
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
      {fromTemplate && (
        <Dialog variant="drawer" title="New agent from a template or a definition" onClose={() => setFromTemplate(false)}>
          <AgentEditor id={null} onClose={() => { setFromTemplate(false); store.invalidate(['ax_agents']); }} />
        </Dialog>
      )}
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

function Detail({ agent, canManage, onEdit, onRemove, onToggle, onClose, orchTool, orchOn }: {
  agent: AgentItem;
  canManage: boolean;
  onEdit: () => void;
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
  const structured = (one.result && !one.result.isError ? one.result.structuredContent : null) as Record<string, unknown> | null;
  const body = structured && typeof structured.body === 'string' ? structured.body : '';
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
            <div className="orch-facts">
              <button type="button" className="btn btn-subtle btn-sm" aria-pressed={source} onClick={() => setSource((v) => !v)}>{source ? 'Show text' : 'Show source'}</button>
            </div>
            {!source ? (one.loading ? <Skeleton lines={8} /> : body ? <Markdown text={body} /> : <p className="hint">No text.</p>)
              : !canManage ? <><p className="hint">The fields of the source need the admin grant; this is its text.</p><pre className="orch-log" aria-label="Source">{body}</pre></>
                : (
                  <QueryView query={full} what={`the source of ${agent.name}`} empty="" lines={8}>
                    {() => <pre className="orch-log" aria-label="Source">{agentSource(item?.frontmatter, typeof item?.body === 'string' ? item.body : '')}</pre>}
                  </QueryView>
                )}
          </>
        )}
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
              return <pre className="orch-log" aria-label="Source">{JSON.stringify(definition, null, 2)}</pre>;
            }}
          </QueryView>
        )}
      </div>
    </PageCard>
  );
}

function EditDialog({ agent, taken, onClose, onSaved, manage, conflictOf }: {
  agent: AgentItem | null;
  /** Names in use, so a new agent never replaces one without saying so. */
  taken: readonly string[];
  onClose: () => void;
  onSaved: (name: string, conflict: string) => void;
  manage: (args: Record<string, unknown>) => Promise<{ structuredContent: unknown }>;
  conflictOf: (structured: unknown) => string;
}) {
  const [draft, setDraft] = useState<AgentDraft | null>(agent ? null : agentDraftFrom(null, NEW_BODY));
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // An existing agent is loaded in full (text and every key) before editing.
  useEffect(() => {
    if (!agent) return;
    let live = true;
    void manage({ action: 'get', id: agent.name }).then(
      (result) => {
        if (!live) return;
        const got = (result.structuredContent ?? {}) as Record<string, unknown>;
        const full = (got.item ?? {}) as Record<string, unknown>;
        setDraft(agentDraftFrom(full.frontmatter, typeof full.body === 'string' ? full.body : ''));
      },
      (e: unknown) => { if (live) setError(e instanceof Error ? e.message : 'Could not load it'); },
    );
    return () => { live = false; };
  }, [agent, manage]);

  const set = (patch: Partial<AgentDraft>) => { setDraft((d) => (d ? { ...d, ...patch } : d)); setError(null); };
  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!draft) return;
    const problem = agentDraftProblem(draft);
    if (problem) { setError(problem); return; }
    const name = draft.name.trim();
    if (!agent && taken.includes(name)) { setError(`An agent named ${name} already exists. Open it to change it.`); return; }
    setBusy(true);
    try {
      const result = await manage({ action: 'save', item: agentArgument(draft) });
      onSaved(name, conflictOf(result.structuredContent));
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Saving failed');
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog
      variant="drawer"
      title={agent ? `Edit ${agent.name}` : 'New agent'}
      subtitle="Project scope. An agent that is on is written to .claude/agents when that file is absent or was written by Ax."
      onClose={onClose}
      footer={
        <div className="admin-actions admin-actions--end">
          {error && <span className="drawer-error" role="alert">{error}</span>}
          <button type="button" className="btn btn-subtle" onClick={onClose}>Cancel</button>
          <button type="submit" form="agent-editor" className="btn" disabled={busy || !draft}>{busy ? 'Saving…' : 'Save'}</button>
        </div>
      }
    >
      {!draft ? (error ? null : <Skeleton lines={10} />) : (
        <form id="agent-editor" className="drawer-editor" onSubmit={(e) => void save(e)} noValidate>
          <section className="drawer-meta" aria-label="Settings">
            <div className="admin-field">
              <label htmlFor="agent-name">Name <span className="admin-field-hint">(a-z, 0-9 and -)</span></label>
              <input id="agent-name" className="settings-input settings-input--mono" value={draft.name} disabled={agent !== null} onChange={(e) => set({ name: e.target.value })} autoFocus={!agent} />
            </div>
            <div className="admin-field">
              <label htmlFor="agent-model">Model <span className="admin-field-hint">(empty: the IDE's default)</span></label>
              <input id="agent-model" className="settings-input settings-input--mono" value={draft.model} onChange={(e) => set({ model: e.target.value })} />
            </div>
            <div className="admin-field drawer-wide">
              <label htmlFor="agent-description">Description <span className="admin-field-hint">(when to use this agent)</span></label>
              <input id="agent-description" className="settings-input" value={draft.description} onChange={(e) => set({ description: e.target.value })} />
            </div>
            <div className="admin-field">
              <label htmlFor="agent-tools">Tools <span className="admin-field-hint">(comma-separated; empty: all)</span></label>
              <input id="agent-tools" className="settings-input settings-input--mono" value={draft.tools} onChange={(e) => set({ tools: e.target.value })} />
            </div>
            <div className="admin-field">
              <label htmlFor="agent-turns">Max turns <span className="admin-field-hint">(empty: no limit)</span></label>
              <input id="agent-turns" className="settings-input num" inputMode="numeric" value={draft.maxTurns} onChange={(e) => set({ maxTurns: e.target.value })} />
            </div>
            <div className="admin-field drawer-toggles">
              <label className="toggle-line"><Switch checked={draft.enabled} label="On" onChange={(enabled) => set({ enabled })} /> On</label>
            </div>
          </section>
          <section className="drawer-body" aria-label="Instructions">
            <div className="drawer-pane">
              <label htmlFor="agent-body" className="drawer-pane-label">Instructions <span className="admin-field-hint">Markdown</span></label>
              <textarea id="agent-body" className="drawer-textarea" value={draft.body} onChange={(e) => set({ body: e.target.value })} spellCheck />
            </div>
            <div className="drawer-pane drawer-preview" aria-label="Preview">
              <span className="drawer-pane-label">Preview</span>
              <div className="drawer-preview-body"><Markdown text={draft.body} /></div>
            </div>
          </section>
        </form>
      )}
    </Dialog>
  );
}
