// A remote Ax server handles the calls of one connection one at a time and
// refuses a call that waited too long (HTTP 429). Pages, background refreshes
// and the reading of large answers would otherwise all start at once, so calls
// per connection go through a small queue, and a busy answer is tried again.

/** Runs at most `max` tasks at once; the others wait in order. */
export function createLimiter(max: number) {
  let running = 0;
  const waiting: (() => void)[] = [];
  const next = () => {
    if (running >= max) return;
    const start = waiting.shift();
    if (start) {
      running++;
      start();
    }
  };
  return function run<T>(task: () => Promise<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      waiting.push(() => {
        task().then(resolve, reject).finally(() => {
          running--;
          next();
        });
      });
      next();
    });
  };
}

export const BUSY_RETRY_MS: readonly number[] = [600, 1500, 3000];

/** Runs `task`; when it fails with `isBusy`, waits and tries again (once per delay). */
export async function retryWhenBusy<T>(
  task: () => Promise<T>,
  isBusy: (error: unknown) => boolean,
  delays: readonly number[] = BUSY_RETRY_MS,
  sleep: (ms: number) => Promise<void> = (ms) => new Promise((r) => setTimeout(r, ms)),
): Promise<T> {
  for (let attempt = 0; ; attempt++) {
    try {
      return await task();
    } catch (error) {
      const delay = delays[attempt];
      if (delay === undefined || !isBusy(error)) throw error;
      await sleep(delay);
    }
  }
}
