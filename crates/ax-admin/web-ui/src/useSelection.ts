import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent } from 'react';
import { anchorOr, extendTo, prune, selectAll, selectRange, toggle, toggleAll, triState, type Row, type Selection, type TriState } from './selectionModel';

export interface SelectionControl {
  /** The ticked rows; only ever rows that are on screen and can be selected. */
  selection: Selection;
  /** How much of the rows on screen is ticked. */
  state: TriState;
  /** A click on a row's box; `shift` extends from the last clicked box. */
  pick: (id: string, shift: boolean) => void;
  /** The box above the list, or with `subset` the box of one section. */
  flip: (subset?: readonly Row[]) => void;
  clear: () => void;
  /** After a bulk run: keep only these (the rows that failed). */
  keep: (ids: readonly string[]) => void;
  /** Cmd/Ctrl+A selects all rows on screen, Escape clears. For the list element. */
  onKeyDown: (event: KeyboardEvent) => void;
  /**
   * A click on a row. Cmd/Ctrl+click ticks or unticks it, Shift+click ticks the
   * range from the anchor. Returns true when the click was used, so the row
   * must not open.
   */
  onRowClick: (event: MouseEvent, id: string) => boolean;
  /** For a row's mousedown: keeps a Shift+click from selecting text. */
  onRowMouseDown: (event: MouseEvent) => void;
  /**
   * A key on a row. Space ticks or unticks it; Shift+Arrow moves the focus and
   * stretches the range from the anchor. Returns true when the key was used.
   */
  onRowKey: (event: KeyboardEvent, id: string) => boolean;
}

/** A key or click that belongs to a control inside the row (a switch, a tick box), not to the row. */
const fromControl = (event: KeyboardEvent | MouseEvent): boolean =>
  event.target !== event.currentTarget && (event.target as HTMLElement).closest('input, button, select, textarea, a, label') !== null;

/**
 * The ticked rows of one list. `rows` are the rows on screen in screen order;
 * a row that leaves the screen leaves the selection. While `locked` (a bulk
 * action runs) nothing changes. A list that cannot be changed passes no rows,
 * and then clicks and keys are left to the page. `open` is the row shown in
 * the detail pane; `focusRow` moves the keyboard focus to a row.
 */
export function useSelection(rows: readonly Row[], locked: boolean, open: string | null = null, focusRow: (id: string) => void = () => {}): SelectionControl {
  const [picked, setPicked] = useState<Selection>(() => new Set<string>());
  const anchor = useRef<string | null>(null);
  const selection = prune(picked, rows);
  // Store the pruned set, so a row that comes back on screen is not ticked again.
  useEffect(() => { if (selection !== picked) setPicked(selection); });
  const enabled = rows.length > 0;
  const selectable = (id: string) => rows.some((row) => row.id === id && row.selectable);

  return {
    selection,
    state: triState(selection, rows),
    pick: (id, shift) => {
      if (locked) return;
      setPicked(shift ? selectRange(selection, rows, anchor.current, id) : toggle(selection, id));
      anchor.current = id;
    },
    flip: (subset = rows) => { if (!locked) setPicked(toggleAll(selection, subset)); },
    // An emptied selection has no anchor: the next range starts at the open row again.
    clear: () => { if (!locked) { setPicked(new Set<string>()); anchor.current = null; } },
    keep: (ids) => { setPicked(new Set(ids)); anchor.current = null; },
    onRowClick: (event, id) => {
      const modifier = event.metaKey || event.ctrlKey;
      if (!enabled || fromControl(event) || (!modifier && !event.shiftKey)) return false;
      if (locked) return true;
      if (event.shiftKey) {
        setPicked(selectRange(selection, rows, anchorOr(anchor.current, open, rows), id));
      } else if (selectable(id)) {
        setPicked(toggle(selection, id));
      }
      if (selectable(id)) anchor.current = id;
      return true;
    },
    onRowMouseDown: (event) => {
      if (enabled && event.shiftKey && !fromControl(event)) event.preventDefault();
    },
    onRowKey: (event, id) => {
      if (!enabled || fromControl(event) || event.altKey) return false;
      if (event.key === ' ' && !event.shiftKey) {
        event.preventDefault();
        if (!locked && selectable(id)) {
          setPicked(toggle(selection, id));
          anchor.current = id;
        }
        return true;
      }
      if (event.shiftKey && (event.key === 'ArrowDown' || event.key === 'ArrowUp')) {
        event.preventDefault();
        const at = rows.findIndex((row) => row.id === id);
        const target = rows[Math.max(0, Math.min(rows.length - 1, at + (event.key === 'ArrowDown' ? 1 : -1)))];
        if (at < 0 || !target) return true;
        if (!locked) {
          // A run starts at the anchor, or at the row the keys leave when there is none.
          const start = anchorOr(anchor.current, open, rows) ?? id;
          anchor.current = start;
          setPicked(extendTo(selection, rows, start, id, target.id));
        }
        focusRow(target.id);
        return true;
      }
      return false;
    },
    onKeyDown: (event) => {
      if (locked) return;
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === 'a') {
        event.preventDefault();
        setPicked(selectAll(rows));
      } else if (event.key === 'Escape' && selection.size > 0) {
        event.preventDefault();
        event.stopPropagation();
        setPicked(new Set<string>());
        anchor.current = null;
      }
    },
  };
}
