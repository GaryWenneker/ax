// The chat has one scroll area: the wheel over the composer scrolls the chat, unless the
// composer's own text box can still scroll that way. Pure, so it is tested with node.

export interface ScrollBox { scrollTop: number; scrollHeight: number; clientHeight: number }

/** Who takes a wheel turn over the composer: its text box while it can scroll that way, else the chat. */
export function composerWheel(deltaY: number, box: ScrollBox | null): 'composer' | 'chat' {
  if (deltaY === 0 || !box || box.scrollHeight <= box.clientHeight + 1) return 'chat';
  const room = deltaY > 0 ? box.scrollHeight - box.clientHeight - box.scrollTop : box.scrollTop;
  return room > 1 ? 'composer' : 'chat';
}
