import { useCallback, useEffect, useState } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import { bannerJobs, jobLine, parseJobs, type ModelJob } from '../answerModel';
import Icon from '../ui/Icon';
import { useVirtualItems } from '../ui/VirtualList';
import { ANSWER_TOOL } from './ModelAnswer';
import '../styles/pages/model-jobs.css';

const POLL_MS = 2_000;
/** After an error (an older server), ask again much later. */
const BACKOFF_MS = 60_000;

/**
 * An agent's preflight that needs ax's local model longer, as a banner on every
 * page: Wait, or Go on without it (the agent then gets the standard preflight).
 * When the model finishes first, the job leaves the list, and with it the question.
 * Answers are not shown here: a chat shows its own writing indicator and Stop.
 */
export default function ModelJobs() {
  const { id: connectionId } = useActiveConnection();
  const [jobs, setJobs] = useState<ModelJob[]>([]);
  const [waiting, setWaiting] = useState<ReadonlySet<string>>(new Set());
  const [busy, setBusy] = useState<string | null>(null);

  const load = useCallback(async (): Promise<boolean> => {
    try {
      const result = await callTool(connectionId, ANSWER_TOOL, { action: 'jobs' });
      if (result.isError) return false;
      setJobs(bannerJobs(parseJobs(result.structuredContent)));
      return true;
    } catch {
      return false;
    }
  }, [connectionId]);

  // Read every 2 s while the page is visible.
  useEffect(() => {
    let live = true;
    let timer: number | null = null;
    const tick = async () => {
      let ok = true;
      if (document.visibilityState === 'visible') ok = await load();
      if (live) timer = window.setTimeout(() => void tick(), ok ? POLL_MS : BACKOFF_MS);
    };
    void tick();
    const shown = () => { if (document.visibilityState === 'visible') void load(); };
    document.addEventListener('visibilitychange', shown);
    return () => { live = false; if (timer !== null) window.clearTimeout(timer); document.removeEventListener('visibilitychange', shown); };
  }, [load]);

  const act = async (job: ModelJob, args: Record<string, unknown>) => {
    setBusy(job.job);
    try {
      await callTool(connectionId, ANSWER_TOOL, args);
      if (args.choice === 'wait') setWaiting((w) => new Set(w).add(job.job));
      await load();
    } catch {
      // The next read shows the state.
    } finally {
      setBusy(null);
    }
  };

  const grow = useVirtualItems(jobs);
  if (jobs.length === 0) return null;
  return (
    <div className="model-jobs" role="status" aria-live="polite" data-testid="model-jobs">
      <ul {...grow.box}>
        {grow.shown.map((j) => (
          <li key={j.job} className="model-job" data-kind={j.kind}>
            <Icon name="loading" className="model-job-spin" />
            <span className="model-job-text">{jobLine(j)} <span className="hint">{Math.floor(j.elapsedMs / 1000)}s</span></span>
            {j.kind === 'preflight' ? (
              <>
                {j.waiting || waiting.has(j.job)
                  ? <span className="hint">Waiting for the model…</span>
                  : <button type="button" className="btn btn-sm" disabled={busy === j.job} onClick={() => void act(j, { action: 'choose', job: j.job, choice: 'wait' })}>Wait</button>}
                <button type="button" className="btn btn-subtle btn-sm" disabled={busy === j.job} onClick={() => void act(j, { action: 'choose', job: j.job, choice: 'skip' })}>Go on without it</button>
              </>
            ) : (
              <button type="button" className="btn btn-subtle btn-sm" disabled={busy === j.job} onClick={() => void act(j, { action: 'cancel', job: j.job })}><Icon name="debug-stop" /> Stop</button>
            )}
          </li>
        ))}
      </ul>
    </div>
  );
}
