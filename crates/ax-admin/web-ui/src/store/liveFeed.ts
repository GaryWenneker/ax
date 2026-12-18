/**
 * Live data from ax, pushed: the server says which parts of its data changed (`/api/remote/events`,
 * Server-Sent Events) the moment they are written, and the page reads again exactly the queries on
 * screen that show those parts. No timer asks "anything new?"; while the feed is connected the
 * per-query refresh timers are off too (`useLiveFeedUp`). When the feed is down (an older ax, a
 * network break) the timers a query set itself come back until it reconnects.
 */
import { useEffect, useSyncExternalStore } from 'react';
import type { QueryStore } from './queryStore';

export type LiveTopic = 'usage' | 'history' | 'graph' | 'memory' | 'policy' | 'settings' | 'global' | 'tracker';
export const LIVE_TOPICS: readonly LiveTopic[] = ['usage', 'history', 'graph', 'memory', 'policy', 'settings', 'global', 'tracker'];

/**
 * Tools that compute something heavy, or answer what the user typed: they are read again only when
 * the user asks, never because data changed under them.
 */
const NOT_LIVE = /^ax_(answer$|ask|report|insights|explore|context|index|sync|neural_|impact|path|cycles|ship|guard|preflight|search|node|callers|callees|affected|diagnostics|lsp|policy_capture|remember|expand|stash)/;

/** Which topics each tool shows. A tool not listed here, and not heavy, follows every topic. */
const TOOL_TOPICS: readonly [RegExp, readonly LiveTopic[]][] = [
  [/^ax_(logs|cost|budget|tool_economics|optimization_advice|cache_status|usage)/, ['usage', 'settings']],
  [/^ax_(sessions?|turn|work)/, ['usage', 'history', 'memory']],
  // Chats and turns are written to usage.db, which reports `usage`; the project history store reports `history`.
  [/^ax_history/, ['history', 'usage']],
  [/^ax_durable/, ['history']],
  // Work tracker writes touch `.ax/tracker.stamp`, which the feed reports as `tracker` and `history`.
  [/^ax_track\b/, ['tracker', 'history']],
  [/^ax_(memory|recall|project_memory|artifact|notes|intel)/, ['memory', 'history']],
  [/^ax_(rules|skill|agents|policy|spec|global_policy|plugins)/, ['policy', 'global']],
  [/^ax_(files|symbol|architecture|graph)/, ['graph']],
  [/^ax_status/, ['graph', 'usage', 'memory', 'policy', 'settings']],
  [/^ax_settings/, ['settings', 'global']],
];

/** Whether a query of `tool` shows data of any of `topics`. */
export function toolFollows(tool: string, topics: readonly string[]): boolean {
  if (tool === 'ax_answer') return true; // the answer model's job list, not an answer: it follows everything
  if (NOT_LIVE.test(tool)) return false;
  const entry = TOOL_TOPICS.find(([re]) => re.test(tool));
  return entry ? entry[1].some((t) => topics.includes(t)) : topics.length > 0;
}

/** Parses one `change` event: `{"topics":["usage"],"at":…}`. Unknown topics are kept: a newer ax may add some. */
export function parseChange(data: string): string[] | null {
  try {
    const raw = JSON.parse(data) as { topics?: unknown };
    if (!Array.isArray(raw.topics)) return null;
    const topics = raw.topics.filter((t): t is string => typeof t === 'string');
    return topics.length > 0 ? topics : null;
  } catch {
    return null;
  }
}

// Whether the feed of the shown environment is up; queries switch their own timers off while it is.
let up = false;
const listeners = new Set<() => void>();
function setUp(next: boolean) {
  if (up === next) return;
  up = next;
  for (const l of listeners) l();
}
export function useLiveFeedUp(): boolean {
  return useSyncExternalStore((l) => { listeners.add(l); return () => listeners.delete(l); }, () => up);
}

/** Connects the page to the environment's live changes for as long as it shows that environment. */
export function useLiveFeed(store: QueryStore | null, connectionId: string | null): void {
  useEffect(() => {
    if (!store || !connectionId || typeof EventSource === 'undefined') return undefined;
    let source: EventSource | null = null;
    let retry: number | undefined;
    let closed = false;
    let wait = 1000;
    const open = () => {
      source = new EventSource(`/api/remote/events?connection=${encodeURIComponent(connectionId)}`);
      source.addEventListener('ready', () => {
        wait = 1000;
        // Whatever changed while the feed was down is read once now.
        if (!up) store.refreshLive(() => true);
        setUp(true);
      });
      source.addEventListener('change', (e) => {
        const topics = parseChange((e as MessageEvent<string>).data);
        if (topics) store.refreshLive((tool) => toolFollows(tool, topics));
      });
      source.onerror = () => {
        source?.close();
        setUp(false);
        if (closed) return;
        retry = window.setTimeout(open, wait);
        wait = Math.min(wait * 2, 30_000);
      };
    };
    open();
    return () => {
      closed = true;
      window.clearTimeout(retry);
      source?.close();
      setUp(false);
    };
  }, [store, connectionId]);
}
