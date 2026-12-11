// How `ax_project_memory` answers read for the Project memory page.

export interface NoteSummary {
  topic: string;
  description: string;
  updated: string;
  chars: number;
}

export interface NoteList {
  notes: NoteSummary[];
  folder: string;
  budgetChars: number;
}

export interface Note extends NoteSummary {
  body: string;
}

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const str = (v: unknown): string => (typeof v === 'string' ? v : '');
const num = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) ? v : 0);

function summary(raw: Record<string, unknown>): NoteSummary {
  return { topic: str(raw.topic), description: str(raw.description), updated: str(raw.updated), chars: num(raw.chars) };
}

/** A `list` answer; `null` when it is not one. */
export function parseNoteList(raw: unknown): NoteList | null {
  if (!isRecord(raw) || !Array.isArray(raw.notes)) return null;
  const notes = raw.notes.filter(isRecord).map(summary).filter((n) => n.topic !== '');
  return { notes, folder: str(raw.folder), budgetChars: num(raw.budgetChars) };
}

/** A `get` (or `set`) answer: the note; `null` when there is none. */
export function parseNote(raw: unknown): Note | null {
  if (!isRecord(raw) || !isRecord(raw.note)) return null;
  const note = raw.note;
  const base = summary(note);
  return base.topic ? { ...base, body: str(note.body) } : null;
}
