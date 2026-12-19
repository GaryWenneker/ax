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
  await page.addInitScript(() => {
    window.localStorage.setItem('ax-admin:mode', 'pro');
    window.localStorage.setItem('ax-admin:theme', 'dark');
  });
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
/** The panel is closed by default, below one line; open it (the one of the page now shown) to see the shared items. */
async function openShared(page: Page) {
  const kind = /#\/shared\/(rules|skills|agents)/.exec(page.url())?.[1]?.replace(/s$/, '') ?? 'rule';
  const toggle = page.locator(`.shared-policy--${kind}`).getByTestId('shared-policy-toggle');
  await expect(toggle).toBeVisible();
  if ((await toggle.getAttribute('aria-expanded')) !== 'true') await toggle.click();
  await expect(toggle).toHaveAttribute('aria-expanded', 'true');
}

test('a colleague’s Copilot agent shows who shared it and where it comes from', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/agents');
  await openShared(page);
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
  await openShared(page);
  await expect(panel(page).getByRole('button', { name: /^release, Repository, Shared by Ada Colleague, Claude Code/ })).toBeVisible();

  await page.goto('/#/shared/rules');

  await openShared(page);
  const shared = panel(page);
  await expect(shared.getByRole('button', { name: /^testing, Repository, Shared by Ada Colleague, Cursor/ })).toBeVisible();
  await expect(shared.getByRole('button', { name: /^style, Repository, Shared by you, Cursor/ })).toBeVisible();
  const conflicts = shared.getByRole('list', { name: 'Conflicts' });
  await expect(conflicts).toContainText('style');
  await shot(page, 'ax-admin-shared-policy-rules');
  await conflicts.getByRole('button', { name: 'Resolve' }).first().click();
  const blade = page.getByTestId('shared-conflict-blade');
  await expect(blade).toContainText('Indent with tabs.');
  await expect(blade).toContainText('Indent with two spaces.');
  await expect(blade.getByTestId('conflict-diff')).toBeVisible();
  await shot(page, 'ax-admin-shared-policy-conflict');
  await page.keyboard.press('Escape');
});

test('a skill conflict merges line by line, keeps one file and trashes the other', async ({ page }) => {
  await connect(page);
  await page.goto('/#/shared/skills');
  await openShared(page);
  const shared = panel(page);
  const conflicts = shared.getByRole('list', { name: 'Conflicts' });
  await expect(conflicts).toContainText('deploy');
  // Several conflicts can be selected and settled at once.
  await conflicts.getByRole('checkbox', { name: 'Select deploy' }).check();
  await expect(shared.getByTestId('conflict-bulk-ignore')).toBeEnabled();
  await shot(page, 'ax-admin-conflict-bulk');
  await conflicts.getByRole('checkbox', { name: 'Select deploy' }).uncheck();

  await conflicts.getByRole('button', { name: 'Resolve' }).first().click();
  const blade = page.getByTestId('shared-conflict-blade');
  const diff = blade.getByTestId('conflict-diff');
  await expect(diff).toBeVisible();
  await expect(diff).toContainText('After a hotfix');
  // Words that differ are marked inside a changed line.
  await expect(diff.locator('mark.mrg-word').first()).toBeVisible();
  await expect(blade.getByTestId('conflict-hunk')).toHaveCount(2);
  await shot(page, 'ax-admin-conflict-split');

  // Take the whole first hunk from both sides, and one line of the second from the right.
  const hunks = blade.getByTestId('conflict-hunk');
  await hunks.nth(0).getByRole('button', { name: 'Take both' }).click();
  await hunks.nth(1).getByRole('button', { name: 'Take right' }).click();
  // Single lines: keep the old second step as well.
  await diff.getByRole('checkbox', { name: 'Take left line 11' }).check();
  await expect(hunks.nth(1)).toContainText('Some lines');
  const result = blade.getByRole('region', { name: 'Merged result' });
  await expect(result).toContainText('After a hotfix');
  await expect(result).toContainText('-p ax-admin');
  await expect(result).toContainText('Copy the binary to ~/.local/bin');
  await result.scrollIntoViewIfNeeded();
  await shot(page, 'ax-admin-conflict-merge');

  await blade.getByRole('radio', { name: 'Unified' }).click();
  await diff.scrollIntoViewIfNeeded();
  await shot(page, 'ax-admin-conflict-unified');

  // Keep the merge in the Claude Code file, trash the Cursor copy.
  const files = blade.getByRole('region', { name: 'Files' });
  await files.scrollIntoViewIfNeeded();
  await files.getByRole('radiogroup', { name: 'What to do with .claude/skills/deploy/SKILL.md' }).getByRole('radio', { name: 'Keep' }).click();
  await files.getByRole('radiogroup', { name: 'What to do with .cursor/skills/deploy/SKILL.md' }).getByRole('radio', { name: 'Trash' }).click();
  await shot(page, 'ax-admin-conflict-files');
  await blade.getByTestId('conflict-save').click();
  const confirm = page.getByRole('dialog', { name: /Move 1 file to the trash/ });
  await expect(confirm).toBeVisible();
  await confirm.getByRole('button', { name: 'Save and trash' }).click();
  await expect(blade).toBeHidden();
  await expect(shared).toContainText('deploy: conflict resolved');
  await expect(shared.getByRole('list', { name: 'Conflicts' })).toHaveCount(0);

  // The trashed copy can be put back.
  await shared.getByTestId('conflict-trash-open').click();
  const trash = shared.getByRole('list', { name: 'Trash' });
  await expect(trash).toContainText('.cursor/skills/deploy');
  await shot(page, 'ax-admin-conflict-trash');
  await trash.getByRole('button', { name: 'Put back' }).click();
  await expect(shared).toContainText('deploy put back.');
});

test('what a colleague commits after your last visit is marked new', async ({ page }) => {
  test.skip(!ROOT, 'needs the project folder');
  await connect(page);
  await page.goto('/#/shared/agents');
  await openShared(page);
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
