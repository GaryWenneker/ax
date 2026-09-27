export interface MemoryBodyParts {
  prompt: string;
  filesNote: string | null;
  commits: string | null;
  outcome: string | null;
}

/** Split a turn-style memory body into the prompt and the labeled sections after it. */
export function splitMemoryBody(body: string): MemoryBodyParts {
  const blocks = body.replace(/\r\n/g, '\n').split(/\n\n+/);
  let prompt = '';
  let filesNote: string | null = null;
  let commits: string | null = null;
  let outcome: string | null = null;
  const extra: string[] = [];
  for (const raw of blocks) {
    const block = raw.trim();
    if (!block) continue;
    if (block.startsWith('Files:')) {
      filesNote = block.slice('Files:'.length).trim();
    } else if (block.startsWith('Commits:')) {
      commits = block.slice('Commits:'.length).trim();
    } else if (block.startsWith('Outcome:')) {
      outcome = block.slice('Outcome:'.length).trim();
    } else if (!prompt) {
      prompt = block;
    } else {
      extra.push(block);
    }
  }
  if (extra.length > 0) {
    prompt = prompt ? `${prompt}\n\n${extra.join('\n\n')}` : extra.join('\n\n');
  }
  return { prompt, filesNote, commits, outcome };
}
