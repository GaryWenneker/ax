import { useCallback, useEffect, useState } from 'react';

import StatsPage from './pages/Stats';
import NodesPage from './pages/Nodes';
import GraphPage from './pages/Graph';
import FilesPage from './pages/Files';
import SearchPage from './pages/Search';
import PolicyRulesPage from './pages/PolicyRules';
import PolicyRuleEditor from './pages/PolicyRuleEditor';
import PolicySkillsPage from './pages/PolicySkills';
import PolicySkillEditor from './pages/PolicySkillEditor';
import PolicyMatchPage from './pages/PolicyMatch';
import PolicyReviewPage from './pages/PolicyReview';
import PolicySyncPage from './pages/PolicySync';
import UnresolvedPage from './pages/Unresolved';
import ShipPage from './pages/Ship';
import SettingsPage from './pages/Settings';
import LoggingPage from './pages/Logging';
import SavingsPage from './pages/Savings';
import PricesPage from './pages/Prices';
import MemoryPage from './pages/Memory';
import StatusBar from './components/StatusBar';
import { McpQualityHost } from './components/McpQualitySlideout';
import HeaderWaves from './components/HeaderWaves';
import LoggingProjectSwitch from './components/LoggingProjectSwitch';
import SidebarResizeHandle, { initSidebarWidth } from './components/SidebarResize';
import { initBladeWidth } from './components/BladeResize';
import { NavIcon, adjustUiScale, initUiScale, loadUiScale, type NavId } from './components/NavIcons';
import { ErrorBoundary } from './components/ErrorBoundary';
import { UiProvider } from './context/UiContext';
import { initTheme } from './lib/themes';
import { AX_FULL_NAME } from './lib/brand';
import {
  FULL_BLEED_PAGES,
  migrateLegacyHash,
  navigateRoute,
  parseLocation,
  type Page,
  type RouteState,
} from './lib/routes';
import { fetchShipConfig } from './shipApi';
import { WORKSPACE_SWITCHED } from './workspaceEvents';

const NAV_MAIN_BASE: Array<{ id: NavId; label: string }> = [
  { id: 'stats', label: 'Stats' },
  { id: 'nodes', label: 'Nodes' },
  { id: 'graph', label: 'Graph' },
  { id: 'files', label: 'Files' },
  { id: 'search', label: 'Search' },
  { id: 'unresolved', label: 'Unresolved' },
  { id: 'savings', label: 'Savings' },
  { id: 'prices', label: 'Prices' },
  { id: 'ship', label: 'Command Center' },
];

const NAV_CONFIG: Array<{ id: NavId; label: string }> = [
  { id: 'settings', label: 'Settings' },
  { id: 'logging', label: 'Logging' },
];

const NAV_KNOWLEDGE: Array<{ id: NavId; label: string }> = [
  { id: 'policy-rules', label: 'Rules' },
  { id: 'policy-skills', label: 'Skills' },
  { id: 'memory', label: 'Memory' },
];

const NAV_POLICY_SYNC: Array<{ id: NavId; label: string }> = [
  { id: 'policy-sync', label: 'Sync' },
  { id: 'policy-review', label: 'Review' },
];

const SCALE_STEP = 0.05;

/** True when hosted inside Takumi 匠 / IDE webview (`?embed=1` or `?takumi=1`). */
function detectEmbedMode(): boolean {
  try {
    const q = new URLSearchParams(window.location.search);
    return q.get('embed') === '1' || q.get('takumi') === '1' || q.get('bonzai') === '1';
  } catch {
    return false;
  }
}

function stripValid(parsed: RouteState & { valid?: boolean }): RouteState {
  const { valid: _valid, ...route } = parsed;
  return route;
}

function AppShell() {
  const [route, setRoute] = useState<RouteState>(() => stripValid(parseLocation()));
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [fontScale, setFontScale] = useState(loadUiScale);
  const [showSavings, setShowSavings] = useState(true);
  const [workspaceKey, setWorkspaceKey] = useState(0);
  const [embedMode] = useState(detectEmbedMode);
  const [mcpReloadBusy, setMcpReloadBusy] = useState(false);
  const [mcpToast, setMcpToast] = useState<{ kind: 'ok' | 'err'; text: string } | null>(null);

  const { page, ruleId: editRuleId, skillName: editSkillName, sonarTab, ruleEditMode, skillEditMode, origin: routeOrigin, projectId: routeProjectId } = route;

  function refreshNavConfig() {
    fetchShipConfig()
      .then((d) => {
        setShowSavings(d.config.ui?.show_savings ?? d.config.ui?.show_tokens ?? true);
      })
      .catch(() => {});
  }

  function applyRoute(next: RouteState, replace = false) {
    setRoute(next);
    navigateRoute(next, replace);
  }

  function syncRouteFromBrowser() {
    const parsed = parseLocation();
    setRoute(stripValid(parsed));
    if (!parsed.valid) {
      navigateRoute(stripValid(parsed), true);
    }
    refreshNavConfig();
  }

  useEffect(() => {
    initUiScale();
    initSidebarWidth();
    initBladeWidth();
    initTheme();
    setFontScale(loadUiScale());
    if (embedMode) {
      document.documentElement.dataset.axEmbed = '1';
      document.body.classList.add('ax-embed');
    }

    migrateLegacyHash();
    const initial = parseLocation();
    setRoute(stripValid(initial));
    if (!initial.valid || window.location.pathname === '/' || window.location.pathname === '') {
      navigateRoute(stripValid(initial), true);
    }

    refreshNavConfig();
  }, [embedMode]);

  useEffect(() => {
    function onWorkspaceSwitched() {
      setWorkspaceKey((k) => k + 1);
      refreshNavConfig();
    }
    window.addEventListener(WORKSPACE_SWITCHED, onWorkspaceSwitched);
    return () => window.removeEventListener(WORKSPACE_SWITCHED, onWorkspaceSwitched);
  }, []);

  useEffect(() => {
    if (!sidebarOpen) return;
    const prev = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    function onKey(e: KeyboardEvent) {
      if (e.key === 'Escape') setSidebarOpen(false);
    }
    window.addEventListener('keydown', onKey);
    return () => {
      document.body.style.overflow = prev;
      window.removeEventListener('keydown', onKey);
    };
  }, [sidebarOpen]);

  useEffect(() => {
    if (page === 'sonar' || page === 'agent') {
      const next = { ...route, page: 'stats' as const };
      setRoute(next);
      navigateRoute(next, true);
    }
  }, [page]);

  useEffect(() => {
    if (page === 'savings' && !showSavings) {
      const next = { ...route, page: 'stats' as const };
      setRoute(next);
      navigateRoute(next, true);
    }
  }, [page, showSavings]);

  useEffect(() => {
    function onPopState() {
      syncRouteFromBrowser();
    }
    window.addEventListener('popstate', onPopState);
    function onShipConfigUpdated(ev: Event) {
      const detail = (ev as CustomEvent<{ show_savings?: boolean }>).detail;
      if (typeof detail?.show_savings === 'boolean') {
        setShowSavings(detail.show_savings);
      }
      refreshNavConfig();
    }
    window.addEventListener('ax-ship-config-updated', onShipConfigUpdated);
    return () => {
      window.removeEventListener('popstate', onPopState);
      window.removeEventListener('ax-ship-config-updated', onShipConfigUpdated);
    };
  }, []);

  function navigate(
    p: Page,
    extras?: Partial<Pick<RouteState, 'ruleId' | 'skillName' | 'kind' | 'sonarTab' | 'ruleEditMode' | 'skillEditMode' | 'origin' | 'projectId'>>,
  ) {
    const keepRules = p === 'policy-rules' || p === 'policy-rule-edit';
    const keepSkills = p === 'policy-skills' || p === 'policy-skill-edit';
    const next: RouteState = {
      page: p,
      ruleId: extras?.ruleId !== undefined ? extras.ruleId : keepRules ? editRuleId : null,
      skillName: extras?.skillName !== undefined ? extras.skillName : keepSkills ? editSkillName : null,
      kind: extras?.kind !== undefined ? extras.kind : p === 'unresolved' ? route.kind : null,
      sonarTab: extras?.sonarTab ?? route.sonarTab,
      ruleEditMode: false,
      skillEditMode: false,
      origin: extras?.origin !== undefined ? extras.origin : keepRules || keepSkills ? route.origin : null,
      projectId: extras?.projectId !== undefined ? extras.projectId : keepRules || keepSkills ? route.projectId : null,
    };
    if (p === 'policy-rule-edit') {
      next.ruleEditMode = extras?.ruleEditMode ?? Boolean(next.ruleId);
    } else if (extras?.ruleEditMode !== undefined) {
      next.ruleEditMode = extras.ruleEditMode;
    }
    if (p === 'policy-skill-edit') {
      next.skillEditMode = extras?.skillEditMode ?? Boolean(next.skillName);
    } else if (extras?.skillEditMode !== undefined) {
      next.skillEditMode = extras.skillEditMode;
    }
    setRoute(next);
    setSidebarOpen(false);
    navigateRoute(next);
  }

  const selectPolicyRule = useCallback(
    (id: string | null) => {
      navigate('policy-rules', { ruleId: id, ruleEditMode: false });
    },
    [editRuleId, editSkillName, route.kind, route.sonarTab],
  );

  const selectPolicySkill = useCallback(
    (name: string | null) => {
      navigate('policy-skills', { skillName: name, skillEditMode: false });
    },
    [editRuleId, editSkillName, route.kind, route.sonarTab],
  );

  // Old bookmarks: /policy/rules/edit?id=x → slideout view at /policy/rules?id=x
  useEffect(() => {
    if (page === 'policy-rule-edit' && editRuleId && !ruleEditMode) {
      applyRoute(
        {
          page: 'policy-rules',
          ruleId: editRuleId,
          skillName: editSkillName,
          kind: route.kind,
          sonarTab: route.sonarTab,
          ruleEditMode: false,
          skillEditMode: false,
        },
        true,
      );
    }
    if (page === 'policy-skill-edit' && editSkillName && !skillEditMode) {
      applyRoute(
        {
          page: 'policy-skills',
          ruleId: editRuleId,
          skillName: editSkillName,
          kind: route.kind,
          sonarTab: route.sonarTab,
          ruleEditMode: false,
          skillEditMode: false,
        },
        true,
      );
    }
  }, [page, editRuleId, editSkillName, ruleEditMode, skillEditMode, route.kind, route.sonarTab]);

  function adjFont(delta: number) {
    setFontScale(adjustUiScale(delta));
  }

  async function reloadMcpDaemon() {
    if (mcpReloadBusy) return;
    setMcpReloadBusy(true);
    setMcpToast(null);
    try {
      const res = await fetch('/api/ops/mcp-reload', { method: 'POST' });
      const body = (await res.json()) as {
        ok?: boolean;
        error?: string;
        startedPid?: number;
        connected?: boolean;
        hint?: string;
      };
      if (!res.ok || body.ok === false) {
        setMcpToast({
          kind: 'err',
          text: body.error || body.hint || 'MCP reload failed',
        });
      } else {
        const pid = body.startedPid ? ` pid ${body.startedPid}` : '';
        setMcpToast({
          kind: 'ok',
          text: `MCP daemon reloaded${pid}. ${body.hint || 'If the IDE is still DEGRADED, restart MCP servers there.'}`,
        });
      }
    } catch (e) {
      setMcpToast({
        kind: 'err',
        text: e instanceof Error ? e.message : 'MCP reload request failed',
      });
    } finally {
      setMcpReloadBusy(false);
      setSidebarOpen(false);
    }
  }

  const navMain = NAV_MAIN_BASE.filter((n) => {
    if (n.id === 'savings' && !showSavings) return false;
    return true;
  });

  const containerClass = FULL_BLEED_PAGES.has(page) ? 'container container--full' : 'container';

  return (
    <>
      {sidebarOpen && (
        <div
          className="sidebar-overlay open"
          onClick={() => setSidebarOpen(false)}
          aria-hidden="true"
        />
      )}

      <div className={`app${embedMode ? ' app--embed' : ''}`}>
        {!embedMode && (
        <header className="titlebar">
          <div className="titlebar-inner">
            <div style={{ display: 'flex', alignItems: 'center', gap: '8px' }}>
              <button
                className="hamburger"
                type="button"
                onClick={() => setSidebarOpen(!sidebarOpen)}
                aria-label="Toggle menu"
                aria-expanded={sidebarOpen}
              >
                <i className="codicon codicon-menu" aria-hidden="true" />
              </button>
              <span className="titlebar-brand" title={AX_FULL_NAME}>
                <abbr className="titlebar-brand-ax" title={AX_FULL_NAME}>
                  ax
                </abbr>{' '}
                <span>/ graph + policy</span>
              </span>
            </div>
            <div className="titlebar-tools">
              <LoggingProjectSwitch variant="header" />
              <div className="font-ctrl">
                <button type="button" className="font-btn" onClick={() => adjFont(-SCALE_STEP)} title="Smaller text" aria-label="Smaller text">
                  <i className="codicon codicon-remove" aria-hidden="true" />
                </button>
                <span className="font-size-lbl">{Math.round(fontScale * 100)}%</span>
                <button type="button" className="font-btn" onClick={() => adjFont(SCALE_STEP)} title="Larger text" aria-label="Larger text">
                  <i className="codicon codicon-add" aria-hidden="true" />
                </button>
              </div>
            </div>
          </div>
          <HeaderWaves />
        </header>
        )}
        {embedMode && (
          <button
            className="hamburger embed-menu"
            type="button"
            onClick={() => setSidebarOpen(!sidebarOpen)}
            aria-label="Toggle menu"
            aria-expanded={sidebarOpen}
          >
            <i className="codicon codicon-menu" aria-hidden="true" />
          </button>
        )}

        <nav className={`sidebar${sidebarOpen ? ' open' : ''}`} aria-label="Main navigation">
          {navMain.map((n) => (
            <button
              key={n.id}
              type="button"
              className={`nav-item${page === n.id ? ' active' : ''}`}
              onClick={() => navigate(n.id as Page)}
            >
              <NavIcon id={n.id} />
              {n.label}
            </button>
          ))}
          <div className="nav-section-label">Configuration</div>
          {NAV_CONFIG.map((n) => (
            <button
              key={n.id}
              type="button"
              className={`nav-item${page === n.id ? ' active' : ''}`}
              onClick={() => navigate(n.id as Page)}
            >
              <NavIcon id={n.id} />
              {n.label}
            </button>
          ))}
          <div className="nav-section-label">Rules · Skills · Memory</div>
          {NAV_KNOWLEDGE.map((n) => (
            <button
              key={n.id}
              type="button"
              className={`nav-item${page === n.id || (n.id === 'policy-rules' && page === 'policy-rule-edit') || (n.id === 'policy-skills' && page === 'policy-skill-edit') ? ' active' : ''}`}
              onClick={() => navigate(n.id as Page)}
            >
              <NavIcon id={n.id} />
              {n.label}
            </button>
          ))}
          <div className="nav-divider" aria-hidden="true" />
          {NAV_POLICY_SYNC.map((n) => (
            <button
              key={n.id}
              type="button"
              className={`nav-item${page === n.id ? ' active' : ''}`}
              onClick={() => navigate(n.id as Page)}
            >
              <NavIcon id={n.id} />
              {n.label}
            </button>
          ))}
          <div className="nav-section-label">Ops</div>
          <button
            type="button"
            className="nav-item nav-item--action"
            onClick={() => void reloadMcpDaemon()}
            disabled={mcpReloadBusy}
            title="Restart the shared MCP daemon and clear stale locks"
          >
            <i className="codicon codicon-refresh" aria-hidden="true" />
            {mcpReloadBusy ? 'Reloading MCP…' : 'Reload MCP'}
          </button>
        </nav>

        <SidebarResizeHandle />

        <div className="workspace">
          {mcpToast && (
            <div
              className={`settings-toast settings-toast--${mcpToast.kind} mcp-reload-toast`}
              role="status"
            >
              <span>{mcpToast.text}</span>
              <button
                type="button"
                className="mcp-reload-toast-dismiss"
                onClick={() => setMcpToast(null)}
                aria-label="Dismiss"
              >
                ✕
              </button>
            </div>
          )}
          <main className={containerClass} id="main-content">
            <ErrorBoundary key={page} fallbackTitle="This view failed to render">
            {page === 'stats' && <StatsPage key={workspaceKey} />}
            {page === 'nodes' && <NodesPage key={workspaceKey} />}
            {page === 'graph' && <GraphPage key={workspaceKey} />}
            {page === 'files' && <FilesPage key={workspaceKey} />}
            {page === 'search' && <SearchPage key={workspaceKey} />}
            {page === 'memory' && <MemoryPage key={workspaceKey} />}
            {page === 'unresolved' && <UnresolvedPage key={workspaceKey} route={route} onRouteChange={applyRoute} />}
            {page === 'savings' && showSavings && <SavingsPage key={workspaceKey} />}
            {page === 'prices' && <PricesPage key={workspaceKey} />}
            {page === 'ship' && <ShipPage key={workspaceKey} />}
            {page === 'settings' && <SettingsPage key={workspaceKey} />}
            {page === 'logging' && <LoggingPage key={workspaceKey} />}
            {(page === 'policy-rules' || (page === 'policy-rule-edit' && editRuleId && !ruleEditMode)) && (
              <PolicyRulesPage
                key={workspaceKey}
                selectedId={editRuleId}
                onSelect={selectPolicyRule}
                onEditFull={(id, origin, projectId) =>
                  navigate('policy-rule-edit', { ruleId: id, ruleEditMode: true, origin: origin ?? null, projectId: projectId ?? null })
                }
                onMatch={() => navigate('policy-match')}
              />
            )}
            {page === 'policy-rule-edit' && (ruleEditMode || !editRuleId) && (
              <PolicyRuleEditor
                key={workspaceKey}
                ruleId={editRuleId}
                origin={routeOrigin === 'global' ? 'global' : undefined}
                projectId={routeProjectId ?? undefined}
                onBack={() => navigate('policy-rules', { ruleId: editRuleId, ruleEditMode: false })}
              />
            )}
            {(page === 'policy-skills' || (page === 'policy-skill-edit' && editSkillName && !skillEditMode)) && (
              <PolicySkillsPage
                key={workspaceKey}
                selectedName={editSkillName}
                onSelect={selectPolicySkill}
                onEditFull={(name, origin, projectId) =>
                  navigate('policy-skill-edit', { skillName: name, skillEditMode: true, origin: origin ?? null, projectId: projectId ?? null })
                }
                onMatch={() => navigate('policy-match')}
              />
            )}
            {page === 'policy-skill-edit' && (skillEditMode || !editSkillName) && (
              <PolicySkillEditor
                key={workspaceKey}
                skillName={editSkillName}
                origin={routeOrigin === 'global' ? 'global' : undefined}
                projectId={routeProjectId ?? undefined}
                onBack={() => navigate('policy-skills', { skillName: editSkillName, skillEditMode: false })}
              />
            )}
            {page === 'policy-match' && <PolicyMatchPage key={workspaceKey} onClose={() => navigate('policy-rules')} />}
            {page === 'policy-sync' && (
              <PolicySyncPage key={workspaceKey} onOpenReview={() => navigate('policy-review')} />
            )}
            {page === 'policy-review' && <PolicyReviewPage key={workspaceKey} />}
            </ErrorBoundary>
          </main>
        </div>

        <StatusBar />
        <McpQualityHost />
      </div>
    </>
  );
}

export default function App() {
  return (
    <UiProvider>
      <AppShell />
    </UiProvider>
  );
}
