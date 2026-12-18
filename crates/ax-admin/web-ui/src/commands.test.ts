import assert from 'node:assert/strict';
import { test } from 'node:test';
import { arg, cd, folderCommands, initCommands, homeConfig, hostFrom, inFolder, managedCommands, quote, shellName, shortPath, UNKNOWN_HOST, type HostInfo } from './commands.ts';

const MAC: HostInfo = hostFrom({ os: 'macos', shell: 'posix', home: '/Users/me', axProgram: 'ax', adminProgram: 'ax-admin', separator: '/' });
const LINUX: HostInfo = hostFrom({ os: 'linux', shell: 'posix', home: '/home/me', axProgram: 'ax', adminProgram: 'ax-admin', separator: '/' });
const WIN: HostInfo = hostFrom({ os: 'windows', shell: 'powershell', home: 'C:\\Users\\me', axProgram: 'ax.exe', adminProgram: 'ax-admin.exe', separator: '\\' });

test('the host answer is read defensively', () => {
  assert.deepEqual(hostFrom(null), UNKNOWN_HOST);
  assert.deepEqual(hostFrom({ shell: 'powershell' }), { os: 'unknown', shell: 'powershell', home: '', axProgram: 'ax.exe', adminProgram: 'ax-admin.exe', separator: '\\' });
  assert.equal(shellName(MAC), 'macOS Terminal');
  assert.equal(shellName(LINUX), 'Linux shell');
  assert.equal(shellName(WIN), 'Windows PowerShell');
});

test('folders are quoted the way each shell reads them', () => {
  assert.equal(cd('posix', '/Users/me/my project'), 'cd "/Users/me/my project"');
  assert.equal(cd('posix', "/tmp/it's $HOME"), `cd '/tmp/it'\\''s $HOME'`);
  assert.equal(cd('powershell', 'C:\\Users\\me\\my project'), 'cd "C:\\Users\\me\\my project"');
  assert.equal(cd('powershell', "C:\\a$b\\o'k"), "cd 'C:\\a$b\\o''k'");
  assert.equal(quote('posix', 'a"b'), `'a"b'`);
  assert.equal(arg('posix', '.ax/remote-mcp.json'), '.ax/remote-mcp.json');
  assert.equal(arg('posix', '/a b/c.json'), '"/a b/c.json"');
  assert.equal(arg('powershell', '.ax\\remote-mcp.json'), '.ax\\remote-mcp.json');
  assert.equal(arg('powershell', 'C:\\a b\\c.json'), '"C:\\a b\\c.json"');
});

test('the user configuration is written for each shell', () => {
  assert.equal(homeConfig(MAC), '~/.ax/remote-mcp.json');
  assert.equal(homeConfig(WIN), '"$env:USERPROFILE\\.ax\\remote-mcp.json"');
});

test('folder commands start with cd into the folder and use the program of the computer', () => {
  const mac = folderCommands(MAC, '/Users/me/io/ax', 7081);
  assert.equal(mac.index, 'cd "/Users/me/io/ax"\nax init .\nax index .');
  assert.equal(mac.init, 'cd "/Users/me/io/ax"\nax mcp remote init --config .ax/remote-mcp.json --port 7081');
  assert.equal(mac.serve, 'cd "/Users/me/io/ax"\nax mcp remote serve --config .ax/remote-mcp.json --port 7081');
  assert.equal(mac.key, 'cd "/Users/me/io/ax"\nax mcp remote key --config .ax/remote-mcp.json');
  const win = folderCommands(WIN, 'C:\\Users\\me\\My Project', 7191);
  assert.equal(win.serve, 'cd "C:\\Users\\me\\My Project"\nax.exe mcp remote serve --config .ax\\remote-mcp.json --port 7191');
  assert.ok(!win.index.includes('&&'), 'Windows PowerShell 5 has no &&');
  // A configuration outside the folder keeps its full path.
  const other = folderCommands(LINUX, '/srv/p', 7200, '/etc/ax/r.json');
  assert.equal(other.serve, 'cd "/srv/p"\nax mcp remote serve --config /etc/ax/r.json --port 7200');
  assert.equal(inFolder(MAC, null, ['ax version']), 'ax version');
});

test('a managed ax gets the command of its manager', () => {
  const launchd = managedCommands(MAC, { by: 'launchd', name: 'dev.ax.remote-local', axStack: true, uid: 501 });
  assert.deepEqual(launchd.map((c) => c.value), ['ax-stack restart', 'ax-stack status', 'launchctl kickstart -k gui/501/dev.ax.remote-local', 'launchctl bootout gui/501/dev.ax.remote-local']);
  assert.deepEqual(managedCommands(LINUX, { by: 'systemd', name: 'ax-remote.service', axStack: false, uid: null }).map((c) => c.value), ['systemctl --user restart ax-remote.service', 'systemctl --user stop ax-remote.service']);
  assert.deepEqual(managedCommands(WIN, { by: 'windows-service', name: 'Ax Remote', axStack: false, uid: null }).map((c) => c.value), ['Restart-Service -Name "Ax Remote"', 'Stop-Service -Name "Ax Remote"']);
});

test('home folders are shortened for display on macOS and Linux only', () => {
  assert.equal(shortPath(MAC, '/Users/me/io/ax'), '~/io/ax');
  assert.equal(shortPath(MAC, '/Users/meme/x'), '/Users/meme/x');
  assert.equal(shortPath(WIN, 'C:\\Users\\me\\x'), 'C:\\Users\\me\\x');
});

test('initCommands shows the keep, extra-ids, custom, import and team-policy variants', () => {
  const mac = MAC;
  assert.match(initCommands(mac, '/p', { profile: 'existing', workspace: false, ides: null, servePort: null }), /ax init \. --non-interactive --profile existing$/);
  assert.match(initCommands(mac, '/p', { profile: 'recommended', workspace: false, ides: null, servePort: null, select: ['capture', ' old-coder '], sharedPolicy: '/team/policy' }), /--with policy --profile recommended --select capture,old-coder --shared-policy \/team\/policy$/);
  const custom = initCommands(mac, '/p', { profile: 'custom', workspace: false, ides: null, servePort: null, select: ['capture'] });
  assert.match(custom, /--non-interactive --with policy --select capture$/);
  assert.doesNotMatch(custom, /--profile/);
  assert.match(initCommands(mac, '/p', { profile: 'import', workspace: false, ides: null, servePort: null, importFile: '/sel.json', select: ['x'] }), /--non-interactive --with policy --import \/sel\.json$/);
});

test('initCommands starts in the folder, answers the IDE question and never forces', () => {
  const mac = hostFrom({ os: 'macos', shell: 'posix', home: '/Users/a', axProgram: 'ax', adminProgram: 'ax-admin', separator: '/' });
  const text = initCommands(mac, '/Users/a/my app', { profile: 'clean', workspace: false, ides: ['claude', 'cursor'], servePort: 7444 });
  assert.equal(text, [
    'cd "/Users/a/my app"',
    'export AX_INIT_IDES="claude cursor"',
    'ax init . --non-interactive --profile clean',
    'ax mcp remote init --config .ax/remote-mcp.json --path . --port 7444',
  ].join('\n'));
  assert.ok(!text.includes('--force'));
  const kept = initCommands(mac, '/p', { profile: 'full', workspace: true, ides: null, servePort: 7444 }, true);
  assert.equal(kept, 'cd "/p"\nax init . --non-interactive --with policy --profile full --workspace');
  const off = initCommands(mac, '/p', { profile: 'clean', workspace: false, ides: null, servePort: null, statusline: false });
  assert.equal(off, 'cd "/p"\nax init . --non-interactive --profile clean');
  const cli = initCommands(mac, '/p', { profile: 'clean', workspace: false, ides: null, servePort: null, mode: 'cli', extras: ['stacks', 'savings'], statusline: true });
  assert.equal(cli, 'cd "/p"\nax init . --non-interactive --mode cli --with stacks,savings,statusline --profile clean');
  assert.match(initCommands(mac, '/p', { profile: 'clean', workspace: false, hooks: false, ides: null, servePort: null }), /--profile clean --no-hooks$/);
  const win = hostFrom({ os: 'windows', shell: 'powershell', home: 'C:\\Users\\a', axProgram: 'ax.exe', adminProgram: 'ax-admin.exe', separator: '\\' });
  const w = initCommands(win, 'C:\\work\\app', { profile: 'clean', workspace: false, ides: [], servePort: null });
  assert.match(w, /\$env:AX_INIT_IDES = "none"/);
  assert.match(w, /ax\.exe init \. --non-interactive --profile clean$/);
});
