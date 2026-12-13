// Padding guard (Gary, 2026-12-13: content never runs against the edge of a card, table, blade or
// dialog). `paddingViolations` runs in the page: for every visible card and dialog (blades are
// dialogs too) it measures where text, controls, chips and pictures are actually drawn, cut by any
// scroller or ellipsis between them and the panel, and reports each one closer than `min` pixels to
// the panel's left or right edge. e2e/padding.spec.ts runs it on every page; in a dev build it is
// also `window.__axPaddingViolations()` for the browser console.

export interface PaddingViolation {
  /** The panel: its tag, classes and label, to find it again. */
  panel: string;
  /** What touches the edge: its tag, classes and the start of its text. */
  what: string;
  side: 'left' | 'right';
  /** Pixels between what is drawn and the panel's edge (negative: drawn past it). */
  gap: number;
}

export const PANELS = '.card, .dialog';

/** Runs in the browser. Self-contained, so Playwright can send it into the page. */
export function paddingViolations(min = 8, panels = '.card, .dialog'): PaddingViolation[] {
  const out: PaddingViolation[] = [];
  const visible = (r: DOMRect) => r.width > 0.5 && r.height > 0.5;
  const describe = (el: Element) => {
    const cls = typeof el.className === 'string' ? el.className.trim().split(/\s+/).filter(Boolean).slice(0, 3).join('.') : '';
    const text = (el.textContent ?? '').trim().replace(/\s+/g, ' ').slice(0, 50);
    return `${el.tagName.toLowerCase()}${cls ? `.${cls}` : ''}${text ? ` "${text}"` : ''}`;
  };
  // The part of `r` that is drawn: cut by every ancestor up to `stop` that clips. Text is also cut
  // by the element that holds it (an ellipsis cell clips its own text).
  const clipped = (el: Element, r: DOMRect, stop: Element, self: boolean): DOMRect | null => {
    let left = r.left;
    let right = r.right;
    let top = r.top;
    let bottom = r.bottom;
    for (let a: Element | null = self ? el : el.parentElement; a && a !== stop; a = a.parentElement) {
      const cs = getComputedStyle(a);
      if (cs.overflowX !== 'visible' || cs.overflowY !== 'visible') {
        const b = a.getBoundingClientRect();
        // The holder of the text cuts it where its padding starts: that is where an ellipsis is drawn.
        const own = self && a === el;
        const pl = own ? parseFloat(cs.paddingLeft) || 0 : 0;
        const pr = own ? parseFloat(cs.paddingRight) || 0 : 0;
        const c = new DOMRect(b.left + pl, b.top, Math.max(0, b.width - pl - pr), b.height);
        // Cut by a sideways scroller that has more to show: the rest is one scroll away, and a
        // scroller's edge is not padding to keep. Only the parts it does not cut are measured.
        const scrolls = (cs.overflowX === 'auto' || cs.overflowX === 'scroll') && a.scrollWidth > a.clientWidth + 1;
        if (scrolls && (r.left < c.left - 0.5 || r.right > c.right + 0.5)) return null;
        left = Math.max(left, c.left);
        right = Math.min(right, c.right);
        top = Math.max(top, c.top);
        bottom = Math.min(bottom, c.bottom);
      }
    }
    return right - left > 0.5 && bottom - top > 0.5 ? new DOMRect(left, top, right - left, bottom - top) : null;
  };
  for (const panel of Array.from(document.querySelectorAll(panels))) {
    const box = panel.getBoundingClientRect();
    if (!visible(box) || getComputedStyle(panel).visibility === 'hidden' || panel.closest('[hidden]')) continue;
    // A panel inside another panel is measured on its own.
    const own = (el: Element) => el.closest(panels) === panel;
    const label = panel.getAttribute('aria-label');
    const name = `${describe(panel).split(' "')[0]}${label ? ` [${label}]` : ''}`;
    const check = (el: Element, r: DOMRect, self = false) => {
      if (!visible(r) || el.closest('[data-bleed], .vlist-spacer, [aria-hidden="true"]')) return;
      const shown = clipped(el, r, panel, self);
      if (!shown || shown.bottom <= box.top || shown.top >= box.bottom) return;
      const leftGap = Math.round(shown.left - box.left);
      const rightGap = Math.round(box.right - shown.right);
      if (leftGap < min) out.push({ panel: name, what: describe(el), side: 'left', gap: leftGap });
      if (rightGap < min) out.push({ panel: name, what: describe(el), side: 'right', gap: rightGap });
    };
    const walker = document.createTreeWalker(panel, NodeFilter.SHOW_TEXT);
    for (let n = walker.nextNode(); n; n = walker.nextNode()) {
      const host = n.parentElement;
      if (!host || !n.textContent?.trim() || !own(host)) continue;
      const cs = getComputedStyle(host);
      if (cs.visibility === 'hidden' || cs.display === 'none') continue;
      const range = document.createRange();
      range.selectNodeContents(n);
      for (const r of Array.from(range.getClientRects())) check(host, r, true);
    }
    for (const el of Array.from(panel.querySelectorAll('input:not([type=hidden]), select, textarea, button, img, .chip, .badge'))) {
      if (!own(el)) continue;
      // A row-wide button (a list row you click) may span the panel: what counts is where its
      // padding lets its content start and end.
      const r = el.getBoundingClientRect();
      if (el.tagName === 'BUTTON') {
        const cs = getComputedStyle(el);
        const pl = parseFloat(cs.paddingLeft) || 0;
        const pr = parseFloat(cs.paddingRight) || 0;
        check(el, new DOMRect(r.left + pl, r.top, Math.max(0, r.width - pl - pr), r.height));
      } else check(el, r);
    }
  }
  // One line per element and side.
  return [...new Map(out.map((v) => [`${v.panel}|${v.what}|${v.side}`, v])).values()];
}
