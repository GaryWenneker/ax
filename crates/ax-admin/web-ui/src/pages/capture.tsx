import { useState, type FormEvent } from 'react';
import type { Tool } from '../api';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Markdown from '../components/Markdown';
import { draftFrom, draftProblem, itemArgument, itemFrom, type Draft } from '../policyModel';
import { useNavigation, usePersistentState, useStore, useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { PageCard, PageHero, PageShell } from '../ui/Layout';

type Fields = Record<string, unknown>;
const fields = (v: unknown): Fields => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Fields) : {});

/** The proposal inside an `ax_policy_capture` propose answer, wherever it sits. */
export function proposalFrom(structured: unknown): { frontmatter: Fields; body: string } | null {
  const top = fields(structured);
  for (const candidate of [top.captureProposal, top.proposal, top.rule, top]) {
    const c = fields(candidate);
    const front = fields(c.frontmatter);
    if (typeof c.body === 'string' && (typeof front.id === 'string' || typeof c.suggestedId === 'string')) {
      return { frontmatter: { ...front, id: front.id ?? c.suggestedId }, body: c.body };
    }
  }
  return null;
}

/** The `action` values a tool's input schema allows. */
export function actionsOf(schema: unknown): string[] {
  const values = fields(fields(fields(schema).properties).action).enum;
  return Array.isArray(values) ? values.filter((v): v is string => typeof v === 'string') : [];
}

const EXAMPLES = [
  'Always write commit messages in English.',
  'Never call the payment API from the frontend.',
  'Every new endpoint needs an integration test.',
];

export function CapturePage({ tools }: { tools: readonly Tool[] }) {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  const nav = useNavigation();
  const canSave = actionsOf(tools.find((t) => t.name === 'ax_policy_capture')?.inputSchema).includes('save');
  const [sentence, setSentence] = usePersistentState('capture:sentence', '');
  const [draft, setDraft] = useState<Draft | null>(null);
  const [busy, setBusy] = useState<'propose' | 'save' | null>(null);
  const [error, setError] = useState<string | null>(null);

  const propose = async (event: FormEvent) => {
    event.preventDefault();
    if (!sentence.trim()) return;
    setBusy('propose');
    setError(null);
    try {
      const result = await callTool(connection.id, 'ax_policy_capture', { action: 'propose', prompt: sentence.trim() });
      const proposal = proposalFrom(result.structuredContent);
      if (result.isError || !proposal) throw new Error(result.text || 'Ax did not read a rule in this sentence. Start with "always" or "never".');
      const item = itemFrom('rule', { ...proposal.frontmatter, body: proposal.body });
      setDraft(draftFrom(item, proposal.body));
    } catch (e) {
      setError(e instanceof Error ? e.message : 'The proposal failed');
    } finally {
      setBusy(null);
    }
  };

  const save = async () => {
    if (!draft) return;
    const problem = draftProblem('rule', draft);
    if (problem) { setError(problem); return; }
    setBusy('save');
    setError(null);
    try {
      const rule = itemArgument('rule', draft);
      const result = await callTool(connection.id, 'ax_policy_capture', { action: 'save', prompt: sentence.trim(), rule });
      if (result.isError) throw new Error(result.text || 'The environment did not save the rule');
      toast('ok', `${draft.id} is a rule now. Agents follow it from their next turn.`);
      store.invalidate(['ax_rules']);
      setDraft(null);
      setSentence('');
      nav.go('shared-rules', draft.id.trim());
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Saving failed');
    } finally {
      setBusy(null);
    }
  };

  const set = (patch: Partial<Draft>) => setDraft((d) => (d ? { ...d, ...patch } : d));

  return (
    <PageShell>
      <PageHero eyebrow="Shared Intelligence" title="Capture" subtitle="Say it once, every agent remembers. Type how this team works; Ax turns it into a rule." />
      <PageCard>
        <form className="capture-form" onSubmit={(e) => void propose(e)}>
          <textarea
            className="capture-input"
            value={sentence}
            onChange={(e) => setSentence(e.target.value)}
            placeholder="Always …  /  Never …"
            aria-label="The rule in your own words"
            rows={2}
            onKeyDown={(e) => { if (e.key === 'Enter' && (e.metaKey || e.ctrlKey)) void propose(e); }}
          />
          <div className="capture-bar">
            <div className="chip-list">
              {EXAMPLES.map((ex) => <button key={ex} type="button" className="chip chip--button" onClick={() => setSentence(ex)}>{ex}</button>)}
            </div>
            <button type="submit" className="btn" disabled={!sentence.trim() || busy !== null}>
              <Icon name="sparkle" /> {busy === 'propose' ? 'Reading…' : 'Propose a rule'}
            </button>
          </div>
        </form>
        {error && <div className="card-body"><div className="settings-toast settings-toast--err" role="alert">{error}</div></div>}
      </PageCard>

      {draft && (
        <PageCard title="Proposed rule" description="Adjust what you like, then save it for the whole project." className="capture-proposal">
          <div className="admin-form">
            <div className="edit-grid">
              <div className="admin-field">
                <label htmlFor="cap-id">Id</label>
                <input id="cap-id" className="settings-input settings-input--mono" value={draft.id} onChange={(e) => set({ id: e.target.value })} />
              </div>
              <div className="admin-field">
                <label htmlFor="cap-level">Level</label>
                <select id="cap-level" className="settings-input" value={draft.level} onChange={(e) => set({ level: e.target.value as Draft['level'] })}>
                  <option value="CRITICAL">critical: binding</option>
                  <option value="WARNING">warning: should</option>
                  <option value="INFO">info: good to know</option>
                </select>
              </div>
              <div className="admin-field">
                <label htmlFor="cap-triggers">Triggers</label>
                <input id="cap-triggers" className="settings-input" value={draft.triggers} onChange={(e) => set({ triggers: e.target.value })} />
              </div>
              <div className="admin-field">
                <label htmlFor="cap-globs">Files</label>
                <input id="cap-globs" className="settings-input settings-input--mono" value={draft.globs} onChange={(e) => set({ globs: e.target.value })} placeholder="all files" />
              </div>
            </div>
            <div className="capture-preview">
              <textarea className="settings-input settings-input--mono edit-body" value={draft.body} onChange={(e) => set({ body: e.target.value })} aria-label="Rule text" />
              <div className="capture-rendered"><Markdown text={draft.body} /></div>
            </div>
            <div className="admin-actions admin-actions--end">
              <button type="button" className="btn btn-subtle" onClick={() => setDraft(null)}>Discard</button>
              <button type="button" className="btn" onClick={() => void save()} disabled={busy !== null || !canSave} title={canSave ? undefined : 'This connection has read access only'}>
                {busy === 'save' ? 'Saving…' : canSave ? 'Save rule' : 'Save needs write access'}
              </button>
            </div>
          </div>
        </PageCard>
      )}
    </PageShell>
  );
}
