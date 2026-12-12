// What a blade (the slide-over editor of ui/Blade.tsx) does when it is asked
// to close. Pure, so the tests run in node.

/** Close at once, ask before unsaved changes are thrown away, or wait while a save is on its way. */
export type CloseStep = 'close' | 'ask' | 'wait';

export function closeStep(dirty: boolean, busy: boolean): CloseStep {
  if (busy) return 'wait';
  return dirty ? 'ask' : 'close';
}

/** The question before unsaved changes are thrown away. */
export function discardQuestion(what: string): { title: string; message: string; confirm: string; cancel: string } {
  return {
    title: 'Discard unsaved changes?',
    message: `The changes to ${what} are not saved. Closing throws them away; what is stored stays as it is.`,
    confirm: 'Discard',
    cancel: 'Keep editing',
  };
}
