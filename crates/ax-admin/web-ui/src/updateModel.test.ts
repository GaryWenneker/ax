import { test } from 'node:test';
import assert from 'node:assert/strict';
import { afterPoll, stopPlan, bannerFor, footerBadge, isNewer, jobFrom, parseRelease, updateStatusFrom, type UpdateStatus } from './updateModel.ts';

function status(over: Partial<UpdateStatus> = {}): UpdateStatus {
  return {
    ...updateStatusFrom({
      instance: 'a',
      program: 'ax admin',
      adminVersion: '2026.11.0',
      ax: { version: '2026.11.0', path: '/home/me/.local/bin/ax', headless: true },
      latest: '2026.12.0',
      releaseNotes: 'https://github.com/GaryWenneker/ax/releases/tag/v2026.12.0',
      updateAvailable: true,
      canUpdate: true,
      blocked: null,
      serverIsLocal: true,
      remoteCommand: 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh',
      remoteCommandWindows: 'irm https://getax.wenneker.io/install-slim.ps1 | iex',
      job: { state: 'idle', steps: [], log: [] },
    }),
    ...over,
  };
}

test('releases compare by number, pre-releases never count', () => {
  assert.deepEqual(parseRelease('v2026.12.0'), [2026, 12, 0]);
  assert.equal(parseRelease('2026.12.0-rc.1'), null);
  assert.ok(isNewer('2026.12.0', '2026.11.0'));
  assert.ok(isNewer('2026.10.0', '2026.9.0'));
  assert.ok(!isNewer('2026.11.0', '2026.11.0'));
  assert.ok(isNewer('2026.12.0', 'ax 2026.11.0 (headless)'));
  assert.ok(!isNewer('2027.1.0-rc.1', '2026.11.0'));
});

test('the banner names the new version and the one you have', () => {
  const banner = bannerFor(status(), '2026.11.0');
  assert.ok(banner);
  assert.equal(banner.headline, 'ax 2026.12.0 is available (you have 2026.11.0)');
  assert.equal(banner.canUpdate, true);
  assert.equal(banner.notes, 'https://github.com/GaryWenneker/ax/releases/tag/v2026.12.0');
  assert.match(banner.detail, /ax and its AX Admin/);
  assert.equal(banner.remote, null);
  assert.equal(footerBadge(status(), '2026.11.0'), '2026.12.0 available');
});

test('no banner when everything is current or the check failed', () => {
  assert.equal(bannerFor(status({ latest: '2026.11.0' }), '2026.11.0'), null);
  assert.equal(bannerFor(status({ latest: null }), '2026.11.0'), null);
  assert.equal(bannerFor(null, '2026.11.0'), null);
  assert.equal(footerBadge(status({ latest: null }), ''), null);
});

test('a server on another computer gets the command to run there', () => {
  const s = status({ latest: '2026.11.0', serverIsLocal: false });
  const banner = bannerFor(s, '2026.10.0');
  assert.ok(banner);
  assert.equal(banner.headline, 'ax 2026.11.0 is available (you have 2026.10.0)');
  assert.deepEqual(banner.remote, {
    version: '2026.10.0',
    command: 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh',
    commandWindows: 'irm https://getax.wenneker.io/install-slim.ps1 | iex',
  });
});

test('the reason is shown when this computer cannot update from here', () => {
  const banner = bannerFor(status({ canUpdate: false, blocked: 'This is a local build (/src/target/release/ax). Build it again to update it.' }), '');
  assert.ok(banner);
  assert.equal(banner.canUpdate, false);
  assert.match(banner.detail, /local build/);
});

test('the standalone ax-admin lists what it updates', () => {
  const s = status({ program: 'ax-admin', adminVersion: '2026.11.0', ax: { version: '2026.10.0', path: '/usr/local/bin/ax', headless: true } });
  const banner = bannerFor(s, '2026.10.0');
  assert.ok(banner);
  assert.equal(banner.headline, 'ax 2026.12.0 is available (you have 2026.10.0)');
  assert.match(banner.detail, /Updates ax, AX Admin and the local Ax server on this computer/);
});

test('answers are read defensively', () => {
  const s = updateStatusFrom({ latest: 7, releaseNotes: 'https://evil.example/x', job: { state: 'exploded', steps: [{ state: 'bad' }], log: [1, 'line'] } });
  assert.equal(s.latest, null);
  assert.equal(s.releaseNotes, null);
  assert.equal(s.job.state, 'idle');
  assert.equal(s.job.steps[0]!.state, 'pending');
  assert.deepEqual(s.job.log, ['line']);
  assert.equal(jobFrom(null).state, 'idle');
});

test('polling waits through the restart and reloads on the new AX Admin', () => {
  const running = status({ job: jobFrom({ state: 'running' }) });
  assert.equal(afterPoll('a', running), 'wait');
  assert.equal(afterPoll('a', null), 'wait');
  assert.equal(afterPoll('a', status({ instance: 'b' })), 'reload');
  assert.equal(afterPoll('a', status({ job: jobFrom({ state: 'failed' }) })), 'stop');
  assert.equal(afterPoll('a', status({ job: jobFrom({ state: 'done' }) })), 'stop');
});

test('the confirmation lists what stops and what starts again', () => {
  const s = updateStatusFrom({
    processes: [
      { pid: 12, kind: 'server', shown: '/bin/ax mcp remote serve --config /c.json' },
      { pid: 13, kind: 'stdio', shown: '/bin/ax mcp' },
      { pid: 14, kind: 'shortLived', shown: '/bin/ax turn-hook end' },
      { pid: 15, kind: 'thisAdmin', shown: '/bin/ax admin' },
      { pid: 'x', kind: 'server', shown: 'bad' },
    ],
  });
  assert.equal(s.processes.length, 4);
  assert.deepEqual(stopPlan(s.processes), {
    restarted: ['/bin/ax mcp remote serve --config /c.json (pid 12)'],
    editors: ['/bin/ax mcp (pid 13)'],
    waited: ['/bin/ax turn-hook end (pid 14)'],
  });
});
