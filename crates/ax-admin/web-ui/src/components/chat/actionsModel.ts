// What the hover bar of a chat message offers. Pure, so it is tested with node.

export interface MessageActionHandlers {
  /** Opens the reaction picker at this button. */
  onReact: (anchor: HTMLElement) => void;
  onReply: () => void;
  onCopy: () => void;
  onCopyMarkdown: () => void;
  /** The person's own messages only. */
  onEdit?: (() => void) | null;
  /** Model answers only. */
  onRegenerate?: (() => void) | null;
  onDelete: () => void;
}

/** One entry of the More menu. */
export interface MoreItem { id: string; label: string; icon: string; run: () => void; danger?: boolean }

/** The More menu's entries for a message: Copy as Markdown, Edit & resend or Regenerate, Delete. */
export function moreItems(h: MessageActionHandlers): MoreItem[] {
  const items: MoreItem[] = [{ id: 'markdown', label: 'Copy as Markdown', icon: 'markdown', run: h.onCopyMarkdown }];
  if (h.onEdit) items.push({ id: 'edit', label: 'Edit & resend', icon: 'edit', run: h.onEdit });
  if (h.onRegenerate) items.push({ id: 'regenerate', label: 'Regenerate', icon: 'refresh', run: h.onRegenerate });
  items.push({ id: 'delete', label: 'Delete from this chat', icon: 'trash', run: h.onDelete, danger: true });
  return items;
}
