/**
 * Terminal pictures of ax commands for the documentation (site/public/screenshots/cli-*.png).
 *
 *   AX_BIN=target-dev/headless/debug/ax node site/scripts/capture-cli-screenshots.mjs
 *   AX_SHOTS=cli-status.png,cli-explore.png AX_BIN=… node site/scripts/capture-cli-screenshots.mjs
 *
 * Every command really runs, against a copy of scripts/sample-project in a temp folder with
 * its own HOME, so a picture shows the output of this build and nothing of a real project.
 * The output is drawn as text in a terminal window, in the site's colors (near-black ground,
 * Cursor frost accent), and photographed with puppeteer.
 */
import { execFileSync, spawnSync } from 'node:child_process';
import { cpSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const outDir = path.resolve(here, '../public/screenshots');
const axBin = process.env.AX_BIN ? path.resolve(process.env.AX_BIN) : '';
if (!axBin) throw new Error('AX_BIN is not set: the path of the ax binary to photograph');
const only = (process.env.AX_SHOTS || '').split(',').map((name) => name.trim()).filter(Boolean);

const work = mkdtempSync(path.join(os.tmpdir(), 'ax-cli-shots-'));
const home = path.join(work, 'home');
const project = path.join(work, 'billing');
/** A copy of AX_MODEL_FOLDER next to the project, so the picture shows a short relative path. */
function modelFolder() {
  const copy = path.join(work, 'e5-small');
  cpSync(path.resolve(process.env.AX_MODEL_FOLDER), copy, { recursive: true });
  return '../e5-small';
}
mkdirSync(home);
cpSync(path.join(here, 'sample-project'), project, { recursive: true });
const env = {
  PATH: `${path.dirname(axBin)}:${process.env.PATH}`, HOME: home, AX_TELEMETRY: '0', DO_NOT_TRACK: '1',
  AX_USAGE_DB: path.join(home, 'usage.db'), NO_COLOR: '1', TERM: 'dumb',
  // `ax admin` reads ax-admin's saved connections; never those of this machine.
  AX_ADMIN_HOME: path.join(home, '.ax-admin'), AX_ADMIN_SECRET_STORE: 'memory',
  GIT_AUTHOR_NAME: 'Ax docs', GIT_AUTHOR_EMAIL: 'docs@example.invalid',
  GIT_COMMITTER_NAME: 'Ax docs', GIT_COMMITTER_EMAIL: 'docs@example.invalid',
};

/** Runs ax in the sample project and returns what it printed, with the temp paths shortened. */
function ax(args, { check = true, input = '', cwd = project } = {}) {
  const result = spawnSync(axBin, args, { cwd, env, encoding: 'utf8', input, timeout: 180_000 });
  if (check && result.status !== 0) throw new Error(`ax ${args.join(' ')} failed (${result.status}): ${result.stderr}`);
  return `${result.stdout}${result.stderr}`
    .replace(/\x1b\[[0-9;]*m/g, '')
    .replaceAll(realpathSync(project), '~/billing').replaceAll(project, '~/billing')
    .replaceAll(home, '~').replaceAll(realpathSync(work), '~').replaceAll(work, '~')
    .trimEnd();
}

execFileSync('git', ['init', '-q', '.'], { cwd: project, env });
ax(['init', '.', '--profile', 'full']);
writeFileSync(path.join(work, 'reviewer.yaml'), 'id: reviewer\nname: reviewer\ndescription: Reviews a change against the approved spec\nvendor: claude\n');
writeFileSync(path.join(work, 'nightly.json'), JSON.stringify({
  id: 'nightly-review', agent: 'reviewer', trigger: { kind: 'cron', expression: '30 2 * * *' },
  timezone: 'Europe/Amsterdam', overlap: 'skip', missed: 'skip', prompt: 'Review what changed today',
}));

/**
 * One picture: the commands typed, in order. `show` limits the output lines drawn for a command;
 * what is cut is said in the picture. `quiet` runs a command without drawing it.
 */
const SHOTS = [
  { name: 'cli-version-doctor.png', title: 'ax version, ax doctor', steps: [{ args: ['version'] }, { args: ['doctor'] }] },
  {
    name: 'cli-call-log.png', title: 'CLI calls in the call log',
    steps: [
      { args: ['recall', 'ledger', '--limit', '3'], quiet: true },
      { args: ['history', 'today'], quiet: true, check: false },
      { args: ['tool', 'ax_logs', '--args', '{"limit":4}'] },
    ],
  },
  {
    name: 'cli-doctor.png', title: 'ax doctor --fix',
    steps: [
      { args: ['session', 'start', '--session', 'copilot-hooktest', '--agent', 'copilot'], quiet: true },
      { args: ['session', 'end', '--session', 'copilot-hooktest'], quiet: true },
      { args: ['doctor', '--fix'] },
    ],
  },
  { name: 'cli-status.png', title: 'ax status', steps: [{ args: ['status'] }] },
  { name: 'cli-model-list.png', title: 'ax model list, ax model check', steps: [{ args: ['model', 'list'] }, { args: ['model', 'check'] }] },
  {
    // Needs the model files on disk: AX_MODEL_FOLDER names the folder (as `ax model pull --from` takes it).
    name: 'cli-semantic-recall.png', title: 'A Dutch question finds an English memory by meaning', needsModel: true,
    steps: [
      { args: ['remember', 'SQLite lock contention in usage.db: writers waited on the write lock (SQLITE_BUSY); fixed with a busy timeout', '--kind', 'bug_fix'], quiet: true },
      { args: ['recall', 'wanneer onderzochten we database vergrendeling'] },
      { args: ['model', 'pull', 'multilingual-e5-small', '--from', '@models', '--use'] },
      { args: ['recall', 'wanneer onderzochten we database vergrendeling'] },
      { args: ['model', 'status'] },
    ],
  },
  {
    name: 'cli-semantic-exact-first.png', title: 'Exact hits first, neighbours by meaning otherwise', needsModel: true,
    steps: [
      { args: ['remember', 'Note 1337: the russet heron rampart setting was reviewed', '--kind', 'note'], quiet: true },
      { args: ['remember', 'We settled on Postgres for the audit trail', '--kind', 'decision'], quiet: true },
      { args: ['remember', 'Deploys go out on Thursday afternoon', '--kind', 'note'], quiet: true },
      { args: ['model', 'pull', 'multilingual-e5-small', '--from', '@models', '--use'], quiet: true },
      { args: ['recall', 'russet heron rampart', '--limit', '5'] },
      { args: ['recall', 'where do we store the compliance log', '--limit', '1'] },
    ],
  },
  {
    name: 'cli-project-in-use.png', title: 'A folder with its own empty .ax: ax names the project it uses',
    steps: [
      { setup: () => mkdirSync(path.join(project, 'scratch', '.ax'), { recursive: true }) },
      { args: ['recall', 'late fee', '--limit', '1'], dir: path.join(path.basename(project), 'scratch'), check: false },
    ],
  },
  {
    name: 'cli-admin.png', title: 'ax admin',
    steps: [{ args: ['admin', 'version'] }, { args: ['admin', 'connections'] }, { args: ['admin', '--help'] }],
  },
  { name: 'cli-files.png', title: 'ax files', steps: [{ args: ['files'] }] },
  { name: 'cli-explore.png', title: 'ax explore', steps: [{ args: ['explore', 'how is a payment recorded in the ledger'], show: 34 }] },
  { name: 'cli-insights.png', title: 'ax insights', steps: [{ args: ['insights'], show: 30 }] },
  {
    name: 'cli-memory.png', title: 'ax remember, ax recall',
    steps: [
      { args: ['remember', 'Invoices are charged in cents, never in floating point euros', '--trigger', 'money-in-cents'] },
      { args: ['recall', '--cue', 'money-in-cents'] },
    ],
  },
  {
    name: 'cli-memory-count.png', title: 'ax tool recall: count, and an unknown session',
    steps: [
      { args: ['tool', 'recall', '--args', '{"countText":"charged in cents"}'] },
      { args: ['recall', 'cents', '--session', 'axs_0000000000000000'], check: false },
    ],
  },
  {
    name: 'cli-notes.png', title: 'ax notes: project memory in .agents/memory',
    steps: [
      { args: ['notes', 'set', 'release-flow', '--description', 'How this project is released', '--body', 'Run the Release workflow by hand after CI is green.'], quiet: true },
      { args: ['notes', 'append', 'release-flow', 'Publish the site after each release'], quiet: true },
      { args: ['notes'] },
      { args: ['notes', 'preflight', 'how do we release?'] },
    ],
  },
  {
    name: 'cli-delivery.png', title: 'ax delivery manifest, ax delivery replay',
    steps: [
      { delivery: true },
      { args: ['delivery', 'manifest', '--session', '@session', '--turn', '@turn'], show: 16 },
      { args: ['delivery', 'replay', '--session', '@session', '--turn', '@turn', '--destination', path.join(work, 'rebuilt')] },
    ],
  },
  {
    name: 'cli-session-resume.png', title: 'ax session resume --turn',
    steps: [
      { delivery: true },
      { args: ['session', 'end', '--session', '@session'], quiet: true },
      { args: ['session', 'resume', '--session', '@session', '--turn', '@turn'] },
      { args: ['session', 'resume', '--session', '@session', '--turn', 'trn_0000000000000000'], check: false },
    ],
  },
  {
    name: 'cli-chat-turn.png', title: 'A turn without file changes, recorded by the hooks',
    steps: [
      { args: ['turn-hook', 'start'], quiet: true, input: JSON.stringify({ session_id: 'chat-late-fees', cwd: project, hook_event_name: 'UserPromptSubmit', prompt: 'Why are late fees charged in cents?' }) },
      { args: ['turn-hook', 'end'], quiet: true, input: JSON.stringify({ session_id: 'chat-late-fees', cwd: project, hook_event_name: 'Stop', last_assistant_message: 'Cents avoid rounding errors when a fee is split over invoices.' }) },
      { args: ['sessions', 'get', 'chat-late-fees'], show: 14 },
      { args: ['durable', 'read', '--session', 'chat-late-fees'] },
    ],
  },
  {
    name: 'cli-history-conversations.png', title: 'An answer found across sessions',
    steps: [
      { args: ['turn-hook', 'start'], quiet: true, input: JSON.stringify({ session_id: 'chat-rounding', cwd: project, hook_event_name: 'UserPromptSubmit', prompt: 'How are late fees rounded?' }) },
      { args: ['turn-hook', 'end'], quiet: true, input: JSON.stringify({ session_id: 'chat-rounding', cwd: project, hook_event_name: 'Stop', last_assistant_message: 'Late fees are kept in cents and rounded half up per invoice.' }) },
      { args: ['history', '--conversations', 'late fees cents'] },
      { args: ['history', '--conversations', 'fees', '--kind', 'user'] },
    ],
  },
  {
    name: 'cli-history-period.png', title: 'What was done today, from every chat and folder',
    steps: [
      {
        setup: () => {
          // A chat in a folder without .ax or git, and a commit in the project.
          mkdirSync(path.join(work, 'notes'), { recursive: true });
          writeFileSync(path.join(project, 'ROUNDING.md'), 'Late fees are rounded half up per invoice.\n');
          execFileSync('git', ['add', '-A'], { cwd: project, env });
          execFileSync('git', ['commit', '-q', '-m', 'Round late fees half up per invoice'], { cwd: project, env });
        },
      },
      { args: ['turn-hook', 'start'], quiet: true, input: JSON.stringify({ session_id: 'chat-invoice-mail', cwd: path.join(work, 'notes'), hook_event_name: 'UserPromptSubmit', prompt: 'Draft the mail that tells customers about the new late fee' }) },
      { args: ['turn-hook', 'end'], quiet: true, input: JSON.stringify({ session_id: 'chat-invoice-mail', cwd: path.join(work, 'notes'), hook_event_name: 'Stop', last_assistant_message: 'Drafted the mail in notes/late-fee-mail.md.' }) },
      { args: ['history', 'today', '--all'], show: 24 },
    ],
  },
  {
    name: 'cli-history-pages.png', title: 'A long period comes in pages',
    steps: [
      { args: ['history', 'today', '--limit', '1'], show: 16 },
    ],
  },
  {
    name: 'cli-history-days-ago.png', title: 'A day, counted back from today',
    steps: [
      { args: ['history', '3 dagen geleden'], show: 6 },
      { args: ['history', '3 days ago'], show: 6 },
    ],
  },
  {
    name: 'cli-sessions-get-pages.png', title: 'The turns of a session, a page at a time',
    steps: [
      ...['Add a late fee', 'Round the fee to cents', 'Mail the invoice', 'Test the reminder', 'Write the changelog'].flatMap((ask) => [
        { args: ['turn-hook', 'start'], quiet: true, input: JSON.stringify({ session_id: 'chat-invoices', cwd: project, hook_event_name: 'UserPromptSubmit', prompt: ask }) },
        { args: ['turn-hook', 'end'], quiet: true, input: JSON.stringify({ session_id: 'chat-invoices', cwd: project, hook_event_name: 'Stop', last_assistant_message: `${ask}: done.` }) },
      ]),
      { args: ['sessions', 'get', 'chat-invoices', '--limit', '3'], show: 14 },
    ],
  },
  {
    name: 'cli-no-record.png', title: 'A run that records nothing',
    steps: [
      { sh: ['env', 'AX_NO_RECORD=1', axBin, 'recall', 'late fees', '--limit', '2'], shown: 'AX_NO_RECORD=1 ax recall "late fees" --limit 2' },
      { args: ['tool', 'ax_logs', '--args', '{"limit":4}'] },
    ],
  },
  {
    name: 'cli-recall-long-request.png', title: 'A word from the middle of a long request finds its turn',
    steps: [
      { args: ['turn-hook', 'start'], quiet: true, input: JSON.stringify({ session_id: 'chat-ledger', cwd: project, hook_event_name: 'UserPromptSubmit', prompt: 'Review the invoice ledger. ' + 'Check every line item and its tax code. '.repeat(120) + 'Keep the escrow holdback at 30 days. ' + 'Then summarise. '.repeat(40) }) },
      { args: ['turn-hook', 'end'], quiet: true, input: JSON.stringify({ session_id: 'chat-ledger', cwd: project, hook_event_name: 'Stop', last_assistant_message: 'Reviewed the ledger; the escrow holdback stays at 30 days.' }) },
      { args: ['recall', 'escrow holdback', '--limit', '1'] },
    ],
  },
  { name: 'cli-agent-run.png', title: 'ax agent run --help', steps: [{ args: ['agent', 'run', '--help'] }] },
  { name: 'cli-policy-rules.png', title: 'ax policy rules', steps: [{ args: ['policy', 'rules'], show: 18 }] },
  { name: 'cli-policy-skills.png', title: 'ax policy skills', steps: [{ args: ['policy', 'skills'], show: 18 }] },
  { name: 'cli-policy-managers.png', title: 'ax policy managers', steps: [{ args: ['policy', 'managers', 'list'] }, { args: ['policy', 'managers', 'grant', 'nobody'], check: false }] },
  // The whole list: its last line says how many tools tools/list leaves out and how to see them.
  { name: 'cli-tool-list.png', title: 'ax tool --list', steps: [{ args: ['tool', '--list'] }] },
  // ax_tool as an agent calls it: the tools that are not listed, then the arguments of one of them.
  {
    name: 'cli-tool-by-name.png', title: 'ax_tool: a tool that is not in tools/list, by name',
    steps: [
      { args: ['tool', 'ax_tool'], show: 12 },
      { args: ['tool', 'ax_tool', '--args', '{"name":"ax_cost","schema":true}'], show: 12 },
    ],
  },
  {
    name: 'cli-agents.png', title: 'ax agent, ax schedule',
    steps: [
      { args: ['settings', 'set', 'orchestration.enabled=true', 'orchestration.defaultRuntime=claude'], quiet: true },
      { args: ['agent', 'create', path.join(work, 'reviewer.yaml')], quiet: true },
      { args: ['agent', 'enable', 'reviewer'], quiet: true },
      { args: ['schedule', 'create', path.join(work, 'nightly.json'), '--create'], quiet: true },
      { args: ['agent', 'list'] },
      { args: ['schedule', 'list'] },
    ],
  },
];

// The help of a command, one picture each: cli-help-<command words>.png, for the guides and the
// CLI reference (one picture per command; Gary, 2026-12-13).
const HELP = [
  ['admin'], ['admin', 'connections'], ['admin', 'public'], ['mcp', 'remote'], ['mcp', 'remote', 'serve'], ['mcp', 'remote', 'init'],
  ['mcp', 'remote', 'key'], ['mcp', 'remote', 'login'], ['mcp', 'remote', 'proxy'], ['init'], ['upgrade'],
  ['statusline'], ['sync'], ['index'], ['doctor'], ['intel', 'resume'], ['intel', 'features'],
  ['intel', 'feature'], ['intel', 'estimate'], ['intel', 'rebuild-prepare'], ['intel', 'rebuild-score'],
  ['intel', 'subject'], ['intel', 'asked'],
];
for (const words of HELP) {
  SHOTS.push({ name: `cli-help-${words.join('-')}.png`, title: `ax ${words.join(' ')} --help`, steps: [{ args: [...words, '--help'], show: 40 }] });
}
// Real output for the AX Admin guide.
SHOTS.push(
  { name: 'cli-admin-version.png', title: 'ax admin version', steps: [{ args: ['admin', 'version'] }] },
  // The key goes to a file in the temp project, so the picture shows the address and never a key.
  {
    name: 'cli-admin-public-status.png', title: 'ax admin public enable, ax admin public status',
    steps: [
      { args: ['admin', 'public', 'enable', '--origin', 'https://admin.example.com', '--key-file', 'public-key.txt'], redact: true },
      { args: ['admin', 'public', 'status'] },
    ],
  },
  { name: 'cli-remote-status.png', title: 'ax mcp remote status', steps: [{ args: ['mcp', 'remote', 'status'] }] },
  // Without --config and --port: init writes .ax/remote-mcp.json, serve finds it (or says where it looked).
  { name: 'cli-remote-init-defaults.png', title: 'ax mcp remote init, without flags', steps: [{ args: ['mcp', 'remote', 'init'], redact: true }] },
  {
    name: 'cli-remote-serve-no-config.png', title: 'ax mcp remote serve, in a folder without a configuration',
    steps: [{ setup: () => mkdirSync(path.join(work, 'elsewhere'), { recursive: true }) }, { args: ['mcp', 'remote', 'serve'], dir: 'elsewhere', check: false }],
  },
  { name: 'cli-doctor-capabilities.png', title: 'ax doctor --capabilities', steps: [{ args: ['doctor', '--capabilities'], show: 40 }] },
  { name: 'cli-sync.png', title: 'ax sync', steps: [{ args: ['sync'] }] },
  {
    name: 'cli-logs-quality.png', title: 'Preflight quality from ax_logs',
    steps: [
      { args: ['preflight', '--prompt', 'how is a payment recorded in the ledger'], quiet: true, check: false },
      { args: ['tool', 'ax_logs', '--args', '{"quality":{"trend":"week","byAgent":true}}'], show: 30 },
    ],
  },
  { name: 'cli-logs-emoji.png', title: 'Emoji rule violations from ax_logs', steps: [{ args: ['tool', 'ax_logs', '--args', '{"quality":{"violations":"emoji"}}'], show: 24 }] },
);

// The pictures of the docs pages beyond the guides above (see cli-doc-shots.mjs).
const { docShots } = await import('./cli-doc-shots.mjs');
SHOTS.push(...docShots({ path, work, project, repo: path.resolve(here, '../..') }));

const delivery = { session: '', turn: '' };
const escapeHtml = (text) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
const quote = (arg) => (/^[A-Za-z0-9_.,:=/@-]+$/.test(arg) ? arg : `"${arg.replace(/"/g, '\\"')}"`);

function terminalHtml(title, blocks) {
  const body = blocks.map(({ command, output, cwd }) =>
    `<div class="line"><span class="prompt">${escapeHtml(cwd || '~/billing')} $</span> <span class="cmd">${escapeHtml(command)}</span></div>` +
    (output ? `<pre>${escapeHtml(output)}</pre>` : '')).join('');
  return `<!doctype html><html><head><meta charset="utf-8"><style>
    html { background: #0a0a0a; }
    body { margin: 0; padding: 28px; width: 1144px; background: #0a0a0a; }
    .window { border: 1px solid #242a2e; border-radius: 12px; background: #0f1112; overflow: hidden; box-shadow: 0 12px 40px rgba(0,0,0,.5); }
    .bar { display: flex; align-items: center; gap: 8px; padding: 12px 16px; background: #14181a; border-bottom: 1px solid #242a2e; }
    .dot { width: 11px; height: 11px; border-radius: 50%; background: #333b40; }
    .title { margin-left: 10px; color: #8c979c; font: 13px ui-monospace, 'DejaVu Sans Mono', Menlo, Consolas, monospace; }
    .screen { padding: 18px 20px 22px; font: 14px/1.5 ui-monospace, 'DejaVu Sans Mono', Menlo, Consolas, monospace; color: #d8dee2; }
    .line { margin-top: 10px; } .line:first-child { margin-top: 0; }
    .prompt { color: #6c787e; } .cmd { color: #88c0d0; }
    pre { margin: 6px 0 0; font: inherit; white-space: pre-wrap; word-break: break-word; }
  </style></head><body><div class="window"><div class="bar"><span class="dot"></span><span class="dot"></span><span class="dot"></span><span class="title">${escapeHtml(title)}</span></div><div class="screen">${body}</div></div></body></html>`;
}

const require = createRequire(import.meta.url);
const puppeteer = require('puppeteer');
const browser = await puppeteer.launch({
  headless: true,
  executablePath: process.env.AX_CHROME_PATH || undefined,
  args: ['--no-sandbox', '--disable-setuid-sandbox'],
});
mkdirSync(outDir, { recursive: true });
try {
  for (const shot of SHOTS) {
    if (shot.needsModel && !process.env.AX_MODEL_FOLDER) {
      console.log(`${shot.name}: skipped, AX_MODEL_FOLDER is not set`);
      continue;
    }
    const blocks = [];
    for (const step of shot.steps) {
      if (step.delivery) {
        if (delivery.session) continue;
        // One real turn with a commit, so the manifest and the rebuild show a delivery of this build.
        execFileSync('git', ['add', '-A'], { cwd: project, env });
        execFileSync('git', ['commit', '-q', '-m', 'Sample project'], { cwd: project, env });
        delivery.session = JSON.parse(ax(['session', 'start', '--title', 'Late fee', '--json'])).session;
        const begin = spawnSync(axBin, ['turn', 'begin', '--session', delivery.session, '--prompt-stdin', '--json'],
          { cwd: project, env, encoding: 'utf8', input: 'Add a note that late fees are charged in cents.' });
        delivery.turn = JSON.parse(begin.stdout).turnId;
        writeFileSync(path.join(project, 'LATE-FEES.md'), 'Late fees are charged in cents.\n');
        execFileSync('git', ['add', '-A'], { cwd: project, env });
        execFileSync('git', ['commit', '-q', '-m', 'Note on late fees'], { cwd: project, env });
        spawnSync(axBin, ['turn', 'finish', '--session', delivery.session, '--turn', delivery.turn, '--outcome-stdin', '--json'],
          { cwd: project, env, encoding: 'utf8', input: 'Added LATE-FEES.md.' });
        continue;
      }
      if (step.setup) {
        step.setup();
        continue;
      }
      if (step.sh) {
        // Another program (an installer's --help, ls): shown as typed, run in the sample project.
        const result = spawnSync(step.sh[0], step.sh.slice(1), { cwd: step.dir ? path.join(work, step.dir) : project, env, encoding: 'utf8', timeout: 60_000 });
        const out = `${result.stdout}${result.stderr}`.replaceAll(realpathSync(home), '~').replaceAll(home, '~').replaceAll(realpathSync(work), '~').replaceAll(work, '~').replaceAll(os.homedir(), '~').trimEnd();
        if (step.quiet) continue;
        // `cwd` names the folder in the prompt when the command does not run in the sample project.
        blocks.push({ command: step.shown, output: out, cwd: step.cwd });
        continue;
      }
      if (step.file) {
        // A configuration file, shown as `cat <file>`.
        const file = path.join(project, step.file);
        if (step.write !== undefined) { mkdirSync(path.dirname(file), { recursive: true }); writeFileSync(file, step.write); }
        if (step.quiet) continue;
        blocks.push({ command: `cat ${step.label || step.file}`, output: readFileSync(file, 'utf8').replaceAll(realpathSync(work), '~').replaceAll(work, '~').trimEnd() });
        continue;
      }
      step.args = step.args.map((arg) => (arg === '@session' ? delivery.session : arg === '@turn' ? delivery.turn
        : arg === '@models' ? modelFolder() : arg));
      let output = ax(step.args, { check: step.check !== false, input: step.input || '', cwd: step.dir ? path.join(work, step.dir) : project });
      // A key printed once (ax mcp remote init): never photograph a token, also not a throwaway one.
      if (step.redact) output = output.replace(/\b[0-9a-f]{64}\b/g, '•'.repeat(16) + ' (shown once)');
      if (step.quiet) continue;
      const lines = output.split('\n').map((line) => (line.length > 132 ? `${line.slice(0, 131)}…` : line));
      if (step.show && lines.length > step.show) {
        output = `${lines.slice(0, step.show).join('\n')}\n… (${lines.length - step.show} more lines)`;
      } else output = lines.join('\n');
      const shown = step.args.map((arg) => arg.replace(`${work}/`, '')).map(quote).join(' ');
      blocks.push({ command: `ax ${shown}`, output, cwd: step.dir ? `~/${step.dir}` : undefined });
    }
    if (only.length && !only.includes(shot.name)) continue;
    const page = await browser.newPage();
    await page.setViewport({ width: 1200, height: 800, deviceScaleFactor: 1 });
    await page.setContent(terminalHtml(shot.title, blocks));
    const body = await page.$('body');
    await body.screenshot({ path: path.join(outDir, shot.name) });
    await page.close();
    console.log(`${shot.name}: ${blocks.map((block) => block.command).join('; ')}`);
  }
} finally {
  await browser.close();
  rmSync(work, { recursive: true, force: true });
}
