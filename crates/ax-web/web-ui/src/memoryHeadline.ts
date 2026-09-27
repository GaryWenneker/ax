/** One-line label for a memory row.
 * Turn titles are stored clipped. When the body keeps the rest of that same line, show it. */
export function memoryRowHeadline(memory: { title: string; body: string }): string {
  const title = memory.title.trim();
  const first =
    memory.body
      .split('\n')
      .map((line) => line.trim())
      .find((line) => line.length > 0) ?? '';
  if (title.length > 0 && first.startsWith(title) && first.length > title.length) {
    return first;
  }
  return memory.title;
}
