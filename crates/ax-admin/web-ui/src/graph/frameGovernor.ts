// Keeps the Architecture map's layout animation smooth and on time on slow
// machines. The force layout advances one step per animation frame; when frames
// take longer (a slow laptop, a busy CPU) the governor adds layout steps per
// frame so the map settles in about the same wall-clock time, and lowers the
// drawing detail while the nodes move. Once the layout rests, the map is drawn
// at full detail again.

/** Drawing detail while nodes move: 0 full, 1 light, 2 minimal. */
export type MotionLevel = 0 | 1 | 2;

/** One frame at 60 Hz, the pace the layout's step count was tuned for. */
export const FRAME_MS = 1000 / 60;

/** Smoothing of the measured costs; higher follows changes faster. */
const EMA = 0.25;
/** At most this many extra layout steps per frame. */
const MAX_EXTRA_TICKS = 6;
/** Extra layout steps may use this much of a frame. */
const TICK_BUDGET_MS = 8;

/** Thresholds with a gap between going up and coming down, so the level does not flicker. */
const UP_1 = { draw: 9, interval: 24 };
const UP_2 = { draw: 18, interval: 40 };
const DOWN_1 = { draw: 4, interval: 19 };
const DOWN_2 = { draw: 10, interval: 28 };

function ema(prev: number, next: number): number {
  return prev + (next - prev) * EMA;
}

export class FrameGovernor {
  /** Smoothed time between frames, ms. */
  interval = FRAME_MS;
  /** Smoothed cost of one draw, ms. */
  drawMs = 0;
  /** Smoothed cost of one layout step, ms. */
  tickMs = 0.3;
  level: MotionLevel = 0;
  private last = 0;
  /** When the current animation started, and the layout steps it has taken. */
  private startedAt = 0;
  private ticks = 0;

  /** A new animation starts: the gap since the last one is not a frame. */
  start(): void {
    this.last = 0;
    this.startedAt = 0;
    this.ticks = 0;
  }

  /** Call once at the start of every animated frame. */
  frame(now: number): void {
    // After a pause (the layout rested, then a drag woke it) the pace starts anew.
    if (this.last > 0 && now - this.last > 250) this.start();
    if (this.last > 0) {
      // A long pause (a hidden tab, a debugger) says nothing about the machine.
      this.interval = ema(this.interval, Math.min(now - this.last, 120));
    }
    this.last = now;
    if (this.startedAt === 0) this.startedAt = now - FRAME_MS;
    this.ticks += 1; // the layout's own step this frame
    this.updateLevel();
  }

  recordDraw(ms: number): void {
    this.drawMs = ema(this.drawMs, ms);
    this.updateLevel();
  }

  recordTicks(ms: number, ticks: number): void {
    if (ticks <= 0) return;
    this.tickMs = ema(this.tickMs, ms / ticks);
    this.ticks += ticks;
  }

  /**
   * Layout steps to add this frame: the steps a 60 Hz machine would have taken
   * since the animation started, minus the steps taken, within the frame's
   * step budget. A slow machine catches up, so the map settles on time.
   */
  extraTicks(): number {
    if (this.startedAt === 0 || this.last === 0) return 0;
    const due = Math.floor((this.last - this.startedAt) / FRAME_MS);
    const behind = due - this.ticks;
    const room = Math.floor(TICK_BUDGET_MS / Math.max(this.tickMs, 0.05));
    return Math.max(0, Math.min(behind, room, MAX_EXTRA_TICKS));
  }

  private updateLevel(): void {
    const { drawMs: d, interval: i } = this;
    if (this.level < 2 && (d > UP_2.draw || i > UP_2.interval)) this.level = 2;
    else if (this.level < 1 && (d > UP_1.draw || i > UP_1.interval)) this.level = 1;
    else if (this.level === 2 && d < DOWN_2.draw && i < DOWN_2.interval) this.level = 1;
    else if (this.level === 1 && d < DOWN_1.draw && i < DOWN_1.interval) this.level = 0;
  }
}

/** Edges to draw while nodes move at `level`, out of `limit` at rest. */
export function motionEdgeLimit(limit: number, level: MotionLevel): number {
  if (level === 2) return Math.min(limit, 300);
  if (level === 1) return Math.max(150, Math.floor(limit / 2));
  return limit;
}
