// ax's local models never make things up (rule model-answers-grounded): every
// answer a model writes is checked against the evidence it was given. A line
// naming a path, code name, commit hash, number or date the evidence does not
// hold is dropped; with numbered evidence a bullet must cite a source ([n]).
// The same rules as crates/ax-neural/src/semantic/grounded.rs. Shared by the
// History answer, the Search answer and the chat component.

export interface CheckedAnswer {
  /** The lines that passed, as Markdown (or "Nothing found for …"). */
  text: string;
  dropped: number;
  /** Nothing passed or there was no evidence. */
  empty: boolean;
}

/** The facts a line states that must be in the evidence. */
export function factsOf(line: string): string[] {
  const out: string[] = [];
  for (const raw of line.split(/[\s()"'`“”‘’,;!?<>*]+/)) {
    const word = raw.replace(/^[.:]+|[.:]+$/g, '');
    if (!word) continue;
    const digit = /\d/.test(word);
    const alpha = /\p{L}/u.test(word);
    const hash = word.length >= 7 && /^[0-9a-f]+$/i.test(word) && digit && alpha;
    const num = digit && !alpha;
    const ext = word.lastIndexOf('.');
    const path = ((word.includes('/') || word.includes('\\')) && alpha)
      || (ext > 0 && /^[a-z0-9]{1,5}$/i.test(word.slice(ext + 1)) && /[a-z]/i.test(word.slice(ext + 1)));
    // A kebab-case name (rule id, topic) of three parts or more, or with a digit.
    const kebab = /^[a-z0-9]+(-[a-z0-9]+)+$/i.test(word) && alpha && ((word.match(/-/g) ?? []).length >= 2 || digit);
    const code = word.includes('::') || (word.includes('_') && alpha) || /^\p{Ll}.*\p{Lu}/u.test(word) || kebab;
    if (hash || num || path || code) out.push(word.toLowerCase());
  }
  return out;
}

function holds(evidence: string, fact: string): boolean {
  return evidence.includes(fact) || evidence.includes(fact.replace(/,/g, '.')) || evidence.includes(fact.replace(/\./g, ','));
}

/** "Nothing found for …", in the question's language. */
export function nothingFound(question: string, lang: 'nl' | 'en'): string {
  return lang === 'nl' ? `Ik vond niets over “${question.trim()}”.` : `Nothing found for “${question.trim()}”.`;
}

/** Checks a model's Markdown answer against its evidence (text the model was given). */
export function checkAnswer(answer: string, evidence: string, question: string, lang: 'nl' | 'en'): CheckedAnswer {
  const ev = evidence.toLowerCase();
  const numbers = [...evidence.matchAll(/^\s*\[(\d+)\]/gm)].map((m) => Number(m[1]));
  const numbered = numbers.length > 0;
  const none = !evidence.trim() || evidence.trim() === '(nothing found)';
  const kept: string[] = [];
  let dropped = 0;
  let bullets = 0;
  let fence = false;
  for (const line of answer.split('\n')) {
    const t = line.trim();
    if (t.startsWith('```')) { fence = !fence; kept.push(line); continue; }
    if (!t || fence) { kept.push(line); continue; }
    const bullet = /^([-*•]\s|\d+\.\s)/.test(t);
    const cites: number[] = [];
    const bare = t.replace(/\[([\d,;\s]+)\]/g, (_, list: string) => { for (const n of list.split(/[,;]/)) if (n.trim()) cites.push(Number(n.trim())); return ''; });
    const factsOk = factsOf(bare).every((f) => holds(ev, f));
    const citesOk = cites.every((n) => !numbered || numbers.includes(n));
    const keep = !none && factsOk && citesOk && (!numbered || !bullet || cites.some((n) => numbers.includes(n)));
    if (keep) { kept.push(line); if (bullet) bullets++; } else dropped++;
  }
  const body = kept.join('\n').trim();
  const empty = none || !body || (numbered && bullets === 0);
  return { text: empty ? nothingFound(question, lang) : body, dropped, empty };
}
