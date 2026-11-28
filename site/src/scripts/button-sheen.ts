// After a button is pressed, a thin band of light runs once along its edge, as if
// the border were glossy and lit from behind. Decorative only: skipped with reduced
// motion, and the light is an empty element hidden from assistive technology.

/** What counts as a button on the website. */
export const SHEEN_TARGETS = 'button, [role="button"], .ax-deploy, .sl-link-button';

/** One lap of the light, in milliseconds. Matches `animation-duration` in button-sheen.css. */
export const SHEEN_MS = 900;

export function mountButtonSheen(doc: Document = document): () => void {
  const reduce = doc.defaultView?.matchMedia('(prefers-reduced-motion: reduce)');

  const onClick = (event: Event) => {
    if (reduce?.matches) return;
    const target = event.target instanceof Element ? event.target.closest<HTMLElement>(SHEEN_TARGETS) : null;
    if (!target || target.matches(':disabled')) return;
    // A second press restarts the lap.
    target.querySelector(':scope > .ax-sheen')?.remove();
    if (getComputedStyle(target).position === 'static') target.classList.add('ax-sheen-host');
    const light = doc.createElement('span');
    light.className = 'ax-sheen';
    light.setAttribute('aria-hidden', 'true');
    const done = () => {
      light.remove();
      if (!target.querySelector(':scope > .ax-sheen')) target.classList.remove('ax-sheen-host');
    };
    light.addEventListener('animationend', done, { once: true });
    // Fallback when the animation never runs (for example a hidden tab).
    window.setTimeout(done, SHEEN_MS + 200);
    target.append(light);
  };

  doc.addEventListener('click', onClick, true);
  return () => doc.removeEventListener('click', onClick, true);
}
