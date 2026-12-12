import assert from 'node:assert/strict';
import { test } from 'node:test';
import { moreItems } from './actionsModel.ts';

const noop = () => {};
const base = { onReact: noop, onReply: noop, onCopy: noop, onCopyMarkdown: noop, onDelete: noop };

test('More offers Edit & resend on the person\'s messages and Regenerate on answers', () => {
  assert.deepEqual(moreItems({ ...base, onEdit: noop }).map((i) => i.label), ['Copy as Markdown', 'Edit & resend', 'Delete from this chat']);
  assert.deepEqual(moreItems({ ...base, onRegenerate: noop }).map((i) => i.label), ['Copy as Markdown', 'Regenerate', 'Delete from this chat']);
  assert.deepEqual(moreItems({ ...base, onEdit: null, onRegenerate: null }).map((i) => i.id), ['markdown', 'delete']);
  assert.equal(moreItems(base).at(-1)?.danger, true);
});

test('each entry runs its own handler', () => {
  const ran: string[] = [];
  const items = moreItems({ ...base, onCopyMarkdown: () => ran.push('md'), onEdit: () => ran.push('edit'), onDelete: () => ran.push('del') });
  for (const i of items) i.run();
  assert.deepEqual(ran, ['md', 'edit', 'del']);
});
