import assert from 'node:assert/strict';
import { test } from 'node:test';
import { configFor, parseDevice, parseShare, shareProblem, syncAsk, syncSummary, tokenNote, type ShareForm } from './shareModel.ts';

const ANSWER = {
  config: { provider: 'github', content: { rules: true, skills: true, memory: false }, importMode: 'review', autoSyncMinutes: 15, onedrive: { shareUrl: 'https://1drv.ms/f/x' }, github: { repoUrl: 'https://git.example/team/policy.git', branch: 'main', subpath: '.ax', tokenSet: true, tokenUnreadable: false } },
  sync: { lastSyncAt: 1795900000000, lastError: null, provider: 'github', rulesAdded: 2, skillsAdded: 1, rulesPending: 1, skillsPending: 0, memoryInserted: 0, memoryUpdated: 0, remoteFiles: 9 },
  microsoft: { signedIn: false, account: null, expiresAt: null, clientConfigured: true, customClientId: false },
};
const form = (): ShareForm => parseShare(ANSWER)!.form;

test('K1: a share status is read into a form, the last sync and the sign-in', () => {
  const share = parseShare(ANSWER);
  assert.deepEqual(share?.form, { provider: 'github', rules: true, skills: true, memory: false, importMode: 'review', autoSyncMinutes: 15, shareUrl: 'https://1drv.ms/f/x', repoUrl: 'https://git.example/team/policy.git', branch: 'main', subpath: '.ax', token: '', clearToken: false });
  assert.deepEqual(share?.token, { set: true, unreadable: false });
  assert.deepEqual(share?.microsoft, { signedIn: false, account: '', clientConfigured: true });
  assert.equal(share?.lastError, null);
  for (const raw of [null, {}, 'x', { config: 'x' }]) assert.equal(parseShare(raw), null);
  // Odd values fall back to the careful choice, never to "force".
  const odd = parseShare({ config: { provider: 'ftp', importMode: 'whatever', autoSyncMinutes: '5', content: { memory: 'yes' } } });
  assert.equal(odd?.form.provider, 'onedrive');
  assert.equal(odd?.form.importMode, 'review');
  assert.equal(odd?.form.autoSyncMinutes, 15);
  assert.equal(odd?.form.memory, false);
});

test('K1: the saved configuration carries a token only when one was typed', () => {
  assert.deepEqual(configFor(form()), {
    provider: 'github', content: { rules: true, skills: true, memory: false }, importMode: 'review', autoSyncMinutes: 15,
    onedrive: { shareUrl: 'https://1drv.ms/f/x' }, github: { repoUrl: 'https://git.example/team/policy.git', branch: 'main', subpath: '.ax' },
  });
  assert.deepEqual((configFor({ ...form(), token: ' secret ' }).github as Record<string, unknown>).token, 'secret');
  assert.deepEqual((configFor({ ...form(), clearToken: true }).github as Record<string, unknown>).clearToken, true);
  // Clearing and setting at once keeps the new token and does not ask to clear.
  const both = configFor({ ...form(), token: 'new', clearToken: true }).github as Record<string, unknown>;
  assert.equal(both.token, 'new');
  assert.equal('clearToken' in both, false);
});

test('K1: obvious mistakes are caught before the save', () => {
  assert.equal(shareProblem(form()), null);
  assert.equal(shareProblem({ ...form(), repoUrl: ' ' }), 'Enter the address of the git repository.');
  assert.equal(shareProblem({ ...form(), branch: '' }), 'Enter the branch to sync with.');
  assert.equal(shareProblem({ ...form(), provider: 'onedrive', shareUrl: '' }), 'Enter the OneDrive share link.');
  assert.equal(shareProblem({ ...form(), provider: 'onedrive', shareUrl: 'ftp://x' }), 'The OneDrive share link starts with https://.');
  assert.equal(shareProblem({ ...form(), autoSyncMinutes: -1 }), 'Enter 0 or more minutes; 0 switches automatic sync off.');
  assert.equal(shareProblem({ ...form(), autoSyncMinutes: 1.5 }), 'Enter 0 or more minutes; 0 switches automatic sync off.');
  assert.equal(shareProblem({ ...form(), rules: false, skills: false, memory: false }), 'Choose at least one thing to share.');
  // A git provider does not need the OneDrive link, and the other way round.
  assert.equal(shareProblem({ ...form(), shareUrl: '' }), null);
  assert.equal(shareProblem({ ...form(), provider: 'onedrive', repoUrl: '' }), null);
});

test('K1: the token line says what the server has, never the token', () => {
  assert.equal(tokenNote({ set: true, unreadable: false }), 'A token is stored on the server. Leave the field empty to keep it.');
  assert.equal(tokenNote({ set: false, unreadable: false }), 'No token is stored.');
  assert.equal(tokenNote({ set: false, unreadable: true }), 'The credential store of the server could not be read, so whether a token is stored is unknown.');
});

test('K1: a sync is asked about and summed up', () => {
  assert.deepEqual(syncAsk('Alpha admin', 'push', 'review'), { title: 'Send the policy of Alpha admin to the share?', message: 'Rules and skills of this project are written to the shared location, where other machines pick them up.', confirm: 'Send' });
  assert.equal(syncAsk('Alpha admin', 'pull', 'review').message, 'Rules and skills from the shared location are brought in. What differs from active items waits for review.');
  assert.equal(syncAsk('Alpha admin', 'pull', 'force').message, 'Rules and skills from the shared location are brought in, and overwrite active items that differ, without review.');
  assert.equal(syncAsk('Alpha admin', 'both', 'merge').title, 'Sync the policy of Alpha admin both ways?');
  assert.equal(syncSummary(ANSWER.sync), '3 added, 1 waiting for review, 9 files at the shared location.');
  assert.equal(syncSummary({ rulesAdded: 0 }), 'Nothing new.');
  assert.equal(syncSummary(null), null);
});

test('K1: a Microsoft sign-in shows the code to type, not the code the server polls with', () => {
  assert.deepEqual(parseDevice({ device: { userCode: 'ABCD-1234', verificationUri: 'https://microsoft.com/devicelogin', expiresIn: 900, interval: 5, message: 'x', deviceCode: 'SECRET' } }), { userCode: 'ABCD-1234', url: 'https://microsoft.com/devicelogin', minutes: 15 });
  for (const raw of [null, {}, { device: {} }, { device: { userCode: 'A', verificationUri: 'javascript:alert(1)' } }]) assert.equal(parseDevice(raw), null);
});
