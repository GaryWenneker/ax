/**
 * Terminal pictures for the docs pages, beyond the guide pictures in capture-cli-screenshots.mjs.
 * Every docs page shows at least two pictures per two paragraphs (a reference page one per
 * command), and each picture is real output of this build against the sample project.
 *
 * A step is { args } (an ax command), { file, write? } (a file shown as `cat`), { setup } or
 * { args, dir } (an ax command in another folder under the temp work folder).
 */
import { cpSync } from 'node:fs';
import { execFileSync } from 'node:child_process';

const help = (words, show = 40) => ({
  name: `cli-help-${words.join('-')}.png`, title: `ax ${words.join(' ')} --help`,
  steps: [{ args: [...words, '--help'], show }],
});
const run = (name, title, args, extra = {}) => ({ name, title, steps: [{ args, ...extra }] });

export function docShots({ path, work, project, repo }) {
  const sh = (name, title, shown, argv, extra = {}) => ({ name, title, steps: [{ sh: argv, shown, ...extra }] });
  // `echo '<json>' | ax track put <key>`, shown as typed.
  const trackStep = (key, snapshot) => {
    const json = JSON.stringify(snapshot);
    return { sh: ['sh', '-c', `printf '%s' '${json}' | ax track put ${key}`], shown: `echo '${json}' | ax track put ${key}` };
  };
  const track = (name, title, key, snapshot) => ({ name, title, steps: [trackStep(key, snapshot)] });
  const installer = path.join(repo, 'install-slim.sh');
  const rel = 'https://github.com/GaryWenneker/ax/releases/latest/download';
  return [
    // The terminal side of an AX Admin page, for the docs page of that page.
    help(['agent']), help(['schedule']), help(['run']), help(['workflow']), help(['budget']), help(['audit']),
    help(['event']), help(['vendor']), help(['worker']), help(['offline']), help(['policy', 'capture']), help(['spec']),
    help(['intel']), help(['artifact']), help(['sessions']),
    run('cli-logs-tool.png', 'ax_logs for one tool', ['tool', 'ax_logs', '--args', '{"tool":"ax_recall","limit":5}'], { show: 30 }),
    // Getting started: installation, for real, into folders under the temp home.
    sh('cli-installer-help.png', 'install-slim.sh --help', 'sh install-slim.sh --help', ['sh', installer, '--help']),
    sh('cli-installer-admin-help.png', 'install-admin.sh --help', 'sh install-admin.sh --help', ['sh', path.join(repo, 'install-admin.sh'), '--help']),
    sh('cli-installer-run.png', 'install-slim.sh: the newest release', 'sh install-slim.sh --bin-dir ~/bin', ['sh', installer, '--bin-dir', path.join(work, 'home', 'bin')]),
    sh('cli-installer-version.png', 'The installed ax', '~/bin/ax version', [path.join(work, 'home', 'bin', 'ax'), 'version']),
    sh('cli-installer-pinned.png', 'install-slim.sh --version', 'sh install-slim.sh --version v2026.11.0 --bin-dir ~/old', ['sh', installer, '--version', 'v2026.11.0', '--bin-dir', path.join(work, 'home', 'old')]),
    sh('cli-installer-verify.png', 'AX_VERIFY=require', 'AX_VERIFY=require sh install-slim.sh --bin-dir ~/checked', ['sh', '-c', `AX_VERIFY=require sh '${installer}' --bin-dir '${path.join(work, 'home', 'checked')}'`]),
    sh('cli-installer-uninstall.png', 'install-slim.sh --uninstall', 'sh install-slim.sh --bin-dir ~/bin --uninstall', ['sh', installer, '--bin-dir', path.join(work, 'home', 'bin'), '--uninstall']),
    {
      name: 'cli-download-by-hand.png', title: 'An archive downloaded and checked by hand',
      steps: [{
        sh: ['sh', '-c', `mkdir -p '${path.join(work, 'dl')}' && cd '${path.join(work, 'dl')}' && curl -fsSLO ${rel}/ax-slim-darwin-arm64.tar.gz && curl -fsSLO ${rel}/SHA256SUMS && grep ' ax-slim-darwin-arm64.tar.gz$' SHA256SUMS | shasum -a 256 -c - && tar -xzf ax-slim-darwin-arm64.tar.gz && ./ax-slim-darwin-arm64/ax version`],
        shown: "curl -fsSLO …/ax-slim-darwin-arm64.tar.gz; curl -fsSLO …/SHA256SUMS; grep … | shasum -a 256 -c -; tar -xzf …; ./ax-slim-darwin-arm64/ax version",
      }],
    },
    run('cli-install-target.png', 'ax install --target cursor', ['install', '--yes', '--target', 'cursor', '--no-statusline'], { show: 30 }),
    run('cli-install-all.png', 'ax install --yes --all', ['install', '--yes', '--all', '--no-statusline'], { show: 34 }),
    run('cli-install-yes.png', 'ax install --yes', ['install', '--yes', '--no-statusline'], { show: 30 }),
    run('cli-install-cli-only.png', 'ax install --mode cli-only', ['install', '--yes', '--all', '--mode', 'cli-only'], { show: 30 }),
    { name: 'cli-config-scaffold.png', title: 'The global config ax install creates', steps: [{ file: '../home/.ax/config.json', label: '~/.ax/config.json' }] },
    help(['uninstall']), help(['uninit']),
    // Getting started
    help(['install']), help(['query']), help(['callers']), help(['impact']), help(['node']), help(['explore']),
    help(['remember']), help(['recall']), help(['policy']), help(['offload']), help(['export', 'okf']), help(['ship']),
    run('cli-version.png', 'ax version', ['version']),
    run('cli-admin-connections.png', 'ax admin connections', ['admin', 'connections']),
    {
      name: 'cli-init.png', title: 'ax init in a new project',
      steps: [
        {
          setup: () => {
            cpSync(project, path.join(work, 'shop'), { recursive: true, filter: (src) => !src.includes(`${path.sep}.ax`) && !src.includes(`${path.sep}.git`) });
            execFileSync('git', ['init', '-q', '.'], { cwd: path.join(work, 'shop') });
          },
        },
        { args: ['init', '.', '--no-hooks'], dir: 'shop', show: 30 },
      ],
    },
    sh('cli-init-files.png', 'What ax init created', 'ls .ax .agents/rules .agents/skills', ['ls', '.ax', '.agents/rules', '.agents/skills'], { dir: 'shop' }),
    sh('cli-init-axjson.png', 'ax.json after ax init', 'cat ax.json', ['cat', 'ax.json'], { dir: 'shop' }),
    run('cli-query.png', 'ax query', ['query', 'Invoice']),
    run('cli-callers.png', 'ax callers', ['callers', 'record_payment']),
    run('cli-callees.png', 'ax callees', ['callees', 'record_payment']),
    run('cli-impact.png', 'ax impact', ['impact', 'Cents'], { show: 30 }),
    run('cli-node.png', 'ax node', ['node', 'record_payment'], { show: 34 }),
    run('cli-files-list.png', 'ax files', ['files'], { show: 24 }),
    run('cli-offload-status.png', 'ax offload status', ['offload', 'status']),
    run('cli-policy-index.png', 'ax policy index', ['policy', 'index']),
    {
      name: 'cli-config-global.png', title: 'The global config, ~/.ax/config.json',
      steps: [{ file: '../home/.ax/config.json', label: '~/.ax/config.json', write: `${JSON.stringify({ exclude: ['vendor/**'], extensions: { '.vue': 'typescript' } }, null, 2)}\n` }],
    },
    {
      name: 'cli-config-project.png', title: 'A project config, ax.json',
      steps: [{ file: 'ax.json', write: `${JSON.stringify({ exclude: ['generated/**', 'fixtures/**'], extensions: { '.ledger': 'rust' }, reviews: { commentLanguage: 'nl' } }, null, 2)}\n` }],
    },
    { name: 'cli-config-ship.png', title: 'The quality gate, .ax/ship.toml', steps: [{ file: '.ax/ship.toml' }] },
    // Work tracker (guides/work-tracker.md): one pull request and one work item, put, changed and read.
    help(['track']),
    track('cli-track-put.png', 'ax track put: the first snapshot', 'pr:web/120876',
      { status: 'active', isDraft: true, title: 'Footer fix', author: 'Ann', isOwn: true, reviewers: [{ name: 'Bo', vote: 0, required: true }], threads: { active: 2, resolved: 5, human: 1 } }),
    track('cli-track-put-change.png', 'ax track put: what changed becomes events', 'pr:web/120876',
      { status: 'active', isDraft: false, reviewers: [{ name: 'Bo', vote: 10, required: true }, { name: 'Cy', vote: 0 }], threads: { active: 1, resolved: 6, human: 1 } }),
    track('cli-track-put-same.png', 'ax track put: nothing changed, nothing stored', 'pr:web/120876',
      { status: 'active', isDraft: false }),
    run('cli-track-event.png', 'ax track event: an action of your own', ['track', 'event', 'pr:web/120876', 'review_request_sent', '--channel', 'teams', '--post-id', '1718']),
    run('cli-track-get.png', 'ax track get', ['track', 'get', 'pr:web/120876', '--max-age-min', '15'], { show: 34 }),
    run('cli-track-history.png', 'ax track history', ['track', 'history', 'pr:web/120876'], { show: 30 }),
    run('cli-track-history-types.png', 'ax track history --types', ['track', 'history', 'pr:web/120876', '--types', 'review_request_sent']),
    {
      name: 'cli-track-work-item.png', title: 'A work item moves from Committed to Done',
      steps: [
        trackStep('wi:XM/1145699', { state: 'Committed', title: 'Late fee in cents', workItemType: 'Product Backlog Item', assignee: 'Ann' }),
        trackStep('wi:XM/1145699', { state: 'Done' }),
        { args: ['track', 'history', 'wi:XM/1145699', '--types', 'state_changed'] },
      ],
    },
    run('cli-track-list.png', 'ax track list', ['track', 'list'], { show: 24 }),
    run('cli-track-list-waiting.png', 'ax track list --own --waiting-office-hours 4', ['track', 'list', '--own', '--waiting-office-hours', '4']),
    run('cli-track-schema.png', 'ax tool ax_track --schema', ['tool', 'ax_track', '--schema'], { show: 40 }),
    // Sessions (admin/memory-sessions.md): what a clean-up would change, without changing it.
    run('cli-sessions-repair-dry-run.png', 'ax sessions repair --dry-run', ['sessions', 'repair', '--dry-run', '--close-stale', '--drop-dangling'], { show: 24 }),
    // Agents (guides/remote-admin.md): agents found in Copilot's folders, imported into ax on a dry run.
    {
      name: 'cli-policy-import-host.png', title: 'ax policy import --from-host copilot --dry-run',
      steps: [
        { file: '.github/agents/release-notes.agent.md', write: '---\nname: release-notes\ndescription: Writes the release notes from the merged pull requests\n---\nList every merged pull request since the last tag and group them by area.\n', quiet: true },
        { args: ['policy', 'import', '--from-host', 'copilot', '--dry-run'], show: 24 },
      ],
    },
  ];
}
