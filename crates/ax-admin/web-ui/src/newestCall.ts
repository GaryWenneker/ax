// Several calls for the same thing can be on their way at once: the application reloads its
// connections after a change of its own, and again when a page hears that the environment
// changed. Only the newest call may change what is shown, so an older, slower answer is dropped.
//
// A call that is overtaken does not end before the newest one. Whoever waits for a call can then
// rely on what is shown being at least as new as its own request: the Connections panel shows its
// list once the list holds the connection it just saved, and puts the focus on that row.

export interface NewestOnly {
  /**
   * Runs `work`, which asks `current()` before it changes what is shown. The promise ends when
   * `work` has ended, and for a call that a newer one overtook, when the newest call has ended.
   */
  run(work: (current: () => boolean) => Promise<void>): Promise<void>;
  /** No call is the newest any more, so none changes what is shown (the page went away). */
  drop(): void;
}

export function newestOnly(): NewestOnly {
  let ticket = 0;
  let newest: Promise<void> = Promise.resolve();
  return {
    run(work) {
      const mine = ++ticket;
      const own = work(() => mine === ticket);
      // Overtaken while it ran: it ends with the call that overtook it, and that one with the next.
      const ended: Promise<void> = own.then(() => (newest === ended ? undefined : newest));
      newest = ended;
      return ended;
    },
    drop() {
      ticket += 1;
    },
  };
}
