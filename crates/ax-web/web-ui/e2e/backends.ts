/**
 * Which backend each e2e spec needs. Every spec file must be listed here once
 * (src/lib/e2eBackends.test.ts checks it).
 *
 * - `mocked`: the spec mocks every API call it makes (page.route or mockApi), so
 *   it runs against the UI alone. `npm run test:e2e` runs these by default and
 *   starts its own Vite server; CI runs them on every frontend change.
 * - `live`: the spec needs a running `ax web` with project data (rules such as
 *   english-only, graph nodes, log rows, the site screenshot fixtures). Run them
 *   with AX_E2E_BACKEND=live against AX_WEB_URL (default http://127.0.0.1:7070).
 *   memory-files and vault-folders write to that project and remove what they
 *   added when they finish; use a scratch project.
 */
export type E2eBackend = 'mocked' | 'live';

export const E2E_SPECS: Record<string, E2eBackend> = {
  'access-settings.spec.ts': 'mocked',
  'access-workflows.spec.ts': 'mocked',
  'admin-brand-home.spec.ts': 'mocked',
  'agent-retired.spec.ts': 'live',
  'app-feel.spec.ts': 'live',
  'auth-gate-transient.spec.ts': 'mocked',
  'azure-portal.spec.ts': 'mocked',
  'blade-dismiss.spec.ts': 'live',
  'calm-lists.spec.ts': 'live',
  'column-accessibility.spec.ts': 'mocked',
  'column-filter-listeners.spec.ts': 'mocked',
  'command-center-auth.spec.ts': 'mocked',
  'continuity-draft.spec.ts': 'mocked',
  'continuity-panel.spec.ts': 'mocked',
  'control-spacing.spec.ts': 'mocked',
  'file-preview-race.spec.ts': 'mocked',
  'file-tree-filter-expansion.spec.ts': 'mocked',
  'focus-row-density.spec.ts': 'live',
  'graph-obsidian.spec.ts': 'mocked',
  'graph-selection-idle.spec.ts': 'mocked',
  'graph-stale-load.spec.ts': 'mocked',
  'ide-install.spec.ts': 'live',
  'label-filter-keyboard.spec.ts': 'mocked',
  'link-picker-search.spec.ts': 'live',
  'list-columns.spec.ts': 'live',
  'logging-blade.spec.ts': 'live',
  'logging-call-context.spec.ts': 'mocked',
  'logging-history-failure.spec.ts': 'mocked',
  'logging-layout.spec.ts': 'mocked',
  'logging-text.spec.ts': 'live',
  'logging-trace-cap.spec.ts': 'mocked',
  'md-editor-caret.spec.ts': 'live',
  'memory-files.spec.ts': 'live',
  'memory-stable.spec.ts': 'live',
  'mobile-command-center.spec.ts': 'live',
  'mobile-smoke.spec.ts': 'live',
  'nodes-scroll.spec.ts': 'live',
  'policy-comma-values.spec.ts': 'mocked',
  'policy-graph-unsaved.spec.ts': 'mocked',
  'policy-graph.spec.ts': 'mocked',
  'policy-link-origin.spec.ts': 'live',
  'policy-property-name.spec.ts': 'mocked',
  'policy-restore-diff-race.spec.ts': 'mocked',
  'policy-review-density.spec.ts': 'live',
  'policy-workspace-save.spec.ts': 'mocked',
  'policy-wysiwyg.spec.ts': 'live',
  'project-browser-browse.spec.ts': 'mocked',
  'project-switch-failure.spec.ts': 'mocked',
  'project-switch-trash.spec.ts': 'mocked',
  'remote-host.spec.ts': 'live',
  'remote-mcp-login-poll.spec.ts': 'mocked',
  'remote-mcp-publish.spec.ts': 'mocked',
  'remote-mcp.spec.ts': 'mocked',
  'replication-setup.spec.ts': 'mocked',
  'review-compatibility.spec.ts': 'live',
  'share-token-write-only.spec.ts': 'mocked',
  'ship-config-load.spec.ts': 'mocked',
  'specs-page.spec.ts': 'mocked',
  'specs-unsaved.spec.ts': 'mocked',
  'vault-folders.spec.ts': 'live',
  'workspace-request-failures.spec.ts': 'mocked',
};

/** AX_E2E_BACKEND: `mocked` (default), `live`, or `all`. */
export function e2eBackend(value: string | undefined): E2eBackend | 'all' {
  const v = (value ?? '').trim();
  if (!v) return 'mocked';
  if (v === 'mocked' || v === 'live' || v === 'all') return v;
  throw new Error(`AX_E2E_BACKEND must be mocked, live or all, not "${v}"`);
}

/** The spec files a run with `backend` includes. */
export function specsForBackend(backend: E2eBackend | 'all'): string[] {
  return Object.keys(E2E_SPECS).filter((file) => backend === 'all' || E2E_SPECS[file] === backend);
}
