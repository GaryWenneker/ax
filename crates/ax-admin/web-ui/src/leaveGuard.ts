// A page with unsaved work can hold a navigation until the user has answered.

export interface LeaveGuard {
  /** True while leaving would lose something. */
  dirty: () => boolean;
  /** Asked instead of navigating; `target` is the hash the user wanted. */
  ask: (target: string) => void;
}

let guard: LeaveGuard | null = null;

/** Registers the current page's guard. Pass `null` when the page goes away. */
export function setLeaveGuard(next: LeaveGuard | null): void {
  guard = next;
}

/** True when the navigation to `target` must wait; the page has been asked. */
export function holdNavigation(target: string): boolean {
  if (!guard || !guard.dirty()) return false;
  guard.ask(target);
  return true;
}
