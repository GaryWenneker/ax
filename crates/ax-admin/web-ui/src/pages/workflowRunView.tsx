// A workflow run on the designer's canvas (agent-orchestration-overhaul
// SPEC-10 U5, scenario 5): the graph the run started with, read-only, each
// node coloured by its live state and labelled with it in words, read again
// while the run goes on. Cancel (the run), Approve, Reject and Retry (a node)
// are offered where the state allows them, each with a key and a button; a
// list of the same nodes serves screen readers.
import { useEffect, useId, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import ConfirmDialog from '../components/ConfirmDialog';
import { QueryView } from '../components/QueryView';
import { fitView, zoomAt, type View } from '../forceLayout';
import { useQuery, useStore, useToast } from '../store/hooks';
import { useOnce } from '../useOnce';
import { designEdges, designNodes, type DesignNode } from '../workflowDesign';
import { placeNodes, routeEdge, routePath, type Point } from '../workflowLayout';
import {
  canCancel, isLive, liveStateOf, nodeActions, nodeNote, outputSummary, parseLiveRun, questionAfter, questionGone, reasonCount, reasonOver, stateLabel, stateTone, type LiveNode, type LiveRun, type NodeAction, type RunQuestion,
} from '../workflowRunModel';
import { keptRead } from '../orchestrationModel';
import { StartDialog } from './orchestrationEditors';

const TOOL = 'ax_orchestration';
/** The cadence of the run detail: a live run is read again every 3 seconds, an ended one not. */
const REFRESH_MS = 3_000;
const CANVAS_H = 320;
const MAX_FIT = 1;
const KEYS: Record<NodeAction | 'cancel', string> = { approve: 'A', reject: 'R', retry: 'T', cancel: 'X' };
const ACTION_TEXT: Record<NodeAction, string> = { approve: 'Approve', reject: 'Reject', retry: 'Retry' };

const isTyping = (target: EventTarget | null): boolean =>
  target instanceof HTMLElement && (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName));

/**
 * One workflow run, read again while it goes on; a refused first read shows its error, never an empty
 * graph. A later poll that fails keeps the last read with an alert, so an open question and its typed
 * reason stay (review 10-R10 A1).
 */
export function WorkflowRunView({ id }: { id: string }) {
  const [live, setLive] = useState(true);
  const query = useQuery(TOOL, { action: 'workflowRun', id }, live ? { refreshMs: REFRESH_MS } : {});
  // A poll that fails keeps the last good read (review 10-R10 A1): an ended run does not start polling again.
  const good = useRef<unknown>(null);
  good.current = keptRead(good.current, query.result);
  const run = good.current === null ? null : parseLiveRun(good.current);
  const ended = run !== null && !isLive(run);
  useEffect(() => { setLive(!ended); }, [ended]);
  return (
    <div className="wf-run-scroll">
      <QueryView query={query} what="the workflow run" keepLastRead empty="This workflow run was not found." options={{ isEmpty: (data) => parseLiveRun(data) === null }}>
        {(data) => {
          const parsed = parseLiveRun(data);
          return parsed ? <RunCanvas run={parsed} refetch={query.refetch} /> : null;
        }}
      </QueryView>
    </div>
  );
}

type Asking = RunQuestion | null;

function RunCanvas({ run, refetch }: { run: LiveRun; refetch: () => Promise<unknown> }) {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  const once = useOnce();
  const [selected, setSelected] = useState<string | null>(null);
  const [asking, setAsking] = useState<Asking>(null);
  const [said, setSaid] = useState<{ ok: boolean; text: string } | null>(null);
  // A refused Reject stays open with its reason, and says the refusal in the dialog (review round 5, A2).
  const [rejectRefused, setRejectRefused] = useState<string | null>(null);
  const [view, setView] = useState<View | null>(null);
  const [width, setWidth] = useState(640);
  const wrapRef = useRef<HTMLDivElement>(null);
  const uid = useId();
  const drag = useRef<{ pointer: number; x: number; y: number; view: View; moved: boolean } | null>(null);

  // The graph the run started with; from an older server, the run's nodes alone.
  const designed: DesignNode[] = useMemo(() => (run.definition ? designNodes(run.definition) : []), [run.definition]);
  const shown = useMemo(() => {
    const known = new Map(designed.map((n) => [n.id, n]));
    const extra = run.nodes.filter((n) => !known.has(n.node)).map((n): DesignNode => ({ id: n.node, kind: 'agent', needs: [], when: null, raw: {} } as unknown as DesignNode));
    return [...designed, ...extra];
  }, [designed, run.nodes]);
  const edges = useMemo(() => (run.definition ? designEdges(run.definition) : []), [run.definition]);
  const byId = useMemo(() => new Map(run.nodes.map((n) => [n.node, n])), [run.nodes]);
  const stored = useMemo(() => {
    const out: Record<string, Point> = {};
    const layout = run.definition?.layout;
    if (typeof layout === 'object' && layout !== null && !Array.isArray(layout)) {
      for (const [key, p] of Object.entries(layout as Record<string, unknown>)) {
        const q = p as { x?: unknown; y?: unknown } | null;
        if (q && typeof q.x === 'number' && typeof q.y === 'number') out[key] = { x: q.x, y: q.y };
      }
    }
    return out;
  }, [run.definition]);
  const boxes = useMemo(() => placeNodes(
    shown.map((n) => ({ id: n.id, label: n.id, sub: `${n.kind} · ${stateLabel('approval-required')}` })),
    edges.map((e) => ({ from: e.from, to: e.to, label: e.label })),
    stored,
  ), [shown, edges, stored]);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(([entry]) => { if (entry) setWidth(Math.max(200, Math.floor(entry.contentRect.width))); });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const fitted = useMemo(() => {
    const all = [...boxes.values()];
    if (all.length === 0) return { x: 24, y: 24, k: 1 };
    const b = { minX: Math.min(...all.map((x) => x.x)), minY: Math.min(...all.map((x) => x.y)), maxX: Math.max(...all.map((x) => x.x + x.w)), maxY: Math.max(...all.map((x) => x.y + x.h)) };
    const fit = fitView(b, width, CANVAS_H, 24);
    if (fit.k <= MAX_FIT) return fit;
    return { k: MAX_FIT, x: width / 2 - ((b.minX + b.maxX) / 2) * MAX_FIT, y: CANVAS_H / 2 - ((b.minY + b.maxY) / 2) * MAX_FIT };
  }, [boxes, width]);
  const v = view ?? fitted;

  const focusNode = selected ? byId.get(selected) ?? null : null;
  const allowed = focusNode ? nodeActions(run, focusNode) : [];
  const cancellable = canCancel(run);

  /**
   * Runs one change once; the server's refusal is said beside the canvas and in a toast. The
   * question closes, except a refused Reject: it stays open with the typed reason (review round 5, A2).
   */
  const perform = (args: Record<string, unknown>, done: string) => once.run(async () => {
    let ok = false;
    try {
      const result = await callTool(connection.id, TOOL, args);
      if (result.isError) throw new Error(result.text || 'The environment refused the change');
      ok = true;
      setSaid({ ok: true, text: done });
      setRejectRefused(null);
      toast('ok', result.text || done);
      return true;
    } catch (e) {
      const text = e instanceof Error ? e.message : 'The change was refused';
      setSaid({ ok: false, text });
      setRejectRefused(args.action === 'workflowReject' ? text : null);
      toast('err', text);
      return false;
    } finally {
      setAsking((current) => questionAfter(current, ok));
      store.invalidate([TOOL]);
      await refetch();
    }
  });

  // A question whose action a later read no longer offers closes, and says why (review 10-R4 A4).
  // While its own action is on its way the answer closes it.
  const gone = once.busy ? null : questionGone(run, asking);
  useEffect(() => {
    if (!gone) return;
    setAsking(null);
    setSaid({ ok: true, text: gone });
  }, [gone]);

  const start = (action: NodeAction | 'cancel', node?: string) => {
    if (once.busy) return;
    if (action === 'cancel') { if (cancellable) setAsking({ kind: 'cancel' }); return; }
    if (!node) return;
    const target = byId.get(node);
    if (!target || !nodeActions(run, target).includes(action)) return;
    if (action === 'approve') setAsking({ kind: 'approve', node });
    else if (action === 'reject') { setRejectRefused(null); setAsking({ kind: 'reject', node }); }
    else void perform({ action: 'workflowRetry', id: run.id, node }, `Retried ${node}: a new attempt starts.`);
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (isTyping(event.target) || event.metaKey || event.ctrlKey || event.altKey || asking) return;
    const key = event.key.toUpperCase();
    const handled = (() => {
      if (key === KEYS.cancel && cancellable) { start('cancel'); return true; }
      for (const action of ['approve', 'reject', 'retry'] as const) if (key === KEYS[action] && allowed.includes(action)) { start(action, selected!); return true; }
      if (event.key === '+' || event.key === '=') { setView(zoomAt(v, 1.25, width / 2, CANVAS_H / 2)); return true; }
      if (event.key === '-') { setView(zoomAt(v, 0.8, width / 2, CANVAS_H / 2)); return true; }
      if (event.key === '0') { setView(null); return true; }
      return false;
    })();
    if (handled) event.preventDefault();
  };

  const onPointerDown = (event: ReactPointerEvent<SVGSVGElement>) => {
    if (event.button !== 0) return;
    const nodeEl = (event.target as Element).closest('[data-node-id]');
    if (nodeEl) { setSelected(nodeEl.getAttribute('data-node-id')); return; }
    drag.current = { pointer: event.pointerId, x: event.clientX, y: event.clientY, view: v, moved: false };
  };
  const onPointerMove = (event: ReactPointerEvent<SVGSVGElement>) => {
    const d = drag.current;
    if (!d || d.pointer !== event.pointerId) return;
    const dx = event.clientX - d.x;
    const dy = event.clientY - d.y;
    if (!d.moved && Math.hypot(dx, dy) < 4) return;
    d.moved = true;
    setView({ ...d.view, x: d.view.x + dx, y: d.view.y + dy });
  };
  const onPointerUp = () => { drag.current = null; };

  const key = (k: string) => <kbd className="wf-key" aria-hidden="true">{k}</kbd>;
  const obstacles = [...boxes.values()];
  const counts = run.nodes.reduce<Record<string, number>>((acc, n) => { const s = liveStateOf(n); acc[s] = (acc[s] ?? 0) + 1; return acc; }, {});

  return (
    <div className="wf-designer wf-run" onKeyDown={onKeyDown}>
      <div className="wf-run-head">
        <p className="wf-run-state">
          Run <span className={`wf-run-badge wf-tone--${stateTone(run.state === 'running' ? 'running' : run.state)}`}>{stateLabel(run.state)}</span>
          <span className="hint"> {run.workflowId}{run.version !== null ? ` v${run.version}` : ''} · {Object.entries(counts).map(([s, n]) => `${n} ${stateLabel(s).toLowerCase()}`).join(', ')}</span>
        </p>
        <p className="hint" role="status" aria-live="polite">{isLive(run) ? 'Live: read again every 3 seconds while the run goes on.' : 'The run ended; it is no longer read again.'}</p>
      </div>
      <div className="wf-toolbar" role="toolbar" aria-label="Run actions">
        <button type="button" className="btn btn-secondary btn-sm" disabled={!cancellable || once.busy} aria-busy={once.busy && asking?.kind === 'cancel'}
          aria-keyshortcuts={KEYS.cancel} onClick={() => start('cancel')}>Cancel run {key(KEYS.cancel)}</button>
        <span className="wf-toolbar-sep" aria-hidden="true" />
        <button type="button" className="btn btn-subtle btn-sm" aria-keyshortcuts="+" onClick={() => setView(zoomAt(v, 1.25, width / 2, CANVAS_H / 2))}>Zoom in {key('+')}</button>
        <button type="button" className="btn btn-subtle btn-sm" aria-keyshortcuts="-" onClick={() => setView(zoomAt(v, 0.8, width / 2, CANVAS_H / 2))}>Zoom out {key('-')}</button>
        <button type="button" className="btn btn-subtle btn-sm" aria-keyshortcuts="0" onClick={() => setView(null)}>Fit {key('0')}</button>
      </div>
      {said && (said.ok
        ? <p className="hint wf-run-said" role="status">{said.text}</p>
        : <p className="orch-error wf-run-said" role="alert"><strong>Refused:</strong> {said.text}</p>)}
      <div className="wf-canvas-wrap" ref={wrapRef}>
        <svg className="wf-canvas wf-canvas--run" width={width} height={CANVAS_H} role="group" aria-label="Workflow run canvas"
          onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={onPointerUp}>
          <defs>
            <marker id="wf-run-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M0 0 L10 5 L0 10 z" className="wf-arrow" />
            </marker>
          </defs>
          <rect className="wf-backdrop" x={0} y={0} width={width} height={CANVAS_H} />
          <g transform={`translate(${v.x},${v.y}) scale(${v.k})`}>
            {edges.map((e) => {
              const from = boxes.get(e.from);
              const to = boxes.get(e.to);
              if (!from || !to) return null;
              return (
                <g key={`${e.from}→${e.to}`} className={`wf-edge${e.guarded ? ' wf-edge--guarded' : ''}`} aria-hidden="true">
                  <path d={routePath(routeEdge(from, to, obstacles))} className="wf-edge-line" markerEnd="url(#wf-run-arrow)" />
                </g>
              );
            })}
            {shown.map((n, index) => {
              const b = boxes.get(n.id);
              const state = byId.get(n.id);
              if (!b) return null;
              const live = state ? liveStateOf(state) : 'pending';
              const note = state ? nodeNote(state) : null;
              const max = Math.max(8, Math.floor((b.w - 20) / 5.6));
              const short = note && note.length > max ? `${note.slice(0, max - 1)}…` : note;
              return (
                <g key={n.id} data-node-id={n.id} data-state={live} transform={`translate(${b.x},${b.y})`} role="button" tabIndex={0}
                  aria-pressed={selected === n.id} aria-describedby={note ? `${uid}-${index}-desc` : undefined}
                  className={`wf-node wf-run-node wf-node--${n.kind} wf-tone--${stateTone(live)}${selected === n.id ? ' is-selected' : ''}`}
                  onKeyDown={(event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); setSelected(n.id); } }}>
                  {/* Named by its visible text (each line ends in a space); the whole note is its description. */}
                  {note && <desc id={`${uid}-${index}-desc`}>{note}</desc>}
                  <rect className="wf-focus-ring" x={-5} y={-5} width={b.w + 10} height={b.h + 10} aria-hidden="true" />
                  <rect className="wf-node-box" width={b.w} height={b.h} />
                  <text className="wf-node-id" x={10} y={17}>{`${n.id} `}</text>
                  <text className="wf-run-label" x={10} y={32}>{`${n.kind} · ${stateLabel(live)} `}</text>
                  {short && <text className="wf-node-tags" x={10} y={47}>{short}</text>}
                </g>
              );
            })}
          </g>
        </svg>
      </div>
      <p className="hint wf-help">Select a node (click it, or focus it and press Enter) to see its state and act on it. Keys: A approves and R rejects a node that waits for approval; T retries a failed, blocked or cancelled node; X cancels the run; +, - and 0 zoom.</p>
      <div className="wf-side">
        <NodePanel run={run} node={focusNode} allowed={allowed} busy={once.busy} onAct={(action) => start(action, focusNode?.node)} actionKey={(a) => key(KEYS[a])} />
        <RunList run={run} order={shown.map((n) => n.id)} selected={selected} onSelect={setSelected} />
      </div>
      {asking?.kind === 'cancel' && (
        <ConfirmDialog title={`Cancel this run of ${run.workflowId}?`} message="Its running nodes are stopped and no further node starts. The run ends cancelled."
          confirmLabel="Cancel the run" busy={once.busy}
          onConfirm={() => void perform({ action: 'workflowCancel', id: run.id }, 'The run was cancelled.')} onCancel={() => setAsking(null)} />
      )}
      {asking?.kind === 'approve' && (
        <ConfirmDialog title={`Approve ${asking.node}?`} message="The workflow goes on past this node; an agent node's run starts with the permissions and budget of its agent."
          confirmLabel="Approve" busy={once.busy}
          onConfirm={() => void perform({ action: 'workflowApprove', id: run.id, node: asking.node }, `Approved ${asking.node}.`)} onCancel={() => setAsking(null)} />
      )}
      {asking?.kind === 'reject' && (
        <StartDialog title={`Reject ${asking.node}?`} label="Reject" field="Reason" hint="The node fails with this reason; what needs it is skipped unless it tests that failure."
          count={reasonCount} over={reasonOver} error={rejectRefused}
          onStart={async (reason) => Boolean(await perform({ action: 'workflowReject', id: run.id, node: asking.node, reason }, `Rejected ${asking.node}.`))}
          onClose={() => { setRejectRefused(null); setAsking(null); }} />
      )}
    </div>
  );
}

/** The selected node: its state in words, why, what it produced, and what can be done with it. */
function NodePanel({ run, node, allowed, busy, onAct, actionKey }: {
  run: LiveRun; node: LiveNode | null; allowed: readonly NodeAction[]; busy: boolean;
  onAct: (action: NodeAction) => void; actionKey: (action: NodeAction) => ReactNode;
}) {
  if (!node) {
    return (
      <section className="wf-panel" aria-labelledby="wf-run-panel-title">
        <h3 id="wf-run-panel-title" className="wf-panel-title">Run {run.id.slice(0, 8)}</h3>
        <p className="hint">Select a node to see its state and act on it.</p>
      </section>
    );
  }
  const live = liveStateOf(node);
  const note = nodeNote(node);
  const output = outputSummary(node.output);
  return (
    <section className="wf-panel" aria-labelledby="wf-run-panel-title">
      <h3 id="wf-run-panel-title" className="wf-panel-title">Node {node.node}</h3>
      <dl className="orch-dl">
        <div><dt>State</dt><dd><span className={`wf-run-badge wf-tone--${stateTone(live)}`}>{stateLabel(live)}</span></dd></div>
        {note && <div><dt>{live === 'blocked' ? 'Blocked' : live === 'failed' ? 'Failed' : 'Message'}</dt><dd>{note}</dd></div>}
        {output && <div><dt>Output</dt><dd className="mono">{output}</dd></div>}
        <div><dt>Attempt</dt><dd>{node.attempt}{node.retriesUsed > 0 ? ` (${node.retriesUsed} of its retries used)` : ''}</dd></div>
        {node.runId && <div><dt>Agent run</dt><dd className="mono">{node.runId.slice(0, 8)}</dd></div>}
      </dl>
      <div className="wf-panel-actions" role="group" aria-label={`Actions for ${node.node}`}>
        {allowed.length === 0 && <p className="hint">Nothing to do for this node in its state.</p>}
        {allowed.map((action) => (
          <button key={action} type="button" className={`btn btn-sm ${action === 'reject' ? 'btn-danger-subtle' : 'btn-secondary'}`} disabled={busy} aria-busy={busy}
            aria-keyshortcuts={KEYS[action]} onClick={() => onAct(action)}>
            {ACTION_TEXT[action]} {node.node} {actionKey(action)}
          </button>
        ))}
      </div>
    </section>
  );
}

/** The same nodes as a list, each with its state in words, for screen readers and keyboards. */
function RunList({ run, order, selected, onSelect }: { run: LiveRun; order: readonly string[]; selected: string | null; onSelect: (id: string) => void }) {
  const byId = new Map(run.nodes.map((n) => [n.node, n]));
  return (
    <section className="wf-list" aria-labelledby="wf-run-list-title">
      <h3 id="wf-run-list-title" className="wf-panel-title">Nodes as a list</h3>
      <ul>
        {order.map((id) => {
          const node = byId.get(id);
          const live = node ? liveStateOf(node) : 'pending';
          const note = node ? nodeNote(node) : null;
          const output = node ? outputSummary(node.output) : null;
          return (
            <li key={id}>
              <button type="button" className="btn-reset wf-list-item" aria-pressed={selected === id} onClick={() => onSelect(id)}>
                <span className="mono">{id}</span> <span className={`wf-run-badge wf-tone--${stateTone(live)}`}>{stateLabel(live)}</span>
                {note && <span className="hint"> {note}</span>}
                {output && <span className="hint"> Output: {output}</span>}
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

