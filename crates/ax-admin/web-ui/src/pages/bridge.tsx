import { Fragment, useMemo, useState } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import JsonTree from '../components/JsonTree';
import SessionLink from '../components/SessionLink';
import {
  MOVE_STATES, approvalBadge, canDecide, decisionArgs, decisionLine, decisionsOf, findingTone, parseOverview, parseThread, stateTone,
  type Decision, type Message, type Overview, type SessionRef, type Task,
} from '../bridgeModel';
import type { PageId } from '../pages';
import { useNavigation, useQuery, useToast } from '../store/hooks';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import { VirtualItems } from '../ui/VirtualList';
import { useSessionLinks } from '../useSessionLinks';
import { Problem, useAccess } from './settingsAccess';
import { UI_LOCALE } from '../locale.ts';
import '../styles/pages/settings.css';
import '../styles/pages/bridge.css';

const TOOL = 'ax_bridge_admin';
const OVERVIEW_ARGS = { action: 'overview', limit: 300 };
const REFRESH_MS = 15_000;

function when(iso: string | null): string {
  if (!iso) return '–';
  const t = Date.parse(iso);
  return Number.isNaN(t) ? iso : new Date(t).toLocaleString(UI_LOCALE);
}

function Stat({ value, label, tone }: { value: number; label: string; tone?: 'warn' | 'ok' | undefined }) {
  return (
    <span className={`stat${tone ? ` stat--${tone}` : ''}`}>
      <span className="stat-value num">{value.toLocaleString('en-US')}</span>
      <span className="stat-label">{label}</span>
    </span>
  );
}

function Sessions({ sessions, onOpen }: { sessions: readonly SessionRef[]; onOpen: ((id: string) => void) | null }) {
  if (sessions.length === 0) return <span className="hint">no session recorded</span>;
  return (
    <span className="bridge-sessions">
      {sessions.map((s) => (
        <span key={`${s.agent}:${s.sessionId}`} className="bridge-session">
          <span className="hint">{s.agent}</span>
          <SessionLink id={s.sessionId} max={24} onOpen={onOpen ? () => onOpen(s.sessionId) : null} />
        </span>
      ))}
    </span>
  );
}

function DecisionList({ decisions }: { decisions: readonly Decision[] }) {
  if (decisions.length === 0) return <p className="hint">No decision yet.</p>;
  return (
    // fixed-list: the decisions of one task, a handful at most
    <ul className="bridge-decisions">
      {decisions.map((d) => (
        <li key={d.messageId} className={d.countsAsUser ? '' : 'bridge-decision--foreign'}>
          <Icon name={d.countsAsUser ? (d.type === 'approval.deny' ? 'error' : 'pass') : 'globe'} />
          <span>{decisionLine(d, when)}</span>
        </li>
      ))}
    </ul>
  );
}

// ---------- Deciding ----------

type Ask = { title: string; message: string; confirm: string; args: Record<string, unknown> } | null;

function DecideBlade({ task, onClose, onDone }: { task: Task; onClose: () => void; onDone: () => void }) {
  const { call, busy, error, setError } = useAccess(TOOL);
  const toast = useToast();
  const [reason, setReason] = useState('');
  const send = async (action: 'approve' | 'deny') => {
    const built = decisionArgs(action, { message: task.requestId, task: task.taskId, reason, note: reason });
    if (!built.ok) { setError(built.error); return; }
    const answer = await call(built.args);
    if (answer === null) return;
    toast('ok', action === 'approve' ? `${task.taskId} approved.` : `${task.taskId} denied.`);
    onDone();
    onClose();
  };
  return (
    <Blade
      title={`Decide ${task.taskId}`}
      subtitle={task.title || 'Task request'}
      meta={<><Badge icon="account" label={`${task.requester ?? '?'} → ${task.assignee ?? '?'}`} /><Badge icon="shield" label={task.autonomy ?? 'autonomy unknown'} /></>}
      dirty={reason.trim() !== ''}
      busy={busy}
      what={`the decision on ${task.taskId}`}
      onClose={onClose}
      footer={(close) => (
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn btn-subtle" onClick={close} disabled={busy}>Cancel</button>
          <button type="button" className="btn btn-danger-subtle" disabled={busy} onClick={() => void send('deny')}><Icon name="error" /> Deny</button>
          <button type="button" className="btn" disabled={busy} onClick={() => void send('approve')}><Icon name="pass" /> Approve</button>
        </div>
      )}
    >
      <div className="card-body">
        <Problem message={error} />
        <p className="hint"><Icon name="shield" /> Your decision is written as you, the signed-in user, with the time. It is the only kind of approval that counts on this machine: agents cannot write one, and approvals that arrive from another machine are shown but never counted.</p>
        <label className="admin-field">
          <span className="admin-field-label">Reason (needed to deny) or note</span>
          <textarea className="settings-input bridge-reason" rows={4} maxLength={2000} value={reason} onChange={(e) => setReason(e.target.value)} placeholder="Why" />
        </label>
      </div>
    </Blade>
  );
}

function TaskBlade({ task, overview, onClose, onDone, toSession }: {
  task: Task; overview: Overview; onClose: () => void; onDone: () => void; toSession: ((id: string) => void) | null;
}) {
  const thread = useQuery(TOOL, task.threadId ? { action: 'thread', thread: task.threadId } : null, { maxAgeMs: 5_000 });
  const detail = parseThread(thread.result?.structuredContent);
  const { call, busy, error } = useAccess(TOOL);
  const toast = useToast();
  const [state, setState] = useState<string>('');
  const [reason, setReason] = useState('');
  const [ask, setAsk] = useState<Ask>(null);
  const [deciding, setDeciding] = useState(false);
  const decisions = decisionsOf(task, detail?.decisions ?? overview.decisions);
  const badge = approvalBadge(task);
  const move = () => {
    const built = decisionArgs('move', { task: task.taskId, state, reason });
    if (!built.ok) { toast('warn', built.error); return; }
    setAsk({ title: `Move ${task.taskId} to ${state}?`, message: 'The task move is written as you and shown to both agents. It is never changed afterwards; a later move replaces its state.', confirm: 'Move', args: built.args });
  };
  const run = async (args: Record<string, unknown>) => {
    const answer = await call(args);
    if (answer === null) return;
    toast('ok', `${task.taskId} moved to ${String(args.state)}.`);
    setState('');
    setReason('');
    onDone();
    void thread.refetch();
  };
  return (
    <Blade
      title={task.taskId}
      subtitle={task.title || 'Task'}
      width="lg"
      meta={<>
        <Badge icon="pulse" label={task.state} tone={stateTone(task.state)} />
        <Badge icon={badge.icon} label={badge.label} tone={badge.tone} />
        <Badge icon="account" label={`${task.requester ?? '?'} → ${task.assignee ?? '?'}`} />
      </>}
      onClose={onClose}
      footer={(close) => (
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn btn-subtle" onClick={close}>Close</button>
          {canDecide(task) && <button type="button" className="btn" onClick={() => setDeciding(true)}><Icon name="shield" /> Approve or deny</button>}
        </div>
      )}
    >
      <div className="card-body bridge-blade">
        <Problem message={error} />
        <h3 className="offline-sub">Approval</h3>
        {decisions.length === 0 && task.approval === 'not needed' ? <p className="hint">This task needs no approval.</p> : <DecisionList decisions={decisions} />}
        <h3 className="offline-sub">Move</h3>
        <div className="bridge-move">
          <select aria-label="New state" className="settings-input select-compact" value={state} onChange={(e) => setState(e.target.value)}>
            <option value="">choose a state</option>
            {MOVE_STATES.map((s) => <option key={s} value={s}>{s}</option>)}
          </select>
          <input aria-label="Reason for the move" className="settings-input" value={reason} maxLength={500} placeholder="Reason (optional)" onChange={(e) => setReason(e.target.value)} />
          <button type="button" className="btn btn-subtle" disabled={busy || state === ''} onClick={move}><Icon name="arrow-right" /> Move</button>
        </div>
        <h3 className="offline-sub">Durable tasks</h3>
        {task.durable.length === 0 ? <p className="hint">None: the assignee accepted without an ax session, or has not accepted yet.</p> : (
          // fixed-list: one durable task per agent that accepted
          <ul className="bridge-decisions">
            {task.durable.map((d) => (
              <li key={`${d.agent}:${d.durableTask}`}>
                <Icon name="checklist" />
                <span className="mono">{d.durableTask}</span>
                <Badge icon="pulse" label={d.state} tone={d.state === 'finished' ? 'ok' : 'info'} />
                <SessionLink id={d.sessionId} max={24} onOpen={toSession ? () => toSession(d.sessionId) : null} />
              </li>
            ))}
          </ul>
        )}
        <h3 className="offline-sub">Thread {task.threadId ?? ''}</h3>
        {detail && <Sessions sessions={detail.sessions} onOpen={toSession} />}
        {thread.loading && <Skeleton lines={3} />}
        {detail && <MessageList messages={detail.messages} />}
      </div>
      {ask && (
        <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.confirm} busy={busy}
          onCancel={() => setAsk(null)} onConfirm={() => { const args = ask.args; setAsk(null); void run(args); }} />
      )}
      {deciding && <DecideBlade task={task} onClose={() => setDeciding(false)} onDone={() => { onDone(); void thread.refetch(); }} />}
    </Blade>
  );
}

// ---------- Lists ----------

function MessageList({ messages }: { messages: readonly Message[] }) {
  const [open, setOpen] = useState<string | null>(null);
  if (messages.length === 0) return <PageEmpty title="No messages" />;
  return (
    <div className="admin-table-wrap bridge-messages">
      <VirtualItems items={messages} what="messages">{(shown) => (
        <table className="admin-table">
          <thead><tr><th className="num">#</th><th>Type</th><th>Thread</th><th>From → to</th><th>Title</th><th>Origin</th><th>Read by</th><th>Created</th></tr></thead>
          <tbody>
            {shown.map((m) => (
              <Fragment key={m.messageId}>
                <tr tabIndex={0} className={`offline-row${open === m.messageId ? ' offline-row--selected' : ''}`} aria-selected={open === m.messageId}
                  onClick={() => setOpen(open === m.messageId ? null : m.messageId)}
                  onKeyDown={(ev) => { if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); setOpen(open === m.messageId ? null : m.messageId); } }}>
                  <td className="num">{m.seq}</td>
                  <td><Badge icon={m.type.startsWith('approval.') || m.type === 'task.move' ? 'shield' : m.type.startsWith('finding.') ? 'bug' : 'mail'} label={m.type} tone={m.priority === 'P1' ? 'warn' : undefined} /></td>
                  <td className="mono">{m.threadId}</td>
                  <td>{m.from} → {m.to}</td>
                  <td className="bridge-title" title={m.title}>{m.title}{m.requiresApproval && <> <Badge icon="warning" label="asks approval" tone="warn" /></>}</td>
                  <td>{m.origin === 'local' ? <Badge icon="device-desktop" label="local" /> : <Badge icon="globe" label={`${m.origin}, not local`} tone="warn" />}</td>
                  <td>{m.readBy.join(', ') || '–'}</td>
                  <td>{when(m.createdAt)}</td>
                </tr>
                {open === m.messageId && (
                  <tr className="bridge-envelope"><td colSpan={8}>{m.envelope ? <JsonTree value={m.envelope} /> : <span className="hint">Open the task for the full envelope.</span>}</td></tr>
                )}
              </Fragment>
            ))}
          </tbody>
        </table>
      )}</VirtualItems>
    </div>
  );
}

function Pending({ overview, onOpen }: { overview: Overview; onOpen: (task: Task) => void }) {
  return (
    <PageCard title="Waiting for your approval" description="Task requests that ask for the user's approval before the agent acts.">
      <div className="card-body">
        {overview.pending.length === 0 ? <p className="hint"><Icon name="pass" /> Nothing waits for you.</p> : (
          // fixed-list: the open approvals, a handful at most
          <ul className="bridge-pending">
            {overview.pending.map((t) => (
              <li key={t.taskId}>
                <span className="mono">{t.taskId}</span>
                <span className="bridge-title">{t.title}</span>
                <span className="hint">{t.requester ?? '?'} → {t.assignee ?? '?'} · {when(t.updatedAt)}</span>
                <button type="button" className="btn" onClick={() => onOpen(t)}><Icon name="shield" /> Decide</button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </PageCard>
  );
}

function Tasks({ overview, selected, onOpen }: { overview: Overview; selected: string | null; onOpen: (task: Task) => void }) {
  return (
    <PageCard title="Tasks" description="Every task's state from its messages. Click a task for its thread, approvals, durable task and Move.">
      <div className="card-body">
        {overview.tasks.length === 0 ? <PageEmpty title="No tasks yet" /> : (
          <div className="admin-table-wrap">
            <VirtualItems items={overview.tasks} what="tasks">{(shown) => (
              <table className="admin-table">
                <thead><tr><th>Task</th><th>Title</th><th>State</th><th>Approval</th><th>From → to</th><th>Updated</th></tr></thead>
                <tbody>
                  {shown.map((t) => {
                    const badge = approvalBadge(t);
                    return (
                      <tr key={t.taskId} tabIndex={0} className={`offline-row${selected === t.taskId ? ' offline-row--selected' : ''}`} aria-selected={selected === t.taskId}
                        onClick={() => onOpen(t)} onKeyDown={(ev) => { if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); onOpen(t); } }}>
                        <td className="mono">{t.taskId}</td>
                        <td className="bridge-title" title={t.title}>{t.title}</td>
                        <td><Badge icon="pulse" label={t.state} tone={stateTone(t.state)} /></td>
                        <td title={t.approvalBy ? `by ${t.approvalBy} · ${when(t.approvalAt)}` : undefined}><Badge icon={badge.icon} label={badge.label} tone={badge.tone} />{t.approvalBy && <span className="hint"> {t.approvalBy}</span>}</td>
                        <td>{t.requester ?? '?'} → {t.assignee ?? '?'}</td>
                        <td>{when(t.updatedAt)}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            )}</VirtualItems>
          </div>
        )}
      </div>
    </PageCard>
  );
}

function Findings({ overview }: { overview: Overview }) {
  return (
    <PageCard title="Findings" description="Reported by finding.report; the newest finding.status sets the state.">
      <div className="card-body">
        {overview.findings.length === 0 ? <PageEmpty title="No findings yet" /> : (
          <div className="admin-table-wrap">
            <VirtualItems items={overview.findings} what="findings">{(shown) => (
              <table className="admin-table">
                <thead><tr><th>Finding</th><th>Title</th><th>State</th><th>Severity</th><th>Version</th><th>Reported by</th><th>Updated</th></tr></thead>
                <tbody>
                  {shown.map((f) => (
                    <tr key={f.findingId}>
                      <td className="mono">{f.findingId}</td>
                      <td className="bridge-title" title={f.title}>{f.title}</td>
                      <td><Badge icon="bug" label={f.state} tone={findingTone(f.state)} /></td>
                      <td>{f.severity ?? '–'}</td>
                      <td>{f.version ?? '–'}</td>
                      <td>{f.reportedBy ?? '–'}</td>
                      <td>{when(f.updatedAt)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}</VirtualItems>
          </div>
        )}
      </div>
    </PageCard>
  );
}

function Threads({ overview, toSession }: { overview: Overview; toSession: ((id: string) => void) | null }) {
  return (
    <PageCard title="Threads" description="Each thread with its participants and the ax sessions they wrote from: open one to see that chat.">
      <div className="card-body">
        {overview.threads.length === 0 ? <PageEmpty title="No threads yet" /> : (
          <div className="admin-table-wrap">
            <VirtualItems items={overview.threads} what="threads">{(shown) => (
              <table className="admin-table">
                <thead><tr><th>Thread</th><th>Started with</th><th className="num">Messages</th><th>Participants</th><th>Sessions</th><th>Updated</th></tr></thead>
                <tbody>
                  {shown.map((t) => (
                    <tr key={t.threadId}>
                      <td className="mono">{t.threadId}</td>
                      <td className="bridge-title" title={t.title}>{t.title}</td>
                      <td className="num">{t.messages}</td>
                      <td>{t.participants.join(', ')}</td>
                      <td><Sessions sessions={t.sessions} onOpen={toSession} /></td>
                      <td>{when(t.updatedAt)}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            )}</VirtualItems>
          </div>
        )}
      </div>
    </PageCard>
  );
}

// ---------- The page ----------

export function BridgePage({ pages }: { pages: readonly PageId[] }) {
  const query = useQuery(TOOL, OVERVIEW_ARGS, { refreshMs: REFRESH_MS });
  const overview = parseOverview(query.result?.structuredContent);
  const nav = useNavigation();
  const links = useSessionLinks(pages, { titles: false });
  const toSession = links.canSession ? links.toSession : null;
  const [deciding, setDeciding] = useState<Task | null>(null);
  const open = useMemo(() => overview?.tasks.find((t) => t.taskId === nav.item) ?? null, [overview, nav.item]);
  const refresh = () => void query.refetch();

  return (
    <PageShell className="page--wide bridge-page">
      <PageHero
        eyebrow="AI Independence"
        title="Agent bridge"
        subtitle="Agents on this machine hand each other tasks, findings and questions through ax. Here you follow every thread and give the approvals only you can give."
        actions={<button type="button" className="btn btn-subtle" onClick={refresh} disabled={query.refreshing}><Icon name="refresh" /> Refresh</button>}
      />
      {query.loading && <PageCard><Skeleton lines={5} /></PageCard>}
      {(query.error || query.result?.isError) && (
        <PageCard><div className="card-body"><Problem message={query.error ?? query.result?.text ?? null} /></div></PageCard>
      )}
      {overview && (
        <>
          <PageCard title="State" description="Counted from the bridge store in usage.db on the machine this connection reaches.">
            <div className="card-body">
              <div className="stat-strip" aria-label="The bridge in numbers">
                <Stat value={overview.pending.length} label="waiting for approval" tone={overview.pending.length > 0 ? 'warn' : 'ok'} />
                <Stat value={overview.tasks.length} label="tasks" />
                <Stat value={overview.findings.length} label="findings" />
                <Stat value={overview.threads.length} label="threads" />
                <Stat value={overview.total ?? overview.messages.length} label="messages" />
              </div>
            </div>
          </PageCard>
          <Pending overview={overview} onOpen={setDeciding} />
          <Tasks overview={overview} selected={nav.item} onOpen={(t) => nav.setItem(t.taskId)} />
          <Findings overview={overview} />
          <Threads overview={overview} toSession={toSession} />
          <PageCard title="Messages" description="The newest messages, newest first. Click one for its envelope.">
            <div className="card-body"><MessageList messages={overview.messages} /></div>
          </PageCard>
        </>
      )}
      {open && overview && (
        <TaskBlade task={open} overview={overview} onClose={() => nav.setItem(null)} onDone={refresh} toSession={toSession} />
      )}
      {deciding && <DecideBlade task={deciding} onClose={() => setDeciding(null)} onDone={refresh} />}
    </PageShell>
  );
}
