// A page with unsaved work can hold a navigation until the user has answered.
// Pages stay mounted once visited, so a guard names the page it protects and
// only speaks up when the user leaves that page.

export interface LeaveGuard {
  /** The page this guard protects. */
  page: string;
  /** True while leaving would lose something. */
  dirty: () => boolean;
  /** Asked instead of navigating; `target` is the hash the user wanted. */
  ask: (target: string) => void;
}

let guard: LeaveGuard | null = null;

/** Registers a page's guard. Pass `null` when the page goes away. */
export function setLeaveGuard(next: LeaveGuard | null): void {
  guard = next;
}

/** True when leaving `from` for `target` must wait; the page has been asked. */
export function holdNavigation(from: string, target: string): boolean {
  if (!guard || guard.page !== from || !guard.dirty()) return false;
  guard.ask(target);
  return true;
}
