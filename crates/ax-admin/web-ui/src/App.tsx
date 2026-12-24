import { useCallback, useEffect, useRef, useState } from 'react';
import { isNews } from './environmentNews';
import { lookOf, nextDelay, reaction, WATCH_BASE_MS, type Look } from './healthWatch';
import { newestOnly } from './newestCall';
import Icon from './ui/Icon';
import { ErrorBoundary } from './ui/ErrorBoundary';
import { PageCard, PageLoading } from './ui/Layout';
import { disconnectConnection, listConnections, remoteHealth, remoteInfo, type Connection, type RemoteInfo } from './api';
import ConnectionForm from './components/ConnectionForm';
import QuickStart from './components/QuickStart';
import { CONNECTIONS_CHANGED, EnvironmentsView } from './pages/environments';
import ConnectionsPanel from './components/ConnectionsPanel';
import GridBackdrop from './components/GridBackdrop';
import SavedConnections from './components/SavedConnections';
import Shell from './Shell';
import AxMark from './ui/AxMark';

type Remote =
  | { state: 'loading' }
  /** Connections are saved, but none is in use (after Disconnect). */
  | { state: 'none' }
  | { state: 'ready'; info: RemoteInfo; connection: Connection }
  | { state: 'error'; message: string };

const describe = (e: unknown): string => (e instanceof Error ? e.message : 'Something went wrong');

/** Removes what ax-admin remembered for a connection that no longer exists. */
function forgetRemoved(connections: readonly Connection[]) {
  try {
    const known = new Set(connections.map((c) => c.id));
    for (let i = window.localStorage.length - 1; i >= 0; i -= 1) {
      const key = window.localStorage.key(i) ?? '';
      const match = /^ax-admin:(?:cache:)?([0-9a-f-]{36})/.exec(key);
      if (match?.[1] && !known.has(match[1])) window.localStorage.removeItem(key);
    }
  } catch {
    // Storage is unavailable: nothing was remembered either.
  }
}

export default function App() {
  const [connections, setConnections] = useState<Connection[] | null>(null);
  const [startupError, setStartupError] = useState<string | null>(null);
  const [remote, setRemote] = useState<Remote>({ state: 'loading' });
  const [panel, setPanel] = useState(false);
  // The environment chosen on the connect screen: Ax on this computer follows it.
  const [chosen, setChosen] = useState<Connection | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [reloads] = useState(newestOnly);

  // Loads the saved connections and the active environment. Only the newest
  // call may change what is shown: an older, slower answer is dropped. A call
  // that is overtaken ends when the newest one does (newestCall.ts), so
  // whoever waits for a reload finds its own change in what is shown.
  const reload = useCallback(() => reloads.run(async (current) => {
    try {
      const list = await listConnections();
      if (!current()) return;
      setConnections(list.connections);
      forgetRemoved(list.connections);
      setStartupError(null);
      if (!list.activeId) {
        if (list.connections.length === 0) setPanel(false);
        setRemote({ state: 'none' });
        return;
      }
      setRemote((old) => (old.state === 'ready' && old.connection.id === list.activeId ? old : { state: 'loading' }));
      try {
        const loaded = await remoteInfo();
        if (current()) setRemote({ state: 'ready', ...loaded });
      } catch (e) {
        if (current()) setRemote({ state: 'error', message: describe(e) });
      }
    } catch (e) {
      if (current()) setStartupError(describe(e));
    }
  }), [reloads]);

  useEffect(() => {
    void reload();
    return () => reloads.drop();
  }, [reload, reloads]);

  const reloadSoon = useCallback(() => { void reload(); }, [reload]);
  // What a refused call of a page is judged against (environmentNews.ts): the
  // environment this window shows, and whether it is loading a change it made
  // itself. That lasts until the change is shown, since an overtaken reload
  // ends with the newest one.
  const showing = useRef<string | null>(null);
  useEffect(() => {
    showing.current = remote.state === 'ready' ? remote.connection.id : null;
  }, [remote]);
  const ownChanges = useRef(0);
  const reloadOwnChange = useCallback(async () => {
    ownChanges.current += 1;
    setNotice(null);
    try {
      await reload();
    } finally {
      ownChanges.current -= 1;
    }
  }, [reload]);
  // The health watch: a light look at the active environment while the tab is
  // visible, so "ax isn't running" shows (and goes) without a reload.
  const watched = remote.state === 'ready' ? 'ready' : remote.state === 'error' ? 'error' : null;
  useEffect(() => {
    if (!watched) return;
    let live = true;
    let delay = WATCH_BASE_MS;
    let timer = 0;
    const look = async () => {
      if (!live) return;
      if (document.hidden) return; // Resumed by visibilitychange.
      let seen: Look = 'failed';
      let error: string | null = null;
      try {
        const h = await remoteHealth();
        seen = lookOf(h.status);
        error = h.error;
      } catch {
        seen = 'failed';
      }
      if (!live) return;
      const r = reaction(watched, seen);
      if (r === 'down') { setRemote({ state: 'error', message: error ? `ax stopped answering: ${error}.` : 'ax stopped answering.' }); return; }
      // Loading again may still fail while ax starts: keep looking until the page changes.
      if (r === 'back') void reload();
      delay = nextDelay(delay, seen);
      timer = window.setTimeout(() => void look(), delay);
    };
    const visible = () => {
      if (document.hidden) { window.clearTimeout(timer); return; }
      window.clearTimeout(timer);
      void look();
    };
    timer = window.setTimeout(() => void look(), delay);
    document.addEventListener('visibilitychange', visible);
    return () => { live = false; window.clearTimeout(timer); document.removeEventListener('visibilitychange', visible); };
  }, [watched, reload]);
  // The Environments page switched or added the active connection.
  useEffect(() => {
    const changed = () => { setPanel(false); void reloadOwnChange(); };
    window.addEventListener(CONNECTIONS_CHANGED, changed);
    return () => window.removeEventListener(CONNECTIONS_CHANGED, changed);
  }, [reloadOwnChange]);
  const [disconnecting, setDisconnecting] = useState(false);
  const disconnect = useCallback(async () => {
    setDisconnecting(true);
    try {
      await disconnectConnection();
      await reloadOwnChange();
    } catch (e) {
      setNotice(describe(e));
    } finally {
      setDisconnecting(false);
    }
  }, [reloadOwnChange]);
  // A page's call was refused because `environment` is not the active one any
  // more. The page says so only when that is news to this window.
  const environmentChanged = useCallback((message: string, environment: string) => {
    if (isNews(ownChanges.current > 0, showing.current, environment)) setNotice(message);
    void reload();
  }, [reload]);

  const connectionsPanel = panel && connections && connections.length > 0 ? (
    <ErrorBoundary fallbackTitle="The connections panel failed to render">
      <ConnectionsPanel connections={connections} onClose={() => setPanel(false)} onChanged={reloadOwnChange} />
    </ErrorBoundary>
  ) : null;

  if (startupError) {
    return (
      <div className="admin-connect">
        <GridBackdrop />
        <div className="admin-connect-panel">
          <div className="settings-toast settings-toast--err" role="alert">{startupError}</div>
          <div className="admin-actions"><button type="button" className="btn" onClick={reloadSoon}>Try again</button></div>
        </div>
      </div>
    );
  }
  if (connections === null) {
    return <div className="admin-connect"><GridBackdrop /><PageLoading label="Starting…" /></div>;
  }

  // First start, or after Disconnect: nothing else is reachable until an
  // environment is connected. With saved connections the page only offers a
  // choice; adding and managing them is in the Connections panel.
  if (connections.length === 0 || remote.state === 'none') {
    const saved = connections.length > 0;
    return (
      <main className="admin-connect" data-testid="connect-screen">
        <GridBackdrop />
        <header className="admin-connect-bar">
          <span className="admin-connect-brand">
            <span className="ax-app-wordmark"><AxMark /></span>
            <span className="mono">admin</span>
          </span>
          {saved && (
            <button type="button" className="btn btn-secondary btn-sm" onClick={() => setPanel(true)} aria-haspopup="dialog">
              <Icon name="plug" />
              Connections
            </button>
          )}
        </header>
        <div className="admin-connect-panel">
          <div className="connect-intro">
            <span className="connect-logo"><AxMark /></span>
            <span className="eyebrow">The context layer for AI agents</span>
            <h1 className="connect-title">{saved ? 'Welcome back.' : 'Connect your first Ax.'}</h1>
          </div>
          {saved ? (
            <ErrorBoundary fallbackTitle="The saved connections failed to render">
              <PageCard title="Choose an environment" description="Add, test, edit or remove environments with Connections, top right.">
                <SavedConnections connections={connections} onChanged={reload} onSelected={setChosen} />
              </PageCard>
            </ErrorBoundary>
          ) : (
            <ErrorBoundary fallbackTitle="The connect form failed to render">
              <PageCard title="Connect to an Ax environment" description="Enter the address of the environment and credentials for it. You can add more environments afterwards.">
                <ConnectionForm submitLabel="Connect" onSaved={reloadSoon} onChanged={reloadSoon} />
              </PageCard>
            </ErrorBoundary>
          )}
          <ErrorBoundary fallbackTitle="The environments failed to render">
            <EnvironmentsView compact chosen={saved ? chosen : null} />
          </ErrorBoundary>
          <ErrorBoundary fallbackTitle="The quick start failed to render">
            <QuickStart />
          </ErrorBoundary>
        </div>
        {connectionsPanel}
      </main>
    );
  }

  const shown = remote.state === 'ready' ? remote.connection : connections.find((c) => c.active) ?? null;
  return (
    <Shell
      remote={remote}
      shown={shown}
      onConnections={() => setPanel(true)}
      onDisconnect={() => void disconnect()}
      disconnecting={disconnecting}
      onRetry={reloadSoon}
      onChanged={environmentChanged}
      notice={notice}
      onDismissNotice={() => setNotice(null)}
      panel={connectionsPanel}
    />
  );
}
