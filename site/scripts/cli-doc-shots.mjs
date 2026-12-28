/**
 * Terminal pictures for the docs pages, beyond the guide pictures in capture-cli-screenshots.mjs.
 * Every docs page shows at least two pictures per two paragraphs (a reference page one per
 * command), and each picture is real output of this build against the sample project.
 *
 * A step is { args } (an ax command), { file, write? } (a file shown as `cat`), { setup } or
 * { args, dir } (an ax command in another folder under the temp work folder).
 */
import { cpSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { createHash } from 'node:crypto';
import { execFileSync } from 'node:child_process';
import os from 'node:os';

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
  const GUIDE_HAVE = new Set();
  const newHome = path.join(work, 'new-home');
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
    {
      // A home of its own: this Codex config is not UTF-8, so ax reports it and leaves it as it is.
      name: 'cli-install-codex-unreadable.png', title: 'A config.toml that is not UTF-8 is left as it is',
      steps: [
        { setup: () => { mkdirSync(path.join(work, 'codex-home', '.codex'), { recursive: true }); writeFileSync(path.join(work, 'codex-home', '.codex', 'config.toml'), Buffer.from('# caf\xe9\nmodel = "gpt-5"\n', 'latin1')); } },
        { sh: ['sh', '-c', `HOME='${path.join(work, 'codex-home')}' ax install --yes --target codex 2>&1 | sed 's|/codex-home/|/|'`], shown: 'ax install --yes --target codex' },
        { file: '../codex-home/.codex/config.toml', label: '~/.codex/config.toml' },
      ],
    },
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
    // Agent bridge (guides/bridge.md): a v1 folder imported, a task answered, state read, exported.
    help(['bridge']),
    {
      name: 'cli-bridge-import.png', title: 'ax bridge import: a v1 bridge folder',
      steps: [
        { setup: () => writeV1Bridge(path, path.join(work, 'v1-bridge')) },
        { args: ['bridge', 'import', '../v1-bridge'] },
      ],
    },
    run('cli-bridge-inbox.png', 'ax bridge inbox', ['bridge', 'inbox', '--agent', 'claude']),
    sh('cli-bridge-preflight.png', 'The inbox block in every preflight', 'AX_AGENT=claude ax preflight --prompt "charge late fees in cents" | sed -n \'/<ax_inbox/,/<\\/ax_inbox>/p\'',
      ['sh', '-c', "AX_AGENT=claude ax preflight --prompt 'charge late fees in cents' | sed -n '/<ax_inbox/,/<\\/ax_inbox>/p'"]),
    run('cli-bridge-read.png', 'ax bridge read: the next unread message, P1 first', ['bridge', 'read', '--agent', 'claude'], { show: 30 }),
    {
      name: 'cli-bridge-send.png', title: 'ax bridge send: accept, then a result with evidence',
      steps: [
        { args: ['bridge', 'send', '--agent', 'claude', '--to', 'copilot', '--type', 'task.accept', '--payload', '{"task_id":"T-001","plan":"Keep late fees in Cents; round once"}'] },
        { args: ['bridge', 'send', '--agent', 'claude', '--to', 'copilot', '--type', 'task.result', '--attach', 'src/ledger.rs', '--payload', '{"task_id":"T-001","status":"done","summary":"Late fees are charged in cents","evidence":[{"kind":"test","ref":"cargo test late_fee","result":"3 passed"}]}'] },
      ],
    },
    run('cli-bridge-thread.png', 'ax bridge thread T-001', ['bridge', 'thread', 'T-001']),
    run('cli-bridge-tasks.png', 'ax bridge tasks', ['bridge', 'tasks']),
    {
      name: 'cli-bridge-findings.png', title: 'ax bridge findings: state from finding.status',
      steps: [
        { args: ['bridge', 'send', '--agent', 'claude', '--to', 'copilot', '--type', 'finding.status', '--payload', '{"finding_id":"F-001","state":"fixed","pull_request":"#42"}'] },
        { args: ['bridge', 'findings'] },
      ],
    },
    run('cli-bridge-refused.png', 'Approvals are refused to agents', ['bridge', 'send', '--agent', 'user', '--to', 'claude', '--type', 'approval.grant', '--payload', '{"message_id":"copilot-20261214T092000Z-t001"}'], { check: false }),
    {
      name: 'cli-bridge-export.png', title: 'ax bridge export: the v1 folder format',
      steps: [
        { args: ['bridge', 'export', '../bridge.zip'] },
        { args: ['bridge', 'export', '../t001', '--thread', 'T-001'] },
        { sh: ['ls', '-R', path.join(work, 't001', 'mailbox')], shown: 'ls -R ../t001/mailbox' },
      ],
    },
    run('cli-bridge-schema.png', 'ax tool ax_bridge --schema', ['tool', 'ax_bridge', '--schema'], { show: 40 }),
    // ax.bridge v2 (guides/bridge.md): a session's durable task, push and pull, offline events.
    {
      name: 'cli-bridge-session.png', title: 'ax bridge send --session: the accepted task becomes a durable task',
      steps: [
        { args: ['bridge', 'send', '--agent', 'copilot', '--session', 'axs_copilot_docs', '--to', 'claude', '--type', 'task.request', '--payload', '{"task_id":"T-020","title":"Charge interest in cents","goal":"No float money","acceptance_criteria":["cargo test interest"],"autonomy":"propose"}'], quiet: true },
        { args: ['bridge', 'send', '--agent', 'claude', '--session', 'axs_claude_docs', '--to', 'copilot', '--type', 'task.accept', '--payload', '{"task_id":"T-020"}'] },
        { args: ['bridge', 'send', '--agent', 'claude', '--session', 'axs_claude_docs', '--to', 'copilot', '--type', 'task.result', '--payload', '{"task_id":"T-020","status":"done","summary":"Interest is charged in cents","evidence":[{"kind":"test","ref":"cargo test interest","result":"4 passed"}]}'] },
      ],
    },
    {
      name: 'cli-bridge-push.png', title: 'ax bridge push: new messages and receipts to the ax remote server',
      steps: [
        { setup: () => bridgeServer(path, work, project) },
        { sh: ['sh', '-c', `sh ${path.join(work, 'bridge-server', 'start.sh')}`], shown: '', quiet: true },
        { sh: ['sh', '-c', 'AX_KEY=$(cat ../bridge-server/key) ax bridge push --remote http://127.0.0.1:47311/projects/billing/mcp --key-env AX_KEY'], shown: 'ax bridge push --remote http://127.0.0.1:47311/projects/billing/mcp --key-env AX_KEY' },
        { sh: ['sh', '-c', 'AX_KEY=$(cat ../bridge-server/key) ax bridge push --remote http://127.0.0.1:47311/projects/billing/mcp --key-env AX_KEY'], shown: 'ax bridge push --remote http://127.0.0.1:47311/projects/billing/mcp --key-env AX_KEY' },
      ],
    },
    {
      name: 'cli-bridge-pull.png', title: 'ax bridge pull on the other machine: stored as remote, approvals never counted',
      steps: [
        { sh: ['sh', '-c', 'AX_USAGE_DB="$PWD/../laptop.db" AX_KEY=$(cat ../bridge-server/key) ax bridge pull --remote http://127.0.0.1:47311/projects/billing/mcp --key-env AX_KEY'], shown: 'ax bridge pull --remote http://127.0.0.1:47311/projects/billing/mcp --key-env AX_KEY' },
        { sh: ['sh', '-c', 'AX_USAGE_DB="$PWD/../laptop.db" ax bridge tasks'], shown: 'ax bridge tasks' },
        { sh: ['sh', '-c', 'kill $(cat ../bridge-server/pid) 2>/dev/null; true'], shown: '', quiet: true },
      ],
    },
    run('cli-bridge-no-remote.png', 'ax bridge push without an ax remote server', ['bridge', 'push'], { check: false }),
    {
      name: 'cli-bridge-offline.png', title: 'A bridge.message offline event, imported once',
      steps: [
        { args: ['offline', 'status'], quiet: true },
        { setup: () => offlineBridgeEvent(path, project) },
        { sh: ['sh', '-c', 'cat .ax/offline/pending/7f1d2c3b-0a4e-4b6f-9c1d-5e2f3a4b5c6d.json'], shown: 'cat .ax/offline/pending/7f1d2c3b-….json' },
        { args: ['offline', 'sync'] },
        { args: ['bridge', 'thread', 'T-021'] },
      ],
    },
    // Offline memory (guides/offline-memory.md): a chat an agent wrote as offline events is a
    // session of the project, with its turns. `sessions get` needs the id ax gave the chat.
    {
      name: 'cli-offline-session.png', title: 'A chat that came in as offline events',
      steps: [
        { args: ['offline', 'status'], quiet: true },
        { setup: () => offlineChat(path, project) },
        { args: ['offline', 'sync'], quiet: true },
        { args: ['sessions', 'list', '--source', 'offline'] },
        { setup: () => { offlineChatGet.args[2] = offlineChatSession(path, project); } },
        offlineChatGet,
      ],
    },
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
    // Guides: the help of every command a guide explains, and real output where a command reads
    // the sample project. Only the pictures a page shows are kept.
    ...[
    ["configure"],
    ["watch"],
    ["status"],
    ["history"],
    ["capture-git"],
    ["context"],
    ["preflight"],
    ["tool"],
    ["delivery"],
    ["specs"],
    ["settings"],
    ["cycles"],
    ["api"],
    ["insights"],
    ["report"],
    ["diff"],
    ["test-impact"],
    ["unlock"],
    ["daemon"],
    ["version"],
    ["telemetry"],
    ["savings"],
    ["pricing"],
    ["costs"],
    ["model"],
    ["neural"],
    ["answer"],
    ["web"],
    ["desktop"],
    ["share"],
    ["lsp"],
    ["docs-catalog"],
    ["plugins"],
    ["server"],
    ["global"],
    ["skill"],
    ["skills"],
    ["rules"],
    ["memory"],
    ["notes"],
    ["session"],
    ["cache"],
    ["db"],
    ["durable"],
    ["turn"],
    ["files"],
    ["serve"],
    ["bootstrap"],
    ["mcp"],
    ["policy", "shared"],
    ["policy", "index"],
    ["policy", "import"],
    ["policy", "dedup"],
    ["policy", "pull"],
    ["policy", "export"],
    ["policy", "match"],
    ["policy", "rules"],
    ["policy", "skills"],
    ["policy", "agents"],
    ["policy", "skill"],
    ["policy", "stats"],
    ["policy", "quality"],
    ["policy", "guard"],
    ["policy", "test"],
    ["policy", "sync"],
    ["policy", "agents-dir"],
    ["policy", "storage"],
    ["policy", "stack"],
    ["policy", "pack"],
    ["policy", "review"],
    ["policy", "share"],
    ["policy", "managers"],
    ["policy", "enable"],
    ["policy", "disable"],
    ["policy", "history"],
    ["policy", "restore"],
    ["mcp", "audit"],
    ["offline", "inspect"],
    ["offline", "sync"],
    ["offline", "resolve"],
    ["offline", "prune"],
    ["lsp", "status"],
    ["lsp", "enrich"],
    ["global", "init"],
    ["global", "sync"],
    ["global", "status"],
    ["plugins", "list"],
    ["plugins", "trust"],
    ["model", "list"],
    ["model", "check"],
    ["model", "pull"],
    ["model", "use"],
    ["model", "off"],
    ["model", "remove"],
    ["model", "status"],
    ["model", "preflight"],
    ["neural", "graph"],
    ["neural", "share"],
    ["neural", "export"],
    ["export", "concepts"],
    ["export", "graph-html"],
    ["export", "graph"],
    ["budget", "plan"],
    ["budget", "simulate"],
    ["budget", "set"],
    ["budget", "reset"],
    ["agent", "list"],
    ["agent", "create"],
    ["agent", "show"],
    ["agent", "validate"],
    ["agent", "import"],
    ["agent", "export"],
    ["agent", "history"],
    ["agent", "templates"],
    ["agent", "install"],
    ["agent", "run"],
    ["agent", "economics"],
    ["agent", "optimize"],
    ["agent", "preview"],
    ["savings", "import"],
    ["savings", "tag-session"],
    ["savings", "hook"],
    ["daemon", "status"],
    ["daemon", "stop"],
    ["daemon", "restart"],
    ["memory", "export"],
    ["memory", "import"],
    ["memory", "reindex"],
    ["memory", "list"],
    ["memory", "get"],
    ["memory", "edit"],
    ["memory", "forget"],
    ["notes", "list"],
    ["notes", "show"],
    ["notes", "preflight"],
    ["notes", "set"],
    ["notes", "append"],
    ["notes", "delete"],
    ["settings", "get"],
    ["settings", "set"],
    ["session", "start"],
    ["session", "get"],
    ["session", "add"],
    ["session", "update"],
    ["session", "compact"],
    ["session", "fork"],
    ["session", "handoff"],
    ["session", "resume"],
    ["session", "end"],
    ["server", "run"],
    ["server", "discover"],
    ["server", "enroll"],
    ["server", "sync"],
    ["server", "apply"],
    ["server", "status"],
    ["skill", "search"],
    ["skill", "add"],
    ["skill", "list"],
    ["skill", "update"],
    ["skill", "remove"],
    ["skill", "publish"],
    ["skill", "audit"],
    ["skills", "list"],
    ["skills", "enable"],
    ["skills", "disable"],
    ["rules", "list"],
    ["rules", "enable"],
    ["rules", "disable"],
    ["cache", "stash"],
    ["cache", "expand"],
    ["cache", "status"],
    ["durable", "append"],
    ["durable", "read"],
    ["durable", "search"],
    ["durable", "compact"],
    ["durable", "fork"],
    ["durable", "handoff"],
    ["turn", "begin"],
    ["turn", "event"],
    ["turn", "checkpoint"],
    ["turn", "finish"],
    ["turn", "fail"],
    ["turn", "status"],
    ["artifact", "list"],
    ["artifact", "search"],
    ["artifact", "show"],
    ["artifact", "create"],
    ["artifact", "update"],
    ["artifact", "diff"],
    ["artifact", "restore"],
    ["intel", "overview"],
    ["intel", "topic"],
    ["intel", "turns"],
    ["intel", "earlier"],
    ["intel", "proposals"],
    ["intel", "scan-sessions"],
    ["intel", "accept"],
    ["intel", "dismiss"],
    ["intel", "summarize"],
    ["track", "history"],
    ["track", "event"],
    ["docs-catalog", "sync"],
    ["auth", "microsoft"],
    ["callees"], ["cursor", "auth"], ["memory", "prune-file-changes"], ["read-guard"],
    ["specs", "list"], ["stop-hook"],
    ].map((words) => help(words)).filter((shot) => !GUIDE_HAVE.has(shot.name)),
    run('cli-run-policy-stats.png', 'ax policy stats', ['policy', 'stats'], { check: false, show: 30 }),
    run('cli-run-policy-quality.png', 'ax policy quality', ['policy', 'quality'], { check: false, show: 30 }),
    run('cli-run-policy-agents.png', 'ax policy agents', ['policy', 'agents'], { check: false, show: 30 }),
    run('cli-run-policy-managers.png', 'ax policy managers', ['policy', 'managers'], { check: false, show: 30 }),
    run('cli-run-policy-storage.png', 'ax policy storage', ['policy', 'storage'], { check: false, show: 30 }),
    run('cli-run-policy-stack.png', 'ax policy stack', ['policy', 'stack'], { check: false, show: 30 }),
    run('cli-run-policy-history.png', 'ax policy history', ['policy', 'history'], { check: false, show: 30 }),
    run('cli-run-policy-match.png', 'ax policy match', ['policy', 'match', 'record a payment'], { check: false, show: 30 }),
    run('cli-run-policy-guard.png', 'ax policy guard', ['policy', 'guard', 'src/billing.rs'], { check: false, show: 30 }),
    run('cli-run-offline-status.png', 'ax offline status', ['offline', 'status'], { check: false, show: 30 }),
    run('cli-run-offline-doctor.png', 'ax offline doctor', ['offline', 'doctor'], { check: false, show: 30 }),
    run('cli-run-offline-list.png', 'ax offline list', ['offline', 'list'], { check: false, show: 30 }),
    run('cli-run-lsp-status.png', 'ax lsp status', ['lsp', 'status'], { check: false, show: 30 }),
    run('cli-run-global-status.png', 'ax global status', ['global', 'status'], { check: false, show: 30 }),
    run('cli-run-plugins-list.png', 'ax plugins list', ['plugins', 'list'], { check: false, show: 30 }),
    run('cli-run-model-status.png', 'ax model status', ['model', 'status'], { check: false, show: 30 }),
    run('cli-run-neural-status.png', 'ax neural status', ['neural', 'status'], { check: false, show: 30 }),
    run('cli-run-budget-plan.png', 'ax budget plan', ['budget', 'plan'], { check: false, show: 30 }),
    run('cli-run-savings.png', 'ax savings', ['savings'], { check: false, show: 30 }),
    run('cli-run-daemon-status.png', 'ax daemon status', ['daemon', 'status'], { check: false, show: 30 }),
    run('cli-run-memory-list.png', 'ax memory list', ['memory', 'list'], { check: false, show: 30 }),
    run('cli-run-notes-list.png', 'ax notes list', ['notes', 'list'], { check: false, show: 30 }),
    run('cli-run-skills-list.png', 'ax skills list', ['skills', 'list'], { check: false, show: 30 }),
    run('cli-run-rules-list.png', 'ax rules list', ['rules', 'list'], { check: false, show: 30 }),
    run('cli-run-cache-status.png', 'ax cache status', ['cache', 'status'], { check: false, show: 30 }),
    run('cli-run-db-check.png', 'ax db check', ['db', 'check'], { check: false, show: 30 }),
    run('cli-run-turn-status.png', 'ax turn status', ['turn', 'status'], { check: false, show: 30 }),
    run('cli-run-artifact-list.png', 'ax artifact list', ['artifact', 'list'], { check: false, show: 30 }),
    run('cli-run-intel-overview.png', 'ax intel overview', ['intel', 'overview'], { check: false, show: 30 }),
    run('cli-run-track-list.png', 'ax track list', ['track', 'list'], { check: false, show: 30 }),
    run('cli-run-cycles.png', 'ax cycles', ['cycles'], { check: false, show: 30 }),
    run('cli-run-path.png', 'ax path', ['path', 'record_payment', 'Cents'], { check: false, show: 30 }),
    run('cli-run-report.png', 'ax report', ['report'], { check: false, show: 34 }),
    run('cli-run-affected.png', 'ax affected', ['affected', 'src/billing.rs'], { check: false, show: 30 }),
    run('cli-run-test-impact.png', 'ax test-impact', ['test-impact', 'src/billing.rs'], { check: false, show: 30 }),
    run('cli-run-validate.png', 'ax validate', ['validate'], { check: false, show: 30 }),
    run('cli-run-pricing.png', 'ax pricing', ['pricing'], { check: false, show: 30 }),
    run('cli-run-costs.png', 'ax costs', ['costs'], { check: false, show: 30 }),
    run('cli-run-export-concepts.png', 'ax export concepts', ['export', 'concepts'], { check: false, show: 30 }),
    run('cli-run-context.png', 'ax context', ['context', 'record a payment'], { check: false, show: 30 }),
    run('cli-run-preflight.png', 'ax preflight', ['preflight', '--prompt', 'How is a payment recorded?'], { check: false, show: 34 }),
    run('cli-run-settings-get.png', 'ax settings get', ['settings', 'get'], { check: false, show: 30 }),
    run('cli-run-offload-status.png', 'ax offload status', ['offload', 'status'], { check: false, show: 30 }),
    run('cli-run-specs.png', 'ax specs', ['specs'], { check: false, show: 30 }),
    run('cli-run-telemetry.png', 'ax telemetry', ['telemetry'], { check: false, show: 30 }),
    run('cli-run-mcp-audit.png', 'ax mcp audit', ['mcp', 'audit'], { check: false, show: 30 }),
    run('cli-run-server-status.png', 'ax server status', ['server', 'status'], { check: false, show: 30 }),
    run('cli-run-bridge-inbox.png', 'ax bridge inbox', ['bridge', 'inbox'], { check: false, show: 30 }),
    run('cli-run-agent-templates.png', 'ax agent templates', ['agent', 'templates'], { check: false, show: 30 }),
    run('cli-run-model-check.png', 'ax model check', ['model', 'check'], { check: false, show: 30 }),
    // The packages that install ax from inside an agent, and the command their setup step runs.
    sh('cli-plugin-files.png', 'The packages for Claude Code, Codex and Gemini CLI',
      'find packaging/claude-code-plugin packaging/codex-plugin packaging/gemini-extension commands gemini-extension.json -type f | sort',
      ['sh', '-c', `cd '${repo}' && find packaging/claude-code-plugin packaging/codex-plugin packaging/gemini-extension commands gemini-extension.json -type f | LC_ALL=C sort`],
      { cwd: '~/ax' }),
    // In a home of its own, so the picture shows a first install whatever the pictures above wrote.
    sh('cli-install-target-claude.png', 'ax install --yes --target claude', 'ax install --yes --target claude --no-statusline',
      ['sh', '-c', `mkdir -p '${newHome}' && HOME='${newHome}' ax install --yes --target claude --no-statusline 2>&1 | sed -e 's|${realpathSync(work)}/new-home|~|g' -e 's|${newHome}|~|g'`],
      { dir: 'shop', cwd: '~/shop' }),
    // The GitHub Action (action.yml): its script, run as a job runs it, on a pull request of a
    // small crate. The step's log, the job summary and the outputs are three pictures of one run.
    {
      name: 'cli-action-gate.png', title: 'The ax quality gate step of a GitHub Actions job',
      steps: [
        { setup: () => pullRequest(path, work) },
        { sh: ['sh', '-c', gateStep(path, work, repo)], shown: 'bash "$GITHUB_ACTION_PATH/packaging/github-action/gate.sh"', dir: 'calc', cwd: '~/calc' },
      ],
    },
    sh('cli-action-summary.png', 'The job summary the gate step writes', 'cat "$GITHUB_STEP_SUMMARY"', ['cat', path.join(work, 'gate-summary.md')], { cwd: '~/calc' }),
    sh('cli-action-outputs.png', 'The outputs of the gate step', 'cat "$GITHUB_OUTPUT"', ['cat', path.join(work, 'gate-output.txt')], { cwd: '~/calc' }),

  ];
}

/**
 * A pull request of a small crate in the temp work folder, checked out as actions/checkout
 * leaves it: one commit deep and detached. Its branch changes a function that a test covers.
 */
function pullRequest(path, work) {
  const source = path.join(work, 'calc-source');
  const write = (rel, text) => {
    mkdirSync(path.dirname(path.join(source, rel)), { recursive: true });
    writeFileSync(path.join(source, rel), text);
  };
  const git = (cwd, ...args) => execFileSync('git', ['-c', 'user.name=Ax docs', '-c', 'user.email=docs@example.invalid', ...args], { cwd });
  write('Cargo.toml', '[package]\nname = "calc"\nversion = "0.1.0"\nedition = "2021"\n\n[workspace]\n');
  write('src/lib.rs', 'pub mod price;\n\n#[cfg(test)]\nmod price_test;\n');
  write('src/price.rs', 'pub fn with_tax(cents: i64) -> i64 {\n    cents + cents / 5\n}\n');
  write('src/price_test.rs', 'use crate::price::with_tax;\n\n#[test]\nfn tax_is_a_fifth() {\n    assert_eq!(with_tax(100), 120);\n}\n');
  write('.gitignore', 'target/\nCargo.lock\n');
  git(source, 'init', '-q', '-b', 'main', '.');
  git(source, 'add', '-A');
  git(source, 'commit', '-q', '-m', 'A price with tax');
  git(source, 'checkout', '-q', '-b', 'tax-first');
  write('src/price.rs', 'pub fn with_tax(cents: i64) -> i64 {\n    cents / 5 + cents\n}\n');
  git(source, 'commit', '-q', '-am', 'Add the tax first');
  git(work, 'clone', '-q', '--bare', 'calc-source', 'calc-origin.git');
  git(work, 'clone', '-q', '--depth', '1', '--branch', 'tax-first', `file://${path.join(work, 'calc-origin.git')}`, 'calc');
  git(path.join(work, 'calc'), 'checkout', '-q', '--detach');
  mkdirSync(path.join(work, 'runner-temp'), { recursive: true });
}

/**
 * The gate step as action.yml runs it, with the files a runner gives a step in the temp work
 * folder and the ax of this build as its `ax-bin`. The capture runs with a home of its own, so
 * cargo is pointed at the toolchain of the real one.
 */
function gateStep(path, work, repo) {
  const real = os.homedir();
  return [
    `RUNNER_TEMP='${path.join(work, 'runner-temp')}'`, 'GITHUB_WORKSPACE="$PWD"',
    `GITHUB_OUTPUT='${path.join(work, 'gate-output.txt')}'`, `GITHUB_STEP_SUMMARY='${path.join(work, 'gate-summary.md')}'`,
    'AX_GATE_BIN="$(command -v ax)"', 'AX_GATE_PR_BASE=main',
    `CARGO_TARGET_DIR='${path.join(work, 'gate-target')}'`, 'CARGO_NET_OFFLINE=true',
    `RUSTUP_HOME='${process.env.RUSTUP_HOME || path.join(real, '.rustup')}'`, `CARGO_HOME='${process.env.CARGO_HOME || path.join(real, '.cargo')}'`,
    `bash '${path.join(repo, 'packaging/github-action/gate.sh')}'`,
  ].join(' ');
}

/**
 * An ax remote server for push and pull on a fixed port, in the temp work folder: its own usage
 * database (the server's machine), an API key with the write grant for the sample project.
 */
function bridgeServer(path, work, project) {
  const dir = path.join(work, 'bridge-server');
  mkdirSync(dir, { recursive: true });
  const key = `docs-bridge-${createHash('sha256').update(work).digest('hex').slice(0, 24)}`;
  writeFileSync(path.join(dir, 'key'), key);
  writeFileSync(path.join(dir, 'remote-mcp.json'), JSON.stringify({
    public_url: 'https://ax.example.test',
    oauth: { built_in: true, issuer: 'https://ax.example.test/oauth', jwks_uri: 'https://ax.example.test/oauth/jwks' },
    projects: [{ id: 'billing', root: project, subjects: ['owner'] }],
    api_keys: [{ id: 'laptop', sha256: createHash('sha256').update(key).digest('hex'), projects: ['billing'], write: true }],
  }, null, 2));
  writeFileSync(path.join(dir, 'start.sh'), [
    `cd ${JSON.stringify(dir)}`,
    'AX_USAGE_DB="$PWD/server.db" nohup ax mcp remote serve --config remote-mcp.json --port 47311 > server.log 2>&1 &',
    'echo $! > pid',
    'for i in $(seq 1 100); do grep -q 47311 server.log 2>/dev/null && exit 0; sleep 0.2; done',
    'cat server.log; exit 1',
    '',
  ].join('\n'));
}

/** A bridge.message event in the offline spool, as an agent writes it when ax cannot be reached. */
/** The step that opens the offline chat; its id is filled in once ax has imported the chat. */
const offlineChatGet = { args: ['sessions', 'get', '@offline-chat'], show: 18 };
const OFFLINE_CHAT_FIRST = '2b6d9f10-3c4a-4e7b-8a15-6f0e1d2c3b4a';

/** A chat of two turns as an agent without ax writes it: five events in `.ax/offline/pending`. */
function offlineChat(path, project) {
  const dir = path.join(project, '.ax', 'offline');
  let projectId = 'offline:unresolved-project';
  try { projectId = JSON.parse(readFileSync(path.join(dir, 'manifest.json'), 'utf8')).project_id || projectId; } catch { /* unresolved */ }
  const events = [
    [OFFLINE_CHAT_FIRST, 'session.started', null, '2026-12-19T13:00:00Z', {}],
    ['2b6d9f10-3c4a-4e7b-8a15-6f0e1d2c3b4b', 'turn.started', 'offline:turn-1', '2026-12-19T13:01:00Z', { prompt: 'Send a reminder three days before an invoice is due' }],
    ['2b6d9f10-3c4a-4e7b-8a15-6f0e1d2c3b4c', 'turn.completed', 'offline:turn-1', '2026-12-19T13:24:00Z', { outcome: 'Reminders go out three days before the due date.', files: ['src/lib.rs'] }],
    ['2b6d9f10-3c4a-4e7b-8a15-6f0e1d2c3b4d', 'turn.started', 'offline:turn-2', '2026-12-19T13:30:00Z', { prompt: 'Skip the invoices that are paid already' }],
    ['2b6d9f10-3c4a-4e7b-8a15-6f0e1d2c3b4e', 'turn.completed', 'offline:turn-2', '2026-12-19T13:42:00Z', { outcome: 'A paid invoice gets no reminder.', files: ['src/lib.rs'] }],
  ];
  mkdirSync(path.join(dir, 'pending'), { recursive: true });
  events.forEach(([id, type, turn, at, payload], sequence) => {
    const event = {
      protocol: 'ax.offline', schema_version: 1, event_id: id, event_type: type, publication: 'marker',
      created_at: at, project_id: projectId, session_id: 'offline:chat-reminders', ...(turn ? { turn_id: turn } : {}),
      stream_id: 'offline:claude-cloud-4c2e', sequence,
      source: { agent: 'claude', transport: 'offline', reason: 'mcp_and_cli_unavailable' }, payload,
    };
    writeFileSync(path.join(dir, 'pending', `${id}.json`), `${JSON.stringify(event, null, 2)}\n`);
    writeFileSync(path.join(dir, 'pending', `${id}.ready.json`), JSON.stringify({ protocol: 'ax.offline.ready', schema_version: 1, event_id: id }));
  });
}

/** The id ax gave the offline chat, from the receipt of its first event. */
function offlineChatSession(path, project) {
  const receipt = JSON.parse(readFileSync(path.join(project, '.ax', 'offline', 'receipts', `${OFFLINE_CHAT_FIRST}.json`), 'utf8'));
  return receipt.canonical_ids.session_id;
}

function offlineBridgeEvent(path, project) {
  const dir = path.join(project, '.ax', 'offline');
  let projectId = 'offline:unresolved-project';
  try { projectId = JSON.parse(readFileSync(path.join(dir, 'manifest.json'), 'utf8')).project_id || projectId; } catch { /* unresolved */ }
  const id = '7f1d2c3b-0a4e-4b6f-9c1d-5e2f3a4b5c6d';
  const event = {
    protocol: 'ax.offline', schema_version: 1, event_id: id, event_type: 'bridge.message', publication: 'marker',
    created_at: '2026-12-19T09:10:00Z', project_id: projectId, stream_id: 'offline:codex-7f1d', sequence: 0,
    source: { agent: 'codex', transport: 'offline', reason: 'mcp_and_cli_unavailable' },
    payload: {
      protocol: 'ax.bridge', schema_version: 1, message_id: 'codex-20261219T091000Z-of01', thread_id: 'T-021',
      created_at: '2026-12-19T09:10:00Z', from: { agent: 'codex' }, to: { agent: 'claude' }, type: 'task.request', priority: 'P2',
      payload: { task_id: 'T-021', title: 'Review the interest rounding', goal: 'A second pair of eyes', acceptance_criteria: ['review posted'], autonomy: 'propose' },
    },
  };
  mkdirSync(path.join(dir, 'pending'), { recursive: true });
  writeFileSync(path.join(dir, 'pending', `${id}.json`), `${JSON.stringify(event, null, 2)}\n`);
  writeFileSync(path.join(dir, 'pending', `${id}.ready.json`), JSON.stringify({ protocol: 'ax.offline.ready', schema_version: 1, event_id: id }));
}

/** A small v1 bridge folder: three agents, a finding, a task that needs approval and its approval. */
function writeV1Bridge(path, root) {
  const put = (rel, value) => {
    const file = path.join(root, rel);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, typeof value === 'string' ? value : `${JSON.stringify(value, null, 2)}\n`);
  };
  put('mailbox/agents.json', {
    protocol: 'ax.bridge.agents', schema_version: 1, agents: [
      { id: 'copilot', name: 'GitHub Copilot', ax_agent: 'copilot-cli' },
      { id: 'claude', name: 'Claude Code', ax_agent: 'claude-code' },
      { id: 'user', name: 'The owner' },
    ],
  });
  const log = 'late fee 12.345 -> 12.34 (expected 12.35)\n';
  put('mailbox/attachments/copilot-20261214T091500Z-f001/rounding.log', log);
  const msg = (id, seq, at, from, to, type, payload, extra = {}) => put(`mailbox/messages/${id}.json`, {
    protocol: 'ax.bridge', schema_version: 1, message_id: id, thread_id: extra.thread || payload.task_id || payload.finding_id || 'hello',
    sequence: seq, created_at: at, from: { agent: from }, to: { agent: to }, type, priority: extra.priority || 'P2',
    ...(extra.more || {}), payload,
  });
  msg('copilot-20261214T090000Z-h3l0', 0, '2026-12-14T09:00:00Z', 'copilot', 'any', 'hello',
    { capabilities: ['ax CLI', 'Azure DevOps'], limits: ['no ax MCP'] });
  msg('copilot-20261214T091500Z-f001', 1, '2026-12-14T09:15:00Z', 'copilot', 'claude', 'finding.report',
    { finding_id: 'F-001', title: 'Late fee rounds to the wrong cent', severity: 'high', summary: 'Rounding happens per line instead of once.' },
    { more: { attachments: [{ path: 'mailbox/attachments/copilot-20261214T091500Z-f001/rounding.log', sha256: createHash('sha256').update(log).digest('hex'), media_type: 'text/plain' }] } });
  msg('copilot-20261214T092000Z-t001', 2, '2026-12-14T09:20:00Z', 'copilot', 'claude', 'task.request',
    { task_id: 'T-001', title: 'Charge late fees in cents', goal: 'No rounding error on late fees', acceptance_criteria: ['cargo test late_fee passes'], autonomy: 'act_with_approval' },
    { priority: 'P1', more: { references: { findings: ['F-001'] } } });
  msg('user-20261214T093000Z-ok01', 0, '2026-12-14T09:30:00Z', 'user', 'claude', 'approval.grant',
    { message_id: 'copilot-20261214T092000Z-t001', task_id: 'T-001', note: 'Go ahead' }, { thread: 'T-001' });
  put('mailbox/receipts/copilot-20261214T090000Z-h3l0.claude.json', {
    protocol: 'ax.bridge.receipt', schema_version: 1, message_id: 'copilot-20261214T090000Z-h3l0', agent: 'claude', read_at: '2026-12-14T09:05:00Z',
  });
}
