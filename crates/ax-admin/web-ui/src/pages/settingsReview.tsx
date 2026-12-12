import { useCallback, useEffect, useState } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  approveArgs, approveAsk, effectLabel, parseInvalid, parseItem, parseQueue, queueSummary, rejectArgs, rejectAsk,
  type InvalidRow, type ReviewItem, type ReviewRow,
} from '../reviewModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import Code from '../components/Code';
import { VirtualItems } from '../ui/VirtualList';

export const REVIEW_SECTION = 'policy-review';

/** Rules and skills that were received and wait for a decision: `ax_policy_review`. */
export function ReviewPanel() {
  const { call, busy, error, environment } = useAccess('ax_policy_review');
  const toast = useToast();
  const [rows, setRows] = useState<ReviewRow[] | null>(null);
  const [item, setItem] = useState<ReviewItem | null>(null);
  const [invalid, setInvalid] = useState<InvalidRow[]>([]);
  const [ask, setAsk] = useState<Ask | null>(null);

  const refresh = useCallback(async (args: Record<string, unknown> = {}) => {
    const answer = await call(args);
    if (answer === null) return false;
    const parsed = parseQueue(answer);
    if (parsed) setRows(parsed);
    setInvalid(parseInvalid(answer));
    return true;
  }, [call]);
  useEffect(() => { void refresh(); }, [refresh]);

  const open = async (row: ReviewRow) => {
    const parsed = parseItem(await call({ action: 'show', id: row.id, kind: row.kind }));
    // An item that is gone or changed: show the queue as it is now.
    if (parsed) setItem(parsed);
    else void refresh();
  };
  const decide = (target: ReviewItem, approve: boolean) => {
    const question = approve ? approveAsk(environment, target) : rejectAsk(environment, target);
    setAsk({
      title: question.title,
      message: question.message,
      label: question.confirm,
      run: async () => {
        const done = await refresh(approve ? approveArgs(target) : rejectArgs(target));
        if (done) {
          setItem(null);
          toast('ok', `${approve ? 'Approved' : 'Rejected'} the ${target.kind} ${target.id} on ${environment}.`);
        }
      },
    });
  };

  return (
    <section aria-label="Review">
      <Head icon="checklist" title="Review" about={`Rules and skills that ${environment} received from a replication Primary or a policy pack. They reach agents only after somebody approves them here.`} />
      <Problem message={error} />
      {rows && !item && (
        <>
          <p className="stg-panel-about" data-testid="review-summary">{queueSummary(rows)}</p>
          {rows.length > 0 && (
            <VirtualItems items={rows} what="items">{(shown) => (<table className="stg-table" data-testid="review-queue">
              <thead><tr><th scope="col">Item</th><th scope="col">From</th><th scope="col">Effect</th><th scope="col"><span className="sr-only">Actions</span></th></tr></thead>
              <tbody>
                {shown.map((row) => {
                  const effect = effectLabel(row.effect);
                  return (
                    <tr key={`${row.kind}:${row.id}`}>
                      <th scope="row"><span className="stg-cap-detail">{row.kind}</span> <code>{row.id}</code></th>
                      <td>{row.origin || <span className="stg-cap-detail">not recorded</span>}</td>
                      <td><Badge icon={row.effect === 'replacement' ? 'replace' : 'circle-outline'} label={effect.label} tone={effect.tone} /></td>
                      <td className="stg-row-actions"><button type="button" className="stg-btn" disabled={busy} onClick={() => void open(row)} aria-label={`Review the ${row.kind} ${row.id}`}><Icon name="eye" /> Review</button></td>
                    </tr>
                  );
                })}
              </tbody>
            </table>)}</VirtualItems>
          )}
          {invalid.length > 0 && (
            <div className="stg-banner stg-banner--warn" role="alert" data-testid="review-invalid">
              <Icon name="warning" />
              <span>
                {invalid.length === 1 ? 'One received file is not a valid rule or skill and cannot be reviewed:' : `${invalid.length} received files are not valid rules or skills and cannot be reviewed:`}
                {invalid.map((row) => <span key={`${row.kind}:${row.id}`} className="stg-invalid"><code>{row.id}</code> ({row.kind}): {row.error}</span>)}
              </span>
            </div>
          )}
        </>
      )}
      {item && (() => {
        const effect = effectLabel(item.effect);
        return (
          <div data-testid="review-item">
            <div className="stg-review-head">
              <button type="button" className="stg-btn" onClick={() => setItem(null)}><Icon name="arrow-left" /> Back to the queue</button>
              <span><span className="stg-cap-detail">{item.kind}</span> <code>{item.id}</code> <Badge icon="circle-outline" label={effect.label} tone={effect.tone} /></span>
            </div>
            <p className="stg-panel-about">{effect.about} {item.origin && <>Received from: {item.origin}.</>}</p>
            {item.changedFields.length > 0 && <p className="stg-panel-about">Differs in: {item.changedFields.map((field) => <span key={field} className="chip mono">{field}</span>)}</p>}
            <div className={`stg-review-texts${item.current === null ? ' stg-review-texts--one' : ''}`}>
              {item.current !== null && (
                <div>
                  <h3 className="stg-sub">Active now</h3>
                  <Code className="stg-review-text" data-testid="review-current" tabIndex={0} text={item.current} language="markdown" />
                </div>
              )}
              <div>
                <h3 className="stg-sub">Received</h3>
                <Code className="stg-review-text" data-testid="review-incoming" tabIndex={0} text={item.incoming} language="markdown" />
              </div>
            </div>
            <div className="acc-actions">
              <button type="button" className="stg-btn stg-btn--primary" disabled={busy} onClick={() => decide(item, true)}><Icon name="check" /> Approve</button>
              <button type="button" className="stg-btn" disabled={busy} onClick={() => decide(item, false)}><Icon name="close" /> Reject</button>
            </div>
            <p className="stg-panel-about">The decision is sent with these two texts. When either changed on the server in the meantime, it is refused and you see the new version.</p>
          </div>
        );
      })()}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
