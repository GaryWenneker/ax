// After a button is pressed, a thin band of light runs once along its edge, as if
// the border were glossy and lit from behind. Decorative only: skipped with reduced
// motion, and the light is an empty element hidden from assistive technology.
// A script can also run the light on another button by dispatching `ax:sheen` on it,
// for a press whose result shows on that button (the phone install flow).

/**
 * What counts as a button on the website: real buttons, and links drawn as buttons
 * (deploy buttons, the homepage chip link, the GitHub star, the docs' previous and
 * next blocks, Starlight link buttons, the mobile "On this page" toggle).
 */
export const SHEEN_TARGETS = [
  'button',
  '[role="button"]',
  '.ax-deploy',
  '.ax-feature-strip a',
  '.cg-star',
  '.pagination-links a',
  '.sl-link-button',
  'summary',
].join(', ');

/**
 * Copy buttons (the install buttons on the homepage, the copy button on docs code
 * blocks) get a bolder lap in a contrasting warm amber, so a copy is unmistakable.
 */
export const SHEEN_COPY = [
  // Not while the homepage button only opens the platform menu (no platform detected, as on phones).
  '[data-ax-download]:not([data-ax-action="choose"])',
  '[data-ax-install-copy]',
  '.expressive-code .copy button',
].join(', ');

/**
 * Whether a background colour is a light fill (such as the frost accent), where a
 * lighter band would vanish; there the light runs white. `rgb(…)`/`rgba(…)` input.
 */
export function isLightFill(background: string): boolean {
  const m = background.match(/rgba?\(\s*([\d.]+)[,\s]+([\d.]+)[,\s]+([\d.]+)(?:[,\s/]+([\d.]+))?/);
  if (!m) return false;
  const alpha = m[4] === undefined ? 1 : Number(m[4]);
  if (alpha < 0.5) return false;
  const lin = (v: string) => {
    const c = Number(v) / 255;
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * lin(m[1] ?? '0') + 0.7152 * lin(m[2] ?? '0') + 0.0722 * lin(m[3] ?? '0') > 0.3;
}

/** One lap of the light, in milliseconds. Matches `animation-duration` in button-sheen.css. */
export const SHEEN_MS = 900;

export function mountButtonSheen(doc: Document = document): () => void {
  const reduce = doc.defaultView?.matchMedia('(prefers-reduced-motion: reduce)');

  const play = (target: HTMLElement) => {
    if (reduce?.matches || target.matches(':disabled')) return;
    // A second press restarts the lap.
    target.querySelector(':scope > .ax-sheen')?.remove();
    const style = getComputedStyle(target);
    if (style.position === 'static') target.classList.add('ax-sheen-host');
    const light = doc.createElement('span');
    light.className = 'ax-sheen';
    if (target.matches(SHEEN_COPY)) light.dataset.tone = 'copy';
    else if (isLightFill(style.backgroundColor)) light.dataset.surface = 'fill';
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

  const onClick = (event: Event) => {
    const target = event.target instanceof Element ? event.target.closest<HTMLElement>(SHEEN_TARGETS) : null;
    if (target) play(target);
  };
  const onRequest = (event: Event) => {
    if (event.target instanceof HTMLElement) play(event.target);
  };

  doc.addEventListener('click', onClick, true);
  doc.addEventListener('ax:sheen', onRequest);
  return () => {
    doc.removeEventListener('click', onClick, true);
    doc.removeEventListener('ax:sheen', onRequest);
  };
}
