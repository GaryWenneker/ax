import { useCallback, useEffect, useId, useState, type FormEvent } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  configFor, parseDevice, parseShare, shareProblem, syncAsk, syncSummary, tokenNote,
  type Direction, type Share, type ShareForm,
} from '../shareModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { UI_LOCALE } from '../locale.ts';

export const SHARE_SECTION = 'policy-share';

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** Sharing policy through OneDrive or a git repository: `ax_policy_share`. */
export function SharePanel() {
  const { call, busy, error, environment } = useAccess('ax_policy_share');
  const toast = useToast();
  const [share, setShare] = useState<Share | null>(null);
  const [form, setForm] = useState<ShareForm | null>(null);
  const [formProblem, setFormProblem] = useState<string | null>(null);
  const [result, setResult] = useState<string | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [device, setDevice] = useState<{ userCode: string; url: string; minutes: number } | null>(null);
  const [clientId, setClientId] = useState('');
  const id = useId();

  const take = useCallback((answer: unknown) => {
    const parsed = parseShare(answer);
    if (parsed) {
      setShare(parsed);
      setForm(parsed.form);
    }
    return parsed;
  }, []);
  const refresh = useCallback(async () => { take(await call({})); }, [call, take]);
  useEffect(() => { void refresh(); }, [refresh]);

  const set = <K extends keyof ShareForm>(key: K, value: ShareForm[K]) => {
    setForm((old) => (old ? { ...old, [key]: value } : old));
    setFormProblem(null);
  };
  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!form) return;
    const problem = shareProblem(form);
    setFormProblem(problem);
    if (problem) return;
    if (take(await call({ action: 'set_config', config: configFor(form) }))) {
      setResult('The share settings were saved.');
      toast('ok', `Saved the share settings of ${environment}.`);
    }
  };
  const sync = (direction: Direction) => {
    if (!share) return;
    const question = syncAsk(environment, direction, share.form.importMode);
    setAsk({
      title: question.title,
      message: question.message,
      label: question.confirm,
      run: async () => {
        const answer = await call({ action: 'sync', direction });
        const summary = syncSummary(isRecord(answer) ? answer.sync : null);
        if (summary) {
          setResult(summary);
          toast('ok', `Synced the policy of ${environment}.`);
        }
        await refresh();
      },
    });
  };

  const signIn = async () => {
    const started = parseDevice(await call({ action: 'ms_start' }));
    if (started) setDevice(started);
  };
  const checkSignIn = async () => {
    const answer = await call({ action: 'ms_poll' });
    if (isRecord(answer) && answer.complete === true) {
      setDevice(null);
      setResult('The server is signed in at Microsoft.');
    } else if (answer !== null) {
      setResult('Microsoft has not confirmed the sign-in yet. Enter the code there, then check again.');
    }
    await refresh();
  };
  const signOut = () => setAsk({
    title: `Sign the server of ${environment} out at Microsoft?`,
    message: 'The stored sign-in is removed from the server machine. Sharing through OneDrive stops for every project on it until somebody signs in again.',
    label: 'Sign out',
    run: async () => {
      if (await call({ action: 'ms_sign_out' }) !== null) setResult('The server is signed out at Microsoft.');
      await refresh();
    },
  });
  const saveClient = async () => {
    if (await call({ action: 'ms_set_client', client_id: clientId.trim() }) !== null) {
      setClientId('');
      setResult('The Microsoft application id was saved.');
      await refresh();
    }
  };

  return (
    <section aria-label="Policy sharing">
      <Head icon="organization" title="Policy sharing" about={`Share the rules, skills and memories of ${environment} with other machines, through OneDrive or a git repository.`} />
      <Problem message={error} />
      {share && form && (
        <>
          <form className="stg-vault-form" onSubmit={(e) => void save(e)} noValidate>
            <label htmlFor={`${id}-provider`}>Share through</label>
            <select id={`${id}-provider`} className="stg-input stg-select" value={form.provider} onChange={(e) => set('provider', e.target.value === 'github' ? 'github' : 'onedrive')}>
              <option value="onedrive">OneDrive</option>
              <option value="github">A git repository</option>
            </select>
            {form.provider === 'onedrive' ? (
              <>
                <label htmlFor={`${id}-url`}>OneDrive share link</label>
                <input id={`${id}-url`} className="stg-input stg-input--mono" type="url" spellCheck={false} autoComplete="off" value={form.shareUrl} onChange={(e) => set('shareUrl', e.target.value)} />
              </>
            ) : (
              <>
                <label htmlFor={`${id}-repo`}>Repository address</label>
                <input id={`${id}-repo`} className="stg-input stg-input--mono" type="text" spellCheck={false} autoComplete="off" value={form.repoUrl} onChange={(e) => set('repoUrl', e.target.value)} />
                <label htmlFor={`${id}-branch`}>Branch</label>
                <input id={`${id}-branch`} className="stg-input stg-input--mono" type="text" spellCheck={false} autoComplete="off" value={form.branch} onChange={(e) => set('branch', e.target.value)} />
                <label htmlFor={`${id}-subpath`}>Folder in the repository</label>
                <input id={`${id}-subpath`} className="stg-input stg-input--mono" type="text" spellCheck={false} autoComplete="off" value={form.subpath} onChange={(e) => set('subpath', e.target.value)} />
                <label htmlFor={`${id}-token`}>Access token</label>
                <input id={`${id}-token`} className="stg-input stg-input--mono" type="password" autoComplete="off" placeholder="Leave empty to keep the stored one" value={form.token} onChange={(e) => set('token', e.target.value)} aria-describedby={`${id}-token-note`} />
                <p className="stg-panel-about stg-form-note" id={`${id}-token-note`} data-testid="share-token">{tokenNote(share.token)} A token is kept in the credential store of the server and is never shown.</p>
                {share.token.set && (
                  <label className="stg-check" htmlFor={`${id}-clear`}>
                    <input id={`${id}-clear`} type="checkbox" checked={form.clearToken} onChange={(e) => set('clearToken', e.target.checked)} />
                    <span>Remove the stored token</span>
                  </label>
                )}
              </>
            )}
            <span className="stg-form-label">Share</span>
            <div className="stg-checks">
              {(['rules', 'skills', 'memory'] as const).map((key) => (
                <label key={key} className="stg-check" htmlFor={`${id}-${key}`}>
                  <input id={`${id}-${key}`} type="checkbox" checked={form[key]} onChange={(e) => set(key, e.target.checked)} />
                  <span>{key === 'memory' ? 'Memories' : key === 'rules' ? 'Rules' : 'Skills'}</span>
                </label>
              ))}
            </div>
            <label htmlFor={`${id}-mode`}>Received items</label>
            <select id={`${id}-mode`} className="stg-input stg-select" value={form.importMode} onChange={(e) => set('importMode', e.target.value === 'force' ? 'force' : e.target.value === 'merge' ? 'merge' : 'review')}>
              <option value="review">Wait for review</option>
              <option value="merge">Merge with what is active</option>
              <option value="force">Overwrite what is active</option>
            </select>
            <label htmlFor={`${id}-minutes`}>Sync every (minutes)</label>
            <input id={`${id}-minutes`} className="stg-input stg-input--num" type="number" min={0} step={1} value={Number.isFinite(form.autoSyncMinutes) ? form.autoSyncMinutes : ''} onChange={(e) => set('autoSyncMinutes', e.target.value === '' ? Number.NaN : Number(e.target.value))} />
            {formProblem && <p className="stg-row-problem" role="alert"><Icon name="error" /> {formProblem}</p>}
            <div className="acc-actions"><button type="submit" className="stg-btn stg-btn--primary" disabled={busy}><Icon name="save" /> Save share settings</button></div>
          </form>

          <h3 className="stg-sub">Sync now</h3>
          <dl className="stg-server" data-testid="share-status">
            <div><dt>Last sync</dt><dd>{share.lastSyncAt ? new Date(share.lastSyncAt).toLocaleString(UI_LOCALE) : 'never'}</dd></div>
            {share.lastError && <div><dt>Last problem</dt><dd><Badge icon="warning" label="failed" tone="warn" /> {share.lastError}</dd></div>}
          </dl>
          <div className="acc-actions">
            <button type="button" className="stg-btn" disabled={busy} onClick={() => sync('pull')}><Icon name="cloud-download" /> Bring in</button>
            <button type="button" className="stg-btn" disabled={busy} onClick={() => sync('push')}><Icon name="cloud-upload" /> Send</button>
            <button type="button" className="stg-btn" disabled={busy} onClick={() => sync('both')}><Icon name="sync" /> Both ways</button>
          </div>
          {result && <div className="stg-result" role="status" data-testid="share-result"><strong>{result}</strong></div>}

          <h3 className="stg-sub">Microsoft sign-in of the server</h3>
          <p className="stg-panel-about">OneDrive needs the server to be signed in at Microsoft. The sign-in is kept on the server machine and is used for every project on it.</p>
          <dl className="stg-server" data-testid="share-microsoft">
            <div><dt>State</dt><dd>{share.microsoft.signedIn ? <>Signed in{share.microsoft.account && <> as <code>{share.microsoft.account}</code></>}</> : 'Not signed in'}</dd></div>
            <div><dt>Application id</dt><dd>{share.microsoft.clientConfigured ? 'Set' : 'Not set: sign-in is not possible yet'}</dd></div>
          </dl>
          {device && (
            <div className="stg-result" role="status" data-testid="share-device">
              <strong>Enter this code at Microsoft: <code>{device.userCode}</code></strong>
              <p className="stg-panel-about">Open <a href={device.url} target="_blank" rel="noreferrer">{device.url}</a>, type the code and sign in with the account that owns the share. The code is valid for {device.minutes} minutes.</p>
              <button type="button" className="stg-btn" disabled={busy} onClick={() => void checkSignIn()}>I have signed in</button>
            </div>
          )}
          <div className="acc-actions">
            {!share.microsoft.signedIn && <button type="button" className="stg-btn" disabled={busy || !share.microsoft.clientConfigured} onClick={() => void signIn()}><Icon name="sign-in" /> Sign in at Microsoft</button>}
            {share.microsoft.signedIn && <button type="button" className="stg-btn" disabled={busy} onClick={signOut}><Icon name="sign-out" /> Sign out</button>}
          </div>
          <div className="stg-vault-form">
            <label htmlFor={`${id}-client`}>Microsoft application id</label>
            <input id={`${id}-client`} className="stg-input stg-input--mono" type="text" spellCheck={false} autoComplete="off" placeholder="Only when your organization uses its own app registration" value={clientId} onChange={(e) => setClientId(e.target.value)} />
            <div className="acc-actions"><button type="button" className="stg-btn" disabled={busy || !clientId.trim()} onClick={() => void saveClient()}>Save application id</button></div>
          </div>
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
