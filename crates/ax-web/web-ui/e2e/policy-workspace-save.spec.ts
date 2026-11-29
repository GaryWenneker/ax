// Saves from the rule and skill inline workspaces (shared usePolicyDoc hook).
import { expect, test, type Page } from '@playwright/test';

import { emptyQualitySnapshot } from '../src/lib/mcpQuality';

const rule = {
  frontmatter: {
    id: 'alpha',
    level: 'INFO',
    alwaysApply: false,
    enabled: true,
    priority: 50,
    globs: ['src/**/*.{ts,tsx}', '**/*.rs'],
    triggers: ['review'],
    tags: ['misc', 'a,b'],
    scope: 'project',
    status: 'approved',
  },
  body: 'Saved body of alpha.',
};

const skill = {
  frontmatter: {
    name: 'deploy',
    description: 'Ship it',
    triggers: ['deploy', 'ship {prod,staging}'],
    tags: ['release', 'x,y'],
    priority: 50,
    enabled: true,
    scope: 'project',
    status: 'approved',
  },
  body: 'Saved body of deploy.',
};

async function serve(page: Page, saved: Array<Record<string, unknown>>): Promise<void> {
  await page.route('**/api/**', (route) => {
    const req = route.request();
    const path = new URL(req.url()).pathname;
    if (req.method() === 'PUT' && (path === '/api/policy/rules/alpha' || path === '/api/policy/skills/deploy')) {
      const payload = req.postDataJSON() as Record<string, unknown>;
      saved.push(payload);
      return route.fulfill({ json: payload });
    }
    if (path === '/api/links') return route.fulfill({ json: { outgoing: [], backlinks: [] } });
    if (path === '/api/policy/rules') {
      return route.fulfill({ json: { rules: [{ ...rule.frontmatter, body: '', sourcePath: '.agents/rules/alpha.mdc' }] } });
    }
    if (path === '/api/policy/rules/alpha') return route.fulfill({ json: rule });
    if (path === '/api/policy/skills') {
      return route.fulfill({ json: { skills: [{ ...skill.frontmatter, body: '', sourcePath: '.agents/skills/deploy/SKILL.md' }] } });
    }
    if (path === '/api/policy/skills/deploy') return route.fulfill({ json: skill });
    if (path === '/api/stats') {
      return route.fulfill({ json: { project_name: 'Workspace', node_count: 0, edge_count: 0, file_count: 0, languages: [], db_size_bytes: 0 } });
    }
    if (path === '/api/usage/mcp-quality') return route.fulfill({ json: { ...emptyQualitySnapshot(), projectLabel: 'Workspace' } });
    if (path === '/api/ship/config') return route.fulfill({ json: { config: { ship: {}, ui: {} }, sonar: {} } });
    return route.fulfill({ json: {} });
  });
  await page.setViewportSize({ width: 1600, height: 900 });
}

test.describe('Policy inline workspace save', () => {
  test.skip(({ isMobile }) => isMobile, 'desktop blade');

  test('a rule without tags is refused with a message and nothing is sent', async ({ page }) => {
    const saved: Array<Record<string, unknown>> = [];
    await serve(page, saved);
    await page.goto('/policy/rules?id=alpha');
    const blade = page.getByRole('complementary', { name: 'alpha' });
    await blade.getByRole('button', { name: 'Properties' }).click();
    const dialog = page.getByRole('dialog', { name: /Properties/ });
    await dialog.getByRole('button', { name: 'Remove misc' }).click();
    await dialog.getByRole('button', { name: 'Remove a,b' }).click();
    await dialog.getByRole('button', { name: 'Done' }).click();
    await blade.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(blade.getByText('At least one tag is required so rules can be filtered in the list.')).toBeVisible();
    await expect(blade.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
    expect(saved).toEqual([]);
  });

  test('a rule that can never match is refused until it gets a trigger', async ({ page }) => {
    const saved: Array<Record<string, unknown>> = [];
    await serve(page, saved);
    await page.goto('/policy/rules?id=alpha');
    const blade = page.getByRole('complementary', { name: 'alpha' });
    await blade.getByRole('button', { name: 'Properties' }).click();
    const dialog = page.getByRole('dialog', { name: /Properties/ });
    await dialog.getByRole('button', { name: 'Remove src/**/*.{ts,tsx}' }).click();
    await dialog.getByRole('button', { name: 'Remove **/*.rs' }).click();
    await dialog.getByRole('button', { name: 'Remove review' }).click();
    await dialog.getByRole('button', { name: 'Done' }).click();
    await blade.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(blade.getByText(/Turn on Always apply, or set at least one glob or trigger/)).toBeVisible();
    expect(saved).toEqual([]);

    await blade.getByRole('button', { name: 'Properties' }).click();
    await dialog.getByRole('textbox', { name: 'Triggers' }).click();
    await page.keyboard.type('deploy');
    await page.keyboard.press('Enter');
    await dialog.getByRole('button', { name: 'Done' }).click();
    await blade.getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => saved.length).toBe(1);
    await expect(blade.getByText(/Turn on Always apply/)).toHaveCount(0);
    const fm = saved[0].frontmatter as Record<string, unknown>;
    expect(fm.globs).toEqual([]);
    expect(fm.triggers).toEqual(['deploy']);
  });

  test('a skill without tags is refused with its own message', async ({ page }) => {
    const saved: Array<Record<string, unknown>> = [];
    await serve(page, saved);
    await page.goto('/policy/skills?name=deploy');
    const blade = page.getByRole('complementary', { name: 'deploy' });
    await blade.getByRole('button', { name: 'Properties' }).click();
    const dialog = page.getByRole('dialog', { name: /Properties/ });
    await dialog.getByRole('button', { name: 'Remove release' }).click();
    await dialog.getByRole('button', { name: 'Remove x,y' }).click();
    await dialog.getByRole('button', { name: 'Done' }).click();
    await blade.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(blade.getByText('At least one tag is required so skills can be filtered in the list.')).toBeVisible();
    expect(saved).toEqual([]);
  });
});
