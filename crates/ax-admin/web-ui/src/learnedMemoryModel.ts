// What the Learned memory pages know without React (P13 decision 8). The pages
// read `ax_learned_memory` only; every state they show comes from the server.
// P13-R05 fixes the views; P13-R06 fills in how each answer is read.

/** The tool every Learned memory page reads. */
export const LEARNED_TOOL = 'ax_learned_memory';

export type LearnedViewId = 'overview' | 'knowledge' | 'conflicts' | 'datasets' | 'training' | 'evaluations';

export interface LearnedView {
  id: LearnedViewId;
  /** The page title. */
  label: string;
  /** One line under the title. */
  about: string;
}

/** One view per page of the Learned memory group, in sidebar order. */
export const LEARNED_VIEWS: readonly LearnedView[] = [
  { id: 'overview', label: 'Learned memory', about: 'Whether learned memory is on and why, what the store holds, and which parts are deferred.' },
  { id: 'knowledge', label: 'Knowledge', about: 'Derived records, advisory only, each with its lineage to the source records.' },
  { id: 'conflicts', label: 'Conflicts', about: 'Records that disagree, and how they were resolved.' },
  { id: 'datasets', label: 'Datasets', about: 'Generated datasets with their manifest, quality report and evidence.' },
  { id: 'training', label: 'Training', about: 'Training jobs with progress, time used, checkpoints and failures.' },
  { id: 'evaluations', label: 'Evaluations', about: 'Stored evaluations, read only.' },
];

export function learnedViewOf(id: string): LearnedView | undefined {
  return LEARNED_VIEWS.find((view) => view.id === id);
}
