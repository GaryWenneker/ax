// What the Status section knows about the server process without React:
// how an `ax_server` answer reads and what is asked before a stop.

export interface ServerFacts {
  /** The server can be stopped through this connection. */
  canStop: boolean;
  /** How many projects the server serves. */
  projects: number;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);

/** Reads a `status` answer. `null` when it is not one. */
export function parseServer(raw: unknown): ServerFacts | null {
  if (!isRecord(raw) || !('canStop' in raw)) return null;
  const projects = typeof raw.projects === 'number' && Number.isInteger(raw.projects) && raw.projects >= 0 ? raw.projects : 0;
  return { canStop: raw.canStop === true, projects };
}

/** The question before a stop: it says who is cut off and that it does not come back. */
export function stopAsk(environment: string, projects: number): { title: string; message: string; confirm: string } {
  const scope = projects > 1 ? `, for all ${projects} projects it serves and for every connected agent` : ', for every connected agent';
  return {
    title: `Stop the server of ${environment}?`,
    message: `The whole server stops${scope}. ax-admin loses this connection and cannot start the server again: somebody has to start it on the machine itself.`,
    confirm: 'Stop the server',
  };
}

/** Whether an answer says the server is stopping. */
export function stopped(raw: unknown): boolean {
  return isRecord(raw) && raw.stopping === true;
}
