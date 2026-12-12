import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import {
  activateConnection, ApiError, controlEnvironment, createEnvironment, freePort, listEnvironments, removeEnvironment, updateEnvironment,
  type EnvironmentList, type LocalEnvironment,
} from '../api';
import { folderCommands, folderConfigPath, managedCommands, shellName, shortPath, type HostInfo } from '../commands';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import ConnectionForm from '../components/ConnectionForm';
import CopyBlock from '../components/CopyBlock';
import DataTable, { type DataColumn } from '../components/DataTable';
import { actionsFor, connectTarget, healthText, ordered, stateBadge, uptime } from '../environmentsModel';
import Blade from '../ui/Blade';
import InitBlade from '../components/InitBlade';
import Icon from '../ui/Icon';
import { VirtualItems } from '../ui/VirtualList';
import { PageCard, PageHero, PageShell, PageStack, Skeleton } from '../ui/Layout';
import '../styles/pages/environments.css';

/** Fired when the Environments page switched or added the active connection. */
export const CONNECTIONS_CHANGED = 'ax-admin:connections-changed';

const POLL_MS = 5_000;

type Row = { id: string; name: string; folder: string | null; port: number; state: string; pid: number | null; version: string | null; uptime: number | null; health: string };

type Action = 'start' | 'stop' | 'restart';
type BladeState = { mode: 'add'; prefill?: { name?: string | undefined; folder?: string | undefined; port?: number | undefined; config?: string | undefined } } | { mode: 'edit'; env: LocalEnvironment };

const describe = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong');
const keyOf = (e: LocalEnvironment) => e.id ?? `port-${e.port}`;

function rowOf(e: LocalEnvironment): Row {
  return { id: keyOf(e), name: e.name, folder: e.folder, port: e.port, state: stateBadge(e.status).label, pid: e.status.pid, version: e.status.version, uptime: e.status.uptimeSecs, health: healthText(e.status) };
}

/** The Environments page: every ax on this computer, with start, stop and restart. */
export function EnvironmentsPage() {
  return (
    <PageShell>
      <PageHero eyebrow="System" title="Environments" subtitle="Every ax on this computer: its folder, port, status and version. Start, stop and restart them, and switch AX Admin to one." />
      <PageStack><EnvironmentsView /></PageStack>
    </PageShell>
  );
}

/** The list, its actions and its blades; also shown on the connect screen. */
export function EnvironmentsView({ compact = false }: { compact?: boolean }) {
  const [data, setData] = useState<EnvironmentList | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState<Record<string, Action | 'remove' | 'use'>>({});
  const [note, setNote] = useState<{ kind: 'ok' | 'err'; text: string } | null>(null);
  const [confirm, setConfirm] = useState<{ env: LocalEnvironment; action: Action; message: string } | null>(null);
  const [removing, setRemoving] = useState<LocalEnvironment | null>(null);
  const [blade, setBlade] = useState<BladeState | null>(null);
  const [connect, setConnect] = useState<{ env: LocalEnvironment; url: string } | null>(null);
  const [initFor, setInitFor] = useState<{ folder?: string | undefined; port?: number | undefined; initialized?: boolean | undefined } | null>(null);

  const load = useCallback(async () => {
    try {
      setData(await listEnvironments());
      setError(null);
    } catch (e) {
      setError(describe(e));
    }
  }, []);
  useEffect(() => {
    void load();
    const timer = window.setInterval(() => { if (document.visibilityState === 'visible') void load(); }, POLL_MS);
    return () => window.clearInterval(timer);
  }, [load]);

  const host = data?.host;
  const saved = useMemo(() => ordered(data?.environments ?? []), [data]);
  const found = useMemo(() => ordered(data?.found ?? []), [data]);
  const byId = useMemo(() => new Map([...saved, ...found].map((e) => [keyOf(e), e])), [saved, found]);

  const run = async (env: LocalEnvironment, action: Action, confirmed = false) => {
    if (!env.id) return;
    const id = env.id;
    setBusy((b) => ({ ...b, [id]: action }));
    setNote(null);
    try {
      await controlEnvironment(id, action, confirmed);
      const done = action === 'start' ? 'started' : action === 'stop' ? 'stopped' : 'restarted';
      setNote({ kind: 'ok', text: `${env.name} ${done}.` });
      setConfirm(null);
    } catch (e) {
      if (e instanceof ApiError && e.code === 'needs_confirm') setConfirm({ env, action, message: e.message });
      else setNote({ kind: 'err', text: `${env.name}: ${describe(e)}` });
    } finally {
      setBusy((b) => { const { [id]: _, ...rest } = b; return rest; });
      await load();
    }
  };

  const use = async (env: LocalEnvironment) => {
    const target = connectTarget(env);
    if (target.kind === 'add') { setConnect({ env, url: target.url }); return; }
    if (target.kind !== 'use') return;
    setBusy((b) => ({ ...b, [keyOf(env)]: 'use' }));
    try {
      await activateConnection(target.id);
      window.dispatchEvent(new Event(CONNECTIONS_CHANGED));
      setNote({ kind: 'ok', text: `AX Admin now uses ${env.name}.` });
    } catch (e) {
      setNote({ kind: 'err', text: describe(e) });
    } finally {
      setBusy((b) => { const { [keyOf(env)]: _, ...rest } = b; return rest; });
    }
  };

  const remove = async (env: LocalEnvironment) => {
    if (!env.id) return;
    try {
      await removeEnvironment(env.id);
      setRemoving(null);
      await load();
    } catch (e) {
      setNote({ kind: 'err', text: describe(e) });
    }
  };

  const columns: DataColumn<Row>[] = [
    { key: 'name', label: 'Name', search: true, render: (r) => <strong>{r.name}</strong> },
    { key: 'folder', label: 'Folder', search: true, wrap: true, render: (r) => r.folder && host ? <span className="env-folder"><code title={r.folder}>{shortPath(host, r.folder)}</code> <Badge icon="device-desktop" label="This computer" tone="info" /></span> : <span className="hint">Not known</span> },
    { key: 'port', label: 'Port', numeric: true },
    { key: 'state', label: 'Status', filter: true, render: (r) => { const e = byId.get(r.id); if (!e) return null; const b = stateBadge(e.status); return <span className="env-status"><Badge icon={b.icon} label={b.label} tone={b.tone} />{e.status.managed && <Badge icon="lock" label={`Managed by ${e.status.managed.by}`} tone="warn" />}{e.status.startedHere && <Badge icon="rocket" label="Started here" tone="muted" />}{e.id && e.folderExists && !e.initialized && <Badge icon="circle-slash" label="Not initialized" tone="warn" />}</span>; } },
    { key: 'pid', label: 'PID', numeric: true },
    { key: 'version', label: 'Version', render: (r) => r.version ?? '—' },
    { key: 'uptime', label: 'Up', numeric: true, render: (r) => uptime(r.uptime) },
    { key: 'health', label: 'Health', render: (r) => <span className={r.health === '200' ? 'env-health env-health--ok' : 'env-health'}>{r.health}</span> },
  ];

  const compactColumns: DataColumn<Row>[] = [
    { key: 'name', label: 'Environment', search: true, wrap: true, render: (r) => <span><strong>{r.name}</strong>{r.folder && host && <code className="env-sub" title={r.folder}>{shortPath(host, r.folder)}</code>}</span> },
    { key: 'port', label: 'Port', numeric: true },
    { key: 'state', label: 'Status', wrap: true, render: (r) => { const e = byId.get(r.id); if (!e) return null; const b = stateBadge(e.status); return <span className="env-status"><Badge icon={b.icon} label={b.label} tone={b.tone} />{e.status.managed && <Badge icon="lock" label={`Managed by ${e.status.managed.by}`} tone="warn" />}{e.status.startedHere && <Badge icon="rocket" label="Started here" tone="muted" />}{e.id && e.folderExists && !e.initialized && <Badge icon="circle-slash" label="Not initialized" tone="warn" />}<span className="env-sub">{[e.status.pid ? `pid ${e.status.pid}` : null, e.status.version, e.status.uptimeSecs !== null ? `up ${uptime(e.status.uptimeSecs)}` : null, `health ${healthText(e.status)}`].filter(Boolean).join(' · ')}</span></span>; } },
  ];
  const shownColumns = compact ? compactColumns : columns;
  const [opened, setOpened] = useState<string | null>(null);
  const openedEnv = opened ? byId.get(opened) ?? null : null;

  /** The narrow list of the connect screen: one block per environment, actions below it. */
  const list = (rows: LocalEnvironment[], what: string) => (
    <VirtualItems items={rows} what={what}>{(shown) => (
      <ul className="env-list" aria-label={what}>
        {shown.map((e) => {
          const b = stateBadge(e.status);
          return (
            <li key={keyOf(e)} className="env-item">
              <div className="env-item-main">
                <strong>{e.name}</strong>
                {e.folder && host && <code className="env-sub" title={e.folder}>{shortPath(host, e.folder)} · port {e.port}</code>}
                <span className="env-status"><Badge icon={b.icon} label={b.label} tone={b.tone} />{e.status.managed && <Badge icon="lock" label={`Managed by ${e.status.managed.by}`} tone="warn" />}{e.status.startedHere && <Badge icon="rocket" label="Started here" tone="muted" />}{e.id && e.folderExists && !e.initialized && <Badge icon="circle-slash" label="Not initialized" tone="warn" />}</span>
                <span className="env-sub">{[e.status.pid ? `pid ${e.status.pid}` : null, e.status.version, e.status.uptimeSecs !== null ? `up ${uptime(e.status.uptimeSecs)}` : null, `health ${healthText(e.status)}`].filter(Boolean).join(' · ')}</span>
              </div>
              <div className="env-item-actions">
                {actions(rowOf(e))}
                <button type="button" className="btn btn-subtle btn-sm" onClick={() => setOpened(keyOf(e))} aria-label={`Open ${e.name}`}>Open</button>
              </div>
            </li>
          );
        })}
      </ul>
    )}</VirtualItems>
  );

  const actions = (r: Row) => {
    const e = byId.get(r.id);
    if (!e) return null;
    const a = actionsFor(e);
    const doing = e.id ? busy[e.id] ?? busy[keyOf(e)] : busy[keyOf(e)];
    const target = connectTarget(e);
    return (
      <span className="env-actions">
        {e.id && e.folder && e.folderExists && !e.initialized && <button type="button" className="btn btn-sm" onClick={() => setInitFor({ folder: e.folder ?? undefined, port: e.port })} aria-label={`Initialize ${e.name}`}><Icon name="rocket" /> Initialize</button>}
        {a.start && e.initialized && <button type="button" className="btn btn-sm" disabled={!!doing} onClick={() => void run(e, 'start')} aria-label={`Start ${e.name}`}><Icon name="play" /> {doing === 'start' ? 'Starting…' : 'Start'}</button>}
        {a.restart && <button type="button" className="btn btn-subtle btn-sm" disabled={!!doing} onClick={() => void run(e, 'restart')} aria-label={`Restart ${e.name}`}><Icon name="debug-restart" /> {doing === 'restart' ? 'Restarting…' : 'Restart'}</button>}
        {a.stop && <button type="button" className="btn btn-danger-subtle btn-sm" disabled={!!doing} onClick={() => void run(e, 'stop')} aria-label={`Stop ${e.name}`}><Icon name="debug-stop" /> {doing === 'stop' ? 'Stopping…' : 'Stop'}</button>}
        {target.kind === 'active' && <Badge icon="plug" label="In use" tone="ok" />}
        {(target.kind === 'use' || target.kind === 'add') && <button type="button" className="btn btn-subtle btn-sm" disabled={!!doing} onClick={() => void use(e)} aria-label={`Use ${e.name} in AX Admin`}><Icon name="plug" /> {target.kind === 'use' ? 'Use' : 'Connect…'}</button>}
        {e.id
          ? <>
              <button type="button" className="btn btn-subtle btn-sm" onClick={() => setBlade({ mode: 'edit', env: e })} aria-label={`Edit ${e.name}`}><Icon name="edit" /></button>
              <button type="button" className="btn btn-subtle btn-sm" onClick={() => setRemoving(e)} aria-label={`Remove ${e.name} from the list`}><Icon name="trash" /></button>
            </>
          : <button type="button" className="btn btn-subtle btn-sm" onClick={() => setBlade({ mode: 'add', prefill: { name: e.name, folder: e.folder ?? undefined, port: e.port, config: e.config ?? undefined } })} aria-label={`Add ${e.name} to the list`}><Icon name="add" /> Add to list</button>}
      </span>
    );
  };

  const detail = (r: Row) => {
    const e = byId.get(r.id);
    return e && host ? <EnvironmentDetail env={e} host={host} /> : null;
  };

  return (
    <>
      <PageCard
        title={compact ? 'Ax on this computer' : 'Environments'}
        description={host ? `Folders where ax runs, each on its own port. Commands are for ${shellName(host)}.` : 'Folders where ax runs, each on its own port.'}
        actions={<>
          <button type="button" className="btn btn-subtle btn-sm" onClick={() => void load()} aria-label="Refresh environments"><Icon name="refresh" /></button>
          <button type="button" className="btn btn-subtle btn-sm" onClick={() => setInitFor({})} data-testid="env-init"><Icon name="rocket" /> Initialize a project…</button>
          <button type="button" className="btn btn-sm" onClick={() => setBlade({ mode: 'add' })} data-testid="env-add"><Icon name="add" /> Add environment</button>
        </>}
      >
        <div className="env-body" data-testid="environments">
          {note && <div className={`settings-toast settings-toast--${note.kind}`} role={note.kind === 'err' ? 'alert' : 'status'}>{note.text}</div>}
          {error && <div className="settings-toast settings-toast--err" role="alert">{error}</div>}
          {!data && !error ? <Skeleton lines={3} /> : compact ? (saved.length > 0 ? list(saved, 'Saved environments') : <p className="hint">No environments yet. Add the folder where ax runs and the port it uses.</p>) : (
            <DataTable label="Saved environments" what="environments" rows={saved.map(rowOf)} columns={shownColumns} initialSort="name" rowName={(r) => r.name} actions={actions} detail={detail}
              empty={{ icon: 'server-environment', title: 'No environments yet', text: 'Add the folder where ax runs and the port it uses.', action: <button type="button" className="btn btn-sm" onClick={() => setBlade({ mode: 'add' })}><Icon name="add" /> Add environment</button> }} />
          )}
          {found.length > 0 && (
            <section className="env-found" aria-label="Other ax on this computer">
              <h3 className="env-subtitle">Other ax on this computer</h3>
              <p className="hint">Found because they announce themselves. They are not in your list; add one to start, stop or restart it from here.</p>
              {compact ? list(found, 'Other ax on this computer') : <DataTable label="Other ax on this computer" what="servers" rows={found.map(rowOf)} columns={shownColumns} initialSort="port" rowName={(r) => r.name} actions={actions} detail={detail} />}
            </section>
          )}
          {data?.file && host && <p className="hint">The list is kept in <code>{shortPath(host, data.file)}</code>, not in git.</p>}
        </div>
      </PageCard>
      {openedEnv && host && (
        <Blade title={openedEnv.name} subtitle={`Port ${openedEnv.port} on this computer`} onClose={() => setOpened(null)} width="lg" testId="env-open">
          <div className="drawer-view">
            {openedEnv.folder && openedEnv.folderExists && (
              <div className="admin-actions">
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => { const e = openedEnv; setOpened(null); setInitFor({ folder: e.folder ?? undefined, port: e.port, initialized: e.initialized }); }} data-testid="env-open-init"><Icon name="rocket" /> Initialize project…</button>
              </div>
            )}
            <EnvironmentDetail env={openedEnv} host={host} />
          </div>
        </Blade>
      )}
      {blade && (
        <EnvironmentBlade
          state={blade}
          suggested={data?.suggestedPort ?? null}
          host={host ?? null}
          known={[...saved, ...found].flatMap((e) => (e.folder ? [e.folder] : []))}
          onClose={() => setBlade(null)}
          onSaved={async (text) => { setBlade(null); setNote({ kind: 'ok', text }); await load(); }}
        />
      )}
      {confirm && (
        <ConfirmDialog
          title={`${confirm.action === 'stop' ? 'Stop' : 'Restart'} a process AX Admin did not start?`}
          message={confirm.message}
          confirmLabel={confirm.action === 'stop' ? 'Stop it' : 'Restart it'}
          busy={!!(confirm.env.id && busy[confirm.env.id])}
          onConfirm={() => void run(confirm.env, confirm.action, true)}
          onCancel={() => setConfirm(null)}
        />
      )}
      {removing && (
        <ConfirmDialog title={`Remove “${removing.name}” from the list?`} message="Only the entry goes. Whatever runs on its port keeps running, and nothing in the folder changes." confirmLabel="Remove" onConfirm={() => void remove(removing)} onCancel={() => setRemoving(null)} />
      )}
      {initFor && host && (
        <InitBlade host={host} folder={initFor.folder ?? ''} port={initFor.port ?? data?.suggestedPort ?? null} initialized={initFor.initialized ?? false}
          known={[...saved, ...found].flatMap((e) => (e.folder ? [e.folder] : []))}
          onClose={() => { setInitFor(null); void load(); }}
          onDone={(text) => setNote({ kind: 'ok', text })} />
      )}
      {connect && (
        <Blade title={`Connect to ${connect.env.name}`} subtitle="Paste the API key that ax mcp remote init or key printed." onClose={() => setConnect(null)} testId="env-connect">
          <div className="env-connect-body"><ConnectionForm submitLabel="Connect" initialUrl={connect.url} initialName={connect.env.name}
            onSaved={() => { setConnect(null); window.dispatchEvent(new Event(CONNECTIONS_CHANGED)); }}
            onChanged={() => window.dispatchEvent(new Event(CONNECTIONS_CHANGED))}
            onCancel={() => setConnect(null)} /></div>
        </Blade>
      )}
    </>
  );
}

/** The drawer of one environment: what runs, and every command for it. */
function EnvironmentDetail({ env, host }: { env: LocalEnvironment; host: HostInfo }) {
  const s = env.status;
  const commands = env.folder ? folderCommands(host, env.folder, env.port, env.config ?? undefined) : null;
  return (
    <div className="env-detail" data-testid="env-detail">
      <dl className="env-facts">
        <dt>Folder</dt><dd>{env.folder ? <><code>{env.folder}</code> <Badge icon="device-desktop" label="This computer" tone="info" /></> : 'Not known'}</dd>
        <dt>Address</dt><dd><code>http://127.0.0.1:{env.port}</code></dd>
        <dt>Configuration</dt><dd>{env.config ? <code>{env.config}</code> : 'Not known'}{env.id && !env.configExists && <> <Badge icon="warning" label="Not there yet" tone="warn" /></>}</dd>
        <dt>Process</dt><dd>{s.pid ? <>pid {s.pid}{s.uptimeSecs !== null && <>, up {uptime(s.uptimeSecs)}</>}</> : 'Not running'}</dd>
        {s.command && <><dt>Command line</dt><dd><code className="env-wrap">{s.command}</code></dd></>}
        <dt>Version</dt><dd>{s.version ?? '—'}</dd>
        <dt>Health</dt><dd>{healthText(s)}</dd>
        {s.log && <><dt>Output</dt><dd><code>{s.log}</code></dd></>}
      </dl>
      {s.managed && (
        <section className="env-managed" aria-label="Managed">
          <p><strong>Managed by {s.managed.by}</strong> ({s.managed.name}){s.managed.axStack ? ' — use ax-stack' : ''}. AX Admin does not stop or restart it; run one of these instead:</p>
          {managedCommands(host, s.managed).map((c) => <CopyBlock key={c.label} label={c.label} value={c.value} shell />)}
        </section>
      )}
      {commands && (
        <section aria-label="Commands">
          <h4 className="env-subtitle">Commands for {shellName(host)}</h4>
          <p className="hint">Each starts in the folder of this environment.</p>
          <CopyBlock label="Start the server" value={commands.serve} shell />
          <CopyBlock label="Index the project (first time)" value={commands.index} shell />
          <CopyBlock label="Create the configuration and an admin key (first time)" value={commands.init} shell />
          <CopyBlock label="Add an admin key" value={commands.key} shell />
        </section>
      )}
    </div>
  );
}

/** Add or edit an environment. */
function EnvironmentBlade({ state, suggested, host, known, onClose, onSaved }: {
  state: BladeState;
  suggested: number | null;
  host: HostInfo | null;
  known: string[];
  onClose: () => void;
  onSaved: (text: string) => Promise<void>;
}) {
  const ids = useId();
  const editing = state.mode === 'edit' ? state.env : null;
  const prefill = state.mode === 'add' ? state.prefill : undefined;
  const initial = {
    name: editing?.name ?? prefill?.name ?? '',
    folder: editing?.folder ?? prefill?.folder ?? '',
    port: String(editing?.port ?? prefill?.port ?? suggested ?? ''),
    config: editing?.config ?? prefill?.config ?? '',
  };
  const [v, setV] = useState(initial);
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [free, setFree] = useState<number | null>(suggested);
  const folderRef = useRef<HTMLInputElement>(null);
  useEffect(() => { folderRef.current?.focus(); }, []);
  // No suggestion yet (the list had not answered): ask for a free port once.
  useEffect(() => {
    if (initial.port !== '') return;
    let live = true;
    void freePort().then((p) => { if (live && p) { setFree(p); setV((old) => (old.port === '' ? { ...old, port: String(p) } : old)); } }).catch(() => undefined);
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  const dirty = v.folder !== initial.folder || v.name !== initial.name || v.config !== initial.config || (v.port !== initial.port && initial.port !== '');
  const defaultConfig = host && v.folder.trim() ? folderConfigPath(host, v.folder.trim()) : '<folder>/.ax/remote-mcp.json';

  const save = async () => {
    const port = Number(v.port);
    if (!v.folder.trim()) { setProblem('Enter the folder ax runs in'); folderRef.current?.focus(); return; }
    if (!Number.isInteger(port) || port < 1024 || port > 65535) { setProblem('Choose a port from 1024 to 65535'); return; }
    setSaving(true);
    setProblem(null);
    const input = { name: v.name.trim() || undefined, folder: v.folder.trim(), port, config: v.config.trim() || undefined };
    try {
      if (editing?.id) await updateEnvironment(editing.id, input);
      else await createEnvironment(input);
      await onSaved(editing ? `${v.name || 'The environment'} saved.` : 'Environment added. Start it from the list.');
    } catch (e) {
      setProblem(describe(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Blade
      title={editing ? `Edit ${editing.name}` : 'Add environment'}
      subtitle="A folder on this computer where ax runs, and the port it listens on."
      dirty={dirty}
      busy={saving}
      what="this environment"
      onClose={onClose}
      testId="env-blade"
      footer={(close) => (
        <div className="blade-foot">
          {problem && <span className="settings-toast settings-toast--err" role="alert">{problem}</span>}
          <span className="pm-spacer" />
          <button type="button" className="btn btn-subtle btn-sm" onClick={close}>Cancel</button>
          <button type="button" className="btn btn-sm" disabled={saving} onClick={() => void save()} data-testid="env-save">{saving ? 'Saving…' : editing ? 'Save' : 'Add'}</button>
        </div>
      )}
    >
      <form className="env-form" onSubmit={(e) => { e.preventDefault(); void save(); }}>
        <div className="admin-field">
          <label className="admin-field-label" htmlFor={`${ids}-folder`}>Folder</label>
          <input ref={folderRef} id={`${ids}-folder`} className="settings-input settings-input--mono" list={`${ids}-folders`} value={v.folder} placeholder={host?.shell === 'powershell' ? 'C:\\Users\\me\\project' : '/Users/me/project'} onChange={(e) => setV({ ...v, folder: e.target.value })} spellCheck={false} autoComplete="off" aria-describedby={`${ids}-folder-hint`} />
          <datalist id={`${ids}-folders`}>{[...new Set(known)].map((f) => <option key={f} value={f} />)}</datalist>
          <span className="admin-field-hint" id={`${ids}-folder-hint`}>The full path of the project folder on this computer. Commands start with a cd there.</span>
        </div>
        <div className="admin-field">
          <label className="admin-field-label" htmlFor={`${ids}-port`}>Port</label>
          <span className="env-port">
            <input id={`${ids}-port`} className="settings-input settings-input--mono" inputMode="numeric" value={v.port} onChange={(e) => setV({ ...v, port: e.target.value.replace(/[^0-9]/g, '') })} aria-describedby={`${ids}-port-hint`} />
            {free !== null && String(free) !== v.port && <button type="button" className="btn btn-subtle btn-sm" onClick={() => setV({ ...v, port: String(free) })}>Use free port {free}</button>}
            <button type="button" className="btn btn-subtle btn-sm" onClick={() => void freePort().then((p) => { setFree(p); if (p) setV((old) => ({ ...old, port: String(p) })); })} aria-label="Find a free port"><Icon name="search" /></button>
          </span>
          <span className="admin-field-hint" id={`${ids}-port-hint`}>Loopback only (127.0.0.1). Each environment has its own port.</span>
        </div>
        <div className="admin-field">
          <label className="admin-field-label" htmlFor={`${ids}-name`}>Name <span className="hint">(optional)</span></label>
          <input id={`${ids}-name`} className="settings-input" value={v.name} placeholder="The folder name" onChange={(e) => setV({ ...v, name: e.target.value })} />
        </div>
        <div className="admin-field">
          <label className="admin-field-label" htmlFor={`${ids}-config`}>Configuration <span className="hint">(optional)</span></label>
          <input id={`${ids}-config`} className="settings-input settings-input--mono" value={v.config} placeholder={defaultConfig} onChange={(e) => setV({ ...v, config: e.target.value })} spellCheck={false} />
          <span className="admin-field-hint">The remote MCP configuration it serves; by default .ax/remote-mcp.json in the folder.</span>
        </div>
        <button type="submit" hidden />
      </form>
    </Blade>
  );
}
