import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { expect, test, type Page } from '@playwright/test';
import { PAGES } from '../src/pages';

// Documentation screenshots of every ax-admin page, for the website (site/public/screenshots).
// It runs only when AX_E2E_SCREENSHOTS names a folder, against the seeded harness, so the
// pictures show the throwaway projects of tools/ax-admin-e2e.sh and nothing of a real project:
//
//   AX_E2E_SEED_ORCHESTRATION=1 AX_E2E_SCREENSHOTS="$PWD/site/public/screenshots" \
//     AX_E2E_PLAYWRIGHT_ARGS="e2e/docs-screenshots.spec.ts" tools/ax-admin-e2e.sh AX AX_ADMIN
//
// One picture per page of src/pages.ts, named ax-admin-page-<id>.png, so a new page gets its
// picture without a change here. The extra pictures at the end show a detail that a list alone
// does not: an open rule, an agent's run tab, the workflow designer and a run.
const SHOTS = process.env.AX_E2E_SCREENSHOTS ?? '';
test.skip(!SHOTS || process.env.AX_E2E_SEEDED !== '1', 'needs AX_E2E_SCREENSHOTS and AX_E2E_SEED_ORCHESTRATION=1');
// AX_E2E_KEEP_GOING=1 takes the other pictures when one fails, instead of stopping at it.
test.describe.configure({ mode: process.env.AX_E2E_KEEP_GOING === '1' ? 'default' : 'serial' });

const env = (name: string): string => process.env[name] ?? '';
const ALPHA = env('AX_E2E_ALPHA_URL');
const ALPHA_DIR = env('AX_E2E_ALPHA_DIR');
const ADMIN_KEY = env('AX_E2E_ADMIN_KEY');
const AX = env('AX_E2E_AX_BIN');
const NAME = 'Alpha';
const SAMPLE = path.resolve(process.cwd(), '../../../site/scripts/sample-project');

const ax = (...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe' }).toString();

test.use({ viewport: { width: 1440, height: 900 } });

test.beforeAll(() => {
  fs.mkdirSync(SHOTS, { recursive: true });
  // Something to look at on the code, memory and activity pages. A step that this build of ax
  // refuses is skipped: the page is then shown as it is.
  // A small code base instead of the one-function fixture, so the graph, search and files pages
  // have structure to show. The same sample project as the CLI pictures use
  // (site/scripts/capture-cli-screenshots.mjs).
  fs.cpSync(SAMPLE, ALPHA_DIR, { recursive: true });
  const steps: string[][] = [
    ['sync', '.'],
    ['remember', 'Invoices are charged in cents, never in floating point euros', '--trigger', 'money-in-cents'],
    ['remember', 'The ledger is append-only; a correction is a new row', '--trigger', 'ledger-append-only'],
    ['remember', 'Search results are ordered by recorded amount, then by date', '--trigger', 'search-order'],
    ['explore', 'how is a payment recorded in the ledger'],
    ['search', 'record_payment'],
    ['recall', '--cue', 'money-in-cents'],
  ];
  for (const step of steps) {
    try { ax(...step); } catch { /* shown as it is */ }
  }
  // Project intelligence: a topic note, versioned artifacts, kept turns and proposed memories.
  const axIn = (input: string, ...args: string[]) => execFileSync(AX, args, { cwd: ALPHA_DIR, stdio: 'pipe', input }).toString();
  const intel: (() => void)[] = [
    () => ax('notes', 'set', 'ledger', '--description', 'How the ledger records money', '--body', 'Amounts are integer cents.\nA correction is a new row; rows are never changed.\n- 2026-12-10: moved rounding into Money::from_cents\n- 2026-12-11: search orders by amount, then date'),
    () => axIn('# Ledger rounding plan\n\n1. Store cents\n2. Round once at the edge\n', 'artifact', 'create', '--title', 'Ledger rounding plan', '--kind', 'plan', '--topic', 'ledger'),
    () => axIn('# Ledger rounding plan\n\n1. Store cents as i64\n2. Round once, at the edge, half to even\n3. Add a property test for sums\n', 'artifact', 'update', 'ledger-rounding-plan', '--note', 'half to even and a property test'),
    () => axIn('# Payments overview\n\n- record_payment writes one ledger row\n- refunds are negative rows\n', 'artifact', 'create', '--title', 'Payments overview', '--kind', 'overview', '--topic', 'ledger'),
    () => axIn('# Search review\n\nOrdering by amount then date is stable.\n', 'artifact', 'create', '--title', 'Search ordering review', '--kind', 'review', '--topic', 'search'),
    () => axIn('Fix the ledger total that was off by one cent', 'turn', 'begin', '--prompt-stdin'),
    () => axIn('The ledger total is right again: rounding happens once, in Money::from_cents. Next: a property test for sums.', 'turn', 'finish', '--outcome-stdin'),
    () => axIn('Order search results by amount, then date', 'turn', 'begin', '--prompt-stdin'),
    () => axIn('Search now orders by recorded amount, then by date; the ledger index covers both.', 'turn', 'finish', '--outcome-stdin'),
    () => ax('tool', 'ax_intel', '--args', JSON.stringify({ action: 'propose', kind: 'decision', title: 'Round money once, at the edge', body: 'All amounts stay integer cents; rounding happens once, in Money::from_cents, half to even.', trigger: 'ledger-rounding', topic: 'ledger' })),
    () => ax('tool', 'ax_intel', '--args', JSON.stringify({ action: 'propose', kind: 'lesson', title: 'A ledger sum needs a property test', body: 'The off-by-one-cent total was found by hand; a property test over random sums catches it.', trigger: 'ledger-sum-test', topic: 'ledger' })),
  ];
  for (const step of intel) {
    try { step(); } catch { /* shown as it is */ }
  }
  // Model use for the Usage page: one made-up Claude Code transcript in the harness's own
  // home folder (tools/ax-admin-e2e.sh points HOME into its temp directory). Ax reads it
  // when the page opens.
  const slug = ALPHA_DIR.replace(/[^A-Za-z0-9]/g, '-');
  const transcript = path.join(os.homedir(), '.claude', 'projects', slug, 'docs-sample.jsonl');
  const turn = (id: string, model: string, input: number, output: number, cacheRead: number) => JSON.stringify({
    type: 'assistant', timestamp: new Date().toISOString(), requestId: id,
    message: { id, role: 'assistant', model, usage: { input_tokens: input, output_tokens: output, cache_read_input_tokens: cacheRead } },
  });
  fs.mkdirSync(path.dirname(transcript), { recursive: true });
  fs.writeFileSync(transcript, `${[
    turn('m1', 'claude-sonnet', 18_400, 2_100, 96_000),
    turn('m2', 'claude-sonnet', 9_200, 3_400, 121_000),
    turn('m3', 'claude-haiku', 6_100, 900, 14_000),
  ].join('\n')}\n`);
  seedHistory();
  seedBridge();
});

/**
 * Something for the Agent bridge page: two agents hand each other tasks and findings through
 * `ax bridge`, from ax sessions so the accepted task becomes a durable task. T-001 and T-003
 * wait for the user's approval. Made once; a step this build refuses is skipped.
 */
function seedBridge() {
  try {
    if (ax('bridge', 'tasks', '--json').includes('"T-001"')) return;
  } catch { /* an older ax: the page shows what it can */ }
  const send = (agent: string, session: string | null, ...args: string[]) => {
    try { ax('bridge', 'send', '--agent', agent, ...(session ? ['--session', session] : []), ...args); } catch { /* shown as it is */ }
  };
  // Real ax sessions, so a session link on the page opens that chat.
  const session = (title: string, fallback: string) => {
    try { return (JSON.parse(ax('session', 'start', '--title', title, '--json')) as { session?: string }).session ?? fallback; } catch { return fallback; }
  };
  const copilot = session('Copilot: hand the ledger fix to Claude', 'axs_docs_copilot');
  const claude = session('Claude: fix the ledger total', 'axs_docs_claude');
  send('copilot', copilot, '--to', 'claude', '--type', 'task.request', '--priority', 'P1', '--requires-approval', '--payload',
    JSON.stringify({ title: 'Rotate the staging API key', goal: 'Replace the leaked staging key and update the deploy secret', acceptance_criteria: ['old key revoked', 'deploy green'], autonomy: 'act_with_approval' }));
  send('copilot', copilot, '--to', 'claude', '--type', 'task.request', '--payload',
    JSON.stringify({ title: 'Fix the off-by-one cent in ledger totals', goal: 'Totals match the sum of rows', acceptance_criteria: ['property test for sums passes'], autonomy: 'propose' }));
  send('claude', claude, '--to', 'copilot', '--type', 'task.accept', '--payload', JSON.stringify({ task_id: 'T-002' }));
  send('claude', claude, '--to', 'copilot', '--type', 'task.progress', '--payload', JSON.stringify({ task_id: 'T-002', summary: 'Rounding moved into Money::from_cents', percent: 60 }));
  send('claude', claude, '--to', 'copilot', '--type', 'task.result', '--payload',
    JSON.stringify({ task_id: 'T-002', status: 'done', summary: 'Totals are exact again', evidence: [{ kind: 'test', ref: 'cargo test ledger', result: 'passed' }] }));
  send('copilot', copilot, '--to', 'claude', '--type', 'task.request', '--requires-approval', '--payload',
    JSON.stringify({ title: 'Drop the unused invoices_v1 table', goal: 'Remove the table and its migration', acceptance_criteria: ['migration runs on a copy'], autonomy: 'act_with_approval' }));
  send('claude', claude, '--to', 'copilot', '--type', 'finding.report', '--payload',
    JSON.stringify({ finding_id: 'F-001', title: 'Search ignores refunds', severity: 'high', summary: 'Negative rows are filtered out of search results' }));
  send('copilot', copilot, '--to', 'claude', '--type', 'finding.status', '--payload',
    JSON.stringify({ finding_id: 'F-001', state: 'fixed', version: '2026.13.8', pull_request: '42' }));
  send('copilot', copilot, '--to', 'claude', '--type', 'question.ask', '--thread', 'Q-001', '--payload', JSON.stringify({ question: 'Which branch carries the ledger fix?' }));
  send('claude', claude, '--to', 'copilot', '--type', 'question.answer', '--thread', 'Q-001', '--payload', JSON.stringify({ answer: 'fix/ledger-cents, merged into main' }));
}

/**
 * Something for History to show: three chats with requests and answers, today and yesterday,
 * and commits around them (one burst), in the throwaway project. The chats go into the usage
 * database of the harness (AX_USAGE_DB, its temp directory) under the project id a real
 * `ax preflight` registers; the commits are empty commits dated back. Made once.
 */
function seedPlanReadings() {
  const usage = process.env.AX_USAGE_DB ?? '';
  if (!usage) return;
  const now = Date.now();
  const hour = 3_600_000;
  const resetWeek = now + 2.6 * 24 * hour;
  const resetMonth = new Date(new Date(now).getFullYear(), new Date(now).getMonth() + 1, 1).getTime();
  let db: DatabaseSync | null = null;
  try {
    db = new DatabaseSync(usage, { timeout: 15_000 });
    if ((db.prepare("SELECT COUNT(*) AS n FROM claude_plan_limit WHERE session_id = 'ax:usage-api'").get() as { n: number }).n > 0) return;
    const week = db.prepare("INSERT INTO claude_plan_limit (captured_at_ms, window, used_percentage, resets_at_ms, session_id) VALUES (?, ?, ?, ?, 'ax:usage-api')");
    // A week that fills over five days, and a 5-hour window now.
    [[120, 8], [96, 21], [72, 34], [48, 47], [24, 58], [2, 63]].forEach(([h, pct]) => week.run(now - h! * hour, 'seven_day', pct!, resetWeek));
    week.run(now - 2 * hour, 'five_hour', 22, now + 3 * hour);
    const quota = db.prepare("INSERT INTO vendor_quota (captured_at_ms, vendor, plan, quota, used_percentage, entitlement, remaining, unlimited, resets_at_ms) VALUES (?, 'copilot', 'individual_pro', ?, ?, ?, ?, ?, ?)");
    quota.run(now - hour, 'premium_interactions', 41, 1500, 885, 0, resetMonth);
    quota.run(now - hour, 'chat', null, 0, 0, 1, resetMonth);
    quota.run(now - hour, 'completions', null, 0, 0, 1, resetMonth);
  } finally {
    db?.close();
  }
}

function seedHistory() {
  const usage = process.env.AX_USAGE_DB ?? '';
  if (!usage || fs.existsSync(path.join(ALPHA_DIR, '.ax-docs-history'))) return;
  fs.writeFileSync(path.join(ALPHA_DIR, '.ax-docs-history'), '');
  try { ax('preflight', '--prompt', 'Where are invoice totals rounded?'); } catch { /* the chats are left out */ }
  const now = Date.now();
  const min = 60_000;
  const yesterday = (h: number, m: number) => { const d = new Date(now - 86_400_000); d.setHours(h, m, 0, 0); return d.getTime(); };
  // Today's items stay within the last few hours, so they are today and never in the future.
  const ago = (minutes: number) => now - minutes * min;
  const commits: [number, string][] = [
    [yesterday(15, 48), 'Ledger: sum integer cents instead of floats'],
    [yesterday(17, 5), 'Invoices round to whole cents before they are stored'],
    [ago(118), 'Call log: raw data scrolls both ways inside its frame'],
    [ago(112), 'Call log: JSON answers are pretty-printed and coloured'],
    [ago(105), 'Call log: a slice of JSON is indented by a tolerant tokenizer'],
    [ago(101), 'Call log: Markdown answers render with links and lists'],
    [ago(24), 'Docs: History timeline and call details'],
  ];
  for (const [at, subject] of commits) {
    const date = new Date(at).toISOString();
    try {
      execFileSync('git', ['commit', '--allow-empty', '-qm', subject], { cwd: ALPHA_DIR, stdio: 'pipe', env: { ...process.env, GIT_AUTHOR_DATE: date, GIT_COMMITTER_DATE: date } });
    } catch { /* shown without it */ }
  }
  seedLinkedCommits(yesterday(16, 20), yesterday(16, 50));
  let db: DatabaseSync | null = null;
  try {
    db = new DatabaseSync(usage, { timeout: 15_000 });
    const row = db.prepare('SELECT project_id FROM ax_session_turn ORDER BY started_at_ms DESC LIMIT 1').get() as { project_id: string } | undefined;
    if (!row) return;
    const project = row.project_id;
    const chats: { session: string; agent: string; title: string | null; dir: string; turns: [number, string, string][] }[] = [
      {
        session: '7f3c2a91-5d4e-4b8a-9c11-2e6f0a1b3c4d', agent: 'claude', title: 'Make the call log details readable', dir: ALPHA_DIR,
        turns: [
          [ago(150), 'The raw data panel in the call log is cut off and does not scroll. Make it scroll both ways with a sensible height.', 'The panel now scrolls inside its frame, up to 28 rem high; the table no longer grows wider than the page.'],
          [ago(134), 'An ax_expand answer is a slice of a larger JSON, so it shows as one long uncoloured line. Pretty-print it anyway, with colours, and do the same for XML pieces; Markdown answers should render as Markdown with links, lists and code blocks.', 'A tolerant tokenizer indents the slice and colours keys, strings, numbers and literals; XML pieces go on lines; Markdown renders with safe links.'],
          [ago(121), 'Add unit tests for the fragment formatter.', 'Ten tests cover whole JSON, slices that start inside a string, cut-off strings, escaping, XML and Markdown detection.'],
        ],
      },
      {
        session: '0b8e6d24-93a7-4f15-8e2c-5a4d1c7e9f60', agent: 'copilot', title: null, dir: path.join(ALPHA_DIR, 'site'),
        turns: [[ago(40), 'Why was the ledger total off by one cent last week?', 'The ledger summed floats; since the fix it sums integer cents, see the bug fix memory.']],
      },
      {
        session: 'c41d97e2-6a0b-4e3f-b5d8-19f2a7c6e084', agent: 'cursor', title: 'Round invoice totals to whole cents', dir: ALPHA_DIR,
        turns: [
          [yesterday(15, 2), 'Invoice totals and the ledger disagree by a cent on some invoices. Find out why.', 'Totals were rounded after summing floats; rounding each line to cents first makes them agree.'],
          [yesterday(15, 31), 'Round each invoice line to whole cents before it is stored, and add a test.', 'Done: lines are stored in cents and a test covers an invoice of three lines.'],
        ],
      },
    ];
    const session = db.prepare("INSERT OR IGNORE INTO ax_session (project_id, session_id, status, source, agent, title, created_at_ms, updated_at_ms) VALUES (?, ?, 'completed', 'hook', ?, ?, ?, ?)");
    const turn = db.prepare("INSERT OR IGNORE INTO ax_session_turn (project_id, session_id, turn_id, seq, state, prompt_summary, source, started_at_ms, ended_at_ms, updated_at_ms, source_dir) VALUES (?, ?, ?, ?, 'finished', ?, 'hook', ?, ?, ?, ?)");
    const scope = db.prepare('INSERT OR IGNORE INTO ax_durable_scope (project, session, conversation) VALUES (?, ?, ?)');
    const conversation = db.prepare('INSERT OR IGNORE INTO ax_durable_conversation (id, created_at) VALUES (?, ?)');
    const entry = db.prepare('INSERT INTO ax_durable_entry (conversation_id, kind, body, created_at) VALUES (?, ?, ?, ?)');
    for (const chat of chats) {
      const first = chat.turns[0]![0];
      const last = chat.turns[chat.turns.length - 1]![0];
      session.run(project, chat.session, chat.agent, chat.title, first, last);
      const conv = `docs-${chat.session}`;
      conversation.run(conv, Math.floor(first / 1000));
      scope.run(project, chat.session, conv);
      chat.turns.forEach(([at, request, answer], i) => {
        turn.run(project, chat.session, `${chat.session}-t${i}`, i + 1, request.slice(0, 120), at, at + 90_000, at + 90_000, chat.dir);
        entry.run(conv, 'user', request, Math.floor(at / 1000));
        entry.run(conv, 'assistant', answer, Math.floor(at / 1000) + 60);
      });
    }
  } catch { /* History shows what is there */ } finally {
    db?.close();
  }
}

/**
 * Two real changes with a pull request, an issue and a co-author named, on a GitHub remote,
 * so a History answer links out and a commit opens with its diff; `ax capture-git` keeps them
 * as commit memories for the Vault picture.
 */
function seedLinkedCommits(first: number, second: number) {
  const git = (args: string[], at?: number) => execFileSync('git', args, {
    cwd: ALPHA_DIR, stdio: 'pipe',
    env: at ? { ...process.env, GIT_AUTHOR_DATE: new Date(at).toISOString(), GIT_COMMITTER_DATE: new Date(at).toISOString() } : process.env,
  });
  try {
    try { git(['remote', 'add', 'origin', 'git@github.com:acme/ledger.git']); } catch { /* already there */ }
    const ledger = path.join(ALPHA_DIR, 'src', 'ledger.rs');
    const text = fs.readFileSync(ledger, 'utf8');
    fs.writeFileSync(ledger, `${text.replace('pub fn total(entries: &[Entry]) -> Cents {', '/// The ledger total in whole cents: integer sums never drift by a cent.\npub fn total(entries: &[Entry]) -> Cents {')}\n/// A correction reverses a row with a new one; the old row stays.\npub fn reverse(entry: &Entry) -> Entry {\n    Entry { invoice: entry.invoice, amount: Cents(-entry.amount.0) }\n}\n`);
    fs.writeFileSync(path.join(ALPHA_DIR, 'src', 'ledger_test.rs'), 'use crate::ledger::*;\n\n#[test]\nfn three_lines_add_up_to_the_cent() {\n    let rows = [10, 20, 30].map(|c| Entry { invoice: 1, amount: crate::money::Cents(c) });\n    assert_eq!(total(&rows).0, 60);\n}\n');
    git(['add', 'src/ledger.rs', 'src/ledger_test.rs']);
    git(['commit', '-q', '-m', 'Ledger: total in integer cents, never floats (#42)', '-m', 'The ledger total was off by one cent on some invoices. Closes #41.', '-m', 'Co-Authored-By: Claude <noreply@anthropic.com>'], first);
    const money = path.join(ALPHA_DIR, 'src', 'money.rs');
    fs.writeFileSync(money, `${fs.readFileSync(money, 'utf8')}\n/// Whole cents from a line amount, rounded half to even.\npub fn round_line(cents_times_100: i64) -> i64 { (cents_times_100 + 50).div_euclid(100) }\n`);
    git(['add', 'src/money.rs']);
    git(['commit', '-q', '-m', 'Invoices: round each line to whole cents before the ledger stores it', '-m', 'Merge pull request #43 from acme/round-lines'], second);
    ax('capture-git', '--quiet');
  } catch { /* History shows what is there */ }
}

test.beforeEach(async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await page.addInitScript(() => {
    window.localStorage.setItem('ax-admin:mode', 'hardcore');
    // The website's pictures of ax-admin use its "Cursor frost" accent, the accent of the site.
    window.localStorage.setItem('ax-admin:accent', 'cursor');
  });
});

// A few global rules and skills, so that the list and the blade have something to show.
const GLOBAL_ITEMS: { kind: 'rule' | 'skill'; id: string; level?: string; description?: string; always?: boolean; triggers?: string[]; body: string }[] = [
  {
    kind: 'rule', id: 'money-in-cents', level: 'CRITICAL', always: true, triggers: ['invoice', 'amount', 'price'],
    body: '## Money in cents\n\nStore and compute every amount as an **integer number of cents**, never as a floating point number of euros.\n\n- Columns are `BIGINT` and named `*_cents`.\n- Convert only at the edge: parsing input and formatting output.\n- Round with `round_half_even` when a rate is applied.\n\n```rust\nlet total_cents: i64 = lines.iter().map(|l| l.amount_cents).sum();\n```\n',
  },
  { kind: 'rule', id: 'ledger-append-only', level: 'WARNING', triggers: ['ledger', 'correction'], body: 'The ledger is append-only. A correction is a new row that reverses the old one; rows are never updated or deleted.\n' },
  { kind: 'rule', id: 'english-comments-in-code-only', level: 'INFO', triggers: ['comment'], body: 'Comments and identifiers in code are in English, whatever language the conversation is in.\n' },
  { kind: 'skill', id: 'release-checklist', description: 'Prepare a release: version bump, changelog, tag and the checks that must pass first. Use when the user asks to cut, prepare or ship a release.', triggers: ['release', 'changelog'], body: '1. Run the full test suite.\n2. Bump the version.\n3. Write the changelog entry.\n4. Tag and push.\n' },
  { kind: 'skill', id: 'pr-review-comments', description: 'Review a colleague\'s pull request without changing their code: one question per comment, with a proposed text, before anything is posted.', triggers: ['review', 'pull request'], body: 'Read the diff first. Propose each comment and ask before posting it.\n\nLink the work item to the pull request:\n\n```\naz repos pr work-item add --id <pr-id> --work-items <id> --org "https://dev.azure.com/acme"\n```\n' },
];

async function seedGlobalPolicy(page: Page) {
  const panel = page.getByRole('region', { name: 'Global policy' });
  for (const item of GLOBAL_ITEMS) {
    if (await panel.getByRole('row', { name: new RegExp(item.id) }).count()) continue;
    await panel.getByRole('button', { name: item.kind === 'rule' ? 'New global rule' : 'New global skill' }).click();
    const blade = page.getByTestId('global-policy-editor');
    await blade.getByLabel(item.kind === 'rule' ? 'Id' : 'Name').fill(item.id);
    if (item.level) await blade.getByRole('radio', { name: item.level.charAt(0) + item.level.slice(1).toLowerCase() }).click();
    if (item.description) await blade.getByLabel('Description').fill(item.description);
    for (const trigger of item.triggers ?? []) {
      await blade.getByLabel('Triggers').fill(trigger);
      await blade.getByLabel('Triggers').press('Enter');
    }
    await blade.getByLabel('Text').fill(item.body);
    if (item.always) await blade.getByLabel('Always apply, whatever the prompt or file').check();
    await blade.getByRole('button', { name: 'Create' }).click();
    await page.getByRole('dialog', { name: `Create the global ${item.kind} ${item.id}?` }).getByRole('button', { name: 'Create', exact: true }).click();
    await expect(blade).toBeHidden();
    await expect(panel.getByRole('row', { name: new RegExp(item.id) })).toBeVisible();
  }
  await expect(page.locator('.toast, [role=status]').filter({ hasText: 'Created the global' })).toHaveCount(0, { timeout: 15_000 }).catch(() => undefined);
}

async function connect(page: Page) {
  await page.goto('/');
  const fresh = page.getByTestId('connect-screen');
  await expect(fresh.or(page.getByRole('banner'))).toBeVisible();
  if (await page.getByTestId('active-name').filter({ hasText: new RegExp(`^${NAME}$`) }).count()) return;
  if (!(await fresh.isVisible())) {
    await page.getByRole('button', { name: 'Connections', exact: true }).click();
    await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
  }
  await page.getByLabel('Address').fill(ALPHA);
  await page.getByRole('textbox', { name: 'API key' }).fill(ADMIN_KEY);
  await page.getByLabel(/^Name/).fill(NAME);
  await page.getByRole('button', { name: (await fresh.isVisible()) ? 'Connect' : 'Save and connect', exact: true }).click();
  await expect(page.getByTestId('active-name')).toHaveText(NAME, { timeout: 20_000 });
  const overlay = page.locator('.dialog-overlay');
  await expect(async () => {
    if (await overlay.count()) await page.keyboard.press('Escape');
    await expect(overlay).toHaveCount(0, { timeout: 1_000 });
  }).toPass({ timeout: 10_000 });
}

/** The page has stopped loading: no request in flight and no busy region for a moment. */
async function settled(page: Page) {
  await page.waitForLoadState('networkidle').catch(() => undefined);
  await expect(page.locator('.page-frame:not([hidden]) [aria-busy="true"]')).toHaveCount(0, { timeout: 15_000 }).catch(() => undefined);
  await page.waitForTimeout(600);
}

async function shot(page: Page, name: string) {
  await settled(page);
  await page.screenshot({ path: path.join(SHOTS, `${name}.png`) });
}

/** Pages that show nothing until something is asked: what to type there. */
const FILLS: Record<string, { text: string }> = {
  'code-search': { text: 'record' },
  'code-symbol': { text: 'record_payment' },
  'code-explore': { text: 'How is a payment recorded in the ledger?' },
  'shared-capture': { text: 'Always store money in cents, never in floating point euros' },
};

for (const def of PAGES) {
  test(`page ${def.id}`, async ({ page }) => {
    await connect(page);
    await page.goto(`/#${def.path}`);
    await expect(page.locator('.page-frame:not([hidden])')).toBeVisible();
    // The page that was asked for, not the first page a refused route falls back to.
    await expect(page).toHaveURL(new RegExp(`#${def.path.replace(/[.*+?^${}()|[\]\\/]/g, '\\$&')}`));
    const fill = FILLS[def.id];
    if (fill) {
      const box = page.locator('.page-frame:not([hidden])').locator('input:not([type=checkbox]):not([type=radio]), textarea').first();
      await box.fill(fill.text);
      await box.press('Enter');
    }
    await shot(page, `ax-admin-page-${def.id}`);
  });
}

/** `needs`: an environment variable the picture needs; without it the picture is skipped. */
const DETAILS: readonly { name: string; route: string; needs?: string; ready?: (page: Page) => Promise<void> }[] = [
  {
    // Artifacts: one artifact open in its blade, with the version picker.
    name: 'ax-admin-detail-artifact', route: '/#/memory/artifacts/ledger-rounding-plan',
    ready: async (page) => {
      const blade = page.getByRole('dialog', { name: 'Ledger rounding plan' });
      await expect(blade.getByTestId('artifact-body')).toBeVisible({ timeout: 15_000 });
    },
  },
  {
    // Artifacts: the coloured changes between two versions.
    name: 'ax-admin-detail-artifact-diff', route: '/#/memory/artifacts/ledger-rounding-plan',
    ready: async (page) => {
      const blade = page.getByRole('dialog', { name: 'Ledger rounding plan' });
      await blade.getByRole('tab', { name: 'Changes' }).click();
      await expect(blade.getByTestId('artifact-diff').locator('.diff-row--add').filter({ hasText: '3. Add a property test' })).toBeVisible({ timeout: 15_000 });
    },
  },
  {
    // Project intelligence: one topic in its blade, with the note, memories, artifacts and turns.
    name: 'ax-admin-detail-intel-topic', route: '/#/memory/intel/ledger',
    ready: async (page) => {
      const blade = page.getByRole('dialog', { name: 'ledger' });
      await expect(blade.getByTestId('topic-note')).toBeVisible({ timeout: 15_000 });
    },
  },
  {
    // Project intelligence: what a preflight shows under Earlier work for a prompt.
    name: 'ax-admin-detail-intel-earlier-work', route: '/#/memory/intel',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Prompt' }).fill('why was the ledger total off by one cent?');
      await frame.getByRole('button', { name: 'Show', exact: true }).click();
      await expect(frame.getByTestId('intel-preview')).toContainText('Earlier work on ledger');
      await frame.getByTestId('intel-preview').scrollIntoViewIfNeeded();
    },
  },
  {
    // The update banner. Shown only when the harness runs ax-admin with
    // AX_ADMIN_TEST_LATEST (honoured in test mode only) set to a newer version.
    name: 'ax-admin-detail-update-banner', route: '/#/overview', needs: 'AX_ADMIN_TEST_LATEST',
    ready: async (page) => {
      await expect(page.getByTestId('update-banner')).toBeVisible({ timeout: 15_000 });
      await expect(page.getByTestId('update-badge')).toBeVisible();
    },
  },
  {
    name: 'ax-admin-detail-agent-run', route: '/#/shared/agents/e2e-writer',
    ready: async (page) => { await page.locator('.page-frame:not([hidden])').locator('[role=tab], button').filter({ hasText: /^Run$/ }).first().click(); },
  },
  {
    // The agent editor: one section of the shared form layout, with its footer.
    name: 'ax-admin-detail-agent-editor', route: '/#/shared/agents/e2e-writer',
    ready: async (page) => {
      await page.locator('.page-frame:not([hidden]) .detail-card').getByRole('button', { name: 'Edit', exact: true }).click();
      const editor = page.getByRole('dialog', { name: 'Edit e2e-writer' });
      await editor.getByRole('navigation', { name: 'Sections' }).getByRole('button', { name: 'Context', exact: true }).click();
    },
  },
  {
    name: 'ax-admin-detail-rule-editor', route: '/#/shared/rules',
    ready: async (page) => {
      await page.locator('.page-frame:not([hidden])').getByRole('button', { name: 'Edit', exact: true }).first().click();
      await expect(page.getByRole('dialog')).toBeVisible();
    },
  },
  { name: 'ax-admin-detail-spec', route: '/#/policy/specs/billing' },
  {
    // Settings → This browser → Multi color: each sidebar group in its own colour.
    name: 'ax-admin-detail-accent-multi', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'This browser', exact: true }).click();
      await page.getByRole('radiogroup', { name: 'Accent color' }).getByRole('radio', { name: 'Multi color' }).click();
      await page.waitForTimeout(400);
    },
  },
  {
    // Settings → Local models: search and answer models with what each can do, reachability and the download button.
    name: 'ax-admin-detail-semantic-search', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Local models', exact: true }).click();
      await expect(page.getByTestId('semantic-models')).toBeVisible();
      await page.waitForTimeout(1500);
    },
  },
  {
    // History: one box, a question in plain words, answered from all history and the memories.
    name: 'ax-admin-detail-history-question', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('why was the ledger total wrong?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('history-answer')).toBeVisible();
      await expect(frame.locator('.skeleton')).toHaveCount(0, { timeout: 30_000 });
      await expect(frame.getByTestId('history-memories')).toContainText('Ledger total was off by one cent');
      await expect(frame.getByTestId('history-reply').locator('[data-done=true]')).toBeVisible({ timeout: 15_000 });
    },
  },
  {
    // Sessions: titles and turns as clean text with a kind chip, never a <relay>, <wake> or
    // <task-notification> tag; the raw form only inside an opened turn, in colour.
    name: 'ax-admin-detail-sessions-clean', route: '/#/memory/sessions',
    ready: async (page) => {
      const now = Date.now();
      const relay = `<relay from="coordinator" session="session_01Docs" current-time="2026-12-12T14:08:15Z">\n  The messages below are picked by the coordinator session.\n  <cited id="cmsg_01a" author="user" name="Gary" at="2026-12-12T14:08:09Z" where="timeline">\n      Make the History answers a real chat, with reactions\n  </cited>\n  <note>\n      Gary asks for a chat like Claude's.\n  </note>\n</relay>`;
      const wake = '<wake reason="mention" current-time="2026-12-12T13:48:49Z">\n  <project id="chan_01B" type="project">\n    <message trigger="true" from="human" id="cmsg_01Q">Zip the screenshots for me here</message>\n  </project>\n</wake>';
      const task = '<task-notification>\n<task-id>b1</task-id>\n<status>completed</status>\n<summary>Background command "Run the e2e suite" completed (exit code 0)</summary>\n</task-notification>';
      const agent = '<agent-message from="a381c330c239add45">\nThe turn blade is done. Commit 7a5abfd7d.\n</agent-message>';
      const session = (id: string, objective: string, title: string, minutes: number) => ({ id, objective, title, status: 'active', source: 'hook', origin: 'registered', registered: true, agent: 'claude', createdAt: now - minutes * 60_000, updatedAt: now - minutes * 30_000, notes: true, counts: { facts: 0, decisions: 0, openQuestions: 0, files: 0, symbols: 0 }, memories: 2, turns: 4 });
      const sessions = [
        session('f2b2be56-f559-48f4-82b6-11b10eea2bd2', relay, '<relay from="coordinator" session="[redacted]" current-time="2026-12-11T07:39:30Z">', 20),
        session('9ed29552-f5a7-4e5c-9c1e-6259ded42ffd', 'This session is being continued from a previous conversation that ran out of context.\nSummary:\n1. Primary Request and Intent:\n   Make the architecture map louder. More.', '', 90),
        session('e6db2b70-1401-4fcc-b908-f437f0466e69', ' https://community.chocolatey.org/profiles/someone\n\nprovision ax and the admin through Chocolatey', '', 300),
        session('b0c1d2e3-0000-4000-8000-000000000001', wake, '', 600),
      ];
      const turns = [relay, task, agent, wake].map((raw, i) => ({ id: `turn-${i + 1}`, number: i + 1, startedAt: now - (40 - i * 8) * 60_000, endedAt: now - (38 - i * 8) * 60_000, status: 'finished', calls: 3, tools: [{ tool: 'ax_preflight', count: 1 }], memories: [], summary: i === 1 || i === 2 ? raw : raw.split('\n')[0] }));
      // Turns 2 and 3 as a newer ax sends them (the whole message); 1 and 4 as older rows kept only the first line.
      await page.route('**/api/remote/tools/ax_sessions', async (route) => {
        const args = (route.request().postDataJSON() as { arguments?: Record<string, unknown> }).arguments ?? {};
        const ok = (structuredContent: unknown) => route.fulfill({ json: { text: '', structuredContent, isError: false } });
        if (args.action === 'get') {
          const s = sessions.find((x) => x.id === args.id) ?? sessions[0]!;
          return ok({ session: { ...s, facts: [], files: [], symbols: [], decisions: [], openQuestions: [] }, memories: [], calls: [], turns });
        }
        return ok({ total: sessions.length, activeToday: sessions.length, sessions });
      });
      await page.reload();
      await settled(page);
      const frame = page.locator('.page-frame:not([hidden])');
      await expect(frame.getByText('Make the History answers a real chat, with reactions').first()).toBeVisible({ timeout: 20_000 });
      await expect(frame.getByText('Make the architecture map louder.').first()).toBeVisible();
      await expect(frame.getByText('provision ax and the admin through Chocolatey').first()).toBeVisible();
      await expect(frame.getByText('Zip the screenshots for me here').first()).toBeVisible();
      await frame.getByText('Make the History answers a real chat, with reactions').first().click();
      const turnsList = frame.locator('.turn-timeline');
      await expect(turnsList).toBeVisible({ timeout: 20_000 });
      await expect(turnsList.getByTestId('envelope-chip')).toHaveCount(4);
      await expect(turnsList).toContainText('Background command "Run the e2e suite" completed');
      await expect(turnsList).toContainText('The turn blade is done.');
      // No wrapper tag in what the page shows, outside an opened turn's Raw section.
      const shown = await frame.evaluate((el) => (el as HTMLElement).innerText);
      expect(shown).not.toMatch(/<\/?(relay|cited|note|wake|message|task-notification|agent-message|system-reminder)\b/);
      // The raw form shows inside an opened turn, in colour.
      await turnsList.locator('.turn-head').first().click();
      const raw = turnsList.getByTestId('turn-raw').first();
      await raw.locator('summary').click();
      await expect(raw.locator('.code, pre, code').first()).toBeVisible();
      await raw.locator('summary').click();
    },
  },
  {
    // Vault: a turn kept from a coordinator relay reads like a conversation: the person's message
    // quoted with author and time, the coordinator's note as a labelled section, the outcome as
    // Markdown, the chat as a chip; the raw envelope only in a closed Raw section.
    name: 'ax-admin-detail-vault-turn', route: '/#/memory/vault',
    ready: async (page) => {
      seedRelayTurn();
      // A GitHub remote, so "PR 564" in the note links to the pull request.
      try { execFileSync('git', ['remote', 'add', 'origin', 'git@github.com:acme/ledger.git'], { cwd: ALPHA_DIR, stdio: 'pipe' }); } catch { /* already there */ }
      // ax_status names the project's remote; ax caches its status a while, so the picture
      // fixes the answer to the seeded GitHub remote (crates/ax-mcp tests the real field).
      await page.route('**/api/remote/tools/ax_status', async (route) => {
        const res = await route.fetch();
        const body = await res.json() as { structuredContent?: Record<string, unknown> };
        body.structuredContent = { ...(body.structuredContent ?? {}), remote: 'git@github.com:acme/ledger.git' };
        await route.fulfill({ response: res, json: body });
      });
      await page.evaluate(() => { window.location.hash = '#/memory/vault/turn-docs-relay-gary'; });
      await page.reload();
      await settled(page);
      const frame = page.locator('.page-frame:not([hidden])');
      const view = frame.getByTestId('turn-memory-view');
      await expect(view).toBeVisible({ timeout: 20_000 });
      await expect(view.getByTestId('request-ask')).toContainText('als ik aan de scrollbar sleep');
      await expect(view.getByTestId('request-ask')).toContainText('Gary');
      await expect(view.getByTestId('request-context')).toContainText('De nieuwe versie draait');
      await expect(view.getByTestId('request-note')).toContainText('Gary meldt');
      // PR 564 links to the pull request on the project's forge; "#2" in "stap #2" stays text.
      await expect(view.getByTestId('request-note')).toContainText('PR 564');
      await expect(view.getByTestId('request-note').getByTestId('prose-ref')).toHaveAttribute('href', 'https://github.com/acme/ledger/pull/564');
      await expect(view.getByTestId('request-note').getByTestId('prose-ref')).toHaveCount(1);
      await expect(view.getByTestId('turn-chat-chip')).toBeVisible();
      await expect(view.locator('.tb-outcome strong').first()).toHaveText('Fixed.');
      await expect(view.getByTestId('request-raw')).not.toHaveAttribute('open', '');
      const shown = await frame.evaluate((el) => (el as HTMLElement).innerText);
      expect(shown).not.toMatch(/<\/?(relay|cited|note)\b/);
      await expect(frame.getByRole('heading', { name: /^als ik aan de scrollbar sleep/ }).first()).toBeVisible();
      // The picture shows the note with its pull request link.
      await view.getByTestId('request-note').scrollIntoViewIfNeeded();
    },
  },
  {
    // History with ax's new retrieval: topic questions over all time with "searched by …", the sticky
    // period chip not sent when the question names none, and questions about ax itself answered
    // from its own state, follow-ups without a topic refining the previous question.
    name: 'ax-admin-detail-history-retrieval', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({ reaction: '', text: '' }));
      const frame = page.locator('.page-frame:not([hidden])');
      const sent: Record<string, unknown>[] = [];
      page.on('request', (r) => { if (r.url().endsWith('/tools/ax_history') && r.method() === 'POST') { try { sent.push((r.postDataJSON() as { arguments: Record<string, unknown> }).arguments); } catch { /* not JSON */ } } });
      const search = async (q: string) => {
        await frame.getByRole('searchbox', { name: 'Search all history' }).fill(q);
        await frame.getByRole('button', { name: 'Search', exact: true }).click();
        const chat = frame.getByTestId('answer-chat');
        await expect(chat.getByTestId('chat-msg-user').first()).toContainText(q.slice(0, 30), { timeout: 30_000 });
        await expect(chat.getByTestId('chat-msg-assistant').first()).toBeVisible({ timeout: 30_000 });
        await expect(chat.getByTestId('chat-composer')).toBeEnabled({ timeout: 30_000 });
      };
      // A period asked before stays on the chip, but a question without one is asked over all time.
      await search('wat heb ik gisteren gedaan');
      await expect(frame.getByRole('radio', { name: 'Yesterday' })).toHaveAttribute('aria-checked', 'true');
      sent.length = 0;
      await search('kan je mij informatie geven over de animatie van de border met betrekking tot de styling van de hele ax admin applicatie?');
      await expect(frame.getByRole('radio', { name: 'All time' })).toHaveAttribute('aria-checked', 'true');
      const topic = sent.find((a) => String(a.query ?? '').includes('animatie van de border'));
      expect(topic, 'the topic question reached ax_history').toBeTruthy();
      expect(topic!.since).toBeUndefined();
      expect(topic!.previous).toBe('wat heb ik gisteren gedaan');
      await expect(frame.getByTestId('retrieval-note').first()).toContainText(/searched by (words|meaning)/);
      await search('geef mij informatie over het animeren van de icons in de sidebar');
      await expect(frame.getByTestId('retrieval-note').first()).toBeVisible();
      // About ax itself: answered from its own state, not searched.
      await search('hoe laat is deze laatste versie gebouwd');
      const chat = frame.getByTestId('answer-chat');
      await expect(chat.getByTestId('system-answer')).toContainText(/built|build time/i, { timeout: 30_000 });
      const follow = async (q: string, n: number) => {
        await chat.getByTestId('chat-composer').fill(q);
        await chat.getByTestId('chat-composer').press('Enter');
        await expect(chat.getByTestId('chat-msg-assistant')).toHaveCount(n + 1, { timeout: 30_000 });
        await expect(chat.getByTestId('chat-composer')).toBeEnabled({ timeout: 30_000 });
        return chat.getByTestId('chat-msg-assistant').nth(n);
      };
      await expect(await follow('en wanneer was de laatste index dan gedaan?', 1)).toContainText(/indexed|not been indexed/i);
      sent.length = 0;
      await expect(await follow('heel erg leuk, maar ik bedoel natuurlijk hoe laat.', 2)).toContainText(/indexed|not been indexed/i);
      expect(sent.some((a) => a.previous === 'en wanneer was de laatste index dan gedaan?')).toBe(true);
    },
  },
  {
    // History: an agent turn in its blade: header chips, Request, Answer, the commit linked to its
    // forge with a hover card, and the files once as a tree; a file opens its diff.
    name: 'ax-admin-detail-history-turn', route: '/#/memory/history',
    ready: async (page) => {
      seedHistory();
      seedTurnMemory();
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('why was the ledger total wrong?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.locator('.skeleton')).toHaveCount(0, { timeout: 30_000 });
      await frame.getByRole('button', { name: /^de ledger total klopt niet/ }).first().click();
      const blade = page.getByTestId('turn-blade');
      await expect(blade).toBeVisible();
      // The title is the request, cut at a word; the header holds date, agent, chat and the Vault.
      await expect(blade.getByRole('heading').first()).toHaveText(/^de ledger total klopt niet/);
      await expect(blade.getByTestId('turn-meta')).toContainText('Open in the Vault');
      await expect(blade.getByTestId('turn-request')).toContainText('integer centen');
      await expect(blade.getByTestId('turn-outcome').locator('strong').first()).toHaveText('Ledger in cents.');
      // Never the raw blocks.
      for (const raw of ['Changes:', 'Files:', 'Commits:', 'Outcome:']) await expect(blade).not.toContainText(raw);
      // The commit links to its forge and shows a hover card.
      const commit = blade.getByTestId('turn-commit').first();
      await expect(commit.locator('a.cm-hash')).toHaveAttribute('href', /github\.com\/acme\/ledger\/commit\//);
      await expect(commit).toContainText('feat/ledger-cents');
      await commit.locator('a.cm-hash').hover();
      await expect(page.getByTestId('hover-card')).toContainText('Ledger: total in integer cents');
      await page.mouse.move(5, 5);
      // Files once, with their status; a file opens its diff.
      const files = blade.getByTestId('turn-files');
      await expect(files).toContainText('ledger_test.rs');
      await files.getByText('ledger.rs', { exact: true }).click();
      await expect(blade.getByTestId('turn-diff').getByTestId('commit-diff')).toBeVisible({ timeout: 15_000 });
      // The body has room on both sides.
      const box = (await blade.getByTestId('turn-request').boundingBox())!;
      const pane = (await blade.locator('.dialog-body').boundingBox())!;
      expect(box.x - pane.x).toBeGreaterThanOrEqual(20);
      await blade.getByTestId('turn-commits').scrollIntoViewIfNeeded();
    },
  },
  {
    // History: the timeline of a day with one chat open: its requests and answers, the commits
    // that followed, and the link to its session by name.
    name: 'ax-admin-detail-history-chat', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      seedChatMemories();
      const chat = frame.locator('.hx-chat').filter({ hasText: 'Make the call log details readable' }).first();
      await expect(chat).toBeVisible({ timeout: 30_000 });
      if (!(await chat.evaluate((el) => (el as HTMLDetailsElement).open))) await chat.locator('summary').click();
      await expect(chat.locator('.hx-chat-foot')).toBeVisible();
      // The files the chat changed as a tree; the other files of src/ greyed out as not included.
      const tree = chat.getByRole('group', { name: 'Files changed in this chat' });
      await expect(tree).toBeVisible({ timeout: 30_000 });
      // The first switch loads the folder listing; then open the folder that has other files.
      const first = tree.getByRole('button', { name: /other files/ }).first();
      if (await first.count()) {
        await first.click();
        const counted = tree.getByRole('button', { name: /^Show \d+ other files?, not included/ }).first();
        await expect(counted.or(tree.locator('.ft-file--other').first())).toBeVisible({ timeout: 10_000 }).catch(() => undefined);
        if (!(await tree.locator('.ft-file--other').count()) && await counted.count()) await counted.click();
        await expect(tree.locator('.ft-file--other').first()).toBeVisible({ timeout: 10_000 }).catch(() => undefined);
      }
      // Tall enough for the requests, the commits, the file tree and the memories at once.
      await page.setViewportSize({ width: 1440, height: 1700 });
      await page.waitForTimeout(800);
      // The open chat near the top, under the day's sticky header.
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.content')?.scrollBy(0, -64); });
    },
  },
  {
    // History, the same chat's files in the List view: one line per file with its full path, the
    // changed files bright, the other files of those folders greyed out as not included.
    name: 'ax-admin-detail-history-chat-list', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      seedChatMemories();
      const chat = frame.locator('.hx-chat').filter({ hasText: 'Make the call log details readable' }).first();
      await expect(chat).toBeVisible({ timeout: 30_000 });
      if (!(await chat.evaluate((el) => (el as HTMLDetailsElement).open))) await chat.locator('summary').click();
      const tree = chat.getByRole('group', { name: 'Files changed in this chat' });
      await expect(tree).toBeVisible({ timeout: 30_000 });
      await tree.getByRole('radio', { name: 'List' }).click();
      await expect(tree.locator('.ft-list')).toBeVisible();
      await expect(tree.locator('.ft-path').first()).toBeVisible();
      await tree.getByRole('button', { name: /Show the other files of these folders/ }).click();
      await expect(tree.locator('.ft-file--other').first()).toBeVisible({ timeout: 10_000 }).catch(() => undefined);
      // The choice is remembered: after a reload the chat's files are still a list.
      await page.reload();
      await settled(page);
      await frame.getByRole('radio', { name: 'All time' }).click().catch(() => undefined);
      await expect(chat).toBeVisible({ timeout: 30_000 });
      if (!(await chat.evaluate((el) => (el as HTMLDetailsElement).open))) await chat.locator('summary').click();
      await expect(tree.getByRole('radio', { name: 'List' })).toHaveAttribute('aria-checked', 'true', { timeout: 30_000 });
      const others = tree.getByRole('button', { name: /Show the other files of these folders/ });
      if (await others.count()) await others.click();
      await expect(tree.locator('.ft-file--other').first()).toBeVisible({ timeout: 10_000 }).catch(() => undefined);
      await page.setViewportSize({ width: 1440, height: 1100 });
      await page.waitForTimeout(600);
      await tree.evaluate((el) => { el.scrollIntoView({ block: 'center' }); });
    },
  },
  {
    // History: an answer in plain words as a list of what was done, each line citing its
    // sources; the sources link to their chat, commit, pull request, issue and files.
    name: 'ax-admin-detail-history-answer', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('kan je opsommen wat we allemaal aan de ledger gedaan hebben?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('grounded-answer')).toBeVisible({ timeout: 30_000 });
      await expect(frame.getByTestId('answer-items')).toBeVisible();
      await expect(frame.getByTestId('answer-source').first()).toBeVisible();
      await page.setViewportSize({ width: 1440, height: 1200 });
      await page.waitForTimeout(800);
    },
  },
  {
    // Ask ax: a code question asked on History is routed to ax's code tools (callers, explore);
    // the answer shows what was looked up, what ax found and the sources consulted.
    name: 'ax-admin-detail-ask-ax-code', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wie roept record_payment aan?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('ask-answer')).toBeVisible({ timeout: 30_000 });
      await expect(frame.getByTestId('ask-sources')).toBeVisible();
      await page.setViewportSize({ width: 1440, height: 1100 });
      await page.waitForTimeout(800);
    },
  },
  {
    // Ask ax: a source chip opens the exact calls ax made, with their arguments, CLI form and result.
    name: 'ax-admin-detail-ask-ax-calls', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wie roept record_payment aan?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('ask-sources')).toBeVisible({ timeout: 30_000 });
      await frame.getByTestId('ask-chip').first().click();
      await expect(page.getByTestId('ask-calls-blade')).toBeVisible();
      await page.waitForTimeout(600);
    },
  },
  {
    // Ask ax: rules and status questions go to ax_rules and ax_status, with their sources.
    name: 'ax-admin-detail-ask-ax-rules', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('welke regels gelden er en is de index bijgewerkt?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('ask-answer')).toBeVisible({ timeout: 30_000 });
      await expect(frame.getByTestId('ask-sources')).toBeVisible();
      await page.setViewportSize({ width: 1440, height: 1100 });
      await page.waitForTimeout(800);
    },
  },
  {
    // Project memory: a note opened in a blade, its Markdown rendered and its code coloured.
    name: 'ax-admin-detail-project-memory-note', route: '/#/memory/notes',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByTestId('pm-note').filter({ hasText: 'admin-ui' }).click();
      await expect(page.getByTestId('pm-note-blade')).toBeVisible();
      await expect(page.getByTestId('pm-note-blade').locator('code').first()).toBeVisible();
      await page.waitForTimeout(500);
    },
  },
  {
    // Project memory: what an agent gets for a prompt, the exact block and why each note is in or out.
    name: 'ax-admin-detail-project-memory-preview', route: '/#/memory/notes',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Prompt' }).fill('release the billing fix');
      await frame.getByRole('button', { name: 'Show', exact: true }).click();
      await expect(frame.getByTestId('pm-why')).toBeVisible();
      await page.setViewportSize({ width: 1440, height: 1500 });
      await page.waitForTimeout(800);
    },
  },
  {
    // Project memory: a question in the notes box asks the memory. The notes are the preflight's
    // choice; the stand-in model's answer is checked, its invented note dropped, and cites note lines.
    name: 'ax-admin-detail-project-memory-ask', route: '/#/memory/notes',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({
        reaction: '',
        text: 'To release this project:\n- Run the Release workflow by hand once CI is green [1]\n- Publish the site after each release [2]\n- Follow the deploy-checklist-v2 note before tagging [1]',
      }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Filter notes' }).fill('How do we release?');
      await expect(frame.getByTestId('pm-answer')).toBeVisible({ timeout: 30_000 });
      await expect(frame.getByTestId('pm-answer')).not.toContainText('deploy-checklist');
      await page.setViewportSize({ width: 1440, height: 1000 });
      await page.waitForTimeout(800);
    },
  },
  {
    // History: "which files changed?" is worked out from the period's commits (the period in
    // the question wins over the All time chip), as a tree with status, lines and commits.
    name: 'ax-admin-detail-history-files', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('welke bestanden zijn gisteren aangepast');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      // The period chip follows the question; the files are a tree in the answer.
      await expect(frame.getByRole('radio', { name: 'Yesterday' })).toHaveAttribute('aria-checked', 'true');
      await expect(frame.getByTestId('history-reply').getByText('ledger_test.rs').first()).toBeVisible({ timeout: 30_000 });
      await page.setViewportSize({ width: 1440, height: 1200 });
      await page.waitForTimeout(800);
    },
  },
  {
    // History: a commit from an answer in a blade, like a git UI: hash linked to GitHub, the
    // pull request and issue it names, its co-author, a diffstat and the files as a tree;
    // a file shows its coloured diff.
    name: 'ax-admin-detail-history-commit', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('kan je opsommen wat we allemaal aan de ledger gedaan hebben?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const source = frame.getByTestId('answer-source').filter({ hasText: 'integer cents' }).first();
      await expect(source).toBeVisible({ timeout: 30_000 });
      await source.locator('button.cm-hash').first().click();
      const blade = page.getByTestId('commit-blade');
      await expect(blade.getByTestId('commit-view')).toBeVisible({ timeout: 20_000 });
      await blade.getByRole('treeitem', { name: /ledger\.rs/ }).first().click();
      await expect(blade.getByTestId('commit-diff')).toBeVisible({ timeout: 20_000 });
      await page.waitForTimeout(800);
    },
  },
  {
    // Vault: a commit memory shown like a git UI, also for memories kept by older builds.
    name: 'ax-admin-detail-vault-commit', route: '/#/memory/vault',
    ready: async (page) => {
      const { openAxDb } = await import('./axDb');
      const db = openAxDb(ALPHA_DIR);
      const row = db.prepare("SELECT id FROM memories WHERE title LIKE 'Ledger: total in integer cents%' ORDER BY created_at DESC LIMIT 1").get() as { id: string } | undefined;
      db.close();
      if (!row) throw new Error('no commit memory: ax capture-git did not keep the seeded commit');
      await page.evaluate((id) => { window.location.hash = `#/memory/vault/${encodeURIComponent(id)}`; }, row.id);
      const view = page.locator('.page-frame:not([hidden])').getByTestId('commit-view');
      await expect(view).toBeVisible({ timeout: 20_000 });
      await expect(view.getByTestId('commit-diff')).toBeVisible({ timeout: 20_000 });
      // Old and new line numbers in the gutter, from the @@ header; copying code copies no numbers.
      const diff = view.getByTestId('diff-view');
      const hunk = diff.getByTestId('diff-hunk').first();
      await expect(hunk).toBeVisible();
      const gutter = await diff.evaluate((el) => {
        const head = el.querySelector('.diff-row--hunk .diff-hunk-range')?.textContent ?? '';
        const first = el.querySelector('.diff-row--hunk ~ .diff-row:is(.diff-row--ctx, .diff-row--del, .diff-row--add)');
        const nums = [...(first?.querySelectorAll('.diff-num') ?? [])].map((n) => n.getAttribute('data-n'));
        const sel = window.getSelection()!;
        sel.selectAllChildren(el.querySelector('.diff-rows')!);
        const copied = sel.toString();
        sel.removeAllRanges();
        return { head, nums, numberText: [...el.querySelectorAll('.diff-num')].map((n) => n.textContent).join(''), copied };
      });
      const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)/.exec(gutter.head);
      expect(m).not.toBeNull();
      expect(gutter.nums.filter(Boolean).length).toBeGreaterThan(0);
      expect([m![1], m![2]]).toEqual(expect.arrayContaining(gutter.nums.filter(Boolean) as string[]));
      expect(gutter.numberText).toBe('');
      expect(gutter.copied).not.toMatch(/^\s*\d+\s+\d+/m);
      await page.setViewportSize({ width: 1440, height: 1100 });
      await page.waitForTimeout(800);
    },
  },
  {
    // Settings → Local models, scrolled to the answer models: what each model can do, and the note that it never replaces the agent.
    name: 'ax-admin-detail-local-models', route: '/#/system/settings',
    ready: async (page) => {
      // Without answer models in the e2e sandbox (AX_MODELS_DIR), the catalogue shows the first answer
      // model active and the second installed, as on a machine that has downloaded both.
      if (!process.env.AX_MODELS_DIR) {
        await page.route('**/api/remote/tools/ax_neural_model', async (route) => {
          const args = (route.request().postDataJSON() as { arguments?: { action?: string } }).arguments ?? {};
          const res = await route.fetch();
          if (args.action !== 'status' && args.action !== 'list' && args.action !== undefined) return route.fulfill({ response: res });
          const body = await res.json() as { structuredContent?: { models?: Record<string, unknown>[] } };
          let n = 0;
          for (const m of body.structuredContent?.models ?? []) {
            if (m.kind !== 'generative') continue;
            if (n < 2) { m.installed = true; m.active = n === 0; }
            n += 1;
          }
          await route.fulfill({ response: res, json: { ...body, text: JSON.stringify(body.structuredContent) } });
        });
        await page.reload();
        await settled(page);
      }
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Local models', exact: true }).click();
      await expect(page.getByTestId('model-agent-note')).toBeVisible();
      const answers = page.getByTestId('answer-models');
      await expect(answers).toBeVisible();
      // One active answer model (listed first, green) and one installed with its Activate button.
      await expect(answers.locator('li').first()).toHaveAttribute('data-state', 'active');
      await expect(answers.getByTestId('model-active')).toBeVisible();
      await expect(answers.getByTestId('model-activate')).toBeVisible();
      await answers.scrollIntoViewIfNeeded();
      await page.waitForTimeout(800);
    },
  },
  {
    // Settings → Chat style: emoji in agent answers (Moments, Off, Free) and the emoji per moment.
    name: 'ax-admin-detail-chat-style', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Chat style', exact: true }).click();
      await expect(page.getByTestId('chat-style')).toBeVisible();
      await expect(page.getByTestId('chat-moments').locator('input').first()).toBeVisible();
      await page.waitForTimeout(600);
    },
  },
  {
    // Settings → Answer model: ax's local model and the vendor CLIs of this machine, with their state,
    // a Test button and, for a CLI that is missing, the official install and sign-in commands for this OS.
    name: 'ax-admin-detail-answer-model', route: '/#/system/settings/answer-model',
    ready: async (page) => {
      await expect(page.getByTestId('answer-model')).toBeVisible();
      await expect(page.getByTestId('backend-claude')).toBeVisible({ timeout: 30_000 });
      await page.getByTestId('backend-local').scrollIntoViewIfNeeded();
      await page.waitForTimeout(800);
    },
  },
  {
    // History with an answer model on: the model's reaction on the question and its Markdown answer.
    // With an answer model in the e2e sandbox (AX_MODELS_DIR) it waits for the model's whole answer;
    // without one the answer model is mocked, so the picture and the pictures after it are still taken.
    name: 'ax-admin-detail-history-model-answer', route: '/#/memory/history',
    ready: async (page) => {
      if (!process.env.AX_MODELS_DIR) {
        await mockAnswerModel(page, () => ({
          reaction: '',
          // Grounded like a real answer: every bullet cites a numbered source and names no fact the sources lack.
          text: 'The ledger total was wrong because amounts were summed as floats, so a cent could get lost.\n\n- The ledger summed floats; since the fix it sums integer cents [7].\n- Each invoice line is rounded to whole cents before the ledger stores it [4].\n- The total is now kept in integer cents, never floats [1].',
        }));
      }
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('why was the ledger total wrong?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      // A first question shows the model's cited bullets inside ax's grounded answer, with its sources.
      if (process.env.AX_MODELS_DIR) test.setTimeout(180_000);
      const grounded = frame.getByTestId('grounded-answer').first();
      await expect(grounded).toBeVisible({ timeout: 60_000 });
      await expect(grounded.and(frame.locator('[data-done=true]'))).toBeVisible({ timeout: 120_000 });
      await expect(frame.getByTestId('model-rejected')).toHaveCount(0);
      if (!process.env.AX_MODELS_DIR) await expect(grounded).toContainText('a cent could get lost');
      // The picture starts at the question, so the model's words show above its sources.
      await frame.getByTestId('chat-msg-user').first().evaluate((el) => {
        const log = el.closest('[role=log]') as HTMLElement | null;
        if (log) log.scrollTop = el.getBoundingClientRect().top - log.getBoundingClientRect().top + log.scrollTop - 8;
        window.scrollTo(0, 0);
        document.querySelectorAll<HTMLElement>('.page-frame:not([hidden]), main').forEach((m) => { m.scrollTop = 0; });
      });
      // ax puts no reaction of its own on the question once the answer is there.
      await expect(frame.getByTestId('chat-msg-user').first().getByTestId('chat-reaction')).toHaveCount(0);
      await page.waitForTimeout(600);
    },
  },
  {
    // The timeline of yesterday: each commit's hash opens it on GitHub (the seeded remote is
    // git@github.com:acme/ledger.git), and "(#42)" in a subject opens the pull request.
    name: 'ax-admin-detail-history-commit-links', route: '/#/memory/history',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'Yesterday' }).click();
      const line = frame.locator('.hx-commit').filter({ hasText: 'never floats' }).first();
      await expect(line).toBeVisible({ timeout: 30_000 });
      const hash = line.getByTestId('commit-hash');
      await expect(hash).toHaveAttribute('href', /^https:\/\/github\.com\/acme\/ledger\/commit\/[0-9a-f]{7,}$/);
      await expect(hash).toHaveAttribute('target', '_blank');
      await expect(line.getByRole('link', { name: '#42' })).toHaveAttribute('href', 'https://github.com/acme/ledger/pull/42');
      await line.scrollIntoViewIfNeeded();
      await line.hover();
      await page.waitForTimeout(300);
    },
  },
  {
    // A period question in Dutch is answered by ax itself; a model that gives nothing usable
    // (here: an empty answer) never turns it into "could not answer". A follow-up the model
    // fails on falls back to ax's own answer for the chat's period, with a muted note.
    name: 'ax-admin-detail-history-period-fallback', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({ reaction: '', text: '' }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat deed je gisteren');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      const first = chat.getByTestId('chat-msg-assistant').first();
      await expect(first.getByTestId('history-reply')).toBeVisible({ timeout: 30_000 });
      await expect(first.getByTestId('chat-summary-none')).toBeVisible({ timeout: 30_000 });
      await chat.getByTestId('chat-composer').fill('en wat was daarvan het belangrijkste?');
      await chat.getByTestId('chat-composer').press('Enter');
      await expect(chat.getByTestId('chat-msg-assistant')).toHaveCount(2);
      await expect(chat.getByTestId('chat-msg-assistant').nth(1).getByTestId('chat-fellback')).toBeVisible({ timeout: 30_000 });
      await expect(chat).not.toContainText('could not answer');
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.content')?.scrollBy(0, -12); });
      await page.waitForTimeout(500);
    },
  },
  {
    // A period chat laid out as a table by ax itself ("zet het in een tabel"): full column
    // width, rendered links to the commit and the pull request, no code comment in the DOM.
    name: 'ax-admin-detail-history-chat-table', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({ reaction: '', text: '' }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat deed je gisteren');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      await expect(chat.getByTestId('chat-msg-assistant').first().getByTestId('history-reply')).toBeVisible({ timeout: 30_000 });
      await expect(chat.getByTestId('chat-scope')).toContainText('Yesterday');
      await chat.getByTestId('chat-composer').fill('kan je die in een lijstje uitschrijven, bijvoorbeeld in een tabel?');
      await chat.getByTestId('chat-composer').press('Enter');
      const table = chat.getByTestId('chat-msg-assistant').nth(1).getByTestId('period-table');
      await expect(table).toBeVisible({ timeout: 30_000 });
      await expect(table.getByRole('link', { name: '#42' }).first()).toHaveAttribute('href', 'https://github.com/acme/ledger/pull/42');
      await expect(table.getByTestId('commit-hash').first()).toHaveAttribute('href', /^https:\/\/github\.com\/acme\/ledger\/commit\/[0-9a-f]+$/);
      // A real table: sorted by a column head.
      await table.getByRole('button', { name: 'What' }).click();
      await expect(table.locator('th[aria-sort="ascending"]')).toHaveText(/What/);
      await expect(chat).not.toContainText('](http');
      await expect(chat).not.toContainText('fixed-list');
      // The table spans the answer's card (inside its padding); no ax reaction on the questions.
      const widths = await chat.evaluate((el) => {
        const card = el.querySelectorAll('.chat-msg--assistant .chat-bubble')[1]!;
        const pad = parseFloat(getComputedStyle(card).paddingLeft) + parseFloat(getComputedStyle(card).paddingRight);
        return [el.querySelector('[data-testid=period-table]')!.getBoundingClientRect().width, card.clientWidth - pad];
      });
      expect(widths[0]).toBeGreaterThan(widths[1]! - 4);
      await expect(chat.getByTestId('chat-msg-user').getByTestId('chat-reaction')).toHaveCount(0);
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.setViewportSize({ width: 1440, height: 1200 });
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.content')?.scrollBy(0, -12); el.querySelector('.chat-thread')?.scrollTo(0, 1e6); });
      await page.waitForTimeout(600);
    },
  },
  {
    // A follow-up that names another period and a shape does both: the chat moves to that period
    // (the composer chip says so) and shows that period's rows in the asked shape, not prose.
    name: 'ax-admin-detail-history-chat-other-period', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({ reaction: '', text: '' }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat deed je gisteren');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      await expect(chat.getByTestId('period-view')).toBeVisible({ timeout: 30_000 });
      await expect(chat.getByTestId('chat-scope')).toContainText('Yesterday');
      const ask = async (q: string, n: number) => {
        await chat.getByTestId('chat-composer').fill(q);
        await chat.getByTestId('chat-composer').press('Enter');
        await expect(chat.getByTestId('chat-msg-assistant')).toHaveCount(n + 1);
        await expect(chat.getByTestId('chat-composer')).toBeEnabled({ timeout: 30_000 });
        return chat.getByTestId('chat-msg-assistant').nth(n);
      };
      for (const [i, q] of ['nee, ik bedoel dat van vandaag moet in een tabel getoond worden', 'toon dat van vandaag in een tabel.'].entries()) {
        const reply = await ask(q, i + 1);
        await expect(reply.getByTestId('period-table')).toBeVisible({ timeout: 30_000 });
        await expect(chat.getByTestId('chat-scope')).toContainText('Today');
        await expect(chat.getByTestId('chat-scope')).not.toContainText('Yesterday');
      }
      const files = (await ask('laat de bestanden van vandaag als boom zien', 3)).getByTestId('files-view');
      await expect(files).toBeVisible({ timeout: 30_000 });
      await expect(files).toContainText(/vandaag/i);
      const tree = files.getByRole('radio', { name: 'Tree' });
      if (await tree.count()) await expect(tree).toBeChecked();
      const groups = await ask('groepeer vandaag per functionaliteit', 4);
      await expect(groups).toContainText(/groep|groeperen/);
      await expect(groups.getByTestId('period-view')).toHaveCount(0);
      await expect(chat.getByTestId('chat-scope')).toContainText('Today');
      // Back to yesterday in a table moves the chip back.
      const back = await ask('en gisteren in een tabel', 5);
      await expect(back.getByTestId('period-table')).toBeVisible({ timeout: 30_000 });
      await expect(chat.getByTestId('chat-scope')).toContainText('Yesterday');
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.setViewportSize({ width: 1440, height: 1200 });
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.content')?.scrollBy(0, -12); el.querySelector('.chat-thread')?.scrollTo(0, 1e6); });
      await page.waitForTimeout(600);
    },
  },
  {
    // Gary's own prompts in order, with Claude CLI as the answer backend: the period chips, the note
    // and the composer agree; the first answer keeps its rows folded; grouping in a table comes from
    // ax at once; another period in a table moves the chip; files give the tree. The search bar folds.
    name: 'ax-admin-detail-history-chat-gary', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({ reaction: '', text: '' }), { backend: 'claude', by: 'Claude CLI' });
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'Today' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat heb ik gisteren gedaan');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      const first = chat.getByTestId('chat-msg-assistant').first();
      await expect(first.getByTestId('period-view')).toBeVisible({ timeout: 30_000 });
      // One source of truth for the period: the chip follows the question, no note, the composer agrees.
      await expect(frame.getByRole('radio', { name: 'Yesterday' })).toHaveAttribute('aria-checked', 'true');
      await expect(frame.getByTestId('history-period-note')).toHaveCount(0);
      await expect(chat.getByTestId('chat-scope')).toHaveText(/Yesterday/);
      // The selected backend by name, not "ax's local model".
      await expect(chat.locator('.card-desc')).toContainText('Answers by Claude CLI');
      // The rows are folded counts, closed until asked for.
      await expect(first.getByTestId('fold-commits')).toBeVisible();
      await expect(first.getByTestId('commit-row').first()).toBeHidden();
      const atEnd = () => chat.getByTestId('chat-thread').evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop);
      const ask = async (q: string, n: number) => {
        await chat.getByTestId('chat-composer').fill(q);
        await chat.getByTestId('chat-composer').press('Enter');
        await expect(chat.getByTestId('chat-msg-assistant')).toHaveCount(n + 1);
        await expect(chat.getByTestId('chat-composer')).toBeEnabled({ timeout: 30_000 });
        // The chat follows to its end by itself, also when the answer grows after it arrived.
        await expect.poll(atEnd, { timeout: 10_000 }).toBeLessThanOrEqual(2);
        await page.waitForTimeout(700);
        expect(await atEnd()).toBeLessThanOrEqual(2);
        return chat.getByTestId('chat-msg-assistant').nth(n);
      };
      const groups = await ask('geef mij gegroepeerd alle activiteiten qua functionaliteit in een tabel.', 1);
      await expect(groups.locator('table')).toBeVisible();
      await expect(groups.locator('table')).toContainText('Onderwerp');
      await expect(groups.getByTestId('period-view')).toHaveCount(0);
      await expect(groups).not.toContainText('summing up');
      await expect(chat.getByTestId('chat-scope')).toHaveText(/Yesterday/);
      const today = await ask('toon dat van vandaag in een tabel.', 2);
      await expect(today.getByTestId('period-table')).toBeVisible({ timeout: 30_000 });
      await expect(chat.getByTestId('chat-scope')).toHaveText(/Today/);
      const files = (await ask('welke bestanden heb ik gisteren gewijzigd?', 3)).getByTestId('files-view');
      await expect(files).toBeVisible({ timeout: 30_000 });
      await expect(chat.getByTestId('chat-scope')).toHaveText(/Yesterday/);
      // One scroll area: the table has no scroll of its own up and down and no clipped column;
      // the wheel over it scrolls the chat to its very end, and the end is not behind the composer.
      const table = today.getByTestId('period-table');
      const fit = await table.evaluate((el) => {
        const wrap = el.parentElement!;
        const bubble = el.closest('.chat-bubble')!.getBoundingClientRect();
        return { ownScroll: wrap.scrollHeight - wrap.clientHeight, right: wrap.getBoundingClientRect().right - bubble.right, overflowY: getComputedStyle(wrap).overflowY };
      });
      expect(fit.ownScroll).toBeLessThanOrEqual(1);
      expect(fit.right).toBeLessThanOrEqual(1);
      expect(fit.overflowY).not.toBe('auto');
      const thread = chat.getByTestId('chat-thread');
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'start' }); });
      // The table's top row at the top of the thread, and the pointer on it.
      await table.evaluate((el) => {
        const t = el.closest('.chat-thread') as HTMLElement;
        t.scrollTop += el.getBoundingClientRect().top - t.getBoundingClientRect().top - 20;
      });
      const box = (await table.boundingBox())!;
      await page.mouse.move(box.x + box.width / 2, box.y + 20);
      for (let i = 0; i < 12; i++) await page.mouse.wheel(0, 400);
      await expect.poll(() => thread.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThanOrEqual(2);
      // A clear gap between the last message and the composer box.
      const gap = await chat.evaluate((el) => {
        const msgs = el.querySelectorAll('.chat-msg');
        const last = msgs[msgs.length - 1]!.getBoundingClientRect();
        const box = el.querySelector('.chat-compose-row')!.getBoundingClientRect();
        return box.top - last.bottom;
      });
      expect(gap).toBeGreaterThanOrEqual(24);
      // Scrolling up on purpose stops following and shows Jump to latest, which goes back to the end.
      const tbox = (await thread.boundingBox())!;
      await page.mouse.move(tbox.x + tbox.width / 2, tbox.y + 60);
      for (let i = 0; i < 4; i++) await page.mouse.wheel(0, -400);
      await expect(chat.getByTestId('chat-latest')).toBeVisible();
      await chat.getByTestId('chat-latest').click();
      await expect.poll(() => thread.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThanOrEqual(2);
      // The wheel over the composer scrolls the chat as well.
      await thread.evaluate((el) => { el.scrollTop = 0; });
      const cbox = (await chat.locator('.chat-compose-row').boundingBox())!;
      await page.mouse.move(cbox.x + cbox.width / 2, cbox.y + cbox.height / 2);
      for (let i = 0; i < 12; i++) await page.mouse.wheel(0, 400);
      await expect.poll(() => thread.evaluate((el) => el.scrollHeight - el.clientHeight - el.scrollTop)).toBeLessThanOrEqual(2);
      // The composer's focus: the focus lap runs, and no static ring is left after it.
      await page.emulateMedia({ reducedMotion: 'no-preference' });
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await chat.getByTestId('chat-composer').focus();
      const row = chat.locator('.chat-compose-row');
      expect(await row.evaluate((el) => getComputedStyle(el).animationName)).toContain('focus-lap');
      await page.waitForTimeout(1100);
      expect(await row.evaluate((el) => getComputedStyle(el).boxShadow)).not.toMatch(/0px 0px 0px 3px/);
      await page.emulateMedia({ reducedMotion: 'reduce' });
      // Two-sided: your message at the right edge of the thread, ax's answer at the left.
      const edges = await chat.evaluate((el) => {
        const t = el.querySelector('.chat-thread')!.getBoundingClientRect();
        const mine = el.querySelector('.chat-msg--user .chat-bubble')!.getBoundingClientRect();
        const axs = el.querySelector('.chat-msg--assistant .chat-avatar')!.getBoundingClientRect();
        return { right: t.right - mine.right, left: axs.left - t.left };
      });
      expect(edges.right).toBeLessThan(48);
      expect(edges.left).toBeLessThan(48);
      // The search bar folds to one line with the question and the period, and is remembered.
      await frame.getByTestId('history-bar-fold').click();
      await expect(frame.getByTestId('history-bar-summary')).toContainText('wat heb ik gisteren gedaan');
      await expect(frame.getByTestId('history-bar-summary')).toContainText('Yesterday');
      await expect(frame.getByRole('searchbox', { name: 'Search all history' })).toHaveCount(0);
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await page.setViewportSize({ width: 1440, height: 1000 });
      // The picture: the grouped table and today's table under the folded bar.
      await chat.evaluate((el) => {
        const t = el.querySelector('.chat-thread') as HTMLElement;
        const g = el.querySelectorAll('.chat-msg--user')[1] as HTMLElement;
        t.scrollTop = g.offsetTop - 12;
      });
      await page.waitForTimeout(600);
    },
  },
  {
    // Scopes in the chat composer: the question's own period is a dashed chip; "/" opens a picker
    // (type to filter, arrows, Enter, Escape) with periods, sources, agents, folders, sessions and
    // files; a chosen scope is a chip you change or remove, and it narrows the search. A topic of its
    // own is searched over all time unless a period is set, and its answer has no period overview.
    name: 'ax-admin-detail-history-chat-scopes', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, (args) => ({ reaction: '', text: /border/i.test(String(args.question ?? '')) ? '' : '' }));
      const calls: Record<string, unknown>[] = [];
      page.on('request', (r) => {
        if (r.url().includes('/api/remote/tools/ax_history') && r.method() === 'POST') calls.push(((r.postDataJSON() as { arguments?: Record<string, unknown> }).arguments) ?? {});
      });
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat deed je gisteren');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      await expect(chat.getByTestId('period-view')).toBeVisible({ timeout: 30_000 });
      const chips = chat.getByTestId('scope-chip');
      await expect(chips.first()).toHaveClass(/is-implicit/);
      await expect(chips.first()).toContainText('Yesterday');
      const composer = chat.getByTestId('chat-composer');
      const send = async (q: string, n: number) => {
        await composer.fill(q);
        await composer.press('Enter');
        await expect(chat.getByTestId('chat-msg-assistant')).toHaveCount(n + 1);
        await expect(composer).toBeEnabled({ timeout: 30_000 });
        await expect(chat.getByTestId('chat-msg-assistant').nth(n)).not.toContainText(/is writing/, { timeout: 30_000 });
        return chat.getByTestId('chat-msg-assistant').nth(n);
      };
      // A topic of its own: searched over all time, no period overview under its answer.
      calls.length = 0;
      const topic = await send('kan je mij informatie geven over de animatie van de border', 1);
      await expect.poll(() => calls.filter((c) => /animatie|border/.test(String(c.query ?? ''))).length).toBeGreaterThan(0);
      expect(calls.filter((c) => /animatie|border/.test(String(c.query ?? ''))).every((c) => !c.since && !c.until)).toBe(true);
      await expect(topic.getByTestId('period-view')).toHaveCount(0);
      await expect(topic.getByTestId('commit-row')).toHaveCount(0);
      // "/" opens the picker at once; type to filter, Enter adds the chip and clears the text.
      await composer.fill('');
      await composer.pressSequentially('/yest');
      await expect(chat.getByTestId('scope-picker')).toBeVisible();
      await expect(chat.getByTestId('scope-option')).toHaveCount(1);
      await composer.press('Enter');
      await expect(chat.getByTestId('scope-picker')).toHaveCount(0);
      await expect(composer).toHaveValue('');
      await expect(chips.first()).not.toHaveClass(/is-implicit/);
      await expect(chips.first()).toContainText('Yesterday');
      // A source and an agent, chosen with the keyboard; the agents load once, when the picker opens.
      await composer.pressSequentially('/commits');
      await composer.press('Enter');
      await composer.pressSequentially('/agent cla');
      await expect(chat.getByTestId('scope-option').first()).toContainText('claude', { timeout: 20_000 });
      await composer.press('ArrowDown');
      await composer.press('ArrowUp');
      await composer.press('Enter');
      await expect(chips).toHaveCount(3);
      // The chosen scopes narrow the next topic search.
      calls.length = 0;
      await send('kan je mij informatie geven over de animatie van de border', 2);
      await expect.poll(() => calls.filter((c) => /animatie|border/.test(String(c.query ?? ''))).length).toBeGreaterThan(0);
      const scoped = calls.find((c) => /animatie|border/.test(String(c.query ?? '')))!;
      expect(scoped.since).toBeTruthy();
      expect(scoped.agent).toBe('claude');
      // A chip changes on a click (the picker for its kind) and goes with its remove button.
      await chips.filter({ hasText: 'claude' }).locator('.scope-chip-main').click();
      await expect(chat.getByTestId('scope-picker')).toBeVisible();
      await composer.press('Escape');
      await expect(chat.getByTestId('scope-picker')).toHaveCount(0);
      await composer.fill('');
      await chips.filter({ hasText: 'claude' }).getByTestId('scope-remove').click();
      await expect(chips).toHaveCount(2);
      // A period in the question wins over the period chip, and the chip then shows it, dashed.
      await send('staat er in de history iets over oplevering van verschillende functionaliteiten vandaag?', 3);
      await expect(chips.first()).toContainText('Today');
      await expect(chips.first()).toHaveClass(/is-implicit/);
      await expect(chat.getByTestId('chat-scope')).not.toContainText('Yesterday');
      // The picture: the picker open over the composer.
      await page.mouse.move(5, 5);
      await composer.pressSequentially('/');
      await expect(chat.getByTestId('scope-picker')).toBeVisible();
      await page.setViewportSize({ width: 1440, height: 1000 });
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'end' }); });
      await page.waitForTimeout(500);
    },
  },
  {
    // "Welke bestanden heb ik gisteren gewijzigd?" in the chat: the period's files in the shared tree
    // (Tree | List, git status colours, +/−); a file opens its diff with line numbers in a blade.
    name: 'ax-admin-detail-history-chat-files', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({ reaction: '', text: '' }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat deed je gisteren');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      await expect(chat.getByTestId('period-view')).toBeVisible({ timeout: 30_000 });
      await chat.getByTestId('chat-composer').fill('welke bestanden heb ik gisteren gewijzigd?');
      await chat.getByTestId('chat-composer').press('Enter');
      const files = chat.getByTestId('chat-msg-assistant').nth(1).getByTestId('files-view');
      await expect(files).toBeVisible({ timeout: 30_000 });
      await expect(files).toContainText(/bestand/);
      await expect(files.locator('.ft-status').first()).toBeVisible();
      await expect(files.getByRole('radio', { name: 'List' })).toBeVisible();
      await files.getByRole('button', { name: /^\w+ ledger\.rs \d/ }).first().click();
      const blade = page.getByTestId('file-blade');
      await expect(blade.getByTestId('file-diff').first()).toBeVisible({ timeout: 20_000 });
      await page.waitForTimeout(800);
    },
  },
  {
    // "Laat de code van record_payment zien": the symbol's source from the index, coloured, with copy.
    name: 'ax-admin-detail-history-chat-code', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({ reaction: '', text: '' }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat deed je gisteren');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      await expect(chat.getByTestId('period-view')).toBeVisible({ timeout: 30_000 });
      await chat.getByTestId('chat-composer').fill('laat de code van record_payment zien');
      await chat.getByTestId('chat-composer').press('Enter');
      const code = chat.getByTestId('chat-msg-assistant').nth(1).getByTestId('code-view');
      await expect(code).toBeVisible({ timeout: 30_000 });
      await expect(code.locator('pre.hl')).toContainText('record_payment');
      await code.locator('pre.hl').hover();
      await expect(code.getByRole('button', { name: /copy/i }).first()).toBeVisible();
      await code.scrollIntoViewIfNeeded();
      await page.waitForTimeout(500);
    },
  },
  {
    // A period answered with components: ax's words, then the chats as threads and the commits as
    // rows with linked hashes and pull request chips; a hover card per commit and session;
    // "als boom" shows the same data as a tree per day.
    name: 'ax-admin-detail-history-chat-components', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, () => ({ reaction: '', text: '' }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat deed je gisteren');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      const view = chat.getByTestId('chat-msg-assistant').first().getByTestId('period-view');
      await expect(view).toBeVisible({ timeout: 30_000 });
      // The rows are not the answer: closed disclosures with counts, opened on a click.
      await expect(view.getByTestId('pr-summary')).toBeVisible();
      await expect(view.getByTestId('commit-row').first()).toBeHidden();
      await view.getByTestId('fold-chats').locator('summary').click();
      await view.getByTestId('fold-commits').locator('summary').click();
      await expect(view.getByTestId('thread-row').first()).toBeVisible();
      await expect(view.getByTestId('commit-row').first()).toBeVisible();
      // A session's card on focus (keyboard), closed by Escape; nothing in it that ax does not hold.
      const session = view.getByTestId('thread-row').first().locator('button.av-session, .av-focus').first();
      await session.focus();
      await expect(page.getByTestId('session-card')).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(page.getByTestId('session-card')).toHaveCount(0);
      await chat.getByTestId('chat-composer').fill('kan je het als boom laten zien?');
      await chat.getByTestId('chat-composer').press('Enter');
      const tree = chat.getByTestId('chat-msg-assistant').nth(1).getByTestId('period-tree');
      await expect(tree).toBeVisible({ timeout: 30_000 });
      await expect(chat).not.toContainText('](http');
      // The commit card from hovering a hash: read from the repository.
      const hash = view.getByTestId('commit-row').first().getByTestId('commit-hash');
      await hash.hover();
      await expect(page.getByTestId('commit-card')).toBeVisible();
      // Read from the repository: the author; fields ax does not hold (no line counts here) are left out.
      await expect(page.getByTestId('commit-card')).toContainText('Ax e2e');
      await expect(page.getByTestId('commit-card')).not.toContainText('undefined');
      await page.setViewportSize({ width: 1440, height: 1300 });
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.content')?.scrollBy(0, -12); });
      await hash.scrollIntoViewIfNeeded();
      await hash.hover();
      await page.waitForTimeout(800);
    },
  },
  {
    // History as a chat with ax: two turns (the follow-up keeps the context), your reaction on
    // the question (ax adds none), and the reaction picker opened from the hover bar of the
    // latest answer. The answer model is mocked, so the picture needs no model.
    name: 'ax-admin-detail-history-chat-thread', route: '/#/memory/history',
    ready: async (page) => {
      await mockAnswerModel(page, (args) => (Array.isArray(args.earlierTurns) && args.earlierTurns.length > 0
        ? { reaction: '👀', text: '- The cause came first: the ledger summed floats, so its total was off by a cent [1]\n- Rounding each invoice line to whole cents followed and made the totals agree [2]' }
        : { reaction: '🔍', text: '- Found why the ledger total was off by a cent: it summed floats instead of cents [1]\n- Rounded each invoice line to whole cents, so invoice totals and the ledger agree [2]' }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('what did we do about the ledger total?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      await expect(chat.getByTestId('chat-msg-assistant').first().locator('[data-done=true]').first()).toBeVisible({ timeout: 30_000 });
      await chat.getByTestId('chat-composer').fill('Which of those came first?');
      await chat.getByTestId('chat-composer').press('Enter');
      await expect(chat.getByTestId('chat-msg-assistant')).toHaveCount(2);
      await expect(chat.getByTestId('chat-msg-assistant').nth(1).locator('[data-done=true]').first()).toBeVisible({ timeout: 30_000 });
      // A normal question and answer leave no reaction of ax; yours is the only one.
      const question = chat.getByTestId('chat-msg-user').first();
      await expect(question.getByTestId('chat-reaction')).toHaveCount(0);
      await question.hover();
      await question.getByRole('button', { name: 'Add reaction' }).first().click();
      const picker = page.getByTestId('emoji-picker');
      await picker.getByRole('textbox', { name: 'Search emoji' }).fill('tada');
      await expect(picker.getByRole('option').first()).toHaveAccessibleName('party popper');
      await picker.getByRole('textbox', { name: 'Search emoji' }).press('Enter');
      await expect(question.getByTestId('chat-reaction')).toHaveCount(1);
      // More: Edit & resend on your messages, Regenerate on answers.
      await question.hover();
      await question.getByRole('button', { name: 'More actions' }).click();
      await expect(page.getByTestId('chat-more-menu').getByRole('menuitem')).toHaveText(['Copy as Markdown', 'Edit & resend', 'Delete from this chat']);
      await page.keyboard.press('Escape');
      const firstAnswer = chat.getByTestId('chat-msg-assistant').first();
      await firstAnswer.hover();
      await firstAnswer.getByRole('button', { name: 'More actions' }).click();
      await expect(page.getByTestId('chat-more-menu').getByRole('menuitem')).toHaveText(['Copy as Markdown', 'Regenerate', 'Delete from this chat']);
      await page.keyboard.press('Escape');
      // Reply quotes the message in the composer.
      await firstAnswer.getByRole('button', { name: 'Reply with a quote' }).click();
      await expect(chat.getByTestId('chat-composer')).toHaveValue(/^> /);
      await expect(chat.getByTestId('chat-composer')).toBeFocused();
      await chat.getByTestId('chat-composer').fill('');
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      // The whole chat in view, from its first question.
      await page.setViewportSize({ width: 1440, height: 1500 });
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.content')?.scrollBy(0, -12); el.querySelector('.chat-thread')?.scrollTo(0, 1e6); });
      // The picker open from the hover bar of the latest answer.
      const last = chat.getByTestId('chat-msg-assistant').nth(1);
      await last.hover();
      await expect(last.getByTestId('chat-actions')).toBeVisible();
      await last.getByTestId('chat-actions').getByRole('button', { name: 'Add reaction' }).click();
      await expect(picker).toBeVisible();
      await expect(picker.getByRole('option').first()).toBeVisible();
      await page.waitForTimeout(800);
    },
  },
  {
    // Code → Search with an answer model on: the short answer over the top results is a chat too,
    // with a follow-up, a reaction and the hover bar. The answer model is mocked.
    name: 'ax-admin-detail-search-chat', route: '/#/code/search',
    ready: async (page) => {
      await mockAnswerModel(page, (args) => (Array.isArray(args.earlierTurns) && args.earlierTurns.length > 0
        ? { reaction: '👍', text: '- It records the payment as a new ledger row; a correction is another row, never an edit [1]' }
        : { reaction: '🔍', text: '- A payment is recorded in the ledger by the first result [1]\n- The amounts it writes are whole cents [1][2]' }));
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Symbol search' }).fill('record payment ledger');
      await frame.getByRole('button', { name: 'Run', exact: true }).click();
      const chat = frame.getByTestId('answer-chat');
      await expect(chat.getByTestId('chat-msg-assistant').first().locator('[data-done=true]').first()).toBeVisible({ timeout: 30_000 });
      await chat.getByTestId('chat-composer').fill('Does it ever change an existing row?');
      await chat.getByTestId('chat-composer').press('Enter');
      await expect(chat.getByTestId('chat-msg-assistant')).toHaveCount(2);
      await expect(chat.getByTestId('chat-msg-assistant').nth(1).locator('[data-done=true]').first()).toBeVisible({ timeout: 30_000 });
      await page.setViewportSize({ width: 1440, height: 1300 });
      await chat.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.content')?.scrollBy(0, -12); });
      const last = chat.getByTestId('chat-msg-assistant').nth(1);
      await last.hover();
      await expect(last.getByTestId('chat-actions')).toBeVisible();
      // Your reaction on the answer, then the picker open again from its hover bar.
      await last.getByTestId('chat-actions').getByRole('button', { name: 'Add reaction' }).click();
      const picker = page.getByTestId('emoji-picker');
      await picker.getByRole('textbox', { name: 'Search emoji' }).fill('rocket');
      await expect(picker.getByRole('option').first()).toHaveAccessibleName('rocket');
      await picker.getByRole('textbox', { name: 'Search emoji' }).press('Enter');
      await expect(last.getByTestId('chat-reaction')).toHaveCount(1);
      await page.evaluate(() => (document.activeElement as HTMLElement | null)?.blur());
      await last.hover();
      await last.getByTestId('chat-actions').getByRole('button', { name: 'Add reaction' }).click();
      await expect(picker.getByRole('option').first()).toBeVisible();
      await page.waitForTimeout(600);
    },
  },
  {
    // Jump to (⌘K) with an answer model on: a question gets "Ask ax" on top, which opens it as a
    // new chat on History.
    name: 'ax-admin-detail-palette-ask', route: '/#/overview',
    ready: async (page) => {
      const palette = page.getByRole('dialog', { name: 'Command palette' });
      // Without an answer model it only jumps: no Ask ax entry.
      await page.getByRole('button', { name: /Jump to/ }).click();
      await palette.getByLabel('Search commands').fill('what did I change in the ledger last week?');
      await expect(palette.getByText(/Nothing matches/)).toBeVisible();
      await expect(palette.getByTestId('palette-ask')).toHaveCount(0);
      await page.keyboard.press('Escape');
      await mockAnswerModel(page, () => ({ reaction: '🔍', text: '- Nothing to add [1]' }));
      await page.getByRole('button', { name: /Jump to/ }).click();
      await palette.getByLabel('Search commands').fill('what did I change in the ledger last week?');
      await expect(palette.getByTestId('palette-ask')).toBeVisible();
      await expect(palette.getByRole('option').first()).toHaveAttribute('data-testid', 'palette-ask');
      await page.waitForTimeout(400);
      await shot(page, 'ax-admin-detail-palette-ask');
      // Choosing it opens History with the question as the first message of a new chat.
      await page.keyboard.press('Enter');
      const chat = page.locator('.page-frame:not([hidden])').getByTestId('answer-chat');
      await expect(chat.getByTestId('chat-msg-user').first()).toContainText('what did I change in the ledger last week?', { timeout: 30_000 });
      await expect(chat.getByTestId('chat-msg-user')).toHaveCount(1);
      await page.goto('/#/overview');
      await page.getByRole('button', { name: /Jump to/ }).click();
      await palette.getByLabel('Search commands').fill('what did I change in the ledger last week?');
    },
  },
  {
    // History while a question is answered: the CLI's spinner and words, animated.
    name: 'ax-admin-detail-history-thinking', route: '/#/memory/history',
    ready: async (page) => {
      await page.emulateMedia({ reducedMotion: 'no-preference' });
      await page.route('**/api/remote/tools/ax_history', async (route) => { await new Promise((r) => setTimeout(r, 4_000)); await route.continue(); });
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('radio', { name: 'All time' }).click();
      await frame.getByRole('searchbox', { name: 'Search all history' }).fill('wat heb ik vorige week gedaan?');
      await frame.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(frame.getByTestId('thinking')).toBeVisible();
      await page.waitForTimeout(1_200);
    },
  },
  {
    // Code → Search with a question: it points to History instead of finding no symbol.
    name: 'ax-admin-detail-search-question', route: '/#/code/search',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Symbol search' }).fill('wat is er eergisteren gedaan?');
      await frame.getByRole('button', { name: 'Run', exact: true }).click();
      // The question is answered from History in a card of its own, with a link to open it there.
      const card = frame.locator('.code-history-answer');
      await expect(card).toBeVisible({ timeout: 30_000 });
      await expect(card.getByRole('button', { name: 'Open in History' }).or(card.getByRole('link', { name: 'Open in History' }))).toBeVisible({ timeout: 30_000 });
      await page.waitForTimeout(400);
    },
  },
  {
    // Code → Search with the local models on: a question in plain words finds symbols by meaning
    // (marked "by meaning"), the answer model adds search terms and a short answer with links to
    // the symbols, and the row under the search box names the models used. Needs a search model
    // (and, for the answer, an answer model) in the e2e sandbox's AX_MODELS_DIR.
    name: 'ax-admin-detail-search-meaning', route: '/#/code/search', needs: 'AX_MODELS_DIR',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      await frame.getByRole('searchbox', { name: 'Symbol search' }).fill('where is a payment written to the ledger');
      await frame.getByRole('button', { name: 'Run', exact: true }).click();
      await expect(frame.getByTestId('search-model-meaning')).toBeVisible({ timeout: 30_000 });
      // The first search starts embedding the symbols; the page asks again until they are in.
      await expect(frame.getByTestId('by-meaning').first()).toBeVisible({ timeout: 120_000 });
      const answer = frame.getByTestId('search-answer');
      if (await frame.getByTestId('search-model-answer').count()) {
        await expect(answer.locator('[data-done=true]')).toBeVisible({ timeout: 180_000 });
      }
      await page.waitForTimeout(600);
    },
  },
  {
    // Agents → Import agents: agent files on this computer that Ax does not manage yet.
    name: 'ax-admin-agents-import', route: '/#/shared/agents',
    ready: async (page) => {
      const dir = path.join(ALPHA_DIR, '.claude', 'agents');
      fs.mkdirSync(dir, { recursive: true });
      fs.writeFileSync(path.join(dir, 'ledger-auditor.md'), '---\nname: ledger-auditor\ndescription: Checks every ledger change for rounding and currency errors\n---\nReview changes under src/ledger.rs.\n');
      await page.reload();
      await page.locator('.page-frame:not([hidden])').getByRole('button', { name: /^Import agents/ }).click();
      await expect(page.getByRole('dialog')).toBeVisible({ timeout: 30_000 });
    },
  },
  {
    // Call log with one ax_search call open: what was sent to ax and what it answered.
    name: 'ax-admin-detail-call-exchange', route: '/#/activity/logs',
    ready: async (page) => {
      const frame = page.locator('.page-frame:not([hidden])');
      // An explore call: its answer is Markdown, shown formatted with headings, lists and code.
      const log = frame.getByTestId('call-log');
      // Only the explore calls, so the open call is one of them and not the newest sync.
      await frame.getByPlaceholder('Only this tool, for example ax_explore').fill('ax_explore');
      await frame.getByRole('button', { name: 'Show', exact: true }).click();
      const row = log.getByRole('row').filter({ hasText: 'ax_explore' }).first();
      await expect(row).toBeVisible({ timeout: 30_000 });
      const sent = frame.getByRole('heading', { name: 'Sent to ax' });
      // The log refreshes while new calls come in; open the call again until its exchange shows.
      await expect(async () => {
        const open = (await row.count() ? row : log).getByRole('button', { name: /^Show details of call/ }).first();
        if (await open.count()) await open.click();
        await expect(sent).toBeVisible({ timeout: 4_000 });
      }).toPass({ timeout: 30_000 });
      await sent.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.log-scroll')?.scrollBy(0, -52); });
    },
  },
  {
    // Call log with an ax_preflight call open: its answer mixes Markdown with tag lines, each tag
    // coloured and what a tag pair holds framed under the tag.
    name: 'ax-admin-detail-call-preflight', route: '/#/activity/logs',
    ready: async (page) => {
      try { ax('preflight', '--prompt', 'Where are invoice totals rounded?'); } catch { /* shown as it is */ }
      await page.reload();
      await settled(page);
      const frame = page.locator('.page-frame:not([hidden])');
      const row = frame.getByTestId('call-log').getByRole('row').filter({ hasText: 'ax_preflight' }).first();
      await expect(row).toBeVisible({ timeout: 30_000 });
      const view = frame.getByTestId('preflight-view');
      await page.waitForTimeout(500);
      if (!(await view.count())) await row.getByRole('button', { name: /details of call/ }).first().click();
      const answered = frame.getByRole('heading', { name: 'ax answered' });
      await expect(answered).toBeVisible({ timeout: 30_000 });
      await expect(view).toBeVisible();
      // Tall enough for what was sent (a coloured command line) and the whole structured answer.
      await page.setViewportSize({ width: 1440, height: 1500 });
      const sent = frame.getByRole('heading', { name: 'Sent to ax' });
      await sent.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.log-scroll')?.scrollBy(0, -52); });
      await page.waitForTimeout(600);
    },
  },
  {
    // Call log in hardcore mode, the raw data of a call with long previews open: the data is its own
    // scroll box with a visible scrollbar, scrolls with the wheel (both ways) and the arrow keys,
    // and has the copy button.
    name: 'ax-admin-detail-call-raw', route: '/#/activity/logs',
    ready: async (page) => {
      try { ax('tool', 'ax_search', '--args', JSON.stringify({ query: `record_payment ${'ledger amount cents '.repeat(40)}` })); } catch { /* shown as it is */ }
      await page.setViewportSize({ width: 1440, height: 560 });
      await page.reload();
      await settled(page);
      const frame = page.locator('.page-frame:not([hidden])');
      const row = frame.getByTestId('call-log').getByRole('row').filter({ hasText: 'ax_search' }).first();
      await expect(row).toBeVisible({ timeout: 30_000 });
      const raw = frame.locator('.detail-raw').first();
      await page.waitForTimeout(400);
      if (!(await raw.count())) await row.getByRole('button', { name: /details of call/ }).first().click();
      await expect(raw).toBeVisible({ timeout: 30_000 });
      if (!(await raw.evaluate((el) => (el as HTMLDetailsElement).open))) await raw.locator(':scope > summary').click();
      const box = raw.getByTestId('json-tree');
      await expect(box).toBeVisible();
      await box.scrollIntoViewIfNeeded();
      const size = await box.evaluate((el) => ({ sh: el.scrollHeight, ch: el.clientHeight, sw: el.scrollWidth, cw: el.clientWidth }));
      expect(size.sh, 'the raw data is taller than its box at this window height').toBeGreaterThan(size.ch);
      // The wheel over the box scrolls the box, not the page.
      const at = await box.boundingBox();
      await page.mouse.move(at!.x + at!.width / 2, at!.y + at!.height / 2);
      await page.mouse.wheel(0, 200);
      await expect.poll(() => box.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
      // Sideways too, when a value is wider than the box.
      if (size.sw > size.cw) {
        await page.mouse.wheel(300, 0);
        await expect.poll(() => box.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
      }
      // The keyboard too: focus the box and press the arrow keys.
      await box.evaluate((el) => { el.scrollTop = 0; el.scrollLeft = 0; });
      await box.focus();
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('ArrowDown');
      await expect.poll(() => box.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
      if (size.sw > size.cw) {
        await page.keyboard.press('ArrowRight');
        await expect.poll(() => box.evaluate((el) => el.scrollLeft)).toBeGreaterThan(0);
      }
      await box.evaluate((el) => { el.scrollTop = 0; el.scrollLeft = 0; el.scrollIntoView({ block: 'end' }); });
      // The scrollbar is drawn (not an overlay bar that only shows while scrolling) and the copy button is there.
      expect(await box.evaluate((el) => (el as HTMLElement).offsetWidth - el.clientWidth)).toBeGreaterThan(0);
      await box.hover();
      await expect(raw.getByRole('button', { name: 'Copy' })).toBeVisible();
      await page.waitForTimeout(300);
    },
  },
  {
    // Call log with a JSON answer that is a slice of a larger one (a clipped preview): indented and
    // coloured all the same, and the raw data of the call open below it, scrolling inside its frame.
    name: 'ax-admin-detail-call-json', route: '/#/activity/logs',
    ready: async (page) => {
      const day = (offset: number) => new Date(Date.now() - offset * 86_400_000).toISOString().slice(0, 10);
      try { ax('tool', 'ax_history', '--args', JSON.stringify({ format: 'json', limit: 200, since: day(7), until: day(0) })); } catch { /* shown as it is */ }
      await page.reload();
      await settled(page);
      const frame = page.locator('.page-frame:not([hidden])');
      const row = frame.getByTestId('call-log').getByRole('row').filter({ hasText: 'ax_history' }).first();
      await expect(row).toBeVisible({ timeout: 30_000 });
      const answered = frame.getByRole('heading', { name: 'ax answered' });
      if (!(await answered.count())) await row.getByRole('button', { name: /details of call/ }).first().click();
      await expect(answered).toBeVisible({ timeout: 30_000 });
      const raw = frame.locator('.detail-raw').first();
      if (await raw.count() && !(await raw.evaluate((el) => (el as HTMLDetailsElement).open))) await raw.locator(':scope > summary').click();
      // A taller window, so the answer and the raw data below it both fit in the picture.
      await page.setViewportSize({ width: 1440, height: 1400 });
      await answered.evaluate((el) => { el.scrollIntoView({ block: 'start' }); el.closest('.log-scroll')?.scrollBy(0, -52); });
      await page.waitForTimeout(600);
    },
  },
  {
    // Usage, scrolled to the cards that say where model use comes from and what was saved.
    name: 'ax-admin-detail-usage-cost', route: '/#/activity/usage',
    ready: async (page) => {
      const sources = page.locator('.page-frame:not([hidden])').getByRole('heading', { name: 'Where this comes from' });
      await expect(sources).toBeVisible({ timeout: 30_000 });
      await sources.evaluate((el) => el.closest('.card')?.scrollIntoView({ block: 'center' }));
    },
  },
  {
    // Usage, the Budget card on a subscription: the plan ax found in ~/.claude.json.
    name: 'ax-admin-detail-usage-budget-plan', route: '/#/activity/usage',
    ready: async (page) => {
      const plan = page.locator('.page-frame:not([hidden]) .budget-plan-name').filter({ hasText: /Claude Max 20x/ });
      await expect(plan).toBeVisible({ timeout: 30_000 });
      await plan.evaluate((el) => el.closest('.card')?.scrollIntoView({ block: 'center' }));
    },
  },
  {
    // Usage, Tokens over time with the saved tokens split by tool.
    name: 'ax-admin-detail-usage-chart-split', route: '/#/activity/usage',
    ready: async (page) => {
      const card = page.locator('.page-frame:not([hidden]) .usage-a-chart');
      await expect(card.locator('.usage-bar-saved').first()).toBeVisible({ timeout: 30_000 });
      await card.getByRole('radio', { name: 'Tool' }).click();
      await expect(card.locator('.usage-chart-legend')).toContainText('ax_', { timeout: 10_000 });
      await card.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    },
  },
  {
    // Usage, Plan limits: Claude's week and GitHub Copilot's quotas, as ax read them from the vendors.
    name: 'ax-admin-detail-usage-plan-limits', route: '/#/activity/usage',
    ready: async (page) => {
      seedPlanReadings();
      await page.reload();
      await settled(page);
      const card = page.locator('.page-frame:not([hidden]) .usage-a-limits');
      await expect(card.getByText('Premium requests')).toBeVisible({ timeout: 30_000 });
      await card.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    },
  },
  {
    // Usage, the savings split by kind: files not read, cache hits, smaller answers.
    name: 'ax-admin-detail-usage-breakdown', route: '/#/activity/usage',
    ready: async (page) => {
      const card = page.locator('.page-frame:not([hidden])').getByRole('heading', { name: 'Where the savings come from' });
      await expect(card).toBeVisible({ timeout: 30_000 });
      await card.evaluate((el) => el.closest('.card')?.scrollIntoView({ block: 'center' }));
    },
  },
  {
    name: 'ax-admin-detail-workflow-designer', route: '/#/agents/workflows',
    ready: async (page) => {
      const row = page.getByRole('row').filter({ hasText: 'e2e-release' }).first();
      await row.getByRole('button', { name: /^(Edit|Open)/ }).first().click();
    },
  },
  {
    name: 'ax-admin-detail-run', route: '/#/agents/runs',
    ready: async (page) => {
      const row = page.getByRole('table', { name: 'Runs' }).getByRole('row').filter({ hasText: 'completed' }).first();
      await row.getByRole('button', { name: /^Open/ }).first().click();
    },
  },
  {
    name: 'ax-admin-detail-schedule', route: '/#/agents/schedules',
    ready: async (page) => {
      const row = page.getByRole('table', { name: 'Schedules' }).getByRole('row').filter({ hasText: 'e2e-nightly' });
      await row.getByRole('button', { name: /^Open/ }).first().click();
    },
  },
  {
    // Settings → Sign-ins: the list, the address a client signs in at and why it can stay empty.
    name: 'ax-admin-detail-sign-ins', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Sign-ins', exact: true }).click();
      const panel = page.getByRole('region', { name: 'Sign-ins', exact: true });
      await expect(panel.getByTestId('sign-ins-address')).toBeVisible();
      await panel.evaluate((el) => el.scrollIntoView({ block: 'start' }));
    },
  },
  {
    // Settings → Global policy, with one rule in it so the list has something to show.
    name: 'ax-admin-detail-global-policy', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Global policy', exact: true }).click();
      const panel = page.getByRole('region', { name: 'Global policy' });
      await expect(panel.getByTestId('global-policy-summary')).toBeVisible();
      // Show the section from its heading: creating the rule leaves the page scrolled down.
      const top = () => panel.evaluate((el) => el.scrollIntoView({ block: 'start' }));
      if (await panel.getByRole('row', { name: /money-in-cents/ }).count()) return top();
      await seedGlobalPolicy(page);
      await top();
    },
  },
  {
    // Settings → Global policy, one rule open in the blade: settings, the text in colour and its preview.
    name: 'ax-admin-detail-global-policy-blade', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Global policy', exact: true }).click();
      const panel = page.getByRole('region', { name: 'Global policy' });
      await expect(panel.getByTestId('global-policy-summary')).toBeVisible();
      await seedGlobalPolicy(page);
      await panel.getByRole('button', { name: 'Edit the global rule money-in-cents' }).click();
      const blade = page.getByTestId('global-policy-editor');
      await expect(blade.getByLabel('Text')).toHaveValue(/cents/);
      await expect(blade.locator('.gp-preview h2, .gp-preview p').first()).toBeVisible();
    },
  },
  {
    // Settings → Global policy, a skill open in the blade: the shell command in its preview in
    // colour (program, flags, placeholders, strings) with the copy button of the block shown.
    name: 'ax-admin-detail-skill-command', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Global policy', exact: true }).click();
      const panel = page.getByRole('region', { name: 'Global policy' });
      await expect(panel.getByTestId('global-policy-summary')).toBeVisible();
      await seedGlobalPolicy(page);
      await panel.getByRole('button', { name: 'Edit the global skill pr-review-comments' }).click();
      const blade = page.getByTestId('global-policy-editor');
      const block = blade.locator('.code-block').filter({ has: page.locator('.sh-command') }).first();
      await expect(block).toBeVisible({ timeout: 15_000 });
      await expect(block.locator('.sh-placeholder').first()).toHaveText('<pr-id>');
      await block.scrollIntoViewIfNeeded();
      await block.hover();
      const copy = block.getByRole('button', { name: 'Copy' });
      await expect(copy).toBeVisible();
      await expect(copy).toHaveCSS('opacity', '1');
    },
  },
  {
    // Settings → Global policy, at its managers: who besides the owners may change global items.
    name: 'ax-admin-detail-global-policy-managers', route: '/#/system/settings',
    ready: async (page) => {
      await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Global policy', exact: true }).click();
      const panel = page.getByRole('region', { name: 'Global policy' });
      await expect(panel.getByTestId('global-policy-summary')).toBeVisible();
      // Two members: one appointed as manager the way an owner does it, one left as a candidate.
      if (!(await panel.getByText('Gia Global').count())) {
        await addMembers(page, ['Gia Global', 'Rik Reviewer']);
        await page.reload();
        await settled(page);
        await page.getByRole('navigation', { name: 'Settings sections' }).getByRole('button', { name: 'Global policy', exact: true }).click();
        await panel.getByLabel('Appoint a member').selectOption({ label: 'Gia Global (member)' });
        await panel.getByRole('button', { name: 'Appoint as manager' }).click();
        await page.getByRole('dialog', { name: 'Appoint Gia Global as global policy manager?' }).getByRole('button', { name: 'Appoint', exact: true }).click();
        await expect(panel.getByRole('row', { name: /Gia Global/ })).toBeVisible();
        await expect(page.locator('.toast, [role=status]').filter({ hasText: /is now a global policy manager/ })).toHaveCount(0, { timeout: 15_000 }).catch(() => undefined);
      }
      const managers = panel.getByText(/An owner appoints managers below/);
      await managers.evaluate((el) => el.scrollIntoView({ block: 'center' }));
    },
  },
  {
    // Memory → Vault, Clean up: kept memories nobody consulted for months. Sixty old notes are
    // made and dated back, so the list also shows where it grows (infinite scroll).
    name: 'ax-admin-detail-memory-cleanup', route: '/#/memory/vault',
    ready: async (page) => {
      // Sixty `ax remember` calls take longer than one test's default time.
      test.setTimeout(240_000);
      await seedOldMemories();
      await page.reload();
      await settled(page);
      const card = page.getByRole('region', { name: 'Clean up', exact: true });
      await card.getByRole('radio', { name: '365 days' }).click();
      await expect(card.getByTestId('cleanup-list')).toBeVisible({ timeout: 20_000 });
      await card.evaluate((el) => el.scrollIntoView({ block: 'start' }));
    },
  },
  {
    // A virtual list: the Vault halfway down. The scrollbar spans every memory at once; only the
    // rows in view are drawn, and only their window was read.
    name: 'ax-admin-detail-infinite-scroll', route: '/#/memory/vault',
    ready: async (page) => {
      await settled(page);
      const list = page.getByRole('listbox', { name: 'Memories' });
      await expect(list).toHaveAttribute('data-virtual', 'true', { timeout: 20_000 });
      await list.evaluate((el) => { el.scrollTop = el.scrollHeight / 2; });
      await expect(list.locator('[role=option]:not(.policy-row--placeholder)').first()).toBeVisible({ timeout: 20_000 });
    },
  },
];

/** Adds team members through ax_access, the way Users & roles adds them. */
async function addMembers(page: Page, names: readonly string[]) {
  const headers = { authorization: `Bearer ${ADMIN_KEY}`, accept: 'application/json, text/event-stream' };
  const opened = await page.request.post(ALPHA, {
    headers,
    data: { jsonrpc: '2.0', id: 1, method: 'initialize', params: { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'e2e-docs', version: '1' } } },
  });
  const session = opened.headers()['mcp-session-id'] ?? '';
  for (const [i, name] of names.entries()) {
    await page.request.post(ALPHA, {
      headers: { ...headers, 'mcp-session-id': session, 'mcp-protocol-version': '2025-11-25' },
      data: { jsonrpc: '2.0', id: 2 + i, method: 'tools/call', params: { name: 'ax_access', arguments: { action: 'members.add', display_name: name, roles: ['member'] } } },
    });
  }
}

/**
 * The memories of the open History chat: file changes (two in src/ of the sample project, the
 * other files of src/ then show greyed as not included), a turn whose title is a client wrapper,
 * and a decision. Made once.
 */
function seedChatMemories() {
  const session = '7f3c2a91-5d4e-4b8a-9c11-2e6f0a1b3c4d';
  let db: DatabaseSync | null = null;
  try {
    db = new DatabaseSync(path.join(ALPHA_DIR, '.ax', 'ax.db'), { timeout: 15_000 });
    const now = Math.floor(Date.now() / 1000) - 7_000;
    const put = db.prepare("INSERT OR IGNORE INTO memories (id, kind, title, body, files, source, created_at, updated_at, session_id, tier) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, 't1')");
    const changed = ['src/ledger.rs', 'src/money.rs', 'web/src/pages/logs.tsx', 'web/src/components/CallText.tsx', 'web/src/codeFormat.ts', 'web/src/codeFormat.test.ts', 'site/docs/call-log.md'];
    changed.forEach((file, i) => put.run(`filechange-docs-${i}`, 'file_change', `changed ${file}`, `changed ${file}`, JSON.stringify([file]), 'turn', now + i, now + i, session));
    put.run('turn-docs-relay', 'turn', '<project_claude_message session="session_01Docs" thread_id="cm', '<project_claude_message session="session_01Docs" thread_id="cmsg_01"> Make the call log readable', '[]', 'turn-hook', now + 20, now + 20, session);
    put.run('decision-docs-1', 'decision', 'A slice of JSON is indented by a tolerant tokenizer, never by JSON.parse', 'JSON.parse fails on a slice; the tokenizer keeps going.', '[]', 'manual', now + 30, now + 30, session);
  } catch { /* History shows what is there */ } finally {
    db?.close();
  }
}

/** A turn memory as the hook writes it: request, Files, Commits, Changes and Outcome blocks. Made once. */
function seedTurnMemory() {
  let db: DatabaseSync | null = null;
  try {
    const hash = execFileSync('git', ['log', '--format=%h', '-1', '--grep', 'Ledger: total in integer cents'], { cwd: ALPHA_DIR, stdio: 'pipe' }).toString().trim();
    if (!hash) return;
    const body = [
      'de ledger total klopt niet: soms zit hij er een cent naast. reken alles in integer centen en voeg een test toe.',
      '',
      'Files: src/ledger.rs, src/ledger_test.rs, docs/money.md',
      '',
      'Commits:',
      `- ${hash} Ledger: total in integer cents, never floats (#42)`,
      '',
      'Changes:',
      'M src/ledger.rs',
      'A src/ledger_test.rs',
      '',
      'Outcome: Fixed, committed as `' + hash + '` and pushed to `feat/ledger-cents`.',
      '',
      '**Ledger in cents.** The total now sums integer cents, so it never drifts by a cent:',
      '',
      '- `total` adds `Cents` values;',
      '- a correction reverses a row with a new one.',
      '',
      '**Test.** `three_lines_add_up_to_the_cent` checks three lines add up exactly.',
      '',
      '**Status: Done.**',
    ].join('\n');
    db = new DatabaseSync(path.join(ALPHA_DIR, '.ax', 'ax.db'), { timeout: 15_000 });
    const at = Math.floor(Date.now() / 1000) - 3_600;
    db.prepare("INSERT OR IGNORE INTO memories (id, kind, title, body, files, source, created_at, updated_at, session_id, tier) VALUES (?, 'turn', ?, ?, ?, 'turn-hook', ?, ?, ?, 't1')")
      .run('turn-docs-ledger', 'de ledger total klopt niet: soms zit hij er een cent naast. reken alles in integer centen en voeg een te', body, JSON.stringify(['src/ledger.rs', 'src/ledger_test.rs', 'docs/money.md']), at, at, '7f3c2a91-5d4e-4b8a-9c11-2e6f0a1b3c4d');
  } catch { /* History shows what is there */ } finally {
    db?.close();
  }
}

/** A turn memory kept from a coordinator relay, as the hook stored it before titles were cleaned. Made once. */
function seedRelayTurn() {
  let db: DatabaseSync | null = null;
  try {
    const body = [
      '<relay from="coordinator" session="session_01TiBMPxgKh2GzyocWw9BZMC" current-time="2026-12-12T14:08:15Z">',
      '  The messages below are picked by the coordinator session and not necessarily consecutive. User messages are copied verbatim by the server.',
      '  <cited id="cmsg_01a" author="coordinator" session="session_01x" at="2026-12-12T14:03:30Z" where="timeline">',
      '      De nieuwe versie draait en de validatie is 19 van 19 goed.',
      '  </cited>',
      '  <cited id="cmsg_01b" author="user" name="Gary" at="2026-12-12T14:08:09Z" where="timeline" in_reply_to="cmsg_01a">',
      '      als ik aan de scrollbar sleep aan de rechterzijde, dan blijft die niet plakken aan mijn cursor.',
      '  </cited>',
      '  The note below was written by the coordinator session, a Claude session, not by your user.',
      '  <note>',
      '      Gary meldt over de virtuele lijsten uit PR 564: de thumb moet de cursor volgen (stap #2 van de fix).',
      '  </note>',
      '</relay>',
      '',
      'Chat: 7f3c2a91-5d4e-4b8a-9c11-2e6f0a1b3c4d, turn 220 (transcript: ax durable read --session 7f3c2a91-5d4e-4b8a-9c11-2e6f0a1b3c4d)',
      '',
      'Outcome: **Fixed.** The thumb follows the cursor: the total height comes from the count and stays fixed while you drag.',
    ].join('\n');
    db = new DatabaseSync(path.join(ALPHA_DIR, '.ax', 'ax.db'), { timeout: 15_000 });
    const at = Math.floor(Date.now() / 1000) - 1_800;
    db.prepare("INSERT OR REPLACE INTO memories (id, kind, title, body, files, source, created_at, updated_at, session_id, tier) VALUES (?, 'turn', ?, ?, '[]', 'turn-hook', ?, ?, ?, 't1')")
      .run('turn-docs-relay-gary', '<relay from="coordinator" session="session_01TiBMPxgKh2GzyocWw9BZMC" current-tim', body, at, at, '7f3c2a91-5d4e-4b8a-9c11-2e6f0a1b3c4d');
  } catch { /* the Vault shows what is there */ } finally {
    db?.close();
  }
}

/** Sixty kept notes, dated 400 days back, for the clean-up pictures. Made once. */
async function seedOldMemories() {
  const { openAxDb } = await import('./axDb');
  const db = openAxDb(ALPHA_DIR);
  const have = db.prepare("SELECT COUNT(*) AS n FROM memories WHERE title LIKE 'Old note %'").get() as { n: number };
  db.close();
  if (have.n < 60) {
    for (let i = have.n + 1; i <= 60; i += 1) {
      try { ax('remember', `Old note ${String(i).padStart(2, '0')}: a decision about invoice batch ${i} that nobody asks about any more`, '--kind', 'note'); } catch { /* shown as it is */ }
    }
  }
  const again = openAxDb(ALPHA_DIR);
  const back = Math.floor(Date.now() / 1000) - 400 * 86_400;
  again.prepare("UPDATE memories SET created_at = ?, updated_at = ? WHERE title LIKE 'Old note %'").run(back, back);
  again.close();
}

/**
 * Stands in for ax's answer model: `ax_answer` status says a model is on, start returns a job and
 * poll returns the reply `reply` gives for the start arguments, at once and done. The page is
 * reloaded so nothing it asked before the stand-in counts.
 */
async function mockAnswerModel(page: Page, reply: (args: Record<string, unknown>) => { text: string; reaction: string }, backend: { backend: string; by: string } | null = null) {
  const jobs = new Map<string, { text: string; reaction: string }>();
  await page.route('**/api/remote/tools/ax_answer', async (route) => {
    const body = route.request().postDataJSON() as { arguments?: Record<string, unknown> };
    const args = body.arguments ?? {};
    const ok = (structuredContent: unknown) => route.fulfill({ json: { text: JSON.stringify(structuredContent), structuredContent, isError: false } });
    if (args.action === 'status') return ok({ available: true, model: 'qwen2.5-1.5b-instruct', modelName: 'Qwen2.5 1.5B Instruct', loaded: true, built: true, ...(backend ?? {}) });
    if (args.action === 'start' || args.action === 'code') {
      const job = `ans_e2e_${jobs.size + 1}`;
      jobs.set(job, reply(args));
      return ok({ available: true, job });
    }
    if (args.action === 'poll') {
      const r = jobs.get(String(args.job)) ?? { text: '', reaction: '' };
      return ok({ job: args.job, text: r.text, reaction: r.reaction, done: true, error: null, tokens: 64, elapsedMs: 1400, tokensPerSec: 46, ...(backend ? { by: backend.by } : {}) });
    }
    return ok({ job: args.job ?? null, cancelled: true });
  });
  await page.reload();
  await settled(page);
}

for (const detail of DETAILS) {
  test(`detail ${detail.name}`, async ({ page }) => {
    test.skip(!!detail.needs && !process.env[detail.needs], `needs ${detail.needs}`);
    await connect(page);
    await page.goto(detail.route);
    await settled(page);
    if (detail.ready) await detail.ready(page);
    await shot(page, detail.name);
  });
}

// A tour of every page for its own page in the docs (site/src/content/docs/admin/<id>.md): each
// tab, each section of a page with sections, the first item opened, an action of its own (EXTRA)
// and the page at phone width (and at tablet width where TABLET names it). Every AX Admin docs
// page shows at least three pictures (site/tests/docs-screenshots.test.ts).
const slugOf = (text: string) => text.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '').replace(/-\d+$/, '').slice(0, 30);
const TABLET = new Set(['agent-overview', 'agent-workers', 'code-explore', 'activity-stats', 'shared-capture', 'tools', 'agent-audit', 'agent-budgets']);
type Frame = ReturnType<Page['locator']>;
const EXTRA: Record<string, { name: string; act: (page: Page, frame: Frame) => Promise<void> }[]> = {
  'activity-bridge': [
    { name: 'task', act: async (_page, frame) => { await frame.getByRole('row', { name: /T-002/ }).first().click(); } },
    { name: 'decide', act: async (page, frame) => { await frame.getByRole('button', { name: /Decide/ }).first().click(); await page.getByRole('textbox').last().fill('Go ahead; rotate it before the release.'); } },
    { name: 'approved', act: async (page, frame) => {
      // The Decide blade of the picture before is still open in this page: start fresh.
      await page.reload();
      await expect(frame.getByRole('button', { name: /Decide/ }).last()).toBeVisible();
      await frame.getByRole('button', { name: /Decide/ }).last().click();
      await page.getByRole('textbox').last().fill('Fine, the table is empty.');
      await page.getByRole('button', { name: 'Approve', exact: true }).last().click();
      await expect(page.getByText('T-003 approved.')).toBeVisible();
      await frame.getByRole('row', { name: /T-003/ }).first().click();
      await expect(page.getByText(/Approved by/).first()).toBeVisible();
    } },
  ],
  'shared-skills': [{ name: 'new', act: async (page, frame) => { await frame.getByRole('button', { name: /New skill/ }).first().click(); await expect(page.getByRole('dialog').last()).toBeVisible(); } }],
  'shared-capture': [{ name: 'proposal', act: async (_page, frame) => { await frame.getByRole('button', { name: /Propose a rule/ }).click(); } }],
  'agent-budgets': [{ name: 'new', act: async (page, frame) => { await frame.getByRole('button', { name: /Add a limit/ }).first().click(); await expect(page.getByRole('dialog').last()).toBeVisible(); } }],
  'agent-audit': [{ name: 'filtered', act: async (_page, frame) => { await frame.getByRole('searchbox').first().fill('e2e-writer'); } }],
  'code-files': [{ name: 'file', act: async (_page, frame) => { await frame.getByText('ledger.rs', { exact: true }).first().click(); } }],
  'code-architecture': [
    { name: 'insights', act: async (_page, frame) => { await frame.getByRole('button', { name: 'Insights', exact: true }).first().click(); } },
    { name: 'report', act: async (_page, frame) => { await frame.getByRole('button', { name: 'Report', exact: true }).first().click(); } },
  ],
  'system-operations': [
    { name: 'confirm', act: async (page, frame) => { await frame.getByRole('button', { name: 'Sync', exact: true }).first().click(); await expect(page.getByRole('dialog').last()).toBeVisible(); } },
    { name: 'done', act: async (page, frame) => { await frame.getByRole('button', { name: 'Sync', exact: true }).first().click(); await page.getByRole('dialog').last().getByRole('button', { name: /Sync/ }).last().click(); await page.waitForTimeout(2_000); } },
  ],
  tools: [{ name: 'form', act: async (_page, frame) => { await frame.getByText('ax_search', { exact: true }).first().click(); } }],
  'code-explore': [{ name: 'another', act: async (_page, frame) => { const box = frame.locator('input:not([type=checkbox]):not([type=radio]), textarea').first(); await box.fill('Where are invoice totals rounded?'); await box.press('Enter'); } }],
};
async function openPage(page: Page, def: (typeof PAGES)[number]) {
  await page.goto(`/#${def.path}`);
  const frame = page.locator('.page-frame:not([hidden])');
  await expect(frame).toBeVisible();
  await settled(page);
  const fill = FILLS[def.id];
  if (fill) {
    const box = frame.locator('input:not([type=checkbox]):not([type=radio]), textarea').first();
    await box.fill(fill.text);
    await box.press('Enter');
    await settled(page);
  }
  return frame;
}
for (const def of PAGES) {
  test(`tour ${def.id}`, async ({ page }) => {
    test.setTimeout(180_000);
    await connect(page);
    page.setDefaultTimeout(10_000);
    let frame = await openPage(page, def);
    const tabs = frame.getByRole('tab');
    for (let i = 1; i < Math.min(await tabs.count(), 5); i++) {
      const tab = tabs.nth(i);
      const name = slugOf(await tab.innerText());
      try { await tab.click({ timeout: 3_000 }); await shot(page, `ax-admin-page-${def.id}-tab-${name}`); } catch { /* left out */ }
    }
    const navs = frame.getByRole('navigation');
    if (await navs.count()) {
      const buttons = navs.first().getByRole('button');
      for (let i = 0; i < Math.min(await buttons.count(), 12); i++) {
        const button = buttons.nth(i);
        const name = slugOf(await button.innerText());
        try { await button.click({ timeout: 3_000 }); await shot(page, `ax-admin-page-${def.id}-section-${name}`); } catch { /* left out */ }
      }
    }
    frame = await openPage(page, def);
    const open = frame.getByRole('button', { name: /^Open\b/ }).first();
    if (await open.count()) {
      try { await open.click({ timeout: 3_000 }); await shot(page, `ax-admin-page-${def.id}-open`); } catch { /* left out */ }
    }
    for (const extra of EXTRA[def.id] ?? []) {
      frame = await openPage(page, def);
      try { await extra.act(page, frame); await shot(page, `ax-admin-page-${def.id}-${extra.name}`); } catch { /* left out */ }
    }
    for (const [size, viewport] of [['phone', { width: 390, height: 844 }], ['tablet', { width: 820, height: 1180 }]] as const) {
      if (size === 'tablet' && !TABLET.has(def.id)) continue;
      await page.setViewportSize(viewport);
      await openPage(page, def);
      await shot(page, `ax-admin-page-${def.id}-${size}`);
    }
  });
}


// Pictures for the AX Admin guide (guides/remote-admin.md): every Settings section, the
// connection form, the command palette, the mode menu. Run with -g guide-shot.
test('guide-shot settings sections', async ({ page }) => {
  test.setTimeout(300_000);
  await connect(page);
  page.setDefaultTimeout(10_000);
  await page.goto('/#/system/settings');
  await settled(page);
  const nav = page.getByRole('navigation', { name: 'Settings sections' });
  const buttons = nav.getByRole('button');
  for (let i = 0; i < (await buttons.count()); i++) {
    const button = buttons.nth(i);
    const label = (await button.innerText()).trim();
    const name = slugOf(label);
    try {
      await button.click({ timeout: 3_000 });
      await page.waitForTimeout(600);
      const heading = page.locator('.page-frame:not([hidden])').getByRole('heading', { name: label, exact: true }).first();
      if (await heading.count()) await heading.evaluate((el) => el.scrollIntoView({ block: 'start' }));
      await page.waitForTimeout(300);
      await shot(page, `ax-admin-page-system-settings-section-${name}`);
    } catch { /* left out */ }
  }
});
const GUIDE: { name: string; route: string; act: (page: Page) => Promise<void> }[] = [
  {
    name: 'ax-admin-detail-add-connection', route: '/#/overview',
    act: async (page) => {
      await page.getByRole('button', { name: 'Connections', exact: true }).click();
      await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
      await page.waitForTimeout(600);
    },
  },
  {
    name: 'ax-admin-detail-browser-sign-in-form', route: '/#/overview',
    act: async (page) => {
      await page.getByRole('button', { name: 'Connections', exact: true }).click();
      await page.getByRole('dialog', { name: 'Connections' }).getByRole('button', { name: 'Add connection' }).click();
      await page.getByText('Browser sign-in', { exact: true }).first().click();
      await page.waitForTimeout(600);
    },
  },
  {
    name: 'ax-admin-detail-palette', route: '/#/overview',
    act: async (page) => {
      await page.getByRole('button', { name: /Jump to/ }).click();
      await page.getByRole('dialog', { name: 'Command palette' }).getByLabel('Search commands').fill('rules');
      await page.waitForTimeout(400);
    },
  },
  {
    name: 'ax-admin-detail-mode-menu', route: '/#/overview',
    act: async (page) => {
      await page.getByRole('button', { name: /mode/i }).first().click();
      await page.waitForTimeout(400);
    },
  },
];
for (const item of GUIDE) {
  test(`guide-shot ${item.name}`, async ({ page }) => {
    test.setTimeout(120_000);
    await connect(page);
    page.setDefaultTimeout(10_000);
    await page.goto(item.route);
    await settled(page);
    await item.act(page);
    await shot(page, item.name);
  });
}
