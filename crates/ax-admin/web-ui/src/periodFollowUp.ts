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
  /** The shape asked next to a grouping ("gegroepeerd … in een tabel"), or the layout's own shape. */
  shape: Shape | null;
  /** Only the commits or only the chats ("toon de commits"). */
  only: 'commits' | 'chats' | null;
}

// "toon de commits", "show the chats": the rows themselves, asked for by name.
const SHOW_ROWS = /\b(toon|laat|geef|show|list|give)\b.{0,30}\b(commits?|chats?|sessies|sessions|gesprekken)\b/i;

/** The period and the layout a follow-up asks for; null when it asks for no layout. */
export function periodFollowUp(question: string, now: number): PeriodFollowUp | null {
  const files = fileAsk(question)?.kind === 'files';
  const shape = shapeAsk(question);
  const rows = !files && SHOW_ROWS.exec(question);
  const only = layoutAsk(question)?.only ?? (rows ? (/commit/i.test(rows[2]!) ? 'commits' : 'chats') : null);
  const layout: PeriodLayout | null = groupAsk(question) ? 'groups' : shape ?? (layoutAsk(question) || rows ? 'list' : null);
  if (!layout) return null;
  return { period: questionBounds(question, now), files, layout, shape, only };
}

// Words that ask for a layout, not for a topic: a question of only these (and a period) is
// about the period's work as a whole ("geef mij gegroepeerd alle activiteiten in een tabel").
const LAYOUT_WORDS = new Set(`gegroepeerd groepeer groeperen groepeerd group grouped grouping alle al all activiteiten activiteit
  activities activity werk work qua per by op functionaliteit functionaliteiten functie functies feature features onderwerp
  onderwerpen topic topics thema theme area areas gebied onderdeel onderdelen component tabel table tabelvorm lijst lijstje
  list boom tree overzicht overview toon laat zien show geef give mij me commits commit chats chat kolommen columns indelen
  zet put display weergeven tonen`.split(/\s+/).filter(Boolean));

/** Whether a question's own words (from topicOf) only ask for a layout, so it is about a period as a whole. */
export function onlyLayoutWords(words: readonly string[]): boolean {
  return words.every((w) => LAYOUT_WORDS.has(w.toLowerCase()));
}

// Words that point back at what the chat already found ("wat was daarvan het belangrijkste?",
// "and those?"): such a follow-up stays with the chat's period and evidence.
const POINTS_BACK = /\b(daarvan|daaruit|daarin|daarover|daarna|ervan|erover|eruit|hiervan|hierover|dat|die|deze|dit|those|these|that|them|of it|about it|from it)\b/i;

/**
 * A follow-up about a topic of its own ("kan je mij informatie geven over de animatie van de
 * border?"): words of its own, no period, no layout, and nothing pointing back. It is searched
 * afresh, over all time unless a period scope is set, not in the chat's period.
 */
export function isTopicFollowUp(question: string, topicWords: readonly string[], now: number): boolean {
  if (topicWords.length === 0 || onlyLayoutWords(topicWords)) return false;
  if (questionBounds(question, now) || periodFollowUp(question, now) || fileAsk(question)) return false;
  return !POINTS_BACK.test(question);
}
