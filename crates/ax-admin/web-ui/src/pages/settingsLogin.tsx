import { useCallback, useEffect, useState } from 'react';
import ConfirmDialog from '../components/ConfirmDialog';
import { loginSummary, memberAsk, parseLogin, passkeyAsk, seen, sessionAsk, type Login, type Question } from '../loginModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { VirtualItems } from '../ui/VirtualList';
import { UI_LOCALE } from '../locale.ts';

export const LOGIN_SECTION = 'login-sessions';

/** Who is signed in to the Command Center of that machine: `ax_login`. */
export function LoginPanel() {
  const { call, busy, error, environment } = useAccess('ax_login');
  const toast = useToast();
  const [login, setLogin] = useState<Login | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);

  const apply = useCallback(async (args: Record<string, unknown>, done?: string) => {
    const parsed = parseLogin(await call(args));
    if (!parsed) return;
    setLogin(parsed);
    if (done) toast('ok', done);
  }, [call, toast]);
  useEffect(() => { void apply({}); }, [apply]);

  const confirm = (question: Question, args: Record<string, unknown>, done: string) =>
    setAsk({ title: question.title, message: question.message, label: question.confirm, run: () => apply(args, done) });
  const now = Date.now();

  return (
    <section aria-label="Command Center sign-ins">
      <Head icon="account" title="Command Center sign-ins" about={`Who is signed in to the Command Center on the machine of ${environment}, and which passkeys exist there.`} />
      <Problem message={error} />
      {login && (
        <>
          <p className="stg-panel-about" data-testid="login-summary">{loginSummary(login)}</p>
          {login.sessions.length > 0 && (
            <>
              <h3 className="stg-sub">Sessions</h3>
              <VirtualItems items={login.sessions} what="sessions">{(shown) => (<table className="stg-table" data-testid="login-sessions">
                <thead><tr><th scope="col">Member</th><th scope="col">Last used</th><th scope="col">Ends</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
                <tbody>
                  {shown.map((session) => (
                    <tr key={session.id}>
                      <th scope="row">{session.member}</th>
                      <td>{seen(session.lastSeen, now)}</td>
                      <td>{session.expires > 0 ? new Date(session.expires * 1000).toLocaleString(UI_LOCALE) : 'unknown'}</td>
                      <td className="stg-row-actions">
                        <button type="button" className="stg-btn" disabled={busy} onClick={() => confirm(sessionAsk(session), { action: 'revoke_session', id: session.id }, `Ended a session of ${session.member}.`)} aria-label={`End this session of ${session.member}`}><Icon name="sign-out" /> End</button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>)}</VirtualItems>
              <div className="acc-actions">
                {login.members.map((member) => (
                  <button key={member.id} type="button" className="stg-btn" disabled={busy} onClick={() => confirm(memberAsk(member), { action: 'revoke_member_sessions', member_id: member.id }, `Signed ${member.name} out everywhere.`)}>
                    Sign {member.name} out everywhere
                  </button>
                ))}
              </div>
            </>
          )}
          <h3 className="stg-sub">Passkeys</h3>
          {login.passkeys.length === 0 ? <p className="stg-panel-about">No passkey is registered.</p> : (
            <VirtualItems items={login.passkeys} what="passkeys">{(shown) => (<table className="stg-table" data-testid="login-passkeys">
              <thead><tr><th scope="col">Passkey</th><th scope="col">Member</th><th scope="col">Added</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {shown.map((passkey) => (
                  <tr key={passkey.id}>
                    <th scope="row">{passkey.label}</th>
                    <td>{passkey.member}</td>
                    <td>{passkey.created || 'unknown'}</td>
                    <td className="stg-row-actions">
                      <button type="button" className="stg-btn" disabled={busy} onClick={() => confirm(passkeyAsk(passkey), { action: 'revoke_passkey', id: passkey.id }, `Removed the passkey ${passkey.label}.`)} aria-label={`Remove the passkey ${passkey.label}`}><Icon name="trash" /> Remove</button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>)}</VirtualItems>
          )}
          <p className="stg-panel-about">A passkey is bound to the address of the Command Center, so a new one is added there, not here. The last way an owner can sign in is never removed.</p>
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
