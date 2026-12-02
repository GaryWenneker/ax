/** Whether a log line or memory is the conversation cache, the working context, or the per-turn report that names both. */
export function contextMarks(text: string): { cache: boolean; working: boolean } {
  const report = /ax_context_report/i.test(text);
  return {
    cache: report || /\[ax cache hit\]|conversation cache|ax_context_cache/i.test(text),
    working: report || /ax_working_context|tool=ax_session|working context/i.test(text),
  };
}
