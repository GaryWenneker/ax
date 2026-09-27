import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { splitMemoryBody } from './memoryDetail.ts';

describe('splitMemoryBody', () => {
  it('splits a turn body into prompt, files, commits, and outcome', () => {
    const body = [
      'als je op het azure devops board kijkt, zie je dat ik meer tickets open heb staan.',
      '',
      'Files: .husky/commit-msg, package.json',
      '',
      'Commits:',
      '- 9183e498c Keep only the commit-msg hook.',
      '',
      'Outcome: Nine open pull requests now match PR 421.',
    ].join('\n');
    assert.deepEqual(splitMemoryBody(body), {
      prompt: 'als je op het azure devops board kijkt, zie je dat ik meer tickets open heb staan.',
      filesNote: '.husky/commit-msg, package.json',
      commits: '- 9183e498c Keep only the commit-msg hook.',
      outcome: 'Nine open pull requests now match PR 421.',
    });
  });

  it('keeps an unstructured body as the prompt', () => {
    assert.deepEqual(splitMemoryBody('Use tokio spawn_blocking for file IO.'), {
      prompt: 'Use tokio spawn_blocking for file IO.',
      filesNote: null,
      commits: null,
      outcome: null,
    });
  });

  it('returns an empty prompt for a blank body', () => {
    assert.deepEqual(splitMemoryBody('  \n\n  '), {
      prompt: '',
      filesNote: null,
      commits: null,
      outcome: null,
    });
  });
});
