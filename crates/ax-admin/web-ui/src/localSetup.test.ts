import assert from 'node:assert/strict';
import { test } from 'node:test';
import { hostFrom } from './commands.ts';
import { DEFAULT_PORT, quickStart, setupSteps } from './localSetup.ts';

const MAC = hostFrom({ os: 'macos', shell: 'posix', home: '/Users/me', axProgram: 'ax', adminProgram: 'ax-admin', separator: '/' });
const WIN = hostFrom({ os: 'windows', shell: 'powershell', home: 'C:\\Users\\me', axProgram: 'ax.exe', adminProgram: 'ax-admin.exe', separator: '\\' });

test('the steps index, create the configuration with ax mcp remote init, start on a fixed port and connect', () => {
  const steps = setupSteps(MAC, { folder: '/Users/me/io/ax', port: DEFAULT_PORT });
  assert.equal(steps.length, 4);
  for (const step of steps.slice(0, 3)) {
    assert.ok(step.code.length > 0, step.title);
    for (const code of step.code) assert.ok(code.value.startsWith('cd "/Users/me/io/ax"\n'), code.value);
  }
  assert.equal(steps[1]?.code[0]?.value, 'cd "/Users/me/io/ax"\nax mcp remote init --config .ax/remote-mcp.json --port 7081');
  assert.ok(steps[2]?.code[0]?.value.endsWith(`--port ${DEFAULT_PORT}`));
  const all = steps.flatMap((s) => s.code.map((c) => c.value)).join('\n');
  assert.ok(!all.includes('openssl') && !all.includes('sha256'), all);
  assert.match(steps[3]?.text ?? '', new RegExp(`127\\.0\\.0\\.1:${DEFAULT_PORT}/projects/`));
});

test('on Windows every command is PowerShell with ax.exe', () => {
  const steps = setupSteps(WIN, { folder: 'C:\\Work\\my app', port: 7191 });
  const all = steps.flatMap((s) => s.code.map((c) => c.value));
  for (const v of all) {
    assert.ok(v.startsWith('cd "C:\\Work\\my app"\n'), v);
    assert.ok(!/(^|\n)ax /.test(v), v);
  }
  assert.ok(all.some((v) => v.includes('ax.exe mcp remote serve --config .ax\\remote-mcp.json --port 7191')));
  const quick = quickStart(7080, WIN, { folder: 'C:\\Work\\my app', port: 7191 });
  assert.equal(quick[2]?.value, 'ax-admin.exe --port 7080');
});

test('the quick start brings ax-admin back on its own port and the server in its folder', () => {
  const quick = quickStart(7128, MAC, { folder: '/Users/me/io/ax', port: 7081 });
  assert.equal(quick[0]?.value, 'cd "/Users/me/io/ax"\nax mcp remote serve --config .ax/remote-mcp.json --port 7081');
  assert.equal(quick[2]?.value, 'ax-admin --port 7128');
  assert.equal(quickStart(0, MAC)[2]?.value, 'ax-admin --port 7080');
  assert.ok(quickStart(7080, MAC)[0]?.value.startsWith('cd "/path/to/project"'));
});
