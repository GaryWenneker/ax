import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import StartAx from './components/StartAx';
import { flushSync } from 'react-dom';
import { ADMIN_RESTARTED, ApiError, callTool, discoverLocal, restartLocal, updateStatus, type Connection, type LocalServer, type RemoteInfo } from './api';
import UpdateBanner from './components/UpdateBanner';
import { footerBadge, type UpdateStatus } from './updateModel';
import { useAccent } from './accent';
import { ACCENTS } from './accentModel';
import { ActiveConnectionContext, useActiveConnection, type ActiveConnection } from './activeConnection';
import { answerStatus } from './components/ModelAnswer';
import GridBackdrop from './components/GridBackdrop';
import SettingsDialog from './components/SettingsDialog';
import { holdNavigation } from './leaveGuard';
import {
  MODES, NAV_GROUPS, PAGES, firstRowAddress, hasAdminAccess, hashFor, modeFrom, routeFromHash, visibleGroups, visiblePages,
  type Mode, type PageId,
} from './pages';
import { PageView } from './pages/index';
import { MODULES_CHANGED, learnedMemoryModule, orchestrationOn, type Modules } from './modulesModel';
import { GOVERNANCE_ARGS, governanceShown } from './governanceModel';

/** One stable "no module known" value, so memos keyed on it do not recompute. */
const NO_MODULES: Modules = {};
import { rulesFrom, skillsFrom } from './policyModel';
import {
  ModeContext, NavigationContext, StoreContext, ToastContext, UiNamespaceContext, useStoreBusy,
  type Navigation, type Toast,
} from './store/hooks';
import { QueryStore } from './store/queryStore';
import { useLiveFeed } from './store/liveFeed';
import CommandPalette, { type Command } from './ui/CommandPalette';
import { dialogOpen } from './ui/Dialog';
import ModelJobs from './components/ModelJobs';
import { ProjectRepoProvider } from './projectRepo';
import { ErrorBoundary } from './ui/ErrorBoundary';
import AxMark from './ui/AxMark';
import Icon from './ui/Icon';
import { PageLoading } from './ui/Layout';

type Remote =
  | { state: 'loading' }
  | { state: 'ready'; info: RemoteInfo; connection: Connection }
  | { state: 'error'; message: string };

const MODE_KEY = 'ax-admin:mode';
const NO_TOOLS: RemoteInfo['tools'] = [];

function storage(): Storage | null {
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}

function readMode(): Mode {
  try {
    return modeFrom(window.localStorage.getItem(MODE_KEY));
  } catch {
    return 'pro';
  }
}

/** Runs a DOM update inside a view transition where the browser has them. */
function transition(update: () => void) {
  const doc = document as Document & { startViewTransition?: (cb: () => void) => unknown };
  const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  if (doc.startViewTransition && !reduce && document.visibilityState === 'visible') doc.startViewTransition(() => flushSync(update));
  else update();
}

interface Props {
  remote: Remote;
  shown: Connection | null;
  onConnections: () => void;
  onDisconnect: () => void;
  disconnecting: boolean;
  onRetry: () => void;
  onChanged: (message: string) => void;
  notice: string | null;
  onDismissNotice: () => void;
  /** The connections panel, rendered by App when open. */
  panel: ReactNode;
}

/** The application around the pages: navigation, top bar, data store, palette, modes. */
export default function Shell(props: Props) {
  const { remote, shown } = props;
  const ready = remote.state === 'ready' ? remote : null;
  const connectionId = ready?.connection.id ?? null;

  // ---------- Release check ----------
  // Asked after the page is up, never in its way; an offline computer shows nothing.
  const [update, setUpdate] = useState<UpdateStatus | null>(null);
  const [updateFocus, setUpdateFocus] = useState(0);
  useEffect(() => {
    let live = true;
    const read = () => void updateStatus().then((s) => { if (live && s) setUpdate(s); });
    const first = window.setTimeout(read, 400);
    // The server keeps the answer for hours; asking again is cheap.
    const again = window.setInterval(read, 30 * 60_000);
    return () => {
      live = false;
      window.clearTimeout(first);
      window.clearInterval(again);
    };
  }, []);
  const serverVersion = ready?.info.serverVersion ?? '';
  const updateBadge = footerBadge(update, serverVersion);

  // ---------- Data store per environment ----------
  const changed = props.onChanged;
  const store = useMemo(() => {
    if (!connectionId) return null;
    return new QueryStore(async (tool, args) => {
      try {
        return await callTool(connectionId, tool, args);
      } catch (e) {
        if (e instanceof ApiError && e.code === 'connection_changed') {
          changed('Another window switched ax-admin to a different environment, so this page now shows that one. Nothing was run.');
        }
        throw e;
      }
    }, storage(), `ax-admin:cache:${connectionId}`);
  }, [connectionId, changed]);
  useLiveFeed(store, connectionId);

  // ---------- Mode ----------
  const [mode, setModeState] = useState<Mode>(readMode);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const toastId = useRef(0);
  const toast = useCallback((kind: Toast['kind'], text: string) => {
    const id = ++toastId.current;
    setToasts((all) => [...all.slice(-3), { id, kind, text }]);
    window.setTimeout(() => setToasts((all) => all.filter((t) => t.id !== id)), kind === 'err' ? 8000 : 4200);
  }, []);
  const setMode = useCallback((next: Mode) => {
    setModeState(next);
    try {
      window.localStorage.setItem(MODE_KEY, next);
    } catch {
      // Remembered for this session only.
    }
    const def = MODES.find((m) => m.id === next);
    if (def) toast('ok', `${def.label} mode. ${def.tagline}`);
  }, [toast]);
  const modeState = useMemo(() => ({ mode, setMode }), [mode, setMode]);

  // ---------- Pages and route ----------
  const tools = ready?.info.tools ?? NO_TOOLS;
  const names = useMemo(() => tools.map((t) => t.name), [tools]);
  // Optional modules: read once per environment and again after a settings
  // save that changed one. No polling: an off module costs nothing here.
  const [modules, setModules] = useState<{ env: string | null; state: Modules }>({ env: null, state: NO_MODULES });
  const offersOrchestration = names.includes('ax_orchestration');
  // Learned memory (P13): an admin reads the module from `ax_settings`; a reader is listed the tool only while it is on.
  const offersLearned = names.includes('ax_learned_memory');
  const offersSettings = names.includes('ax_settings');
  // Governance (P13): shown only for a project that opted in, from `ax_admin` `governance`.
  const offersAdmin = names.includes('ax_admin');
  useEffect(() => {
    if (!connectionId || (!offersOrchestration && !offersLearned && !offersAdmin)) {
      setModules({ env: connectionId, state: NO_MODULES });
      return undefined;
    }
    let current = true;
    // Only the newest read may set the state: an older answer that arrives later is dropped.
    let latest = 0;
    /** One module answer, or null when the tool is not listed, refuses or fails. */
    const ask = (name: string, args: Record<string, unknown>): Promise<unknown> =>
      callTool(connectionId, name, args)
        .then((result) => (result.isError ? null : result.structuredContent))
        .catch(() => null);
    const read = () => {
      const mine = ++latest;
      const fresh = () => current && mine === latest;
      const toolNames = [
        ...(offersLearned ? ['ax_learned_memory'] : []),
        ...(offersSettings ? ['ax_settings'] : []),
      ];
      void Promise.all([
        offersOrchestration ? ask('ax_orchestration', { action: 'module' }) : Promise.resolve(null),
        offersLearned && offersSettings ? ask('ax_settings', {}) : Promise.resolve(null),
        offersAdmin ? ask('ax_admin', GOVERNANCE_ARGS) : Promise.resolve(null),
      ]).then(([orchestration, settings, governance]) => {
        if (!fresh()) return;
        setModules({
          env: connectionId,
          state: {
            orchestration: orchestrationOn(orchestration) === true,
            learnedMemory: learnedMemoryModule(toolNames, settings),
            governance: governanceShown(governance) === true,
          },
        });
      });
    };
    read();
    window.addEventListener(MODULES_CHANGED, read);
    return () => {
      current = false;
      window.removeEventListener(MODULES_CHANGED, read);
    };
  }, [connectionId, offersOrchestration, offersLearned, offersSettings, offersAdmin]);
  const moduleState = modules.env === connectionId ? modules.state : NO_MODULES;
  const pages = useMemo(() => visiblePages(names, mode, moduleState), [names, mode, moduleState]);
  const pageIds = useMemo(() => pages.map((p) => p.id), [pages]);
  const groups = useMemo(() => visibleGroups(pages), [pages]);
  const routeKey = connectionId ? `ax-admin:${connectionId}:route` : '';

  const [hash, setHash] = useState(() => window.location.hash);
  // Opening the app without an address continues where this environment was left.
  useEffect(() => {
    if (!routeKey || window.location.hash) return;
    try {
      const saved = window.localStorage.getItem(routeKey);
      if (saved) {
        window.history.replaceState(null, '', saved);
        setHash(saved);
      }
    } catch {
      // Start on the first page.
    }
  }, [routeKey]);
  const route = routeFromHash(hash, pages);
  const routeRef = useRef(route);
  routeRef.current = route;
  const pagesRef = useRef(pages);
  pagesRef.current = pages;

  useEffect(() => {
    const onHash = () => {
      const next = window.location.hash;
      const nextPage = routeFromHash(next, pages).page;
      // A page with unsaved changes keeps the address until the user has answered.
      if (nextPage !== routeRef.current.page && holdNavigation(routeRef.current.page, next)) {
        window.history.replaceState(null, '', hashFor(routeRef.current.page, routeRef.current.item));
        return;
      }
      if (nextPage !== routeRef.current.page) transition(() => setHash(next));
      else setHash(next);
    };
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  }, [pages]);

  useEffect(() => {
    if (!routeKey) return;
    try {
      window.localStorage.setItem(routeKey, hashFor(route.page, route.item));
    } catch {
      // Not remembered.
    }
  }, [routeKey, route.page, route.item]);

  // Pages stay mounted once visited, so they keep their state.
  const [visited, setVisited] = useState<{ env: string | null; pages: PageId[] }>({ env: null, pages: [] });
  const [items, setItems] = useState<Partial<Record<PageId, string | null>>>({});
  // Another environment starts again; the current page is always mounted.
  const mounted = visited.env === connectionId ? visited.pages : [];
  const visitedPages = mounted.includes(route.page) ? mounted : [...mounted, route.page];
  useEffect(() => {
    setVisited((v) => {
      const base = v.env === connectionId ? v.pages : [];
      return base.includes(route.page) && v.env === connectionId ? v : { env: connectionId, pages: [...base.filter((p) => p !== route.page), route.page] };
    });
    setItems((all) => (all[route.page] === route.item ? all : { ...all, [route.page]: route.item }));
  }, [route.page, route.item, connectionId]);

  const go = useCallback((page: PageId, item: string | null = null) => {
    const target = hashFor(page, item);
    if (window.location.hash !== target) window.location.hash = target;
  }, []);

  // An item the page opens by itself (its first row) replaces the address: no step in the history.
  const replace = useCallback((page: PageId, item: string | null = null) => {
    // The live address decides, not the route last rendered: a page the user has just left may still be rendered (D1).
    const target = firstRowAddress(window.location.hash, page, item, pagesRef.current);
    if (!target) return;
    window.history.replaceState(null, '', target);
    setHash(target);
  }, []);

  // ---------- Keyboard ----------
  const [palette, setPalette] = useState(false);
  // Below 860 px the side navigation is a panel behind the Navigation button (SPEC-07 row 16).
  const [navOpen, setNavOpen] = useState(false);
  const menuRef = useRef<HTMLButtonElement>(null);
  // Following a link closes the panel; so does any other change of address.
  useEffect(() => {
    const close = () => setNavOpen(false);
    window.addEventListener('hashchange', close);
    return () => window.removeEventListener('hashchange', close);
  }, []);
  const [settings, setSettings] = useState(false);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'k') {
        event.preventDefault();
        // Not over an open dialog: close that first (review 08-3, see dialogOpen).
        const blocked = dialogOpen();
        setPalette((open) => (open ? false : !blocked));
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  useEffect(() => {
    const page = remote.state === 'ready' ? PAGES.find((p) => p.id === route.page) : undefined;
    document.title = shown ? `${page ? `${page.label} · ` : ''}${shown.name} · Ax Admin` : 'Ax Admin';
  }, [shown, route.page, remote.state]);

  const main = useRef<HTMLElement>(null);
  const firstPage = useRef(true);
  useEffect(() => {
    if (firstPage.current) firstPage.current = false;
    else main.current?.focus({ preventScroll: true });
  }, [route.page]);

  // A server older than this ax-admin offers less (no memory list, no sessions).
  const outdated = ready !== null && !names.includes('ax_memory_manage');
  const [localServer, setLocalServer] = useState<LocalServer | null>(null);
  useEffect(() => {
    if (!outdated || !shown) { setLocalServer(null); return undefined; }
    let live = true;
    void discoverLocal().then((found) => {
      if (live) setLocalServer(found.find((s) => s.url === shown.url && s.running) ?? null);
    });
    return () => { live = false; };
  }, [outdated, shown]);
  const [restarting, setRestarting] = useState(false);
  const restart = async () => {
    if (!localServer) return;
    setRestarting(true);
    try {
      await restartLocal(localServer.serverId);
      toast('ok', 'The server runs on the new build. Memory and Sessions are complete now.');
      props.onRetry();
    } catch (e) {
      toast('err', e instanceof Error ? e.message : 'The restart failed');
    } finally {
      setRestarting(false);
    }
  };

  const active = useMemo<ActiveConnection | null>(
    () => (ready ? { id: ready.connection.id, name: ready.connection.name, url: ready.connection.url, folder: ready.connection.folder, changed } : null),
    [ready, changed],
  );
  // Admin access follows the server's own marking of its tools (ax:admin scope), not names.
  const access = hasAdminAccess(tools) ? 'admin' : names.includes('ax_remember') ? 'write' : 'read';
  // Until the server's tools are known no page is chosen yet; show none rather than the fallback.
  const currentPage = remote.state === 'ready' ? PAGES.find((p) => p.id === route.page) : undefined;
  // The group of the open page, for the multi color accent (design.css). No page, no group.
  const pillar = currentPage?.group;
  useEffect(() => {
    const root = document.documentElement;
    if (pillar) root.setAttribute('data-pillar', pillar); else root.removeAttribute('data-pillar');
    return () => root.removeAttribute('data-pillar');
  }, [pillar]);
  const currentGroup = NAV_GROUPS.find((g) => g.id === currentPage?.group);

  return (
    <ModeContext.Provider value={modeState}>
      <ToastContext.Provider value={toast}>
        <UiNamespaceContext.Provider value={`ax-admin:${connectionId ?? 'none'}`}>
          <div className="shell">
            <GridBackdrop />
            {navOpen && <div className="side-scrim" aria-hidden="true" onClick={() => setNavOpen(false)} />}
            <aside className={`side${navOpen ? ' side--open' : ''}`} id="main-navigation-panel"
              onKeyDown={(e) => { if (e.key === 'Escape' && navOpen) { e.stopPropagation(); setNavOpen(false); menuRef.current?.focus(); } }}>
              <a className="side-brand" href={hashFor('overview')} aria-label="Ax Admin overview">
                <span className="ax-app-wordmark"><AxMark /></span>
                <span className="side-brand-sub mono">admin</span>
              </a>
              <nav className="side-nav" aria-label="Main navigation">
                {groups.map((group) => {
                  const list = pages.filter((p) => p.group === group.id);
                  if (group.id === 'home') {
                    return <div key={group.id} className="side-home" data-pillar={group.id}>{list.map((p) => <NavLink key={p.id} page={p.id} label={p.label} icon={p.icon} active={route.page === p.id} />)}</div>;
                  }
                  return (
                    <div key={group.id} className="side-section" data-pillar={group.id}>
                      <div className="side-section-label">
                        <span>{group.label}</span>
                      </div>
                      {list.map((p) => <NavLink key={p.id} page={p.id} label={p.label} icon={p.icon} active={route.page === p.id} />)}
                    </div>
                  );
                })}
              </nav>
              <button type="button" className={`side-mode side-mode--${mode}`} onClick={() => setSettings(true)} title="Change how much you see">
                <Icon name={MODES.find((m) => m.id === mode)?.icon ?? 'settings'} />
                <span className="side-mode-text">
                  <span className="side-mode-name">{MODES.find((m) => m.id === mode)?.label} mode</span>
                  <span className="side-mode-hint">{mode === 'hardcore' ? 'all the switches' : 'show more or less'}</span>
                </span>
              </button>
            </aside>

            <div className="main">
              <header className="top">
                <button type="button" ref={menuRef} className="icon-btn top-menu" aria-label="Navigation" aria-expanded={navOpen}
                  aria-controls="main-navigation-panel" onClick={() => setNavOpen((open) => !open)}><Icon name="menu" /></button>
                <div className="top-crumbs">
                  {currentGroup && currentGroup.id !== 'home' && (
                    <span className="crumb-section mono">{currentGroup.label}</span>
                  )}
                  <span className="crumb-page">{currentPage?.label}</span>
                </div>
                <div className="top-tools">
                  {store && <BusyDot store={store} />}
                  <button type="button" className="top-search" onClick={() => setPalette(true)} title="Search everything (Cmd K)">
                    {/* Named by its content: the visible words first, then the rest for a screen reader (WCAG 2.5.3). */}
                    <Icon name="search" /> <span>Jump to…</span> <kbd>⌘K</kbd><span className="sr-only">, search everything</span>
                  </button>
                  <span className="env-chip" title={shown?.url} data-testid="active-name">
                    <span className={`env-dot env-dot--${remote.state}`} aria-hidden="true" />
                    {shown?.name}
                  </span>
                  <button type="button" className="icon-btn" onClick={() => setSettings(true)} aria-label="Settings" title="Settings"><Icon name="settings-gear" /></button>
                  <button type="button" className="icon-btn" onClick={props.onConnections} aria-label="Connections" aria-haspopup="dialog" title="Connections"><Icon name="plug" /></button>
                  <button type="button" className="icon-btn" onClick={props.onDisconnect} disabled={props.disconnecting} aria-label="Disconnect" title="Disconnect: stop using this environment, it stays saved"><Icon name="debug-disconnect" /></button>
                </div>
              </header>

              <main ref={main} className="content" id="main-content" tabIndex={-1}>
                <UpdateBanner status={update} serverVersion={serverVersion} onStatus={setUpdate} focus={updateFocus} />
                <RestartedBar />
                {outdated && (
                  <div className="update-bar" role="status">
                    <Icon name="sync" />
                    <span>
                      <strong>This Ax server is older than ax-admin.</strong>{' '}
                      Memory, Sessions and rule and skill management show less until it runs the newest version.
                      {!localServer && <> Restart it where it runs: <code>ax mcp remote serve --config …</code></>}
                    </span>
                    {localServer && (
                      <button type="button" className="btn btn-sm" disabled={restarting} onClick={() => void restart()}>
                        {restarting ? 'Restarting…' : 'Restart on the new build'}
                      </button>
                    )}
                  </div>
                )}
                {props.notice && (
                  <div className="settings-toast settings-toast--warn admin-notice" role="alert">
                    <span>{props.notice}</span>
                    <button type="button" className="btn btn-subtle btn-sm" onClick={props.onDismissNotice}>Dismiss</button>
                  </div>
                )}
                {remote.state === 'loading' && <PageLoading label={`Connecting to ${shown?.name ?? 'the environment'}…`} />}
                {remote.state === 'error' && (
                  <div className="page">
                    <StartAx connection={shown} onStarted={props.onRetry} />
                    <div className="settings-toast settings-toast--err" role="alert"><strong>{shown?.name ?? 'The environment'} is unavailable.</strong> {remote.message}</div>
                    <div className="admin-actions">
                      <button type="button" className="btn" onClick={props.onRetry}>Try again</button>
                      <button type="button" className="btn btn-secondary" onClick={props.onConnections}>Open connections</button>
                      <button type="button" className="btn btn-subtle" onClick={props.onDisconnect} disabled={props.disconnecting}>Disconnect</button>
                    </div>
                  </div>
                )}
                {active && store && (
                  <ActiveConnectionContext.Provider value={active}>
                    <StoreContext.Provider value={store}>
                     <ProjectRepoProvider enabled={names.includes('ax_status')}>
                      {names.includes('ax_answer') && <ModelJobs />}
                      {visitedPages.filter((id) => pageIds.includes(id)).map((id) => (
                        <PageFrame key={`${active.id}:${id}`} id={id} active={id === route.page} item={id === route.page ? route.item : items[id] ?? null} go={go} replace={replace}>
                          <ErrorBoundary fallbackTitle="This view failed to render">
                            <PageView page={id} tools={tools} pages={pageIds} />
                          </ErrorBoundary>
                        </PageFrame>
                      ))}
                      {palette && <Palette store={store} pages={pages.map((p) => ({ id: p.id, label: p.label, icon: p.icon, hint: p.hint, section: NAV_GROUPS.find((g) => g.id === p.group)?.label ?? '' }))} go={go} mode={mode} setMode={setMode} onClose={() => setPalette(false)} onSettings={() => setSettings(true)} />}
                     </ProjectRepoProvider>
                    </StoreContext.Provider>
                  </ActiveConnectionContext.Provider>
                )}
              </main>

              <footer className="foot" aria-label="Connection status">
                {ready && (
                  <>
                    <span data-testid="ax-version">{ready.info.serverName || 'Ax'} {ready.info.serverVersion}</span>
                    {ready.info.adminVersion && <span data-testid="admin-version">AX Admin {ready.info.adminVersion}</span>}
                    {updateBadge && (
                      <button type="button" className="foot-update" data-testid="update-badge" onClick={() => setUpdateFocus((n) => n + 1)} title="Show the update">
                        <Icon name="arrow-circle-up" /> {updateBadge}
                      </button>
                    )}
                    <span>{tools.length} tools</span>
                    <span data-testid="access-level">{access} access</span>
                    <span className="foot-right mono">MCP {ready.info.protocolVersion}</span>
                  </>
                )}
                {remote.state === 'error' && <span>not connected</span>}
              </footer>
            </div>

            {settings && <SettingsDialog mode={mode} onMode={(m) => { setMode(m); setSettings(false); }} onClose={() => setSettings(false)} />}
            {props.panel}
            <div className="toast-stack" aria-live="polite">
              {toasts.map((t) => (
                <div key={t.id} className={`settings-toast settings-toast--${t.kind}`} role={t.kind === 'err' ? 'alert' : 'status'}>
                  <Icon name={t.kind === 'ok' ? 'check' : t.kind === 'err' ? 'error' : 'warning'} /> <span>{t.text}</span>
                </div>
              ))}
            </div>
          </div>
        </UiNamespaceContext.Provider>
      </ToastContext.Provider>
    </ModeContext.Provider>
  );
}

/** How a navigation icon moves when its item is clicked; an icon not listed pops. */
const NAV_MOTION: Record<string, string> = {
  'settings-gear': 'spin', history: 'spin-back', compass: 'spin', rocket: 'launch', play: 'nudge', output: 'nudge',
  search: 'swing', tools: 'swing', law: 'swing', pulse: 'beat', flame: 'beat', lightbulb: 'beat', plug: 'nudge',
  'debug-disconnect': 'swing', calendar: 'flip', book: 'flip', files: 'flip', checklist: 'flip', 'credit-card': 'flip',
  graph: 'rise', dashboard: 'rise', database: 'rise', server: 'rise', 'server-environment': 'rise', 'server-process': 'rise',
  home: 'hop', hubot: 'hop', 'mortar-board': 'hop', unlock: 'swing',
};

function NavLink({ page, label, icon, active }: { page: PageId; label: string; icon: string; active: boolean }) {
  // Counts clicks: a new key remounts the icon, which starts its animation again.
  const [taps, setTaps] = useState(0);
  return (
    <a href={hashFor(page)} className={`side-link${active ? ' side-link--active' : ''}`} aria-current={active ? 'page' : undefined}
      onClick={() => setTaps((n) => n + 1)}>
      <Icon key={taps} name={icon} className={taps ? `nav-motion nav-motion--${NAV_MOTION[icon] ?? 'pop'}` : ''} />
      <span>{label}</span>
    </a>
  );
}

function BusyDot({ store }: { store: QueryStore }) {
  return (
    <StoreContext.Provider value={store}>
      <BusyDotInner />
    </StoreContext.Provider>
  );
}

function BusyDotInner() {
  const busy = useStoreBusy();
  return <span className={`busy-dot${busy ? ' busy-dot--on' : ''}`} role="status" aria-label={busy ? 'Loading' : 'Up to date'} title={busy ? 'Loading…' : 'Up to date'} />;
}

/** One kept-alive page; hidden pages keep their state and scroll position. */
function PageFrame({ id, active, item, go, replace, children }: { id: PageId; active: boolean; item: string | null; go: Navigation['go']; replace: (page: PageId, item: string | null) => void; children: ReactNode }) {
  const nav = useMemo<Navigation>(() => ({
    page: id,
    item,
    go,
    setItem: (next) => go(id, next),
    replaceItem: (next) => replace(id, next),
    active,
  }), [id, item, go, replace, active]);
  return (
    <section className={`page-frame${active ? ' page-frame--active' : ''}`} hidden={!active} aria-hidden={!active}>
      <NavigationContext.Provider value={nav}>{children}</NavigationContext.Provider>
    </section>
  );
}

function Palette({ store, pages, go, mode, setMode, onClose, onSettings }: {
  store: QueryStore;
  pages: { id: PageId; label: string; icon: string; hint: string; section: string }[];
  go: Navigation['go'];
  mode: Mode;
  setMode: (m: Mode) => void;
  onClose: () => void;
  onSettings: () => void;
}) {
  // Re-read the cache when background loads finish.
  const [tick, setTick] = useState(0);
  const [accent, setAccent] = useAccent();
  useEffect(() => store.subscribeAll(() => setTick((n) => n + 1)), [store]);
  const commands = useMemo<Command[]>(() => {
    const list: Command[] = pages.map((p) => ({ id: `page:${p.id}`, title: p.label, group: p.section || 'Page', hint: p.hint, icon: p.icon, run: () => go(p.id) }));
    const has = (id: PageId) => pages.some((p) => p.id === id);
    if (has('shared-rules')) {
      for (const result of store.resultsOf('ax_rules').slice(0, 1)) {
        for (const rule of rulesFrom(result.structuredContent)) list.push({ id: `rule:${rule.id}`, title: rule.id, group: 'Rule', hint: rule.description, icon: 'law', run: () => go('shared-rules', rule.id) });
      }
    }
    if (has('shared-skills')) {
      for (const result of store.resultsOf('ax_skill').slice(0, 3)) {
        for (const skill of skillsFrom(result.structuredContent)) list.push({ id: `skill:${skill.id}`, title: skill.id, group: 'Skill', hint: skill.description, icon: 'book', run: () => go('shared-skills', skill.id) });
      }
    }
    for (const def of MODES) {
      if (def.id !== mode) list.push({ id: `mode:${def.id}`, title: `Switch to ${def.label} mode`, group: 'Mode', hint: def.tagline, icon: def.icon, run: () => setMode(def.id) });
    }
    for (const def of ACCENTS) {
      if (def.id !== accent) list.push({ id: `accent:${def.id}`, title: `Accent: ${def.label}`, group: 'Accent', hint: 'The accent color of this browser', icon: 'symbol-color', run: () => setAccent(def.id) });
    }
    list.push({ id: 'settings', title: 'Settings', group: 'App', hint: 'Experience mode and accent color', icon: 'settings-gear', run: onSettings });
    return list;
  }, [pages, store, go, mode, setMode, accent, setAccent, onSettings, tick]); // eslint-disable-line react-hooks/exhaustive-deps
  // Rules and skills are loaded in the background so the palette can find them.
  useEffect(() => {
    if (pages.some((p) => p.id === 'shared-rules')) void store.fetch('ax_rules', {}).catch(() => {});
    if (pages.some((p) => p.id === 'shared-skills')) void store.fetch('ax_skill', {}).catch(() => {});
  }, [store, pages]);
  // With an answer model on, the palette also asks ax: the text opens a new chat on History.
  const { id: connectionId } = useActiveConnection();
  const [modelOn, setModelOn] = useState(false);
  useEffect(() => {
    let live = true;
    if (pages.some((p) => p.id === 'memory-history')) void answerStatus(connectionId).then((st) => { if (live) setModelOn(st?.available === true); });
    return () => { live = false; };
  }, [connectionId, pages]);
  const onAsk = useCallback((text: string) => {
    // A new chat: what History kept from an earlier one goes.
    try { window.sessionStorage.removeItem('ax-admin.chat.history'); } catch { /* blocked storage: History starts a chat anyway */ }
    go('memory-history', text);
  }, [go]);
  return <CommandPalette commands={commands} onClose={onClose} onAsk={modelOn ? onAsk : null} />;
}

/** ax-admin restarted under this page and a fresh request token did not help: say so, with a reload. */
function RestartedBar() {
  const [restarted, setRestarted] = useState(false);
  useEffect(() => {
    const on = () => setRestarted(true);
    window.addEventListener(ADMIN_RESTARTED, on);
    return () => window.removeEventListener(ADMIN_RESTARTED, on);
  }, []);
  if (!restarted) return null;
  return (
    <div className="update-bar" role="alert" data-testid="admin-restarted">
      <Icon name="refresh" />
      <span><strong>AX Admin restarted.</strong> Reload the page to go on; what you changed here is kept where it was saved.</span>
      <button type="button" className="btn btn-sm" onClick={() => window.location.reload()}>Reload</button>
    </div>
  );
}
