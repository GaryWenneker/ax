import { useCallback, useEffect, useState, type FormEvent } from 'react';
import {
  credentialWithheld, parseCandidates, parseInterfaces, parseStatus, primaryArguments, primaryProblem, reach, replicaArguments,
  replicaProblem, shownCredential, stateOf,
  type Candidate, type Interface, type NodeStatus, type PrimaryForm, type ReplicaForm,
} from '../replicationModel';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import { useToast } from '../store/hooks';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { Problem, SecretDialog, useAccess, type Ask } from './settingsAccess';
import { VirtualItems } from '../ui/VirtualList';

const NO_PRIMARY: PrimaryForm = { address: '', port: '', clusterId: '', projectId: '' };
const NO_REPLICA: ReplicaForm = { primaryUrl: '', token: '', port: '', clusterId: '', projectId: '' };

function Advanced({ clusterId, projectId, onCluster, onProject }: { clusterId: string; projectId: string; onCluster: (v: string) => void; onProject: (v: string) => void }) {
  return (
    <details className="acc-more">
      <summary>Advanced</summary>
      <label>Cluster ID<input className="stg-input stg-input--mono" value={clusterId} maxLength={64} spellCheck={false} autoComplete="off" placeholder="made for you when empty" onChange={(e) => onCluster(e.target.value)} /></label>
      <label>Project ID<input className="stg-input stg-input--mono" value={projectId} maxLength={64} spellCheck={false} autoComplete="off" placeholder="made for you when empty" onChange={(e) => onProject(e.target.value)} /></label>
    </details>
  );
}

/** This Ax as a replication Primary or Replica for the project: `ax_replication`. */
export function ThisNodeCard() {
  const { call, busy, error, setError, environment } = useAccess('ax_replication');
  const toast = useToast();
  const [status, setStatus] = useState<NodeStatus | null>(null);
  const [form, setForm] = useState<'primary' | 'replica' | null>(null);
  const [primary, setPrimary] = useState<PrimaryForm>(NO_PRIMARY);
  const [replica, setReplica] = useState<ReplicaForm>(NO_REPLICA);
  const [interfaces, setInterfaces] = useState<Interface[]>([]);
  const [candidates, setCandidates] = useState<Candidate[] | null>(null);
  const [searching, setSearching] = useState(false);
  const [formProblem, setFormProblem] = useState<string | null>(null);
  const [secret, setSecret] = useState<{ title: string; value: string } | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);

  const apply = useCallback(async (args: Record<string, unknown>, done?: string) => {
    const answer = await call(args);
    if (answer === null) return null;
    const parsed = parseStatus(answer);
    if (parsed) setStatus(parsed);
    if (done) toast('ok', done);
    return answer;
  }, [call, toast]);
  useEffect(() => { void apply({}); }, [apply]);

  const open = (which: 'primary' | 'replica') => {
    setError(null);
    setFormProblem(null);
    setCandidates(null);
    setForm(which);
    if (which === 'primary') void call({ action: 'interfaces' }).then((answer) => setInterfaces(parseInterfaces(answer).filter((i) => !i.loopback)));
  };
  const close = () => {
    setForm(null);
    // The Primary's credential does not stay in the page.
    setReplica(NO_REPLICA);
  };

  const started = (answer: unknown, title: string) => {
    close();
    setPrimary(NO_PRIMARY);
    const credential = shownCredential(answer);
    if (credential) setSecret({ title, value: credential });
    else toast('ok', credentialWithheld(answer) ? 'Replication started. Its credential can be read with an admin connection.' : 'Replication started.');
  };
  const submitPrimary = async (event: FormEvent) => {
    event.preventDefault();
    const problem = primaryProblem(primary);
    setFormProblem(problem);
    if (problem) return;
    const answer = await apply(primaryArguments(primary));
    if (answer !== null) started(answer, 'Replication credential of this Primary');
  };
  const submitReplica = (event: FormEvent) => {
    event.preventDefault();
    const problem = replicaProblem(replica);
    setFormProblem(problem);
    if (problem) return;
    const args = replicaArguments(replica);
    setAsk({
      title: 'Connect this project as a replica?',
      message: `The memories, rules and skills of the Primary at ${replica.primaryUrl.trim()} are applied to this project on ${environment}, and kept up to date from then on. The first sync can take a few minutes.`,
      label: 'Connect as a replica',
      run: async () => {
        const answer = await apply(args);
        if (answer !== null) started(answer, '');
      },
    });
  };
  const discover = async () => {
    setSearching(true);
    const answer = await call({ action: 'discover' });
    setSearching(false);
    if (answer !== null) setCandidates(parseCandidates(answer));
  };
  const restart = (current: NodeStatus) => {
    const s = current.settings;
    if (!s) return;
    void apply({
      action: 'start', role: s.role, port: s.port,
      ...(s.advertise ? { advertise: s.advertise } : {}),
      ...(s.clusterId ? { cluster_id: s.clusterId } : {}),
      ...(s.projectId ? { project_id: s.projectId } : {}),
      ...(s.primaryUrl ? { primary_url: s.primaryUrl } : {}),
    }, 'Replication started.');
  };
  const reveal = async () => {
    const credential = shownCredential(await call({ action: 'credential' }));
    if (credential) setSecret({ title: 'Replication credential of this node', value: credential });
  };

  const settings = status?.settings ?? null;
  const state = status ? stateOf(status) : null;
  const replicaOnly = 'Connecting as a replica needs a connection with the admin grant.';
  return (
    <div className="acc-card acc-node" data-testid="this-node">
      <div className="acc-card-head">
        <div className="acc-card-title">
          <h3>This node</h3>
          <p>{!status ? 'The Ax behind this environment, for this project.' : settings ? `${settings.role === 'primary' ? 'Primary' : 'Replica'} · ${reach(settings)}` : 'Replication is not set up for this project.'}</p>
        </div>
        {state && <Badge icon={state.icon} label={state.label} tone={state.tone} />}
      </div>
      {!form && <Problem message={error} />}
      {status?.problem && <Problem message={status.problem} />}
      {!status ? (error ? null : <div className="stg-loading" role="status"><span className="stg-spinner" aria-hidden="true" /> Loading this node…</div>) : !settings ? (
        <>
          <p className="acc-meta">A Primary shares the memories, rules and skills of this project with other Ax machines. A Replica follows a Primary. The service runs on that machine and keeps running when this page closes.</p>
          <div className="acc-actions">
            <button type="button" className="stg-btn stg-btn--primary" disabled={busy} onClick={() => open('primary')}><Icon name="broadcast" /> Make this a Primary</button>
            <button type="button" className="stg-btn" disabled={busy || !status.can.replica} title={status.can.replica ? undefined : replicaOnly} onClick={() => open('replica')}><Icon name="cloud-download" /> Connect as a Replica</button>
          </div>
        </>
      ) : (
        <>
          <dl className="acc-facts">
            <div><dt>Cluster</dt><dd><code>{settings.clusterId || 'unknown'}</code></dd></div>
            <div><dt>Project ID</dt><dd><code>{settings.projectId || 'unknown'}</code></dd></div>
            {settings.role === 'primary'
              ? <div><dt>Replicas connected</dt><dd>{status.activeReplicas}</dd></div>
              : <div><dt>Last sync</dt><dd>{status.sync ? status.sync.split('_').join(' ') : 'not yet'}</dd></div>}
            <div><dt>In this project</dt><dd>{status.counts.memories} memories · {status.counts.rules} rules · {status.counts.skills} skills</dd></div>
          </dl>
          <p className="acc-meta">This is for this project on the machine behind {environment}. The service runs there and keeps running when this page closes.</p>
          {busy && !status.running && <div className="stg-loading" role="status"><span className="stg-spinner" aria-hidden="true" /> Working… a first sync can take a few minutes.</div>}
          <div className="acc-actions">
            {status.running
              ? <button type="button" className="stg-btn" disabled={busy} onClick={() => setAsk({ title: 'Stop replication?', message: `This project on ${environment} stops exchanging knowledge with the other nodes until it is started again. Settings and credential are kept.`, label: 'Stop replication', run: async () => { await apply({ action: 'stop' }, 'Replication stopped.'); } })}>Stop</button>
              : <button type="button" className="stg-btn stg-btn--primary" disabled={busy || (settings.role === 'replica' && !status.can.replica)} title={settings.role === 'replica' && !status.can.replica ? replicaOnly : undefined} onClick={() => restart(status)}>Start</button>}
            <button type="button" className="stg-btn" disabled={busy || !status.can.credential} title={status.can.credential ? undefined : 'Reading the credential needs a connection with the admin grant.'} onClick={() => void reveal()}><Icon name="key" /> Show credential</button>
            <span className="acc-spacer" />
            <button type="button" className="stg-btn stg-btn--danger" disabled={busy} onClick={() => setAsk({ title: 'Remove replication from this project?', message: `The service on ${environment} is stopped and its settings and credential are deleted. The project's own memories, rules and skills stay. Nodes that used this credential cannot connect any more.`, label: 'Remove replication', run: async () => { await apply({ action: 'remove' }, 'Replication is removed.'); } })}>Remove</button>
          </div>
        </>
      )}

      {form === 'primary' && (
        <Dialog title="Make this a Primary" subtitle={`For this project on ${environment}. The service keeps running on that machine, also when this page is closed.`} onClose={close}>
          <form className="acc-form" onSubmit={(e) => void submitPrimary(e)}>
            <label>Who can connect
              <select className="stg-input stg-select" value={primary.address} onChange={(e) => setPrimary({ ...primary, address: e.target.value })}>
                <option value="">This computer only</option>
                {interfaces.map((i) => <option key={`${i.name}-${i.address}`} value={i.address}>{`Machines on ${i.name} (${i.address})`}</option>)}
              </select>
            </label>
            <label>Port<input className="stg-input stg-input--mono" inputMode="numeric" value={primary.port} placeholder={primary.address ? '9070' : 'a free port'} onChange={(e) => setPrimary({ ...primary, port: e.target.value })} /></label>
            <Advanced clusterId={primary.clusterId} projectId={primary.projectId} onCluster={(clusterId) => setPrimary({ ...primary, clusterId })} onProject={(projectId) => setPrimary({ ...primary, projectId })} />
            <Problem message={formProblem ?? error} />
            <div className="acc-actions acc-actions--end">
              <button type="button" className="stg-btn" onClick={close}>Cancel</button>
              <button type="submit" className="stg-btn stg-btn--primary" aria-disabled={busy}>{busy ? 'Starting…' : 'Start as Primary'}</button>
            </div>
          </form>
        </Dialog>
      )}
      {form === 'replica' && (
        <Dialog title="Connect as a Replica" subtitle={`This project on ${environment} follows a Primary. You need the Primary's address and its replication credential.`} onClose={close}>
          <form className="acc-form" onSubmit={submitReplica}>
            <label>Address of the Primary<input className="stg-input" type="url" value={replica.primaryUrl} placeholder="https://ax.example.com" autoFocus spellCheck={false} onChange={(e) => setReplica({ ...replica, primaryUrl: e.target.value })} /></label>
            <div className="acc-actions">
              <button type="button" className="stg-btn" disabled={searching} onClick={() => void discover()}><Icon name="search" /> {searching ? 'Looking, about 12 seconds…' : 'Find on the server\'s network'}</button>
            </div>
            {candidates !== null && (candidates.length === 0 ? <p className="acc-meta">No Primary answered. Enter its address yourself.</p> : (
              <VirtualItems items={candidates} what="primaries">{(shown) => (<ul className="acc-found" aria-label="Primaries found">
                {shown.map((c) => (
                  <li key={`${c.nodeId}-${c.url}`}><button type="button" className="stg-btn" onClick={() => setReplica({ ...replica, primaryUrl: c.url, clusterId: c.clusterId })}><code>{c.url}</code><span className="acc-meta">cluster {c.clusterId}</span></button></li>
                ))}
              </ul>)}</VirtualItems>
            ))}
            <label>Replication credential of the Primary<input className="stg-input stg-input--mono" type="password" value={replica.token} autoComplete="off" spellCheck={false} onChange={(e) => setReplica({ ...replica, token: e.target.value })} /></label>
            <label>Port on this machine<input className="stg-input stg-input--mono" inputMode="numeric" value={replica.port} placeholder="a free port" onChange={(e) => setReplica({ ...replica, port: e.target.value })} /></label>
            <Advanced clusterId={replica.clusterId} projectId={replica.projectId} onCluster={(clusterId) => setReplica({ ...replica, clusterId })} onProject={(projectId) => setReplica({ ...replica, projectId })} />
            <Problem message={formProblem ?? error} />
            {busy && <div className="stg-loading" role="status"><span className="stg-spinner" aria-hidden="true" /> Connecting… the first sync can take a few minutes.</div>}
            <div className="acc-actions acc-actions--end">
              <button type="button" className="stg-btn" onClick={close}>Cancel</button>
              <button type="submit" className="stg-btn stg-btn--primary" aria-disabled={busy}>Connect</button>
            </div>
          </form>
        </Dialog>
      )}
      {secret && <SecretDialog title={secret.title} label="Replication credential" secret={secret.value} about="A Replica needs it to connect to this Primary. Anyone who has it can copy the memories, rules and skills of this project." onClose={() => setSecret(null)} />}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </div>
  );
}
