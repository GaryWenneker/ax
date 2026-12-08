import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fitView, MAX_ZOOM, MIN_ZOOM, zoomAt } from './viewport.ts';

test('fit puts the centre of the bounds in the centre of the viewport and keeps them inside', () => {
  const v = fitView({ minX: -110, minY: -10, maxX: 110, maxY: 10 }, 500, 300, 20);
  assert.ok(Math.abs(v.x - 250) < 1e-9 && Math.abs(v.y - 150) < 1e-9);
  assert.ok(220 * v.k <= 460 + 1e-9);
  // Huge bounds are not shrunk below the minimum zoom.
  assert.equal(fitView({ minX: 0, minY: 0, maxX: 1e6, maxY: 1e6 }, 500, 300).k, MIN_ZOOM);
});

test('zoom keeps the point under the pointer still and stays within its limits', () => {
  const z = zoomAt({ x: 0, y: 0, k: 1 }, 2, 100, 50);
  assert.equal((100 - z.x) / z.k, 100);
  assert.equal((50 - z.y) / z.k, 50);
  assert.equal(zoomAt({ x: 0, y: 0, k: 3 }, 10, 0, 0).k, MAX_ZOOM);
  assert.equal(zoomAt({ x: 0, y: 0, k: 0.3 }, 0.1, 0, 0).k, MIN_ZOOM);
});
