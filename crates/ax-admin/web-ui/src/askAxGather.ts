// Ask ax: runs the routed tool calls against the connection and works out what
// can be computed (time spent), so the answer rests on real ax output only.

import { callTool } from './api.ts';
import { argsFor, catalogTool, toolChoices, toolsFromModel, validateCall } from './answerTools.ts';
import { classify, factsForModel, gatherFacts, planCalls, symbolsIn, type Fact, type IntentId, type SourceChip, type ToolCall, type ToolResult } from './askAx.ts';
import { languageOf } from './historyAnswer.ts';
import { parseHistory } from './historyModel.ts';
import { periodWords, questionBounds, timeAnswer, timeSpent } from './historyTime.ts';

export interface AskAxEvidence {
  intents: IntentId[];
  /** The intents came from the model's constrained choice, not from the patterns. */
  byModel: boolean;
  facts: Fact[];
  sources: SourceChip[];
}

const POLL_MS = 200;
const CLASSIFY_MS = 20_000;

/** A source's name on its chip, by intent, for a tool the model chose. */
const LABELS: Record<IntentId, string> = {
  activity: 'History', files: 'History', time: 'History', commit: 'Commit', session: 'Sessions', memory: 'Memories',
  notes: 'Project memory', code: 'Code', rules: 'Rules', calls: 'Call log', status: 'Status', specs: 'Specs',
};

/**
 * The model's choice among the numbered fact tools, or none (no model, an error,
 * too slow). It chooses tools only; ax fills in and checks the arguments.
 */
export async function chooseToolsByModel(connectionId: string, question: string, available: ReadonlySet<string> | undefined, signal?: AbortSignal): Promise<ToolCall[]> {
  try {
    const status = await callTool(connectionId, 'ax_answer', { action: 'status' });
    const st = status.structuredContent as { available?: boolean } | null;
    if (!st?.available) return [];
    const choices = toolChoices(available);
    const start = await callTool(connectionId, 'ax_answer', {
      action: 'start',
      question: `Which of the numbered ax tools would find the facts to answer this question? Answer with at most three numbers only, like [2][5]. Question: ${question}`,
      history: { topic: choices.topic, evidence: choices.evidence },
    });
    const job = (start.structuredContent as { job?: string } | null)?.job;
    if (!job) return [];
    const until = Date.now() + CLASSIFY_MS;
    while (Date.now() < until && !signal?.aborted) {
      await new Promise((r) => setTimeout(r, POLL_MS));
      const poll = await callTool(connectionId, 'ax_answer', { action: 'poll', job });
      const p = poll.structuredContent as { done?: boolean; text?: string } | null;
      if (!p?.done) continue;
      const symbols = symbolsIn(question);
      return toolsFromModel(p.text ?? '', choices.tools).slice(0, 3).flatMap((name) => {
        const args = argsFor(name, question, symbols);
        const intent = (catalogTool(name)?.intents?.[0] ?? 'status') as IntentId;
        return args ? [{ intent, tool: name, args, label: LABELS[intent], unit: 'lines' }] : [];
      });
    }
    void callTool(connectionId, 'ax_answer', { action: 'cancel', job }).catch(() => {});
  } catch {
    // No model choice: the question gets "what ax can answer".
  }
  return [];
}

/** Routes the question, calls the real ax tools and returns the numbered facts and the sources consulted. */
export async function gatherAskAx(connectionId: string, question: string, now = Date.now(), signal?: AbortSignal, available?: ReadonlySet<string>): Promise<AskAxEvidence> {
  let intents = classify(question, now);
  let calls = planCalls(intents, question, now);
  let byModel = false;
  if (intents.length === 0) {
    calls = await chooseToolsByModel(connectionId, question, available, signal);
    intents = [...new Set(calls.map((c) => c.intent))];
    byModel = calls.length > 0;
  }
  const results: ToolResult[] = await Promise.all(calls.map(async (planned) => {
    // Every call is checked against the catalogue: a fact source, its schema, a read action.
    const valid = validateCall(planned.tool, planned.args);
    if (!valid.ok) return { call: planned, text: '', structured: null, error: valid.error };
    const call = { ...planned, args: valid.args };
    try {
      const r = await callTool(connectionId, call.tool, call.args);
      return { call, text: r.isError ? '' : r.text, structured: r.isError ? null : r.structuredContent, error: r.isError ? (r.text || 'refused') : null };
    } catch (e) {
      return { call, text: '', structured: null, error: e instanceof Error ? e.message : String(e) };
    }
  }));
  // Time spent is worked out from the request times, never left to the model.
  if (intents.includes('time')) {
    const history = results.find((r) => r.call.tool === 'ax_history' && !r.error);
    const parsed = history ? parseHistory(history.structured) : null;
    if (parsed?.kind === 'overview') {
      const lang = languageOf(question);
      const named = questionBounds(question, now);
      const t = timeAnswer(timeSpent(parsed.days), periodWords(named?.label ?? 'Today', lang), lang);
      results.unshift({ call: { intent: 'time', tool: 'ax_history', args: {}, label: 'Worked out', unit: 'facts' }, text: `${t.headline}\n${t.method}`, structured: null, error: null });
    }
  }
  const { facts, sources } = gatherFacts(results);
  return { intents, byModel, facts, sources };
}

export { factsForModel };
