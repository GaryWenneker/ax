import { useEffect, useRef, useState } from 'react';
import { startUpdate, updateStatus } from '../api';
import { afterPoll, bannerFor, jobActive, stopPlan, type StopPlan, type UpdateJob, type UpdateStatus } from '../updateModel';
import Icon from '../ui/Icon';
import CopyBlock from './CopyBlock';

const POLL_MS = 1000;
/** How long the page waits for a restarted AX Admin before it says so. */
const RESTART_PATIENCE_MS = 90_000;

interface Props {
  status: UpdateStatus | null;
  /** The version the connected Ax server reports. */
  serverVersion: string;
  /** Called with a fresh status after an update step. */
  onStatus: (status: UpdateStatus) => void;
  /** Set by the footer badge: scroll into view and show again. */
  focus: number;
}

function stepIcon(state: string): string {
  if (state === 'done') return 'check';
  if (state === 'failed') return 'error';
  if (state === 'skipped') return 'warning';
  if (state === 'running') return 'loading';
  return 'circle-large-outline';
}

/** The update banner at the top of every page, with the one-click update. */
export default function UpdateBanner({ status, serverVersion, onStatus, focus }: Props) {
  const banner = bannerFor(status, serverVersion);
  const [job, setJob] = useState<UpdateJob | null>(status && jobActive(status.job) ? status.job : null);
  const [error, setError] = useState<string | null>(null);
  const [hidden, setHidden] = useState(false);
  const [lost, setLost] = useState(false);
  /** Set while the person reads what will be stopped, before the update starts. */
  const [confirm, setConfirm] = useState<StopPlan | null>(null);
  const [checking, setChecking] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  const instance = useRef(status?.instance ?? '');

  // An update started from another window (or before a reload) is followed too.
  useEffect(() => {
    if (status && jobActive(status.job) && !job) {
      instance.current = status.instance;
      setJob(status.job);
    }
  }, [status, job]);

  useEffect(() => {
    if (!focus) return;
    setHidden(false);
    ref.current?.scrollIntoView({ block: 'nearest' });
    ref.current?.focus();
  }, [focus]);

  // Follow a running update until it ends or a new AX Admin answers.
  useEffect(() => {
    if (!job || !jobActive(job)) return;
    let live = true;
    const since = Date.now();
    const tick = async () => {
      const polled = await updateStatus();
      if (!live) return;
      const next = afterPoll(instance.current, polled);
      if (next === 'reload') {
        window.location.reload();
        return;
      }
      if (polled) {
        setJob(polled.job);
        if (next === 'stop') {
          onStatus(polled);
          return;
        }
      } else if (Date.now() - since > RESTART_PATIENCE_MS) {
        setLost(true);
      }
      timer = window.setTimeout(() => void tick(), POLL_MS);
    };
    let timer = window.setTimeout(() => void tick(), POLL_MS);
    return () => {
      live = false;
      window.clearTimeout(timer);
    };
    // Only a new job (or its first state) starts polling.
  }, [job?.state === 'running' || job?.state === 'restarting']);

  if (!banner || (hidden && !job)) return null;

  const ask = async () => {
    setError(null);
    setChecking(true);
    const fresh = await updateStatus(false, true);
    setChecking(false);
    setConfirm(stopPlan(fresh?.processes ?? []));
  };

  const run = async () => {
    setConfirm(null);
    setError(null);
    instance.current = status?.instance ?? '';
    try {
      setJob(await startUpdate(serverVersion));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  const busy = !!job && jobActive(job);
  return (
    <div ref={ref} tabIndex={-1} className="update-bar update-bar--release" role="region" aria-label="Update available" data-testid="update-banner">
      <Icon name="arrow-circle-up" />
      <div className="update-body">
        <strong className="update-headline">{banner.headline}</strong>
        <span className="update-detail">{banner.detail}</span>
        {banner.remote && (
          <div className="update-remote">
            <span>The Ax server you are connected to runs {banner.remote.version} on another computer. Update it there, then restart <code>ax mcp remote serve</code>:</span>
            <CopyBlock label="macOS and Linux" value={banner.remote.command} shell />
            <CopyBlock label="Windows (PowerShell)" value={banner.remote.commandWindows} shell />
          </div>
        )}
        {confirm && !job?.steps.length && (
          <div className="update-confirm" data-testid="update-confirm">
            <strong>Before the update</strong>
            {confirm.restarted.length > 0 && (
              <>
                <span>These ax processes are stopped and started again with the same command line:</span>
                <ul className="update-procs">
                  {/* fixed-list: the few ax processes of this computer */}
                  {confirm.restarted.map((p) => <li key={p}><code>{p}</code></li>)}
                </ul>
              </>
            )}
            {confirm.editors.length > 0 && (
              <>
                <span>These MCP servers of editors or agents are stopped. Reload the editor or agent afterwards; its next call starts the new ax:</span>
                <ul className="update-procs">
                  {/* fixed-list: the few ax processes of this computer */}
                  {confirm.editors.map((p) => <li key={p}><code>{p}</code></li>)}
                </ul>
              </>
            )}
            {confirm.waited.length > 0 && (
              <>
                <span>Short calls that are waited for (a few seconds at most):</span>
                <ul className="update-procs">
                  {/* fixed-list: the few ax processes of this computer */}
                  {confirm.waited.map((p) => <li key={p}><code>{p}</code></li>)}
                </ul>
              </>
            )}
            {confirm.restarted.length + confirm.editors.length + confirm.waited.length === 0 && <span>No other ax process runs these programs.</span>}
            <span>AX Admin restarts itself last; this page reconnects by itself.</span>
            <div className="update-actions">
              <button type="button" className="btn btn-sm" onClick={() => void run()}>Stop, update and restart</button>
              <button type="button" className="btn btn-sm btn-subtle" onClick={() => setConfirm(null)}>Cancel</button>
            </div>
          </div>
        )}
        {job && job.state !== 'idle' && (
          <div className="update-progress" aria-live="polite">
            <ol className="update-steps">
              {/* fixed-list: the at most five steps of one update */}
              {job.steps.map((step) => (
                <li key={step.id} className={`update-step update-step--${step.state}`}>
                  <Icon name={stepIcon(step.state)} className={step.state === 'running' ? 'codicon-modifier-spin' : ''} />
                  <span>{step.label}</span>
                  {step.detail && <span className="update-step-detail">{step.detail}</span>}
                </li>
              ))}
            </ol>
            {job.message && <p className={`update-message update-message--${job.state}`} role={job.state === 'failed' ? 'alert' : 'status'}>{job.message}</p>}
            {lost && <p className="update-message update-message--failed" role="alert">AX Admin has not come back yet. Start it again by hand; its output is in the logs folder of its home (~/.ax-admin/logs).</p>}
            {job.state === 'failed' && job.log.length > 0 && (
              <details className="update-log">
                <summary>Installer output</summary>
                <CopyBlock label="Installer output" value={job.log.join('\n')} language="plaintext" />
              </details>
            )}
          </div>
        )}
        {error && <p className="update-message update-message--failed" role="alert">{error}</p>}
      </div>
      <div className="update-actions">
        {banner.canUpdate && job?.state !== 'done' && (
          <button type="button" className="btn btn-sm" disabled={busy || checking || !!confirm} onClick={() => void ask()}>
            {busy ? (job?.state === 'restarting' ? 'Restarting…' : 'Updating…') : job?.state === 'failed' ? 'Try again' : 'Update ax and AX Admin'}
          </button>
        )}
        {banner.notes && (
          <a className="btn btn-sm btn-secondary" href={banner.notes} target="_blank" rel="noreferrer noopener">
            Release notes <Icon name="link-external" />
          </a>
        )}
        {!busy && (
          <button type="button" className="btn btn-sm btn-subtle" onClick={() => setHidden(true)} aria-label="Hide until the next page load">Later</button>
        )}
      </div>
    </div>
  );
}
