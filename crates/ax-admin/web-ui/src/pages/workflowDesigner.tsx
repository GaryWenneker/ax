// The workflow designer (agent-orchestration-overhaul SPEC-10 U1, U2, U4): an
// SVG canvas with pointer events on the architecture page's pan and zoom, a
// palette, a configuration panel, a dependency view, a list view of the same
// graph for screen readers, and the problems of the last check on their node
// or edge. Every action has a focusable control and a key. Live run states
// on the canvas come later (SPEC-10 part 2).
import { createContext, useCallback, useContext, useEffect, useId, useMemo, useRef, useState, type FocusEvent as ReactFocusEvent, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent, type ReactNode } from 'react';
import { fitView, zoomAt, type View } from '../viewport';
import Icon from '../ui/Icon';
import {
  addNode, connect, designEdges, designNodes, GUARD_OPS, guardMode, guardOp, guardValueProblem, guardValueText, moveNode, nodeSummary, outputFields, problemText, readGuardValue, related, removeEdge, removeNode, renameNode,
  setGuard, setNodeField, withLayout, type DesignNode, type Guard, type GuardMode, type NodeKind, type Problem, type WorkflowDoc,
} from '../workflowDesign';
import { autoLayout, labelWidth, placeNodes, routeEdge, routeMiddle, routePath, type Point } from '../workflowLayout';

export type Selection = { type: 'node'; id: string } | { type: 'edge'; from: string; to: string } | null;

const KIND_KEYS: Record<NodeKind, string> = { agent: 'a', approval: 'p', wait: 'w' };
const KIND_TEXT: Record<NodeKind, string> = { agent: 'Agent', approval: 'Approval', wait: 'Wait' };
const STEP = 10;
const BIG_STEP = 50;
const CANVAS_H = 360;
const MAX_FIT = 1;

const edgeKey = (from: string, to: string) => `${from}→${to}`;
const isTyping = (target: EventTarget | null): boolean => {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName);
};

interface Drag {
  pointer: number;
  kind: 'pan' | 'node' | 'link';
  startX: number;
  startY: number;
  moved: boolean;
  view: View;
  id?: string;
  origin?: Point;
}

/** Where focus goes after a removal or a rename (review 10-R11 A2), or Escape in the panel (10-R12 A2). */
type FocusTarget = { type: 'node'; id: string } | { type: 'edge'; from: string; to: string } | { type: 'node-id' } | { type: 'list' };

/** The controls of the panel focus can be given back to (review 10-R12 A1, A2). */
const PANEL_FOCUSABLE = 'input, select, textarea, button, [tabindex]';

/**
 * What a panel control is, the same in the panel before and after a remount (review 10-R12 A1): its
 * `data-field`, else its label, else its name, else its text. Null for something without any.
 */
function panelFieldOf(el: Element): string | null {
  const data = el.getAttribute('data-field');
  if (data) return `field:${data}`;
  if (el instanceof HTMLInputElement || el instanceof HTMLSelectElement || el instanceof HTMLTextAreaElement) {
    const label = el.labels?.[0]?.textContent?.trim();
    if (label) return `label:${label}`;
  }
  const name = el.getAttribute('aria-label');
  if (name) return `name:${name}`;
  const text = el.textContent?.trim();
  return text ? `text:${text}` : null;
}

/** The designer: palette and tools, canvas, list view, configuration panel and problems. */
export function WorkflowDesigner({ doc, onChange, problems, disabled, disabledReason, onDraftProblem, storedId = null, triggers = null }: {
  doc: WorkflowDoc;
  onChange: (doc: WorkflowDoc) => void;
  problems: readonly Problem[];
  disabled: boolean;
  disabledReason?: string | undefined;
  /** The id of the stored workflow being edited: its id field is read-only, as the schedule form's is (review round 5, A1). Null for a new one. */
  storedId?: string | null | undefined;
  /** What starts this workflow (SPEC-10 U2: trigger badges), shown over the canvas; null for none to show. */
  triggers?: ReactNode;
  /** A field of the panel holds text that does not read (not stored), or null: the editor holds Save while it does. */
  onDraftProblem?: ((problem: string | null) => void) | undefined;
}) {
  const nodes = useMemo(() => designNodes(doc), [doc]);
  const edges = useMemo(() => designEdges(doc), [doc]);
  // Review 10-R11 A2: where focus goes once the next render is on screen. A removal takes away the
  // focused node, edge or panel button, and a rename remounts the panel; without this focus would
  // drop to <body> and the designer's keys would stop working.
  const rootRef = useRef<HTMLDivElement>(null);
  const focusNext = useRef<FocusTarget | null>(null);
  useEffect(() => {
    const want = focusNext.current;
    const root = rootRef.current;
    if (!want || !root) return;
    focusNext.current = null;
    const found = want.type === 'node' ? root.querySelector<SVGElement>(`[data-node-id="${CSS.escape(want.id)}"]`)
      : want.type === 'edge' ? root.querySelector<SVGElement>(`[data-edge="${CSS.escape(edgeKey(want.from, want.to))}"]`)
      : want.type === 'node-id' ? root.querySelector<HTMLElement>('[data-field="node-id"]') : null;
    (found ?? root.querySelector<HTMLElement>('#wf-list-title'))?.focus();
  });
  const layoutIn = useMemo(() => nodes.map((n) => ({ id: n.id, label: n.id, sub: nodeSummary(n) })), [nodes]);
  const edgeIn = useMemo(() => edges.map((e) => ({ from: e.from, to: e.to, label: e.label })), [edges]);
  const stored = useMemo(() => {
    const out: Record<string, Point> = {};
    const layout = doc.layout;
    if (typeof layout === 'object' && layout !== null && !Array.isArray(layout)) {
      for (const [id, p] of Object.entries(layout as Record<string, unknown>)) {
        const q = p as { x?: unknown; y?: unknown } | null;
        if (q && typeof q.x === 'number' && typeof q.y === 'number') out[id] = { x: q.x, y: q.y };
      }
    }
    return out;
  }, [doc.layout]);
  const placed = useMemo(() => placeNodes(layoutIn, edgeIn, stored), [layoutIn, edgeIn, stored]);

  const [selection, setSelection] = useState<Selection>(null);
  const [connectFrom, setConnectFrom] = useState<string | null>(null);
  const [dependencyView, setDependencyView] = useState(true);
  const [status, setStatus] = useState('');
  const [view, setView] = useState<View | null>(null);
  const [width, setWidth] = useState(640);
  const [dragAt, setDragAt] = useState<{ id: string; at: Point } | null>(null);
  const [linkAt, setLinkAt] = useState<{ from: string; at: Point } | null>(null);
  const wrapRef = useRef<HTMLDivElement>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const drag = useRef<Drag | null>(null);
  const uid = useId();
  const [drafts, setDrafts] = useState<ReadonlyMap<string, string>>(() => new Map());
  const reportDraft = useCallback<DraftReport>((key, problem) => setDrafts((prev) => {
    if ((prev.get(key) ?? null) === problem) return prev;
    const next = new Map(prev);
    if (problem === null) next.delete(key); else next.set(key, problem);
    return next;
  }), []);
  const draftProblem = drafts.values().next().value ?? null;
  useEffect(() => { onDraftProblem?.(draftProblem); }, [draftProblem, onDraftProblem]);

  // A selection of something that is gone (the source changed) is no selection.
  const selected: Selection = selection?.type === 'node' && !nodes.some((n) => n.id === selection.id) ? null
    : selection?.type === 'edge' && !edges.some((e) => e.from === selection.from && e.to === selection.to) ? null : selection;
  const selectedNode = selected?.type === 'node' ? nodes.find((n) => n.id === selected.id) ?? null : null;
  const selectedEdge = selected?.type === 'edge' ? edges.find((e) => e.from === selected.from && e.to === selected.to) ?? null : null;

  // Review 10-R12 A1, A2: the panel is keyed by what it shows, so a selection changed from inside it (a
  // Needs item, Add need, a new connection) remounts it and takes the focused control, or the
  // one Tab was moving to, away; focus would drop to <body> and the designer's keys would stop. One
  // rule for every such path: while focus is in the panel, the control it is on (or moving to) is
  // kept by what it is; after a remount that left focus on <body>, the same control in the new panel
  // takes it, else the new panel's heading. The key stays, so a draft typed for one node never shows
  // on the next one.
  // A rename keeps the panel (10-R15 A3): it is the same node, and a remount would detach the control
  // the click that applied the rename was pressing, so that click would be lost.
  const [renamed, setRenamed] = useState<{ id: string; key: string } | null>(null);
  // Another node may take the old id later (a new node gets the first free id): its own key then has a
  // suffix no node id can hold, so it never shares the renamed node's panel or drafts (10-R16 A1).
  const nodeKey = (id: string) => {
    const natural = `node:${id}`;
    if (renamed?.id === id) return renamed.key;
    return renamed?.key === natural ? `${natural}|after ${renamed.id}` : natural;
  };
  const panelKey = selectedNode ? nodeKey(selectedNode.id) : selectedEdge ? `edge:${edgeKey(selectedEdge.from, selectedEdge.to)}` : 'workflow';
  const panelFocus = useRef<{ inside: boolean; field: string | null; seq: number }>({ inside: false, field: null, seq: 0 });
  const shownPanel = useRef(panelKey);
  const press = useRef<'panel' | 'outside' | null>(null);
  const inPanel = (el: EventTarget | null): el is Element => el instanceof Element && el.closest('.wf-panel') !== null && rootRef.current?.contains(el) === true;
  const onFocusIn = (event: ReactFocusEvent<HTMLDivElement>) => {
    const el = event.target;
    // The designer itself holds a focus whose control went away (ui/focusKeeper, ui/Dialog): where it
    // goes back to stays as it was.
    if (el === rootRef.current) return;
    const inside = inPanel(el);
    panelFocus.current = { inside, field: inside ? panelFieldOf(el) : null, seq: panelFocus.current.seq + 1 };
  };
  const onFocusOut = (event: ReactFocusEvent<HTMLDivElement>) => {
    const next = event.relatedTarget;
    if (next instanceof Element) {
      // Tab within the panel: what focus moves to is what a remount gives it back to.
      const inside = inPanel(next);
      panelFocus.current = { inside, field: inside ? panelFieldOf(next) : null, seq: panelFocus.current.seq + 1 };
      return;
    }
    // Focus went nowhere. A press on a panel control keeps the panel, also where a click on a button
    // does not focus it (10-R15 A2); a press elsewhere left it, decided now, before what the blur applies
    // is drawn (10-R14 A1). Else the control was removed (it stays in the panel), or focus went to no
    // element, which a later check tells apart by the control still being there.
    if (press.current === 'panel') return;
    if (press.current === 'outside') {
      panelFocus.current = { inside: false, field: null, seq: panelFocus.current.seq + 1 };
      return;
    }
    const left = event.target;
    const seq = panelFocus.current.seq;
    window.setTimeout(() => { if (left.isConnected && panelFocus.current.seq === seq) panelFocus.current = { inside: false, field: null, seq }; }, 0);
  };
  // What the pointer pressed, until its click is handled: a press only says where a blur it causes goes.
  // A press that moves no focus (a port, a touch scroll) changes nothing (10-R15 A1). A press on a panel
  // control is where focus goes back to after a remount, as a focus there would be.
  useEffect(() => {
    const onPress = (event: PointerEvent) => {
      const control = event.target instanceof Element ? event.target.closest(PANEL_FOCUSABLE) : null;
      if (control && inPanel(control)) {
        press.current = 'panel';
        panelFocus.current = { inside: true, field: panelFieldOf(control), seq: panelFocus.current.seq + 1 };
      } else {
        press.current = 'outside';
      }
    };
    // After the click that follows the release, which runs in the same task.
    const onRelease = () => { window.setTimeout(() => { press.current = null; }, 0); };
    document.addEventListener('pointerdown', onPress, true);
    document.addEventListener('pointerup', onRelease, true);
    document.addEventListener('pointercancel', onRelease, true);
    return () => {
      document.removeEventListener('pointerdown', onPress, true);
      document.removeEventListener('pointerup', onRelease, true);
      document.removeEventListener('pointercancel', onRelease, true);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- inPanel reads refs only
  }, []);
  useEffect(() => {
    const moved = shownPanel.current !== panelKey;
    shownPanel.current = panelKey;
    const root = rootRef.current;
    const active = document.activeElement;
    // In a blade, the dialog hands the focus a removed control lost to the designer (ui/Dialog, data-focus-hold):
    // that counts as no focus. A click on the blade's own text focuses the blade: a choice, left alone.
    const lost = active === null || active === document.body || active === root;
    if (!moved || !root || !panelFocus.current.inside || !lost) return;
    const panel = root.querySelector<HTMLElement>('.wf-panel');
    if (!panel) return;
    const field = panelFocus.current.field;
    const same = field === null ? undefined : [...panel.querySelectorAll<HTMLElement>(PANEL_FOCUSABLE)]
      .find((el) => !el.matches(':disabled') && panelFieldOf(el) === field);
    (same ?? panel.querySelector<HTMLElement>('#wf-panel-title'))?.focus();
  }, [panelKey]);

  const boxes = useMemo(() => {
    if (!dragAt) return placed;
    const out = new Map(placed);
    const b = out.get(dragAt.id);
    if (b) out.set(dragAt.id, { ...b, x: dragAt.at.x, y: dragAt.at.y });
    return out;
  }, [placed, dragAt]);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(([entry]) => { if (entry) setWidth(Math.max(200, Math.floor(entry.contentRect.width))); });
    observer.observe(el);
    return () => observer.disconnect();
  }, []);

  const fitted = useMemo(() => {
    const all = [...placed.values()];
    if (all.length === 0) return { x: 24, y: 24, k: 1 };
    const b = { minX: Math.min(...all.map((x) => x.x)), minY: Math.min(...all.map((x) => x.y)), maxX: Math.max(...all.map((x) => x.x + x.w)), maxY: Math.max(...all.map((x) => x.y + x.h + 24)) };
    const view = fitView(b, width, CANVAS_H, 28);
    if (view.k <= MAX_FIT) return view;
    // A small graph is shown at its own size, not blown up.
    return { k: MAX_FIT, x: width / 2 - ((b.minX + b.maxX) / 2) * MAX_FIT, y: CANVAS_H / 2 - ((b.minY + b.maxY) / 2) * MAX_FIT };
  }, [placed, width]);
  const v = view ?? fitted;
  const viewRef = useRef(v);
  viewRef.current = v;

  // Wheel zoom needs a non-passive listener to keep the page from scrolling.
  useEffect(() => {
    const svg = svgRef.current;
    if (!svg) return undefined;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const rect = svg.getBoundingClientRect();
      const factor = Math.exp(-event.deltaY * (event.deltaMode === 1 ? 0.05 : 0.0015));
      setView(zoomAt(viewRef.current, factor, event.clientX - rect.left, event.clientY - rect.top));
    };
    svg.addEventListener('wheel', onWheel, { passive: false });
    return () => svg.removeEventListener('wheel', onWheel);
  }, []);

  const rel = useMemo(() => (dependencyView && selectedNode ? related(doc, selectedNode.id) : null), [dependencyView, selectedNode, doc]);
  const problemsByNode = useMemo(() => {
    const out = new Map<string, Problem[]>();
    for (const p of problems) if (p.node && !p.edge) out.set(p.node, [...(out.get(p.node) ?? []), p]);
    return out;
  }, [problems]);
  const problemsByEdge = useMemo(() => {
    const out = new Map<string, Problem[]>();
    for (const p of problems) {
      if (p.edge) out.set(edgeKey(p.edge.from, p.edge.to), [...(out.get(edgeKey(p.edge.from, p.edge.to)) ?? []), p]);
      // A guard problem is about the guarded edge.
      else if (p.node && p.field.startsWith('when')) {
        const when = nodes.find((n) => n.id === p.node)?.when;
        if (when && edges.some((e) => e.from === when.node && e.to === p.node)) {
          const key = edgeKey(when.node, p.node);
          out.set(key, [...(out.get(key) ?? []), p]);
        }
      }
    }
    return out;
  }, [problems, nodes, edges]);

  /** A canvas edit: positions on screen become stored first, so nothing else moves. */
  const edit = (change: (d: WorkflowDoc) => WorkflowDoc, said: string) => {
    if (disabled) return;
    onChange(change(withLayout(doc, new Map([...placed].map(([id, b]) => [id, { x: b.x, y: b.y }])))));
    setStatus(said);
  };

  const add = (kind: NodeKind) => {
    if (disabled) return;
    const all = [...placed.values()];
    const at = all.length === 0 ? { x: 0, y: 0 } : { x: Math.max(...all.map((b) => b.x + b.w)) + 60, y: Math.min(...all.map((b) => b.y)) };
    const base = withLayout(doc, new Map([...placed].map(([id, b]) => [id, { x: b.x, y: b.y }])));
    const result = addNode(base, kind, at);
    onChange(result.doc);
    setSelection({ type: 'node', id: result.id });
    setView(null);
    setStatus(`Added ${KIND_TEXT[kind].toLowerCase()} node ${result.id}.`);
  };

  const removeSelection = () => {
    if (disabled || !selected) return;
    if (selected.type === 'node') {
      // Focus goes to the next node, or the one before it, or the list heading when none is left.
      const at = nodes.findIndex((n) => n.id === selected.id);
      const rest = nodes.filter((n) => n.id !== selected.id);
      const next = rest[at] ?? rest[at - 1] ?? null;
      focusNext.current = next ? { type: 'node', id: next.id } : { type: 'list' };
      edit((d) => removeNode(d, selected.id), `Removed node ${selected.id}.`);
    } else {
      // Focus goes to the node that needed the removed connection.
      focusNext.current = { type: 'node', id: selected.to };
      edit((d) => removeEdge(d, selected.from, selected.to), `Removed the connection from ${selected.from} to ${selected.to}.`);
    }
    setSelection(null);
  };

  const link = (from: string, to: string): boolean => {
    const result = connect(doc, from, to);
    setConnectFrom(null);
    if ('error' in result) {
      setStatus(result.error);
      return false;
    }
    edit((d) => {
      const again = connect(d, from, to);
      return 'doc' in again ? again.doc : d;
    }, `Connected: ${to} needs ${from}.`);
    setSelection({ type: 'edge', from, to });
    return true;
  };

  const relayout = () => {
    if (disabled) return;
    const auto = autoLayout(layoutIn, edgeIn);
    onChange(withLayout(doc, new Map([...auto.boxes].map(([id, b]) => [id, { x: b.x, y: b.y }]))));
    setView(null);
    setStatus(`Laid out automatically: ${auto.crossings === 1 ? '1 crossing' : `${auto.crossings} crossings`}.`);
  };

  const zoomBy = (factor: number) => setView(zoomAt(v, factor, width / 2, CANVAS_H / 2));

  const nudge = (dx: number, dy: number) => {
    if (disabled || !selectedNode) return;
    const b = placed.get(selectedNode.id);
    if (!b) return;
    edit((d) => moveNode(d, selectedNode.id, { x: b.x + dx, y: b.y + dy }), `Moved ${selectedNode.id} to ${Math.round(b.x + dx)}, ${Math.round(b.y + dy)}.`);
  };

  const startConnect = () => {
    if (disabled || !selectedNode) return;
    setConnectFrom(selectedNode.id);
    setStatus(`Connect mode: choose the node that needs ${selectedNode.id} (click it, or focus it and press Enter). Escape stops.`);
  };

  const onKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (isTyping(event.target) || event.metaKey || event.ctrlKey || event.altKey) return;
    const key = event.key;
    const handled = (() => {
      if (key === 'Escape') {
        if (connectFrom) { setConnectFrom(null); setStatus('Connect mode stopped.'); return true; }
        if (selected) {
          // From the panel, or from Connect or Delete selection, which it disables, focus goes to what was selected
          // (review 10-R12 A2, 10-R22 A3); elsewhere it stays (10-R23 A2).
          if (inPanel(event.target) || (event.target instanceof Element && event.target.matches('[aria-keyshortcuts="C"], [aria-keyshortcuts="Delete"]'))) focusNext.current = selected.type === 'node' ? { type: 'node', id: selected.id } : { type: 'edge', from: selected.from, to: selected.to };
          setSelection(null);
          return true;
        }
        return false;
      }
      if (key === 'Delete' || key === 'Backspace') { removeSelection(); return selected !== null; }
      if (key.startsWith('Arrow') && selectedNode) {
        const step = event.shiftKey ? BIG_STEP : STEP;
        nudge(key === 'ArrowLeft' ? -step : key === 'ArrowRight' ? step : 0, key === 'ArrowUp' ? -step : key === 'ArrowDown' ? step : 0);
        return true;
      }
      const lower = key.toLowerCase();
      for (const kind of Object.keys(KIND_KEYS) as NodeKind[]) if (lower === KIND_KEYS[kind]) { add(kind); return true; }
      if (lower === 'l') { relayout(); return true; }
      if (lower === 'c') { startConnect(); return true; }
      if (lower === 'd') { setDependencyView((on) => !on); return true; }
      if (key === '+' || key === '=') { zoomBy(1.25); return true; }
      if (key === '-') { zoomBy(0.8); return true; }
      if (key === '0') { setView(null); return true; }
      return false;
    })();
    if (handled) event.preventDefault();
  };

  const toCanvas = (clientX: number, clientY: number): Point => {
    const rect = svgRef.current?.getBoundingClientRect();
    const left = rect?.left ?? 0;
    const top = rect?.top ?? 0;
    return { x: (clientX - left - v.x) / v.k, y: (clientY - top - v.y) / v.k };
  };

  const onPointerDown = (event: ReactPointerEvent<SVGSVGElement>) => {
    if (event.button !== 0) return;
    const target = event.target as Element;
    const port = target.closest('[data-port]');
    const nodeEl = target.closest('[data-node-id]');
    const id = (port ?? nodeEl)?.getAttribute(port ? 'data-port' : 'data-node-id') ?? undefined;
    if (port && id && !disabled) {
      drag.current = { pointer: event.pointerId, kind: 'link', startX: event.clientX, startY: event.clientY, moved: false, view: v, id };
      svgRef.current?.setPointerCapture?.(event.pointerId);
      event.preventDefault();
      return;
    }
    if (nodeEl && id) {
      const b = placed.get(id);
      drag.current = { pointer: event.pointerId, kind: 'node', startX: event.clientX, startY: event.clientY, moved: false, view: v, id, origin: b ? { x: b.x, y: b.y } : { x: 0, y: 0 } };
      return;
    }
    if (target.closest('[data-edge]')) return;
    drag.current = { pointer: event.pointerId, kind: 'pan', startX: event.clientX, startY: event.clientY, moved: false, view: v };
  };

  const onPointerMove = (event: ReactPointerEvent<SVGSVGElement>) => {
    const d = drag.current;
    if (!d || d.pointer !== event.pointerId) return;
    const dx = event.clientX - d.startX;
    const dy = event.clientY - d.startY;
    if (!d.moved && Math.hypot(dx, dy) < 4) return;
    if (!d.moved) {
      d.moved = true;
      svgRef.current?.setPointerCapture?.(event.pointerId);
      setView(d.view);
    }
    if (d.kind === 'pan') setView({ ...d.view, x: d.view.x + dx, y: d.view.y + dy });
    else if (d.kind === 'node' && d.id && d.origin && !disabled) setDragAt({ id: d.id, at: { x: Math.round(d.origin.x + dx / d.view.k), y: Math.round(d.origin.y + dy / d.view.k) } });
    else if (d.kind === 'link' && d.id) setLinkAt({ from: d.id, at: toCanvas(event.clientX, event.clientY) });
  };

  const onPointerUp = (event: ReactPointerEvent<SVGSVGElement>) => {
    const d = drag.current;
    drag.current = null;
    if (!d || d.pointer !== event.pointerId) return;
    if (svgRef.current?.hasPointerCapture?.(event.pointerId)) svgRef.current.releasePointerCapture(event.pointerId);
    if (d.kind === 'link' && d.id) {
      setLinkAt(null);
      const under = document.elementFromPoint(event.clientX, event.clientY)?.closest('[data-node-id]')?.getAttribute('data-node-id');
      if (under && under !== d.id) link(d.id, under);
      else if (d.moved) setStatus('Not connected: drop the line on another node.');
      return;
    }
    if (d.kind === 'node' && d.id) {
      if (d.moved && dragAt && !disabled) {
        const at = dragAt.at;
        setDragAt(null);
        edit((x) => moveNode(x, d.id!, at), `Moved ${d.id} to ${at.x}, ${at.y}.`);
        setSelection({ type: 'node', id: d.id });
      } else if (!d.moved) {
        setDragAt(null);
        if (connectFrom && connectFrom !== d.id) link(connectFrom, d.id);
        else setSelection({ type: 'node', id: d.id });
      }
      return;
    }
    if (d.kind === 'pan' && !d.moved) setSelection(null);
  };

  const activateNode = (id: string) => {
    if (connectFrom && connectFrom !== id) link(connectFrom, id);
    else setSelection({ type: 'node', id });
  };

  const tagsOf = (n: DesignNode): string[] => {
    const tags: string[] = [];
    if (selected?.type === 'node' && selected.id === n.id) tags.push('selected');
    if (rel?.ancestors.has(n.id)) tags.push('ancestor');
    if (rel?.dependants.has(n.id)) tags.push('dependant');
    if (connectFrom === n.id) tags.push('connecting');
    const count = problemsByNode.get(n.id)?.length ?? 0;
    if (count > 0) tags.push(count === 1 ? '1 problem' : `${count} problems`);
    return tags;
  };

  const shortcut = (key: string) => <kbd className="wf-key" aria-hidden="true">{key}</kbd>;
  const linkFrom = linkAt ? boxes.get(linkAt.from) : undefined;
  const obstacles = [...boxes.values()];
  const edgeLabels = edges.flatMap((e) => {
    const from = boxes.get(e.from);
    const to = boxes.get(e.to);
    const count = problemsByEdge.get(edgeKey(e.from, e.to))?.length ?? 0;
    const text = [e.label, count > 0 ? (count === 1 ? '1 problem' : `${count} problems`) : null].filter(Boolean).join(' · ');
    if (!from || !to || !text) return [];
    return [{ key: edgeKey(e.from, e.to), from: e.from, to: e.to, text, problem: count > 0, at: routeMiddle(routeEdge(from, to, obstacles)) }];
  });

  return (
    <div className="wf-designer" ref={rootRef} data-focus-hold data-own-escape onKeyDown={onKeyDown} onFocus={onFocusIn} onBlur={onFocusOut}>
      <div className="wf-toolbar" role="toolbar" aria-label="Designer tools">
        <span className="wf-toolbar-label">Add</span>
        {(Object.keys(KIND_KEYS) as NodeKind[]).map((kind) => (
          <button key={kind} type="button" className="btn btn-secondary btn-sm" disabled={disabled} aria-keyshortcuts={KIND_KEYS[kind].toUpperCase()} onClick={() => add(kind)}>
            {KIND_TEXT[kind]} {shortcut(KIND_KEYS[kind].toUpperCase())}
          </button>
        ))}
        <span className="wf-toolbar-sep" aria-hidden="true" />
        <button type="button" className="btn btn-secondary btn-sm" disabled={disabled || !selectedNode} aria-keyshortcuts="C" onClick={startConnect}>Connect {shortcut('C')}</button>
        <button type="button" className="btn btn-secondary btn-sm" disabled={disabled || !selected} aria-keyshortcuts="Delete" onClick={removeSelection}>Delete selection {shortcut('Del')}</button>
        <button type="button" className="btn btn-secondary btn-sm" disabled={disabled || nodes.length === 0} aria-keyshortcuts="L" onClick={relayout}>Auto-layout {shortcut('L')}</button>
        <button type="button" className="btn btn-secondary btn-sm" aria-pressed={dependencyView} aria-keyshortcuts="D" onClick={() => setDependencyView((on) => !on)}>Dependency view {shortcut('D')}</button>
        {/* The view controls as one icon group at the end, so the toolbar fits one line at 1440 px. */}
        <span className="wf-zoom" role="group" aria-label="View">
          <button type="button" className="btn btn-subtle btn-sm wf-zoom-btn" aria-label="Zoom in" title="Zoom in (+)" aria-keyshortcuts="+" onClick={() => zoomBy(1.25)}><Icon name="zoom-in" /></button>
          <button type="button" className="btn btn-subtle btn-sm wf-zoom-btn" aria-label="Zoom out" title="Zoom out (-)" aria-keyshortcuts="-" onClick={() => zoomBy(0.8)}><Icon name="zoom-out" /></button>
          <button type="button" className="btn btn-subtle btn-sm wf-zoom-btn" aria-label="Fit" title="Fit (0)" aria-keyshortcuts="0" onClick={() => setView(null)}><Icon name="screen-normal" /></button>
        </span>
      </div>
      {disabled && disabledReason && <p className="hint wf-disabled">{disabledReason}</p>}
      <p className="hint wf-status" role="status" aria-live="polite">{status}</p>
      {triggers}
      <div className="wf-canvas-wrap" ref={wrapRef}>
        <svg ref={svgRef} className={`wf-canvas${connectFrom ? ' wf-canvas--connecting' : ''}`} width={width} height={CANVAS_H} role="group" aria-label="Workflow canvas"
          onPointerDown={onPointerDown} onPointerMove={onPointerMove} onPointerUp={onPointerUp} onPointerCancel={() => { drag.current = null; setDragAt(null); setLinkAt(null); }}>
          <defs>
            <marker id="wf-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerUnits="userSpaceOnUse" markerWidth="10.5" markerHeight="10.5" orient="auto-start-reverse">
              <path d="M0 0 L10 5 L0 10 z" className="wf-arrow" />
            </marker>
          </defs>
          <rect className="wf-backdrop" x={0} y={0} width={width} height={CANVAS_H} />
          <g className="wf-viewport" transform={`translate(${v.x},${v.y}) scale(${v.k})`}>
            {edges.map((e) => {
              const from = boxes.get(e.from);
              const to = boxes.get(e.to);
              if (!from || !to) return null;
              const points = routeEdge(from, to, obstacles);
              const isSelected = selected?.type === 'edge' && selected.from === e.from && selected.to === e.to;
              const inView = rel !== null && selectedNode !== null && (rel.ancestors.has(e.from) || e.from === selectedNode.id) && (rel.ancestors.has(e.to) || e.to === selectedNode.id || rel.dependants.has(e.to));
              const edgeProblems = problemsByEdge.get(edgeKey(e.from, e.to)) ?? [];
              const middle = routeMiddle(points);
              const label = `Connection from ${e.from} to ${e.to}${e.label ? `, guarded: ${e.label}` : ''}${edgeProblems.length > 0 ? `, ${edgeProblems.map((p) => p.message).join('; ')}` : ''}`;
              return (
                <g key={edgeKey(e.from, e.to)} data-edge={edgeKey(e.from, e.to)} role="button" tabIndex={0} aria-label={label} aria-pressed={isSelected}
                  className={`wf-edge${e.guarded ? ' wf-edge--guarded' : ''}${isSelected ? ' is-selected' : ''}${inView ? ' is-related' : ''}${edgeProblems.length > 0 ? ' has-problem' : ''}`}
                  onClick={() => setSelection({ type: 'edge', from: e.from, to: e.to })}
                  onKeyDown={(event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); setSelection({ type: 'edge', from: e.from, to: e.to }); } }}>
                  <path d={routePath(points)} className="wf-edge-hit" />
                  <path d={routePath(points)} className="wf-edge-focus" aria-hidden="true" />
                  <path d={routePath(points)} className="wf-edge-gap" aria-hidden="true" />
                  <path d={routePath(points)} className="wf-edge-line" markerEnd="url(#wf-arrow)" />
                  <rect className="wf-edge-handle" x={middle.x - 8} y={middle.y - 8} width={16} height={16} />
                </g>
              );
            })}
            {linkFrom && linkAt && (
              <path className="wf-link-preview" d={`M${linkFrom.x + linkFrom.w} ${linkFrom.y + linkFrom.h / 2} L${linkAt.at.x} ${linkAt.at.y}`} />
            )}
            {nodes.map((n, index) => {
              const b = boxes.get(n.id);
              if (!b) return null;
              const tags = tagsOf(n);
              const isSelected = selected?.type === 'node' && selected.id === n.id;
              const nodeProblems = problemsByNode.get(n.id) ?? [];
              const classes = ['wf-node', `wf-node--${n.kind}`, isSelected ? 'is-selected' : '', rel?.ancestors.has(n.id) ? 'is-ancestor' : '', rel?.dependants.has(n.id) ? 'is-dependant' : '', nodeProblems.length > 0 ? 'has-problem' : ''].filter(Boolean).join(' ');
              // Named by its visible text (each line ends in a space, so the words stay apart); problems are its description.
              const ref = `${uid}-n${index}`;
              return (
                <g key={n.id} data-node-id={n.id} transform={`translate(${b.x},${b.y})`} className={classes} role="button" tabIndex={0} aria-pressed={isSelected}
                  aria-describedby={nodeProblems.length > 0 ? `${ref}-desc` : undefined}
                  onKeyDown={(event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); activateNode(n.id); } }}>
                  {nodeProblems.length > 0 && <desc id={`${ref}-desc`}>{nodeProblems.map((p) => p.message).join('; ')}</desc>}
                  <rect className="wf-focus-ring" x={-5} y={-5} width={b.w + 10} height={b.h + 10} aria-hidden="true" />
                  <rect className="wf-node-box" width={b.w} height={b.h} />
                  <text id={`${ref}-id`} className="wf-node-id" x={10} y={18}>{`${n.id} `}</text>
                  <text id={`${ref}-sub`} className="wf-node-sub" x={10} y={33}>{`${nodeSummary(n)} `}</text>
                  {tags.length > 0 && <text id={`${ref}-tags`} className={`wf-node-tags${nodeProblems.length > 0 ? ' wf-node-tags--problem' : ''}`} x={10} y={48}>{tags.join(' · ')}</text>}
                  {!disabled && <circle className="wf-port" data-port={n.id} cx={b.w} cy={b.h / 2} r={7} aria-hidden="true" />}
                </g>
              );
            })}
            {/* Edge labels above the nodes, so a guard stays readable wherever the nodes are; the edge itself carries the same words in its name. */}
            {edgeLabels.map((l) => (
              <g key={l.key} className="wf-edge-label-group" transform={`translate(${l.at.x},${l.at.y})`} aria-hidden="true"
                onClick={() => setSelection({ type: 'edge', from: l.from, to: l.to })}>
                <rect className={`wf-edge-label-bg${l.problem ? ' has-problem' : ''}`} x={-labelWidth(l.text) / 2} y={-9} width={labelWidth(l.text)} height={18} />
                <text className={`wf-edge-label${l.problem ? ' wf-edge-label--problem' : ''}`} textAnchor="middle" y={4}>{l.text}</text>
              </g>
            ))}
          </g>
        </svg>
      </div>
      <p className="hint wf-help">Drag a node to move it, drag from its round port to another node to connect them, drag the background to pan, and use the wheel to zoom. Keys: A, P, W add a node; C connects the selected node; Delete removes the selection; arrows move the selected node (Shift for larger steps); L lays out; D toggles the dependency view; +, - and 0 zoom; Escape clears.</p>
      <div className="wf-side">
        {/* Keyed by what it shows: a draft typed for one node never shows on the next. */}
        <DraftContext.Provider value={reportDraft}>
          <ConfigPanel key={panelKey}
            doc={doc} node={selectedNode} edge={selectedEdge} disabled={disabled} storedId={storedId} onChange={onChange}
            onSelect={setSelection} onRemove={removeSelection} onStatus={setStatus} onConnect={link}
            onRenamed={(id, byEnter) => { setRenamed({ id, key: panelKey }); if (byEnter) focusNext.current = { type: 'node-id' }; }} />
        </DraftContext.Provider>
        <GraphList nodes={nodes} edges={edges} selected={selected} problemsByNode={problemsByNode} onSelect={(s) => { if (s?.type === 'node') activateNode(s.id); else setSelection(s); }} />
      </div>
      <ProblemList problems={problems} nodes={nodes} edges={edges} onSelect={setSelection} />
    </div>
  );
}

/** The graph as a list: each node with the connections into it, for screen readers and keyboards. */
function GraphList({ nodes, edges, selected, problemsByNode, onSelect }: {
  nodes: readonly DesignNode[];
  edges: ReturnType<typeof designEdges>;
  selected: Selection;
  problemsByNode: Map<string, Problem[]>;
  onSelect: (s: Selection) => void;
}) {
  return (
    <section className="wf-list" aria-labelledby="wf-list-title">
      {/* Focusable by script only: focus lands here when the last node is removed (review 10-R11 A2). */}
      <h3 id="wf-list-title" className="wf-panel-title" tabIndex={-1}>Graph as a list</h3>
      {nodes.length === 0 ? <p className="hint">No nodes yet. Add one with the buttons above.</p> : (
        <ul>
          {nodes.map((n) => {
            const into = edges.filter((e) => e.to === n.id);
            const count = problemsByNode.get(n.id)?.length ?? 0;
            return (
              <li key={n.id}>
                <button type="button" className="btn-reset wf-list-item" aria-pressed={selected?.type === 'node' && selected.id === n.id} onClick={() => onSelect({ type: 'node', id: n.id })}>
                  <span className="mono">{n.id}</span> <span className="hint">{nodeSummary(n)}{count > 0 ? ` · ${count === 1 ? '1 problem' : `${count} problems`}` : ''}</span>
                </button>
                {into.length > 0 && (
                  <ul aria-label={`Needs of ${n.id}`}>
                    {/* fixed-list: the needs of one node */}
                    {into.map((e) => (
                      <li key={edgeKey(e.from, e.to)}>
                        <button type="button" className="btn-reset wf-list-item" aria-pressed={selected?.type === 'edge' && selected.from === e.from && selected.to === e.to}
                          aria-label={`needs ${e.from}${e.label ? ` (guarded: ${e.label})` : ''}: connection from ${e.from} to ${e.to}`} onClick={() => onSelect({ type: 'edge', from: e.from, to: e.to })}>
                          needs <span className="mono">{e.from}</span>{e.label ? <span className="hint"> (guarded: {e.label})</span> : null}
                        </button>
                      </li>
                    ))}
                  </ul>
                )}
              </li>
            );
          })}
        </ul>
      )}
    </section>
  );
}

/** The problems of the last check, each one selects its node or edge. */
function ProblemList({ problems, nodes, edges, onSelect }: { problems: readonly Problem[]; nodes: readonly DesignNode[]; edges: ReturnType<typeof designEdges>; onSelect: (s: Selection) => void }) {
  if (problems.length === 0) return null;
  return (
    <section className="wf-problems" aria-labelledby="wf-problems-title">
      <h3 id="wf-problems-title" className="wf-panel-title">{problems.length === 1 ? '1 problem' : `${problems.length} problems`} at the last check</h3>
      <ul className="orch-problems">
        {problems.map((p, i) => {
          const edge = p.edge && edges.some((e) => e.from === p.edge!.from && e.to === p.edge!.to) ? p.edge : null;
          const node = p.node && nodes.some((n) => n.id === p.node) ? p.node : null;
          const target: Selection = edge ? { type: 'edge', from: edge.from, to: edge.to } : node ? { type: 'node', id: node } : null;
          return (
            <li key={`${i}-${p.message}`}>
              {target ? <button type="button" className="btn-reset wf-problem" onClick={() => onSelect(target)}>{problemText(p)}</button> : <span>{problemText(p)}</span>}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

type A11y = { id: string; 'aria-describedby'?: string };

/** Says that the field `key` holds text that does not read (`problem`), or that it no longer does (null). */
type DraftReport = (key: string, problem: string | null) => void;
const DraftContext = createContext<DraftReport>(() => {});

/** Reports a field's unread draft while it is shown; leaving (another node selected) takes it back. */
function useDraftProblem(label: string, owner: string, problem: string | null) {
  const report = useContext(DraftContext);
  const key = `${label} of ${owner}`;
  const said = problem === null ? null : `Not saved yet: ${key} does not read (${problem}). Fix or clear it to save.`;
  useEffect(() => { report(key, said); }, [report, key, said]);
  useEffect(() => () => report(key, null), [report, key]);
}

/** A labelled control: the label names it and the hint describes it, so its name is the label alone. */
function Field({ label, hint, children }: { label: string; hint?: string | null | undefined; children: (a11y: A11y) => ReactNode }) {
  const id = useId();
  const a11y: A11y = hint ? { id, 'aria-describedby': `${id}-hint` } : { id };
  return (
    <div className="admin-field">
      <label className="admin-field-label" htmlFor={id}>{label}</label>
      {children(a11y)}
      {hint && <span className="admin-field-hint" id={`${id}-hint`}>{hint}</span>}
    </div>
  );
}

/** A text field that edits as you type; empty removes the key when `optional`. */
function TextInput({ label, value, hint, disabled, optional = true, multiline = false, onChange }: {
  label: string; value: unknown; hint?: string | undefined; disabled: boolean; optional?: boolean; multiline?: boolean; onChange: (value: string | undefined) => void;
}) {
  const text = typeof value === 'string' ? value : '';
  const change = (next: string) => onChange(optional && next === '' ? undefined : next);
  return (
    <Field label={label} hint={hint}>
      {(a) => (multiline
        ? <textarea {...a} className="drawer-textarea wf-textarea" value={text} disabled={disabled} onChange={(e) => change(e.target.value)} />
        : <input {...a} className="settings-input" value={text} disabled={disabled} onChange={(e) => change(e.target.value)} />)}
    </Field>
  );
}

/** A number field: empty removes the key; text that is not a number stays here with its problem. */
function NumberInput({ label, owner, value, hint, disabled, integer = true, onChange }: {
  label: string; owner: string; value: unknown; hint?: string; disabled: boolean; integer?: boolean; onChange: (value: number | undefined) => void;
}) {
  const outer = typeof value === 'number' ? String(value) : '';
  const [draft, setDraft] = useState(outer);
  const [problem, setProblem] = useState<string | null>(null);
  useDraftProblem(label, owner, problem);
  useEffect(() => { setDraft(outer); setProblem(null); }, [outer]);
  const change = (next: string) => {
    setDraft(next);
    if (next.trim() === '') { setProblem(null); onChange(undefined); return; }
    const n = Number(next);
    if (!Number.isFinite(n) || (integer && !Number.isInteger(n)) || n < 0) { setProblem(integer ? 'A whole number, 0 or more.' : 'A number, 0 or more.'); return; }
    setProblem(null);
    onChange(n);
  };
  return (
    <Field label={label} hint={problem ?? hint}>
      {(a) => (<input {...a} className="settings-input" inputMode={integer ? 'numeric' : 'decimal'} value={draft} disabled={disabled} aria-invalid={problem !== null} onChange={(e) => change(e.target.value)} />)}
    </Field>
  );
}

/** The output schema of an agent node, as JSON; stored once it reads as an object. */
function SchemaInput({ owner, value, disabled, onChange }: { owner: string; value: unknown; disabled: boolean; onChange: (value: unknown) => void }) {
  const schema = typeof value === 'object' && value !== null ? (value as { schema?: unknown }).schema : undefined;
  const outer = schema === undefined ? '' : JSON.stringify(schema, null, 2);
  const [draft, setDraft] = useState(outer);
  const [problem, setProblem] = useState<string | null>(null);
  useDraftProblem('Output schema (JSON)', owner, problem);
  const last = useRef(outer);
  useEffect(() => { if (outer !== last.current) { last.current = outer; setDraft(outer); setProblem(null); } }, [outer]);
  const change = (next: string) => {
    setDraft(next);
    if (next.trim() === '') { setProblem(null); last.current = ''; onChange(undefined); return; }
    try {
      const parsed: unknown = JSON.parse(next);
      if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) { setProblem('The schema is a JSON object.'); return; }
      setProblem(null);
      last.current = JSON.stringify(parsed, null, 2);
      onChange({ schema: parsed });
    } catch (e) {
      setProblem(`Not valid JSON yet: ${e instanceof Error ? e.message : ''}`);
    }
  };
  return (
    <Field label="Output schema (JSON)" hint={problem ?? 'An object with properties and required; empty for no structured output.'}>
      {(a) => (<textarea {...a} className="drawer-textarea wf-textarea mono" spellCheck={false} value={draft} disabled={disabled} aria-invalid={problem !== null} onChange={(e) => change(e.target.value)} />)}
    </Field>
  );
}

const GUARD_VALUE_HINT = 'Read as JSON when it is JSON: 3 is a number, true a boolean, ["a","b"] a list (in needs a list). Anything else is text: ok is the text ok, and "3" in quotes is the text 3. null is no value and is refused; choose exists to test that the field is there.';

/**
 * The value of a field guard. The box keeps what was typed; each change is
 * stored as `readGuardValue` reads it, and the box is only rewritten when the
 * stored value changes from elsewhere (the source, another guard).
 */
function GuardValueInput({ owner, value, onChange }: { owner: string; value: unknown; onChange: (value: unknown) => void }) {
  const stored = value === undefined || value === null ? '' : JSON.stringify(value);
  const [draft, setDraft] = useState(() => guardValueText(value));
  const [problem, setProblem] = useState<string | null>(null);
  useDraftProblem('Value', owner, problem);
  const last = useRef(stored);
  useEffect(() => { if (stored !== last.current) { last.current = stored; setDraft(guardValueText(value)); setProblem(null); } }, [stored]); // eslint-disable-line react-hooks/exhaustive-deps
  const change = (text: string) => {
    setDraft(text);
    // JSON null is no value to the server: it stays here with why, and nothing is stored.
    const refused = guardValueProblem(text);
    setProblem(refused);
    if (refused) return;
    const read = readGuardValue(text);
    last.current = JSON.stringify(read);
    onChange(read);
  };
  return (
    <Field label="Value" hint={problem ?? GUARD_VALUE_HINT}>
      {(a) => (<input {...a} className="settings-input" value={draft} aria-invalid={problem !== null} onChange={(e) => change(e.target.value)} />)}
    </Field>
  );
}

/** The guard (`when`) of `node` on the needed node `from`; `tested` is that node, for its declared output fields. */
function GuardFields({ node, from, tested, disabled, onChange }: { node: DesignNode; from: string; tested: DesignNode | null; disabled: boolean; onChange: (when: Guard | null) => void }) {
  const when = node.when && node.when.node === from ? node.when : null;
  const mode = guardMode(when);
  // The comparison as the server reads it, for the select, the value and the label alike.
  const op = when ? guardOp(when) : 'exists';
  const declared = tested ? outputFields(tested) : [];
  const listId = useId();
  const fieldHint = `${when?.field ? '' : 'No field chosen yet: the guard is not complete. '}${declared.length > 0
    ? `Declared by the output of ${from}: ${declared.join(', ')}.`
    : `The output of ${from} declares no fields: give ${from} an output schema first.`}`;
  const setMode = (next: GuardMode) => {
    if (next === 'none') onChange(null);
    else if (next === 'outcome') onChange({ node: from, outcome: 'completed' });
    else onChange({ node: from, field: '', op: 'eq', value: '' });
  };
  return (
    <fieldset className="wf-fieldset" disabled={disabled}>
      <legend>Guard on {from}</legend>
      {node.when && node.when.node !== from && <p className="hint">The guard of {node.id} tests {node.when.node}; a node has one guard. Choosing one here replaces it.</p>}
      <Field label="Run only when">
        {(a) => (<select {...a} className="settings-input" value={mode} onChange={(e) => setMode(e.target.value as GuardMode)}>
          <option value="none">Always (no guard)</option>
          <option value="outcome">{from} has an outcome</option>
          <option value="field">a field of {from}'s output holds</option>
        </select>)}
      </Field>
      {when && mode === 'outcome' && (
        <Field label="Outcome">
          {(a) => (<select {...a} className="settings-input" value={when.outcome ?? when.is ?? 'completed'} onChange={(e) => onChange({ node: from, outcome: e.target.value })}>
            <option value="completed">completed</option>
            <option value="failed">failed</option>
          </select>)}
        </Field>
      )}
      {when && mode === 'field' && (
        <>
          <Field label="Field" hint={fieldHint}>
            {(a) => (<>
              <input {...a} className="settings-input" list={declared.length > 0 ? listId : undefined} value={typeof when.field === 'string' ? when.field : String(when.field ?? '')}
                onChange={(e) => onChange({ ...when, field: e.target.value })} />
              {declared.length > 0 && <datalist id={listId}>{declared.map((f) => <option key={f} value={f} />)}</datalist>}
            </>)}
          </Field>
          <Field label="Comparison">
            {(a) => (<select {...a} className="settings-input" value={op} onChange={(e) => {
              const chosen = e.target.value;
              const next: Guard = { ...when, op: chosen };
              if (chosen === 'exists') delete next.value;
              else if (next.value === undefined || next.value === null) next.value = '';
              onChange(next);
            }}>
              {GUARD_OPS.map((o) => <option key={o} value={o}>{o}</option>)}
            </select>)}
          </Field>
          {op !== 'exists' && (
            <GuardValueInput owner={node.id} value={when.value} onChange={(value) => onChange({ ...when, value })} />
          )}
        </>
      )}
    </fieldset>
  );
}

/** The configuration of the selected node or connection; with nothing selected, the workflow's id and name. */
function ConfigPanel({ doc, node, edge, disabled, storedId, onChange, onSelect, onRemove, onStatus, onConnect, onRenamed }: {
  doc: WorkflowDoc;
  node: DesignNode | null;
  edge: ReturnType<typeof designEdges>[number] | null;
  disabled: boolean;
  storedId: string | null;
  onChange: (doc: WorkflowDoc) => void;
  onSelect: (s: Selection) => void;
  onRemove: () => void;
  onStatus: (text: string) => void;
  /** Whether it connected; a refused need stays chosen, with the focus on Add need (10-R22 A3). */
  onConnect: (from: string, to: string) => boolean;
  /** A rename: the panel stays (10-R15 A3); with Enter, the Node id field keeps focus (review 10-R11 A2). */
  onRenamed: (id: string, byEnter: boolean) => void;
}) {
  const [idDraft, setIdDraft] = useState(node?.id ?? '');
  const [idProblem, setIdProblem] = useState<string | null>(null);
  const [needDraft, setNeedDraft] = useState('');
  useEffect(() => { setIdDraft(node?.id ?? ''); setIdProblem(null); setNeedDraft(''); }, [node?.id]);
  // An id that does not read holds Save with its reason, as the other drafts do (review 10-R2 A4).
  useDraftProblem('Node id', node?.id ?? '', node ? idProblem : null);
  const set = (key: string, value: unknown) => { if (node) onChange(setNodeField(doc, node.id, key, value)); };

  if (edge) {
    const target = designNodes(doc).find((n) => n.id === edge.to);
    return (
      <section className="wf-panel" aria-labelledby="wf-panel-title">
        <h3 id="wf-panel-title" className="wf-panel-title" tabIndex={-1}>Connection {edge.from} to {edge.to}</h3>
        <p className="hint">{edge.to} needs {edge.from}: it starts after {edge.from} ends.{edge.label ? ` Guarded: ${edge.label}.` : ''}</p>
        {target && <GuardFields node={target} from={edge.from} tested={designNodes(doc).find((n) => n.id === edge.from) ?? null} disabled={disabled} onChange={(when) => onChange(setGuard(doc, target.id, when))} />}
        <div className="wf-panel-actions">
          <button type="button" className="btn btn-danger btn-sm" disabled={disabled} onClick={onRemove}>Remove connection</button>
        </div>
      </section>
    );
  }
  if (!node) {
    return (
      <section className="wf-panel" aria-labelledby="wf-panel-title">
        <h3 id="wf-panel-title" className="wf-panel-title" tabIndex={-1}>Workflow</h3>
        <TextInput label="Workflow id" value={doc.id} disabled={disabled || storedId !== null} optional={false} onChange={(value) => onChange({ ...doc, id: value ?? '' })}
          hint={storedId !== null ? 'A stored workflow keeps its id. To store it under another id, create a new workflow.' : undefined} />
        <TextInput label="Name" value={doc.name} disabled={disabled} onChange={(value) => onChange({ ...doc, name: value ?? '' })} />
        <p className="hint">Select a node or a connection to configure it. Declared inputs are edited in the source.</p>
      </section>
    );
  }
  const others = designNodes(doc).filter((n) => n.id !== node.id && !node.needs.includes(n.id));
  const guardFrom = node.when?.node && node.needs.includes(node.when.node) ? node.when.node : node.needs[0] ?? '';
  // Checked as it is typed; applied when the field is left or Enter is pressed.
  const editId = (next: string) => {
    setIdDraft(next);
    const result = renameNode(doc, node.id, next.trim());
    setIdProblem('error' in result ? result.error : null);
  };
  const commitId = (byEnter = false) => {
    const result = renameNode(doc, node.id, idDraft.trim());
    if ('error' in result) { setIdProblem(result.error); return; }
    setIdProblem(null);
    if (idDraft.trim() !== node.id) {
      onRenamed(idDraft.trim(), byEnter);
      onChange(result.doc);
      onSelect({ type: 'node', id: idDraft.trim() });
      onStatus(`Renamed ${node.id} to ${idDraft.trim()}.`);
    }
  };
  return (
    <section className="wf-panel" aria-labelledby="wf-panel-title">
      <h3 id="wf-panel-title" className="wf-panel-title" tabIndex={-1}>Node {node.id} <span className="hint">({node.kind})</span></h3>
      <fieldset className="wf-fieldset" disabled={disabled}>
        <legend className="sr-only">Node {node.id}</legend>
        <Field label="Node id" hint={idProblem ?? 'Applied when you leave the field or press Enter.'}>
          {(a) => (<input {...a} className="settings-input" value={idDraft} aria-invalid={idProblem !== null} onChange={(e) => editId(e.target.value)}
            data-field="node-id" onBlur={() => commitId()} onKeyDown={(e) => { if (e.key === 'Enter') { e.preventDefault(); commitId(true); } }} />)}
        </Field>
        {node.kind === 'agent' && (
          <>
            <TextInput label="Agent" value={node.raw.agent} disabled={disabled} optional={false} hint="The id of an enabled, approved agent." onChange={(value) => set('agent', value ?? '')} />
            <TextInput label="Prompt" value={node.raw.prompt} disabled={disabled} optional={false} multiline hint="May use {{input}}, {{inputs.<name>}} and {{nodes.<id>.output.<field>}}." onChange={(value) => set('prompt', value ?? '')} />
            <TextInput label="Vendor" value={node.raw.vendor} disabled={disabled} hint="Empty: the agent's own." onChange={(value) => set('vendor', value)} />
            <TextInput label="Model" value={node.raw.model} disabled={disabled} hint="Empty: the agent's own." onChange={(value) => set('model', value)} />
            <NumberInput owner={node.id} label="Timeout (seconds)" value={node.raw.timeoutSecs} disabled={disabled} hint="At most the agent's own." onChange={(value) => set('timeoutSecs', value)} />
            <NumberInput owner={node.id} label="Retries" value={node.raw.retries} disabled={disabled} hint="0 to 5, at most the agent's own." onChange={(value) => set('retries', value)} />
            <NumberInput owner={node.id} label="Cost limit (USD)" value={node.raw.maxCostUsd} disabled={disabled} integer={false} hint="At most the agent's own per-run limit." onChange={(value) => set('maxCostUsd', value)} />
            <SchemaInput owner={node.id} value={node.raw.output} disabled={disabled} onChange={(value) => set('output', value)} />
          </>
        )}
        {node.kind === 'approval' && (
          <NumberInput owner={node.id} label="Timeout (seconds)" value={node.raw.timeoutSecs} disabled={disabled} hint="Empty: no timeout. Without an answer in time the node fails." onChange={(value) => set('timeoutSecs', value)} />
        )}
        {node.kind === 'wait' && (
          <NumberInput owner={node.id} label="Wait (seconds)" value={node.raw.secs} disabled={disabled} hint="1 to 604800 (seven days)." onChange={(value) => set('secs', value)} />
        )}
      </fieldset>
      <fieldset className="wf-fieldset" disabled={disabled}>
        <legend>Needs</legend>
        {node.needs.length === 0 ? <p className="hint">{node.id} needs no node: it starts first.</p> : (
          <ul className="wf-needs">
            {/* fixed-list: the needs of one node */}
            {node.needs.map((need) => (
              <li key={need}>
                <button type="button" className="btn-reset wf-list-item" onClick={() => onSelect({ type: 'edge', from: need, to: node.id })}>
                  <span className="mono">{need}</span>{node.when?.node === need ? <span className="hint"> (guarded)</span> : null}
                </button>
              </li>
            ))}
          </ul>
        )}
        {others.length > 0 && (
          <div className="wf-add-need">
            <Field label="Add a need">
              {(a) => (<select {...a} className="settings-input" value={needDraft} onChange={(e) => setNeedDraft(e.target.value)}>
                <option value="">Choose a node</option>
                {others.map((n) => <option key={n.id} value={n.id}>{n.id}</option>)}
              </select>)}
            </Field>
            <button type="button" className="btn btn-secondary btn-sm" disabled={!needDraft} onClick={() => { if (onConnect(needDraft, node.id)) setNeedDraft(''); }}>Add need</button>
          </div>
        )}
      </fieldset>
      {node.needs.length > 0 && (
        <GuardFields node={node} from={guardFrom} tested={designNodes(doc).find((n) => n.id === guardFrom) ?? null} disabled={disabled} onChange={(when) => onChange(setGuard(doc, node.id, when))} />
      )}
      <div className="wf-panel-actions">
        <button type="button" className="btn btn-danger btn-sm" disabled={disabled} onClick={onRemove}>Remove node</button>
      </div>
    </section>
  );
}
