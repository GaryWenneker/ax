// Questions about files and code in a chat with ax, answered from ax's own data: the files
// the period's commits changed (as a tree, each opening its diff) and the source of a symbol
// (ax_node). Pure, so it is tested with node.

import type { ChangedFile } from './chatMemoryModel.ts';
import { isFileQuestion, type PeriodFile } from './historyFiles.ts';

export type FileAsk =
  | { kind: 'files'; path: string | null }
  | { kind: 'code'; symbol: string };

const FILES_WORD = /\b(bestanden|bestand|files?|mappen|folders?)\b/i;
const SHOW = /\b(laat|toon|geef|zet|show|list|give|put|display)\b/i;
// "wat is er aan ledger.rs veranderd", "what changed in src/ledger.rs", "wijzigingen in X"
const CHANGED_IN = [
  /\b(?:wat|what)\s+(?:is|was|has|have)?\s*(?:er\s+)?(?:aan|in|to)\s+[`'"]?([\w./\\-]+\.\w+|[\w-]+\/[\w./-]+)[`'"]?\s+(?:veranderd|gewijzigd|aangepast|changed|modified)/i,
  /\b(?:what|wat)\s+(?:changed|veranderde|wijzigde)\s+(?:in|aan|to)\s+[`'"]?([\w./\\-]+\.\w+|[\w-]+\/[\w./-]+)[`'"]?/i,
  /\b(?:wijzigingen|veranderingen|changes|diff)\s+(?:in|aan|van|to|of)\s+[`'"]?([\w./\\-]+\.\w+|[\w-]+\/[\w./-]+)[`'"]?/i,
];
// "laat de code van record_payment zien", "show the code of Ledger::record", "broncode van X"
const CODE_OF = /\b(?:code|broncode|bron|source|implementatie|implementation)\s+(?:van|of|for|voor)\s+(?:de\s+|het\s+|the\s+)?(?:functie\s+|function\s+|methode\s+|method\s+|struct\s+|class\s+|klasse\s+)?[`'"]?([A-Za-z_][\w:.]*(?:\(\))?)[`'"]?/i;

const clean = (s: string) => s.replace(/\(\)$/, '').replace(/[.,;:!?]+$/, '');

/** What a follow-up asks about files or code, or null when it is about something else. */
export function fileAsk(question: string): FileAsk | null {
  const code = CODE_OF.exec(question);
  if (code && !/\b(bestand|file)\b/i.test(code[0])) {
    const symbol = clean(code[1]!);
    // "de code van gisteren" is about a period, not a symbol.
    if (symbol && !/^(gisteren|vandaag|eergisteren|today|yesterday|vorige|last|deze|this)$/i.test(symbol)) return { kind: 'code', symbol };
  }
  for (const re of CHANGED_IN) {
    const m = re.exec(question);
    if (m) return { kind: 'files', path: clean(m[1]!) };
  }
  if (isFileQuestion(question)) return { kind: 'files', path: null };
  if (FILES_WORD.test(question) && (SHOW.test(question) || /\b(boom|tree|lijst|list)\b/i.test(question))) return { kind: 'files', path: null };
  return null;
}

/** Files whose path holds the asked name (case ignored); all files without a name. */
export function filesMatching(files: readonly PeriodFile[], path: string | null): PeriodFile[] {
  if (!path) return [...files];
  const want = path.toLowerCase().replace(/\\/g, '/').replace(/^\.\//, '');
  return files.filter((f) => f.path.toLowerCase().endsWith(want) || f.path.toLowerCase().includes(want));
}

/** The files as the shared tree takes them; a field the commits do not give stays out. */
export function treeFiles(files: readonly PeriodFile[]): ChangedFile[] {
  return files.map((f) => ({
    path: f.path,
    memoryId: f.path,
    status: f.status,
    ...(f.binary ? {} : { added: f.added, removed: f.removed }),
  }));
}

/** The line above the tree, in the question's language. */
export function filesIntro(files: readonly PeriodFile[], path: string | null, periodName: string, lang: 'nl' | 'en'): string {
  const commits = new Set(files.flatMap((f) => f.commits.map((c) => c.hash))).size;
  const n = files.length;
  if (path && n === 0) return lang === 'nl' ? `${periodName} veranderde geen commit iets aan ${path}.` : `${periodName} no commit changed ${path}.`;
  if (n === 0) return lang === 'nl' ? `${periodName} is er in de commits geen bestand aangepast.` : `${periodName} no commit changed a file.`;
  const what = path
    ? (lang === 'nl' ? `${n === 1 ? '1 bestand' : `${n} bestanden`} met “${path}”` : `${n === 1 ? '1 file' : `${n} files`} matching “${path}”`)
    : (lang === 'nl' ? (n === 1 ? '1 bestand' : `${n} bestanden`) : (n === 1 ? '1 file' : `${n} files`));
  return lang === 'nl'
    ? `${periodName}: ${what} aangepast in ${commits} ${commits === 1 ? 'commit' : 'commits'}. Kies een bestand voor de diff.`
    : `${periodName}: ${what} changed in ${commits} ${commits === 1 ? 'commit' : 'commits'}. Choose a file for its diff.`;
}
