/**
 * Live changes, app-wide: when a value already on screen changes because fresh data arrived, the
 * element that holds it gets a short, quiet highlight (`live-changed`), and a bar or chart segment
 * that changes size gets a brief brighten (`live-grew`). One MutationObserver on the document does
 * this for every page, so no page needs code for it.
 *
 * It stays calm on purpose:
 * - only elements that have been on screen for a while count; a page, row or card that just
 *   appeared never lights up (that is a mount, not a change);
 * - nothing lights up for a moment after the user scrolls, types or clicks (virtual lists reuse
 *   rows while scrolling, and the user's own edits are not news);
 * - one element lights up at most once per `COOLDOWN_MS`, and at most `MAX_PER_TICK` per frame;
 * - text fields, code, logs that stream and anything under `[data-live="off"]` are left alone;
 * - with prefers-reduced-motion the CSS shows a still outline instead of motion.
 */

/** How long an element must have been on screen before a change to it counts. */
export const SETTLE_MS = 1500;
/** After the user scrolls, types or clicks, changes are not marked for this long. */
export const QUIET_AFTER_INPUT_MS = 1500;
export const COOLDOWN_MS = 2500;
export const MAX_PER_TICK = 12;
const FLASH_MS = 1600;

/** The elements that hold one value; a change inside one of them marks the whole of it. */
export const VALUE_SELECTOR = [
  '[data-live]', '.num', '.stat-value', '.hero-value', '.tool-bar-num', '.badge', 'td', 'th[scope="row"]',
  'strong', 'dd', '.limit-pct', '.thread-tokens', '.budget-plan-name',
].join(',');
/** Elements whose size shows a value: a change to their width or height brightens them. */
export const BAR_SELECTOR = [
  '[data-live-bar] > rect:not(.usage-bar-hit)', '.tool-bar-track > span', '.usage-pct-bar > span', '.limit-bar > span',
  '.compare-split > span', '.thread-bar > span',
].join(',');
const SKIP_SELECTOR = '[data-live="off"], input, textarea, select, pre, code, .cm-editor, [contenteditable="true"]';

/** Whether a changed text is a real change worth marking (not whitespace, not a spinner tick). */
export function isMeaningfulChange(before: string | null, after: string | null): boolean {
  const a = (before ?? '').trim();
  const b = (after ?? '').trim();
  return a !== '' && b !== '' && a !== b;
}

export function installLiveChanges(root: HTMLElement = document.body): () => void {
  if (typeof MutationObserver === 'undefined') return () => {};
  /** When an element (and so its subtree) was put on screen. Elements never recorded were there at start. */
  const added = new WeakMap<Node, number>();
  const lastFlash = new WeakMap<Element, number>();
  let lastInput = 0;
  const started = performance.now();
  const onInput = () => { lastInput = performance.now(); };
  const inputs: (keyof WindowEventMap)[] = ['wheel', 'scroll', 'keydown', 'pointerdown', 'touchmove'];
  for (const e of inputs) window.addEventListener(e, onInput, { capture: true, passive: true });

  const settled = (el: Element, now: number): boolean => {
    for (let n: Node | null = el; n && n !== root; n = n.parentNode) {
      const at = added.get(n);
      if (at !== undefined && now - at < SETTLE_MS) return false;
    }
    return true;
  };

  const flash = (el: Element, cls: 'live-changed' | 'live-grew', now: number): boolean => {
    if (el.closest(SKIP_SELECTOR)) return false;
    if (!settled(el, now)) return false;
    const last = lastFlash.get(el);
    if (last !== undefined && now - last < COOLDOWN_MS) return false;
    const rect = el.getBoundingClientRect();
    // Hidden (a page kept mounted in the background) or scrolled out of view: nobody would see it.
    if (rect.width === 0 && rect.height === 0) return false;
    if (rect.bottom < 0 || rect.top > window.innerHeight || rect.right < 0 || rect.left > window.innerWidth) return false;
    lastFlash.set(el, now);
    el.classList.remove('live-changed', 'live-grew');
    // Restart the animation when the class was still on from an earlier change.
    void (el as HTMLElement).offsetWidth;
    el.classList.add(cls);
    window.setTimeout(() => el.classList.remove(cls), FLASH_MS);
    return true;
  };

  const observer = new MutationObserver((records) => {
    const now = performance.now();
    const quiet = document.hidden || now - started < SETTLE_MS || now - lastInput < QUIET_AFTER_INPUT_MS;
    const values = new Set<Element>();
    const bars = new Set<Element>();
    for (const r of records) {
      if (r.type === 'childList') {
        r.addedNodes.forEach((n) => added.set(n, now));
        if (quiet) continue;
        // A text node replaced inside a value element (React swaps text this way).
        const host = r.target instanceof Element ? r.target : r.target.parentElement;
        const textSwap = [...r.addedNodes].some((n) => n.nodeType === Node.TEXT_NODE) && [...r.removedNodes].some((n) => n.nodeType === Node.TEXT_NODE);
        if (textSwap && host) {
          const value = host.closest(VALUE_SELECTOR);
          if (value) values.add(value);
        }
      } else if (r.type === 'characterData') {
        if (quiet || !isMeaningfulChange(r.oldValue, r.target.textContent)) continue;
        const value = r.target.parentElement?.closest(VALUE_SELECTOR);
        if (value) values.add(value);
      } else if (r.type === 'attributes' && !quiet && r.target instanceof Element && r.target.matches(BAR_SELECTOR)) {
        if (r.oldValue !== r.target.getAttribute(r.attributeName ?? '')) bars.add(r.target);
      }
    }
    let shown = 0;
    for (const el of values) {
      if (shown >= MAX_PER_TICK) break;
      // The innermost value wins: a number inside a row lights up, not the whole table cell around it.
      if ([...values].some((other) => other !== el && el.contains(other))) continue;
      if (flash(el, 'live-changed', now)) shown += 1;
    }
    for (const el of bars) {
      if (shown >= MAX_PER_TICK) break;
      if (flash(el, 'live-grew', now)) shown += 1;
    }
  });
  observer.observe(root, {
    subtree: true, childList: true, characterData: true, characterDataOldValue: true,
    attributes: true, attributeOldValue: true, attributeFilter: ['style', 'height', 'width', 'y'],
  });
  return () => {
    observer.disconnect();
    for (const e of inputs) window.removeEventListener(e, onInput, { capture: true });
  };
}
