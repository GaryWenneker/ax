import { dialogOpen } from './Dialog';

/**
 * Gives the focus back to `control` once it can take it (it is enabled again), as long as the focus
 * is still where it was left (`left`, or nowhere); a person who moved it meanwhile keeps it there.
 * Tries for 10 s.
 */
export function returnWhenEnabled(control: HTMLElement, left: Element | null) {
  let tries = 0;
  const attempt = () => {
    const now = document.activeElement;
    if (!control.isConnected || (now !== left && now !== document.body && now !== null)) return;
    // The person may have scrolled away while the focus waited: giving it back does not scroll (10-R23 A4).
    control.focus({ preventScroll: true });
    if (document.activeElement === control || ++tries >= 100) return;
    window.setTimeout(attempt, 100);
  };
  window.setTimeout(attempt, 0);
}

/** Where the focus waits for `control`: its designer or other marked holder, else its card, else the main content. */
export function holderOf(control: HTMLElement): HTMLElement | null {
  const holder = control.closest<HTMLElement>('[data-focus-hold], .card') ?? document.querySelector<HTMLElement>('#main-content');
  return holder ? focusable(holder) : null;
}

/** `holder`, focusable while it holds the focus. */
function focusable(holder: HTMLElement): HTMLElement {
  if (!holder.hasAttribute('tabindex')) {
    // Focusable while it holds the focus only; it is not a stop in the Tab order.
    holder.setAttribute('tabindex', '-1');
    holder.addEventListener('blur', () => holder.removeAttribute('tabindex'), { once: true });
  }
  return holder;
}

/**
 * Outside a dialog (which does this itself), a focused control that is disabled while its change is on
 * its way would leave the focus on <body> (WCAG 2.4.3, review 10-R22 A2, A3): the focus waits on its
 * holder, where Tab and the holder's keys go on, and comes back to the control once it is enabled.
 * Returns what stops it.
 */
export function installFocusKeeper(): () => void {
  let last: HTMLElement | null = null;
  // Where the last focused control outside a dialog was: a control that goes away (a deleted row's
  // button) leaves the focus there, not on <body> (10-R23 A5).
  let lastHolder: HTMLElement | null = null;
  const onFocusIn = (event: FocusEvent) => {
    last = event.target instanceof HTMLElement ? event.target : null;
    if (last && !last.closest('.dialog')) lastHolder = last.closest<HTMLElement>('[data-focus-hold], .card');
  };
  // A press moves the focus where the person wants it: nothing is held for the control before it.
  const onPointerDown = () => { last = null; lastHolder = null; };
  document.addEventListener('focusin', onFocusIn, true);
  document.addEventListener('pointerdown', onPointerDown, true);
  const observer = new MutationObserver(() => {
    if (dialogOpen() || !last) return;
    if (!last.isConnected) {
      const active = document.activeElement;
      if ((active === null || active === document.body) && lastHolder?.isConnected) focusable(lastHolder).focus({ preventScroll: true });
      return;
    }
    if (!last.matches(':disabled')) return;
    const active = document.activeElement;
    if (active !== null && active !== document.body && active !== last) return;
    const control = last;
    const holder = holderOf(control);
    if (!holder) return;
    holder.focus({ preventScroll: true });
    returnWhenEnabled(control, holder);
  });
  observer.observe(document.body, { subtree: true, childList: true, attributes: true, attributeFilter: ['disabled'] });
  return () => {
    observer.disconnect();
    document.removeEventListener('focusin', onFocusIn, true);
    document.removeEventListener('pointerdown', onPointerDown, true);
  };
}
