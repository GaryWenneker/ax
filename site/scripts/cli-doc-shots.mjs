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

export function docShots({ path, work, project }) {
  return [
    // The terminal side of an AX Admin page, for the docs page of that page.
    help(['agent']), help(['schedule']), help(['run']), help(['workflow']), help(['budget']), help(['audit']),
    help(['event']), help(['vendor']), help(['worker']), help(['offline']), help(['policy', 'capture']), help(['spec']),
    help(['intel']), help(['artifact']), help(['sessions']),
    run('cli-logs-tool.png', 'ax_logs for one tool', ['tool', 'ax_logs', '--args', '{"tool":"ax_recall","limit":5}'], { show: 30 }),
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
  ];
}
