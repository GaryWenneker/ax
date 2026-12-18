import { useEffect, useMemo, useSyncExternalStore } from 'react';
import { useActiveConnection } from '../activeConnection';
import { callTool } from '../api';
import { sessionDetailFrom, sessionListFrom } from '../memoryModel';
import { SESSIONS_LIST_ARGS, listedSessionNames, needsSessionLookup, resolveSessionName, sessionNameFromDetail } from '../sessionLinkModel';
import { useQuery } from '../store/hooks';
import Icon from '../ui/Icon';
import type { OpenLink } from '../openLinkModel';

// Names looked up per session id, shared by every link on every page. A lookup reads the
// session once (`ax_sessions get`), at most a few at a time, and is kept for the page's life.
const looked = new Map<string, string | null>();
/** The IDE link a looked-up session carries (F-038), by the same key. */
const lookedLinks = new Map<string, OpenLink | null>();
const lookedIds = new Map<string, Set<string>>();
const queue: { connection: string; id: string }[] = [];
const listeners = new Set<() => void>();
let version = 0;
let running = 0;
const PARALLEL = 3;

const keyOf = (connection: string, id: string) => `${connection}\u0000${id}`;

function notify() {
  version += 1;
  for (const listener of listeners) listener();
}

function idsOf(connection: string): Set<string> {
  let ids = lookedIds.get(connection);
  if (!ids) { ids = new Set(); lookedIds.set(connection, ids); }
  return ids;
}

function pump() {
  while (running < PARALLEL && queue.length > 0) {
    const job = queue.shift()!;
    running += 1;
    void callTool(job.connection, 'ax_sessions', { action: 'get', id: job.id })
      .then((result) => {
        if (result.isError) return null;
        const detail = sessionDetailFrom(result.structuredContent);
        if (!detail) return null;
        lookedLinks.set(keyOf(job.connection, job.id), detail.session.openLink);
        return sessionNameFromDetail({
          objective: detail.session.objective,
          title: detail.session.title,
          requests: detail.turns.map((t) => ({ at: t.startedAt, text: t.summary })),
          agent: detail.session.agent,
          source: detail.session.source,
          createdAt: detail.session.createdAt,
        });
      })
      .catch(() => null)
      .then((name) => {
        looked.set(keyOf(job.connection, job.id), name);
        running -= 1;
        notify();
        pump();
      });
  }
}

function lookUp(connection: string, id: string) {
  const ids = idsOf(connection);
  if (ids.has(id)) return;
  ids.add(id);
  queue.push({ connection, id });
  pump();
}

const subscribe = (listener: () => void) => { listeners.add(listener); return () => listeners.delete(listener); };
const snapshot = () => version;

/**
 * The name of a session for a link: the session list's name, else `hint` (a name
 * the page already holds), else a name looked up by id (batched and cached), else
 * "Session". `named` is false while no name is known.
 */
export function useSessionName(id: string, hint?: string | null): { name: string; named: boolean; link: OpenLink | null } {
  const connection = useActiveConnection();
  useSyncExternalStore(subscribe, snapshot);
  const list = useQuery('ax_sessions', SESSIONS_LIST_ARGS, { maxAgeMs: 60_000 });
  const sessions = useMemo(() => (list.result && !list.result.isError ? sessionListFrom(list.result.structuredContent).sessions : []), [list.result]);
  const listed = useMemo(() => listedSessionNames(sessions), [sessions]);
  const ask = !list.loading && needsSessionLookup(id, { listed, hint }, idsOf(connection.id));
  useEffect(() => { if (ask) lookUp(connection.id, id); }, [ask, connection.id, id]);
  const link = sessions.find((s) => s.id === id)?.openLink ?? lookedLinks.get(keyOf(connection.id, id)) ?? null;
  return { ...resolveSessionName(id, { listed, hint, fetched: looked.get(keyOf(connection.id, id)) ?? null }), link };
}

/**
 * A session shown by its name, with its short id beside it (the full id in the
 * tooltip): the one way AX Admin shows a session id. With `onOpen` it is a link
 * that opens the session; without, plain text.
 */
export default function SessionLink({ id, hint, link, onOpen, action = 'Open session', max = 64, className }: {
  id: string;
  /** A name the page already holds, such as a History chat's title. */
  hint?: string | null;
  /** The IDE link the page already knows for this chat (History); else the session list's. */
  link?: OpenLink | null;
  onOpen?: (() => void) | null;
  /** What a click does, for the accessible name: "Open session" unless the page says otherwise. */
  action?: string;
  /** Characters of the name shown; the rest is in the tooltip. */
  max?: number;
  className?: string;
}) {
  const { name, named, link: known } = useSessionName(id, hint);
  const open = link ?? known;
  const shown = name.length > max ? `${name.slice(0, max - 1).trimEnd()}…` : name;
  // A `session_01…` id of another client reads by what follows its prefix.
  const bare = id.replace(/^session_/, '');
  const shortId = bare.length > 8 ? bare.slice(0, 8) : bare;
  const title = `${named ? `${name}\n` : ''}${action === 'Open session' ? '' : `${action}\n`}Session ${id}`;
  const body = (
    <>
      <Icon name="comment-discussion" className="session-link-icon" />
      <span className="session-link-name">{shown}</span>
      <span className="session-link-id mono">{shortId}</span>
    </>
  );
  const cls = `session-link${named ? '' : ' session-link--unnamed'}${className ? ` ${className}` : ''}`;
  const badge = !onOpen ? <span className={cls} title={title} data-session={id}>{body}</span> : (
    <button type="button" className={`${cls} session-link--button`} title={title} data-session={id} aria-label={`${action} ${named ? name : id}`} onClick={(ev) => { ev.stopPropagation(); onOpen(); }}>
      {body}
    </button>
  );
  if (!open) return badge;
  // Where the vendor has a link scheme, the chat opens in its IDE from beside the badge (F-038).
  return (
    <span className="session-link-group">
      {badge}
      <a className="session-link-ide" href={open.url} title={`Open this chat in ${open.ide}`} aria-label={`Open ${named ? name : `session ${id}`} in ${open.ide}`} data-testid="session-open-ide" onClick={(ev) => ev.stopPropagation()}>
        <Icon name="link-external" />
      </a>
    </span>
  );
}
