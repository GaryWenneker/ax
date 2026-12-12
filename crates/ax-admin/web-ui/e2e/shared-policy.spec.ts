import { execFileSync } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';

// Agents, skills and rules a colleague shares through the repository.
// Run with tools/ax-admin-shared-policy-e2e.sh AX AX_ADMIN: it commits a Copilot agent,
// a Cursor rule, a Claude Code skill and a clashing Copilot instruction as a second git author.
test.describe.configure({ mode: 'serial' });

const URL = process.env.AX_E2E_SHARED_URL ?? '';
const KEY = process.env.AX_E2E_SHARED_KEY ?? '';
const ROOT = process.env.AX_E2E_SHARED_ROOT ?? '';
test.skip(!URL || !KEY, 'run through tools/ax-admin-shared-policy-e2e.sh');

const shot = async (page: Page, name: string) => {
  const dir = process.env.AX_E2E_SCREENSHOTS;
  if (!dir) return;
  await page.waitForTimeout(700);
  await page.screenshot({ path: `${dir}/${name}.png` });
};

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => window.localStorage.setItem('ax-admin:mode', 'pro'));
});

async function connect(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  const nav = page.getByRole('navigation', { name: 'Main navigation' });
  await expect(fresh.or(nav)).toBeVisible();
  if (!(await fresh.isVisible())) return;
  await page.getByLabel('Address').fill(URL);
  await page.getByRole('textbox', { name: 'API key' }).fill(KEY);
  await page.getByLabel(/^Name/).fill('Team project');
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.getByTestId('active-name')).toHaveText('Team project');
}

const panel = (page: Page) => page.getByRole('region', { name: 'Shared with you' });

test('a colleague’s Copilot agent shows who shared it and where it comes from', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents');
  const shared = panel(page);
  await expect(shared).toBeVisible();
  const reviewer = shared.getByRole('button', { name: /^reviewer, Repository, Shared by Ada Colleague, GitHub Copilot/ });
  await expect(reviewer).toBeVisible();
  await expect(reviewer).toContainText('.github/agents/reviewer.agent.md');
  // A Copilot agent with hand-offs does not map one to one: read-only, with the reason.
  const planner = shared.getByRole('button', { name: /^planner, Repository, Shared by Ada Colleague/ });
  await expect(planner).toContainText('Read-only');
  await shot(page, 'ax-admin-shared-policy-agents');
  await planner.click();
  const blade = page.getByTestId('shared-item-blade');
  await expect(blade).toContainText('handoffs');
  await expect(blade).toContainText('Share the team');
  await shot(page, 'ax-admin-shared-policy-item');
  await page.keyboard.press('Escape');
  await expect(blade).toBeHidden();
});

test('a Cursor rule and a Claude Code skill arrive with their author, and a clash is shown side by side', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/skills');
  await expect(panel(page).getByRole('button', { name: /^release, Repository, Shared by Ada Colleague, Claude Code/ })).toBeVisible();

  await page.goto('/#/shared/rules');
  const shared = panel(page);
  await expect(shared.getByRole('button', { name: /^testing, Repository, Shared by Ada Colleague, Cursor/ })).toBeVisible();
  await expect(shared.getByRole('button', { name: /^style, Repository, Shared by you, Cursor/ })).toBeVisible();
  const conflicts = shared.getByRole('list', { name: 'Conflicts' });
  await expect(conflicts).toContainText('style');
  await shot(page, 'ax-admin-shared-policy-rules');
  await conflicts.getByRole('button', { name: 'Compare' }).first().click();
  const blade = page.getByTestId('shared-conflict-blade');
  await expect(blade).toContainText('Indent with tabs.');
  await expect(blade).toContainText('Indent with two spaces.');
  await expect(blade).toContainText('Ax does not choose');
  await shot(page, 'ax-admin-shared-policy-conflict');
  await page.keyboard.press('Escape');
});

test('what a colleague commits after your last visit is marked new', async ({ page }) => {
  test.skip(!ROOT, 'needs the project folder');
  await connect(page);
  await page.goto('/#/shared/agents');
  await expect(panel(page)).toBeVisible();
  // The visit above is the last one; now a colleague commits another agent.
  writeFileSync(`${ROOT}/.github/agents/docs.agent.md`, '---\nname: docs\ndescription: Keeps the docs current\n---\nUpdate the docs.\n');
  const git = (...args: string[]) => execFileSync('git', ['-C', ROOT, '-c', 'user.name=Ada Colleague', '-c', 'user.email=ada@example.test', '-c', 'core.hooksPath=/dev/null', '-c', 'commit.gpgsign=false', ...args]);
  git('add', '-A');
  git('commit', '-qm', 'Add the docs agent');
  await page.waitForTimeout(50);
  await page.reload();
  const docs = panel(page).getByRole('button', { name: /^docs, Repository, Shared by Ada Colleague/ });
  await expect(docs).toBeVisible({ timeout: 40_000 });
  await expect(docs).toContainText('New since your last visit');
  await expect(panel(page)).toContainText('new since your last visit');
  await shot(page, 'ax-admin-shared-policy-new');
});
