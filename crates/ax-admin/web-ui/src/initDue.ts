// Run the `ax init` a newer ax asks for, from the banner or from a row of Environments.
import { initJob, startInit } from './api';
import { dueRequest } from './environmentsModel';

/** Fired after an `ax init` from here ended, so every list reads the projects again. */
export const INIT_DUE_CHANGED = 'ax-admin:init-due-changed';
const POLL_MS = 500;

/** Runs it and waits for the end; throws with the reason when it failed. */
export async function runDueInit(folder: string): Promise<void> {
  try {
    let job = await startInit(dueRequest(folder));
    while (job.state === 'running') {
      await new Promise((done) => window.setTimeout(done, POLL_MS));
      job = await initJob(job.id, job.next);
    }
    if (job.state === 'failed') throw new Error(job.error ?? 'ax init failed');
  } finally {
    window.dispatchEvent(new Event(INIT_DUE_CHANGED));
  }
}
