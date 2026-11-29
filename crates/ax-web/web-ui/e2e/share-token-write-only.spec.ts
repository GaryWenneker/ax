import { expect, test, type Page } from '@playwright/test';

import { emptyQualitySnapshot } from '../src/lib/mcpQuality';

// The share API token is write-only: GET /api/policy/share/config reports only
// `github.tokenSet`, and the card shows "Token set" with Replace and Clear.

type Github = { repoUrl: string; branch: string; subpath: string; tokenSet?: boolean; tokenUnreadable?: boolean };
type Serve = { github: Github; puts: Array<{ github: Record<string, unknown> }> };

function shareConfig(github: Github) {
  return {
    provider: 'github',
    content: { rules: true, skills: true, memory: false },
    importMode: 'review',
    autoSyncMinutes: 0,
    onedrive: { shareUrl: '' },
    github,
    configPath: 'ax.json',
    scope: 'project',
  };
}

async function serve(page: Page, github: Github): Promise<Serve> {
  const state: Serve = { github, puts: [] };
  await page.route('**/api/**', (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path === '/api/policy/share/config') {
      if (request.method() === 'PUT') {
        const body = request.postDataJSON() as { github: Record<string, unknown> };
        state.puts.push(body);
        const token = typeof body.github.token === 'string' ? body.github.token : '';
        const tokenSet = body.github.clearToken ? false : token ? true : !!state.github.tokenSet;
        state.github = {
          repoUrl: String(body.github.repoUrl ?? ''),
          branch: String(body.github.branch ?? 'main'),
          subpath: String(body.github.subpath ?? '.ax'),
          tokenSet,
        };
        // Like the server: the token is never echoed back.
        return route.fulfill({ json: shareConfig(state.github) });
      }
      return route.fulfill({ json: shareConfig(state.github) });
    }
    if (path === '/api/policy/share/status') {
      return route.fulfill({
        json: {
          sync: { rulesAdded: 0, skillsAdded: 0, rulesPending: 0, skillsPending: 0 },
          microsoft: { signedIn: false },
        },
      });
    }
    if (path === '/api/auth/microsoft/status') return route.fulfill({ json: { signedIn: false } });
    if (path === '/api/ship/config') {
      return route.fulfill({ json: { config: { ui: { show_savings: true } }, sonar: { runtimes: [], preferred: null, container: null, reachable: false, host: '' } } });
    }
    if (path === '/api/stats') {
      return route.fulfill({ json: { project_name: 'Share', node_count: 0, edge_count: 0, file_count: 0, languages: [], db_size_bytes: 0 } });
    }
    if (path === '/api/usage/mcp-quality') return route.fulfill({ json: { ...emptyQualitySnapshot(), projectLabel: 'Share' } });
    if (path === '/api/web-auth/status') return route.fulfill({ json: { enabled: false } });
    if (path === '/api/vault/folders') return route.fulfill({ json: { folders: [] } });
    if (path.replace(/\/$/, '') === '/api/remote-mcp/publications') {
      return route.fulfill({ json: { workspaceId: 'fixture', projectLabel: 'Share', csrf: 'csrf', publications: [] } });
    }
    return route.fulfill({ status: 404, json: { error: 'Fixture endpoint not provided' } });
  });
  return state;
}

const REPO = { repoUrl: 'https://gitlab.example.com/team/policy.git', branch: 'main', subpath: '.ax' };

test.describe('Share API token is write-only', () => {
  test.skip(({ isMobile }) => isMobile, 'desktop settings layout');

  test('a stored token shows Token set with Replace and Clear, and no token field', async ({ page }) => {
    await serve(page, { ...REPO, tokenSet: true });
    await page.goto('/settings?section=policy-sharing');
    const panel = page.locator('#settings-panel-policy-sharing');
    await expect(panel.getByText('Token set', { exact: true })).toBeVisible();
    await expect(panel.getByRole('button', { name: 'Replace token' })).toBeVisible();
    await expect(panel.getByRole('button', { name: 'Clear token' })).toBeVisible();
    await expect(panel.getByLabel('API token')).toHaveCount(0);
  });

  test('Replace sends the new token once and returns to Token set without keeping it', async ({ page }) => {
    const state = await serve(page, { ...REPO, tokenSet: true });
    await page.goto('/settings?section=policy-sharing');
    const panel = page.locator('#settings-panel-policy-sharing');
    await panel.getByRole('button', { name: 'Replace token' }).click();
    const field = panel.getByLabel('API token');
    await expect(field).toBeFocused();
    await expect(field).toHaveValue('');
    await field.fill('glpat-new-secret');
    await panel.getByRole('button', { name: 'Save token' }).click();
    await expect.poll(() => state.puts.length).toBe(1);
    expect(state.puts[0].github.token).toBe('glpat-new-secret');
    expect(state.puts[0].github.clearToken).toBeFalsy();
    await expect(panel.getByText('Token set', { exact: true })).toBeVisible();
    await expect(panel.getByLabel('API token')).toHaveCount(0);

    // A later save of another field must not send the token again.
    const branch = panel.locator('.settings-row', { hasText: 'Branch to pull from' }).locator('input');
    await branch.fill('release');
    await branch.blur();
    await expect.poll(() => state.puts.length).toBe(2);
    expect(state.puts[1].github.token ?? '').toBe('');
    expect(state.puts[1].github.clearToken).toBeFalsy();
  });

  test('Cancel leaves the stored token alone and sends nothing', async ({ page }) => {
    const state = await serve(page, { ...REPO, tokenSet: true });
    await page.goto('/settings?section=policy-sharing');
    const panel = page.locator('#settings-panel-policy-sharing');
    await panel.getByRole('button', { name: 'Replace token' }).click();
    await panel.getByLabel('API token').fill('half-typed');
    await panel.getByRole('button', { name: 'Cancel' }).click();
    await expect(panel.getByText('Token set', { exact: true })).toBeVisible();
    // Blur-saving another field afterwards still sends no token.
    const branch = panel.locator('.settings-row', { hasText: 'Branch to pull from' }).locator('input');
    await branch.fill('dev');
    await branch.blur();
    await expect.poll(() => state.puts.length).toBe(1);
    expect(state.puts[0].github.token ?? '').toBe('');
  });

  test('Clear removes the stored token', async ({ page }) => {
    const state = await serve(page, { ...REPO, tokenSet: true });
    await page.goto('/settings?section=policy-sharing');
    const panel = page.locator('#settings-panel-policy-sharing');
    await panel.getByRole('button', { name: 'Clear token' }).click();
    await expect.poll(() => state.puts.length).toBe(1);
    expect(state.puts[0].github.clearToken).toBe(true);
    expect(state.puts[0].github.token ?? '').toBe('');
    await expect(panel.getByText('Token set', { exact: true })).toHaveCount(0);
    await expect(panel.getByLabel('API token')).toHaveValue('');
  });

  test('with no stored token the field saves a new one on Save token', async ({ page }) => {
    const state = await serve(page, { ...REPO, tokenSet: false });
    await page.goto('/settings?section=policy-sharing');
    const panel = page.locator('#settings-panel-policy-sharing');
    await expect(panel.getByRole('button', { name: 'Clear token' })).toHaveCount(0);
    const field = panel.getByLabel('API token');
    await field.fill('glpat-first');
    await panel.getByRole('button', { name: 'Save token' }).click();
    await expect.poll(() => state.puts.length).toBe(1);
    expect(state.puts[0].github.token).toBe('glpat-first');
    await expect(panel.getByText('Token set', { exact: true })).toBeVisible();
  });

  test('a locked credential store says so and still offers Replace and Clear', async ({ page }) => {
    await serve(page, { ...REPO, tokenSet: false, tokenUnreadable: true });
    await page.goto('/settings?section=policy-sharing');
    const panel = page.locator('#settings-panel-policy-sharing');
    await expect(panel.getByText(/Credential store locked/)).toBeVisible();
    await expect(panel.getByRole('button', { name: 'Replace token' })).toBeVisible();
    await expect(panel.getByRole('button', { name: 'Clear token' })).toBeVisible();
    await expect(panel.getByLabel('API token')).toHaveCount(0);
  });
});
