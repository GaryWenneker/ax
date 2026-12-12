// A follow-up that names a period and a shape at once ("toon dat van vandaag in een tabel",
// "laat de bestanden van vandaag als boom zien", "group today by feature"): ax switches the
// chat to that period and lays out that period's rows in the asked shape, both at once.
// Pure, so it is tested with node.

import { shapeAsk, type Shape } from './answerViews.ts';
import { groupAsk } from './featureGroups.ts';
import { fileAsk } from './fileAnswers.ts';
import { layoutAsk } from './followUp.ts';
import { questionBounds } from './historyTime.ts';

export type PeriodLayout = Shape | 'groups';

export interface PeriodFollowUp {
  /** The period the follow-up names; null keeps the chat's period. */
  period: ReturnType<typeof questionBounds>;
  /** Changed files (a tree or list of them) rather than the period's chats and commits. */
  files: boolean;
  /** The asked layout; null when the follow-up asks for none. */
  layout: PeriodLayout | null;
}

/** The period and the layout a follow-up asks for; null when it asks for no layout. */
export function periodFollowUp(question: string, now: number): PeriodFollowUp | null {
  const files = fileAsk(question)?.kind === 'files';
  const layout: PeriodLayout | null = groupAsk(question) ? 'groups' : shapeAsk(question) ?? (layoutAsk(question) ? 'list' : null);
  if (!layout) return null;
  return { period: questionBounds(question, now), files, layout };
}
