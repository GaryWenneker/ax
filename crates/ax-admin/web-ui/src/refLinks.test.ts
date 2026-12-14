import assert from 'node:assert/strict';
import { test } from 'node:test';
import { commitUrl, fileAtCommitUrl, findRefs, refSegments, refUrl, remoteToWeb } from './refLinks.ts';

const web = (r: string) => {
  const w = remoteToWeb(r);
  return w && { forge: w.forge, url: w.url };
};

test('GitHub and GitHub Enterprise remotes, https and ssh', () => {
  const gh = { forge: 'github', url: 'https://github.com/acme/app' };
  assert.deepEqual(web('https://github.com/acme/app.git'), gh);
  assert.deepEqual(web(`https://gary:${'not-a-real-token'}@github.com/acme/app.git`), gh);
  assert.deepEqual(web('git@github.com:acme/app.git'), gh);
  assert.deepEqual(web('ssh://git@github.com/acme/app'), gh);
  assert.deepEqual(web('ssh://git@ssh.github.com:443/acme/app.git'), gh);
  assert.deepEqual(web('git@github.acme.corp:team/app.git'), { forge: 'github', url: 'https://github.acme.corp/team/app' });
  assert.equal(refUrl(remoteToWeb('git@github.com:acme/app.git'), 'pr', 12), 'https://github.com/acme/app/pull/12');
  assert.equal(commitUrl(remoteToWeb('git@github.com:acme/app.git'), 'abc1234'), 'https://github.com/acme/app/commit/abc1234');
});

test('Azure DevOps remotes on dev.azure.com, visualstudio.com and ssh v3', () => {
  const ado = { forge: 'azure', url: 'https://dev.azure.com/acme/Shop/_git/web' };
  assert.deepEqual(web('https://acme@dev.azure.com/acme/Shop/_git/web'), ado);
  assert.deepEqual(web('git@ssh.dev.azure.com:v3/acme/Shop/web'), ado);
  const vs = { forge: 'azure', url: 'https://acme.visualstudio.com/Shop/_git/web' };
  assert.deepEqual(web('https://acme.visualstudio.com/DefaultCollection/Shop/_git/web'), vs);
  assert.deepEqual(web('https://acme.visualstudio.com/Shop/_git/web'), vs);
  assert.deepEqual(web('acme@vs-ssh.visualstudio.com:v3/acme/Shop/web'), vs);
  const repo = remoteToWeb('git@ssh.dev.azure.com:v3/acme/Shop/web');
  assert.equal(refUrl(repo, 'pr', 77), 'https://dev.azure.com/acme/Shop/_git/web/pullrequest/77');
  assert.equal(refUrl(repo, 'workitem', 1234), 'https://dev.azure.com/acme/Shop/_workitems/edit/1234');
  assert.equal(fileAtCommitUrl(repo, 'abc1234', 'src/a b.ts'), 'https://dev.azure.com/acme/Shop/_git/web?path=/src/a%20b.ts&version=GCabc1234');
});

test('GitLab (nested groups, self-hosted), Bitbucket, Gitea and a generic host', () => {
  assert.deepEqual(web('git@gitlab.com:group/sub/app.git'), { forge: 'gitlab', url: 'https://gitlab.com/group/sub/app' });
  assert.deepEqual(web('https://gitlab.acme.io/a/b/c/app.git'), { forge: 'gitlab', url: 'https://gitlab.acme.io/a/b/c/app' });
  const gl = remoteToWeb('git@gitlab.com:group/sub/app.git');
  assert.equal(refUrl(gl, 'pr', 5), 'https://gitlab.com/group/sub/app/-/merge_requests/5');
  assert.equal(commitUrl(gl, 'abc1234'), 'https://gitlab.com/group/sub/app/-/commit/abc1234');
  assert.equal(fileAtCommitUrl(gl, 'abc1234', 'a/b.rs'), 'https://gitlab.com/group/sub/app/-/blob/abc1234/a/b.rs');

  assert.deepEqual(web('git@bitbucket.org:team/app.git'), { forge: 'bitbucket', url: 'https://bitbucket.org/team/app' });
  assert.equal(refUrl(remoteToWeb('https://me@bitbucket.org/team/app.git'), 'pr', 3), 'https://bitbucket.org/team/app/pull-requests/3');
  assert.equal(commitUrl(remoteToWeb('https://bitbucket.org/team/app.git'), 'abc1234'), 'https://bitbucket.org/team/app/commits/abc1234');

  const bbs = { forge: 'bitbucket-server', url: 'https://git.acme.com/projects/PROJ/repos/app' };
  assert.deepEqual(web('https://git.acme.com/scm/proj/app.git'), bbs);
  assert.deepEqual(web('ssh://git@git.acme.com:7999/proj/app.git'), bbs);
  assert.equal(refUrl(remoteToWeb('https://git.acme.com/scm/proj/app.git'), 'pr', 9), 'https://git.acme.com/projects/PROJ/repos/app/pull-requests/9/overview');

  assert.deepEqual(web('git@codeberg.org:me/app.git'), { forge: 'gitea', url: 'https://codeberg.org/me/app' });
  assert.deepEqual(web('https://gitea.home.lan:3000/me/app.git'), { forge: 'gitea', url: 'https://gitea.home.lan:3000/me/app' });
  assert.equal(refUrl(remoteToWeb('git@codeberg.org:me/app.git'), 'pr', 4), 'https://codeberg.org/me/app/pulls/4');

  assert.deepEqual(web('https://code.acme.org/team/app.git'), { forge: 'generic', url: 'https://code.acme.org/team/app' });
  assert.equal(refUrl(remoteToWeb('https://code.acme.org/team/app.git'), 'pr', 1), null);
  assert.equal(remoteToWeb('/srv/git/app.git'), null);
  assert.equal(remoteToWeb(''), null);
});

test('pull requests, issues and work items are found in text', () => {
  const gh = remoteToWeb('git@github.com:acme/app.git');
  const refs = findRefs('History: answer with links (#564). See PR 12 and https://github.com/acme/app/issues/9, pull request #12 again', gh);
  assert.deepEqual(refs.map((r) => [r.kind, r.number, r.url]), [
    ['pr', 564, 'https://github.com/acme/app/pull/564'],
    ['pr', 12, 'https://github.com/acme/app/pull/12'],
    ['issue', 9, 'https://github.com/acme/app/issues/9'],
  ]);
  assert.deepEqual(findRefs('Merge pull request #7 from acme/feature', gh).map((r) => [r.kind, r.number]), [['pr', 7]]);
  assert.deepEqual(findRefs('branch feature/pr-31-login', gh).map((r) => r.number), [31]);

  const ado = remoteToWeb('https://acme@dev.azure.com/acme/Shop/_git/web');
  const adoRefs = findRefs('Merged PR 1234: Fixes AB#987 and #55; https://dev.azure.com/acme/Shop/_workitems/edit/321', ado);
  assert.deepEqual(adoRefs.map((r) => [r.kind, r.number, r.url]), [
    ['pr', 1234, 'https://dev.azure.com/acme/Shop/_git/web/pullrequest/1234'],
    ['workitem', 987, 'https://dev.azure.com/acme/Shop/_workitems/edit/987'],
    ['workitem', 55, 'https://dev.azure.com/acme/Shop/_workitems/edit/55'],
    ['workitem', 321, 'https://dev.azure.com/acme/Shop/_workitems/edit/321'],
  ]);
  const prUrl = findRefs('see https://acme.visualstudio.com/Shop/_git/web/pullrequest/42');
  assert.deepEqual(prUrl.map((r) => [r.kind, r.number, r.forge]), [['pr', 42, 'azure']]);
  assert.deepEqual(findRefs('MR !8 landed', remoteToWeb('git@gitlab.com:g/app.git')).map((r) => [r.kind, r.number, r.url]), [['pr', 8, 'https://gitlab.com/g/app/-/merge_requests/8']]);
  // Without a remote the number is still found, with no page.
  assert.deepEqual(findRefs('PR 3').map((r) => [r.number, r.url]), [[3, null]]);
  assert.deepEqual(findRefs('colour #fff and C# code, issue#x'), []);
});

test('a commit links to its page on every forge, from https and ssh remotes', () => {
  const sha = '0ef6284ba1c2';
  const cases: [string, string][] = [
    ['https://github.com/acme/app.git', 'https://github.com/acme/app/commit/0ef6284ba1c2'],
    ['git@github.com:acme/app.git', 'https://github.com/acme/app/commit/0ef6284ba1c2'],
    ['ssh://git@github.com/acme/app', 'https://github.com/acme/app/commit/0ef6284ba1c2'],
    ['https://gitlab.com/group/sub/app.git', 'https://gitlab.com/group/sub/app/-/commit/0ef6284ba1c2'],
    ['git@gitlab.example.com:group/app.git', 'https://gitlab.example.com/group/app/-/commit/0ef6284ba1c2'],
    ['ssh://git@gitlab.example.com:2222/group/app.git', 'https://gitlab.example.com/group/app/-/commit/0ef6284ba1c2'],
    ['https://dev.azure.com/acme/Shop/_git/web', 'https://dev.azure.com/acme/Shop/_git/web/commit/0ef6284ba1c2'],
    ['git@ssh.dev.azure.com:v3/acme/Shop/web', 'https://dev.azure.com/acme/Shop/_git/web/commit/0ef6284ba1c2'],
    ['https://acme.visualstudio.com/Shop/_git/web', 'https://acme.visualstudio.com/Shop/_git/web/commit/0ef6284ba1c2'],
    ['acme@vs-ssh.visualstudio.com:v3/acme/Shop/web', 'https://acme.visualstudio.com/Shop/_git/web/commit/0ef6284ba1c2'],
    ['git@bitbucket.org:team/app.git', 'https://bitbucket.org/team/app/commits/0ef6284ba1c2'],
    ['https://user:secret@bitbucket.org/team/app.git', 'https://bitbucket.org/team/app/commits/0ef6284ba1c2'],
  ];
  for (const [remote, url] of cases) assert.equal(commitUrl(remoteToWeb(remote), sha), url, remote);
  assert.equal(commitUrl(remoteToWeb(null), sha), null);
  assert.equal(commitUrl(remoteToWeb('/Users/me/repo'), sha), null);
});

test('a commit subject is cut into text and links to its pull request or work item', () => {
  const gh = remoteToWeb('git@github.com:acme/app.git');
  assert.deepEqual(refSegments('Ledger in cents (#564)', gh).map((s) => [s.text, s.ref?.url ?? null]), [
    ['Ledger in cents (', null], ['#564', 'https://github.com/acme/app/pull/564'], [')', null],
  ]);
  assert.deepEqual(refSegments('Merge pull request #12 from acme/x', gh).map((s) => s.ref?.url ?? null), [null, 'https://github.com/acme/app/pull/12', null]);
  const gl = remoteToWeb('git@gitlab.com:group/app.git');
  assert.equal(refSegments('Merge pull request #12 from x', gl)[1]!.ref?.url, 'https://gitlab.com/group/app/-/merge_requests/12');
  const ado = remoteToWeb('https://dev.azure.com/acme/Shop/_git/web');
  assert.deepEqual(refSegments('Merged PR 77: fix AB#123', ado).filter((s) => s.ref).map((s) => s.ref!.url), [
    'https://dev.azure.com/acme/Shop/_git/web/pullrequest/77', 'https://dev.azure.com/acme/Shop/_workitems/edit/123',
  ]);
  const bb = remoteToWeb('git@bitbucket.org:team/app.git');
  assert.equal(refSegments('Merged in feature (pull request #9)', bb).find((s) => s.ref)?.ref?.url, 'https://bitbucket.org/team/app/pull-requests/9');
  // No remote: the text stays as it is, the reference without a page.
  assert.deepEqual(refSegments('Fix (#5)', null).map((s) => s.text).join(''), 'Fix (#5)');
  assert.deepEqual(refSegments('plain subject', gh), [{ text: 'plain subject', ref: null }]);
});

test('prose links pull requests and issues the words name, and nothing else', async () => {
  const { refSegments, remoteToWeb } = await import('./refLinks.ts');
  const repo = remoteToWeb('git@github.com:acme/app.git');
  const links = (text: string) => refSegments(text, repo, { prose: true }).filter((p) => p.ref).map((p) => [p.text, p.ref!.url]);
  assert.deepEqual(links('Merged in PR 564 today'), [['PR 564', 'https://github.com/acme/app/pull/564']]);
  assert.deepEqual(links('see PR #12 and pull request 13'), [['PR #12', 'https://github.com/acme/app/pull/12'], ['pull request 13', 'https://github.com/acme/app/pull/13']]);
  assert.deepEqual(links('Ledger in cents (#42)'), [['#42', 'https://github.com/acme/app/pull/42']]);
  assert.deepEqual(links('this fixes #9'), [['#9', 'https://github.com/acme/app/issues/9']]);
  assert.deepEqual(links('from other/lib#7 too'), [['other/lib#7', 'https://github.com/other/lib/issues/7']]);
  assert.deepEqual(links('acme/app#8'), [['acme/app#8', 'https://github.com/acme/app/issues/8']]);
  assert.deepEqual(links('https://github.com/acme/app/pull/564'), [['https://github.com/acme/app/pull/564', 'https://github.com/acme/app/pull/564']]);
  // False positives stay text.
  for (const text of ['color #fff and #a0b0c0', '## heading', 'step #2 of 5', 'Item #3', 'channel #general', 'issue-free path/to#x', 'steps #2 and #3']) assert.deepEqual(links(text), [], text);
  // Without a known repository, a number has no page; a full URL still does.
  assert.equal(refSegments('PR 5', null, { prose: true }).find((p) => p.ref)?.ref?.url ?? null, null);
});
