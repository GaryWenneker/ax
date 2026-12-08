// Pan and zoom for the workflow canvases (designer and run view). These were
// part of the old Architecture map's force layout; the map now has its own
// renderer, so the view helpers the workflow pages use live here.

export interface Bounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

/** Pan and zoom: screen = layout * k + (x, y). */
export interface View {
  x: number;
  y: number;
  k: number;
}

export const MIN_ZOOM = 0.2;
export const MAX_ZOOM = 4;

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

/** The view that shows all of `b` inside a `width` x `height` viewport. */
export function fitView(b: Bounds, width: number, height: number, margin = 24): View {
  const w = Math.max(1, b.maxX - b.minX);
  const h = Math.max(1, b.maxY - b.minY);
  const k = clamp(Math.min((width - margin * 2) / w, (height - margin * 2) / h), MIN_ZOOM, 1.6);
  return { k, x: width / 2 - ((b.minX + b.maxX) / 2) * k, y: height / 2 - ((b.minY + b.maxY) / 2) * k };
}

/** Zooms by `factor` keeping the screen point (px, py) still. */
export function zoomAt(view: View, factor: number, px: number, py: number): View {
  const k = clamp(view.k * factor, MIN_ZOOM, MAX_ZOOM);
  const f = k / view.k;
  return { k, x: px - (px - view.x) * f, y: py - (py - view.y) * f };
}
