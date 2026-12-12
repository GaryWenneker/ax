import { useCallback, useEffect, useState } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  DECISION_LABEL, STATUS_LABEL, decisionAsk, decisionsFor, expiryText, otherAddressNote, parseSignIns, signInUrlOf, signInsSummary,
  type Decision, type SignIn, type SignInStatus,
} from '../signInsModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { VirtualItems } from '../ui/VirtualList';

export const SIGN_INS_SECTION = 'access-sign-ins';

const TONE: Record<SignInStatus, 'ok' | 'warn' | 'danger' | undefined> = {
  pending: 'warn', approved: 'ok', delivered: 'ok', denied: 'danger', revoked: 'danger', expired: undefined, unknown: undefined,
};
const STATUS_ICON: Record<SignInStatus, string> = {
  pending: 'watch', approved: 'check', delivered: 'check', denied: 'circle-slash', revoked: 'circle-slash', expired: 'history', unknown: 'question',
};
const DONE: Record<Decision, string> = { approve: 'is approved', deny: 'is denied', revoke: 'is revoked', remove: 'is removed' };
/** A waiting sign-in lasts minutes, so the list is read again while the section is open. */
const REFRESH_MS = 5000;

/** Browser sign-ins of the built-in sign-in for this project: `ax_sign_ins`. */
export function SignInsPanel() {
  const { call, busy, error, environment } = useAccess('ax_sign_ins');
  const toast = useToast();
  const { id: connectionId, url: connectionUrl } = useActiveConnection();
  const [rows, setRows] = useState<SignIn[] | null>(null);
  const [signInUrl, setSignInUrl] = useState('');
  const [ask, setAsk] = useState<Ask | null>(null);
  const [now, setNow] = useState(() => Date.now());

  const refresh = useCallback(async () => {
    const answer = await call({});
    const parsed = parseSignIns(answer);
    if (parsed) {
      setRows(parsed);
      setSignInUrl(signInUrlOf(answer));
      setNow(Date.now());
    }
  }, [call]);
  const note = otherAddressNote(signInUrl, connectionUrl);
  useEffect(() => {
    void refresh();
    // The timed read is quiet: it shows no error and does not block the buttons.
    let current = true;
    const timer = window.setInterval(() => {
      if (document.hidden) return;
      callTool(connectionId, 'ax_sign_ins', {})
        .then((result) => {
          const parsed = result.isError ? null : parseSignIns(result.structuredContent);
          if (current && parsed) {
            setRows(parsed);
            setNow(Date.now());
          }
        })
        .catch(() => undefined);
    }, REFRESH_MS);
    return () => {
      current = false;
      window.clearInterval(timer);
    };
  }, [refresh, connectionId]);

  const decide = async (row: SignIn, decision: Decision) => {
    const parsed = parseSignIns(await call({ action: decision, id: row.id }));
    if (parsed) {
      setRows(parsed);
      setNow(Date.now());
      toast('ok', `The sign-in of ${row.client} ${DONE[decision]} on ${environment}.`);
    } else {
      // Refused: somebody else decided it, or it expired. Show what is true now.
      const fresh = parseSignIns(await call({}));
      if (fresh) setRows(fresh);
    }
  };
  const choose = (row: SignIn, decision: Decision) => {
    const question = decisionAsk(row, decision, environment);
    if (question) setAsk({ ...question, run: () => decide(row, decision) });
    else void decide(row, decision);
  };

  return (
    <section aria-label="Sign-ins">
      <Head
        icon="sign-in"
        title="Sign-ins"
        about={`People who connect a client to ${environment} with the browser sign-in wait until somebody approves them here. A sign-in gives read or read & write access, never the admin grant.`}
        action={<button type="button" className="stg-btn" disabled={busy} onClick={() => void refresh()}><Icon name="refresh" /> Refresh</button>}
      />
      <Problem message={error} />
      {rows && (
        <>
          <p className="stg-panel-about" data-testid="sign-ins-summary">{signInsSummary(rows)}</p>
          {signInUrl && <p className="stg-panel-about" data-testid="sign-ins-address">A client signs in at <code>{signInUrl}</code>.</p>}
          {note && <div className="stg-banner stg-banner--warn" role="note" data-testid="sign-ins-other-address"><Icon name="warning" /><span>{note}</span></div>}
          {rows.length > 0 && (
            <VirtualItems items={rows} what="sign-ins">{(shown) => (<table className="stg-table" data-testid="sign-ins">
              <thead><tr><th scope="col">Client</th><th scope="col">Request ID</th><th scope="col">Access</th><th scope="col">State</th><th scope="col">Expires</th><th scope="col"><span className="sr-only">Decision</span></th></tr></thead>
              <tbody>
                {shown.map((row) => (
                  <tr key={row.id} data-sign-in={row.id}>
                    <th scope="row">{row.client}{row.redirect && <span className="stg-cap-detail"> returns to <code>{row.redirect}</code></span>}</th>
                    <td><code>{row.id}</code></td>
                    <td>{row.access}</td>
                    <td><Badge icon={STATUS_ICON[row.status]} label={STATUS_LABEL[row.status]} tone={TONE[row.status]} /></td>
                    <td>{expiryText(row.expires, now)}</td>
                    <td>
                      <div className="acc-actions">
                        {decisionsFor(row).map((decision) => (
                          <button key={decision} type="button" className={`stg-btn${decision === 'approve' ? ' stg-btn--primary' : decision === 'deny' ? '' : ' stg-btn--danger'}`} disabled={busy} aria-label={`${DECISION_LABEL[decision]} the sign-in of ${row.client}`} onClick={() => choose(row, decision)}>{DECISION_LABEL[decision]}</button>
                        ))}
                      </div>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>)}</VirtualItems>
          )}
          <p className="stg-panel-about">The person who signs in sees a request ID in their browser. Approve a sign-in only when that ID is the one in this list.</p>
        </>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
