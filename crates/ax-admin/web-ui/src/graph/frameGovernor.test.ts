import assert from 'node:assert/strict';
import { test } from 'node:test';
import { FRAME_MS, FrameGovernor, motionEdgeLimit } from './frameGovernor.ts';

/** Frames at `intervalMs`, each drawn in `drawMs`, taking the extra steps the governor asks for. */
function run(g: FrameGovernor, frames: number, intervalMs: number, drawMs: number, tickMs = 0.2) {
  let t = 1000;
  let steps = 0;
  for (let i = 0; i < frames; i++) {
    t += intervalMs;
    g.frame(t);
    const extra = g.extraTicks();
    if (extra) g.recordTicks(extra * tickMs, extra);
    steps += 1 + extra;
    g.recordDraw(drawMs);
  }
  return { steps, ms: frames * intervalMs };
}

test('a fast machine keeps full detail and one layout step per frame', () => {
  const g = new FrameGovernor();
  run(g, 60, FRAME_MS, 2);
  assert.equal(g.level, 0);
  assert.equal(g.extraTicks(), 0);
});

test('a slow machine catches up, so the layout takes the same time', () => {
  const g = new FrameGovernor();
  const { steps, ms } = run(g, 60, 50, 6); // 20 fps for 3 s
  const expected = ms / FRAME_MS;
  assert.ok(steps >= expected - 4 && steps <= expected + 1, `${steps} steps in ${ms} ms`);
  assert.ok(g.level >= 1);
});

test('expensive layout steps limit the catching up', () => {
  const g = new FrameGovernor();
  const cheap = run(g, 30, 66, 6, 2).steps; // 2 ms a step: up to 4 extra
  g.start();
  const dear = run(g, 30, 66, 6, 10).steps; // 10 ms a step: none extra
  assert.ok(cheap > 90, `${cheap}`);
  assert.ok(dear < 45, `${dear}`);
});

test('slow drawing lowers the detail, and it comes back with a gap', () => {
  const g = new FrameGovernor();
  run(g, 30, FRAME_MS, 25);
  assert.equal(g.level, 2);
  run(g, 30, FRAME_MS, 7);
  assert.equal(g.level, 1, 'between the thresholds the level holds');
  run(g, 30, FRAME_MS, 1);
  assert.equal(g.level, 0);
});

test('a pause between animations does not count as a slow frame', () => {
  const g = new FrameGovernor();
  run(g, 30, FRAME_MS, 1);
  g.start();
  g.frame(1_000_000);
  run(g, 1, FRAME_MS, 1);
  assert.equal(g.level, 0);
  assert.equal(g.extraTicks(), 0);
});

test('edges while moving', () => {
  assert.equal(motionEdgeLimit(2000, 0), 2000);
  assert.equal(motionEdgeLimit(2000, 1), 1000);
  assert.equal(motionEdgeLimit(350, 1), 175);
  assert.equal(motionEdgeLimit(2000, 2), 300);
  assert.equal(motionEdgeLimit(200, 2), 200);
});

test('waking after a rest does not catch up on the rest', () => {
  const g = new FrameGovernor();
  run(g, 30, FRAME_MS, 1);
  g.frame(60_000); // a drag wakes the layout a minute later
  assert.equal(g.extraTicks(), 0);
});
