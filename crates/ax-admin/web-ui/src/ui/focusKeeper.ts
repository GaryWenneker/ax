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
    control.focus();
    if (document.activeElement === control || ++tries >= 100) return;
    window.setTimeout(attempt, 100);
  };
  window.setTimeout(attempt, 0);
}

/** Where the focus waits for `control`: its designer or other marked holder, else its card, else the main content. */
function holderOf(control: HTMLElement): HTMLElement | null {
  const holder = control.closest<HTMLElement>('[data-focus-hold], .card') ?? document.querySelector<HTMLElement>('#main-content');
  if (!holder) return null;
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
  const onFocusIn = (event: FocusEvent) => { last = event.target instanceof HTMLElement ? event.target : null; };
  // A press moves the focus where the person wants it: nothing is held for the control before it.
  const onPointerDown = () => { last = null; };
  document.addEventListener('focusin', onFocusIn, true);
  document.addEventListener('pointerdown', onPointerDown, true);
  const observer = new MutationObserver(() => {
    if (dialogOpen() || !last || !last.isConnected || !last.matches(':disabled')) return;
    const active = document.activeElement;
    if (active !== null && active !== document.body && active !== last) return;
    const control = last;
    const holder = holderOf(control);
    if (!holder) return;
    holder.focus({ preventScroll: true });
    returnWhenEnabled(control, holder);
  });
  observer.observe(document.body, { subtree: true, attributes: true, attributeFilter: ['disabled'] });
  return () => {
    observer.disconnect();
    document.removeEventListener('focusin', onFocusIn, true);
    document.removeEventListener('pointerdown', onPointerDown, true);
  };
}
