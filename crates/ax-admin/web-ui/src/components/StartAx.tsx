import { useCallback, useEffect, useId, useState } from 'react';
import { controlEnvironment, createEnvironment, listEnvironments, type Connection, type EnvironmentList } from '../api';
import { actionsFor, environmentFor, localPort } from '../environmentsModel';
import Code from './Code';
import InitBlade from './InitBlade';
import Icon from '../ui/Icon';
import '../styles/pages/init.css';

const describe = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong');

/**
 * Shown when the environment AX Admin uses does not answer: “ax isn't running · Start ax”. Starts
 * the saved environment of this connection (the same start as the Environments page), or, for a
 * port on this computer with no environment yet, asks for its folder first. A folder that was
 * never initialized is offered “Initialize this project”.
 */
export default function StartAx({ connection, onStarted }: { connection: (Pick<Connection, 'id' | 'url' | 'name'> & { folder?: string | null }) | null; onStarted: () => void }) {
  const ids = useId();
  const [list, setList] = useState<EnvironmentList | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  // The folder saved with the connection: it is never asked for again.
  const known = connection?.folder ?? '';
  const [folder, setFolder] = useState(known);
  useEffect(() => { if (known) setFolder((old) => old || known); }, [known]);
  const [init, setInit] = useState(false);

  const load = useCallback(async () => {
    try { setList(await listEnvironments()); } catch { setList(null); }
  }, []);
  useEffect(() => { void load(); }, [load]);

  const port = connection ? localPort(connection.url) : null;
  const env = environmentFor(list, connection);
  if (!connection || port === null || !list) return null;
  const running = env?.status.state === 'running';
  if (running) return null;
  const managed = env?.status.managed ?? null;
  const canStart = env ? actionsFor(env).start : true;

  const start = async () => {
    setBusy(true);
    setError(null);
    try {
      let id = env?.id ?? null;
      if (!id) {
        if (!folder.trim()) { setError('Enter the folder this ax runs in.'); return; }
        id = await createEnvironment({ folder: folder.trim(), port, name: connection.name });
      }
      await controlEnvironment(id, 'start');
      onStarted();
    } catch (e) {
      setError(describe(e));
      await load();
    } finally {
      setBusy(false);
    }
  };

  const notInitialized = env !== null && env.folderExists && !env.initialized;
  return (
    <section className="start-ax" aria-label="ax is not running" data-testid="start-ax">
      <div className="start-ax-head">
        <Icon name="debug-disconnect" />
        <strong>ax isn't running</strong>
        <span className="hint">{env?.folder ? <>in <code>{env.folder}</code> on port {port}</> : <>on port {port} of this computer</>}</span>
        <span className="pm-spacer" />
        {notInitialized
          ? <button type="button" className="btn btn-sm" onClick={() => setInit(true)} data-testid="start-ax-init"><Icon name="rocket" /> Initialize this project</button>
          : managed
            ? null
            : canStart && <button type="button" className="btn btn-sm" disabled={busy} onClick={() => void start()} data-testid="start-ax-start"><Icon name="play" /> {busy ? 'Starting ax…' : 'Start ax'}</button>}
      </div>
      {busy && <p className="hint" role="status">Starting ax and waiting until it answers; this can take up to a minute for a large project.</p>}
      {managed && <p className="hint">It is managed by {managed.by} ({managed.name}); start it there{managed.axStack ? ' — use ax-stack' : ''}.</p>}
      {notInitialized && <p className="hint">This folder has no ax project yet. Initialize it first; AX Admin then starts it and connects.</p>}
      {!env && !managed && known && (
        <p className="hint" data-testid="start-ax-known-folder">Starts in <code>{known}</code>, the folder saved with this connection; it is added to Environments.</p>
      )}
      {!env && !managed && !known && (
        <div className="start-ax-folder">
          <label className="admin-field-label" htmlFor={`${ids}-folder`}>Folder</label>
          <input id={`${ids}-folder`} className="settings-input settings-input--mono" value={folder} onChange={(e) => setFolder(e.target.value)} placeholder="/Users/me/project" spellCheck={false} autoComplete="off" />
          <span className="hint">AX Admin does not know where this ax runs yet: give its folder and it is added to Environments.</span>
        </div>
      )}
      {error && (
        <div role="alert" className="start-ax-error">
          <p className="settings-toast settings-toast--err">Could not start ax.</p>
          <Code text={error} language="plaintext" />
        </div>
      )}
      {init && env?.folder && list && (
        <InitBlade host={list.host} folder={env.folder} port={env.port} onClose={() => { setInit(false); void load(); }} onDone={() => onStarted()} />
      )}
    </section>
  );
}
