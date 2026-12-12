import { useEffect, useMemo, useState } from 'react';
import { useActiveConnection } from '../activeConnection';
import { catalogTool, cliFor } from '../answerTools';
import { chipText, factsText, INTENTS, whatAxCanAnswer, type SourceChip } from '../askAx';
import { useNavigation } from '../store/hooks';
import Blade from '../ui/Blade';
import Code from './Code';
import { factsForModel, gatherAskAx, type AskAxEvidence } from '../askAxGather';
import { checkAnswer } from '../groundedAnswer';
import { languageOf } from '../historyAnswer';
import Icon from '../ui/Icon';
import Thinking from '../ui/Thinking';
import Markdown from './Markdown';
import { useModelReply } from './ModelAnswer';
import '../styles/askAx.css';

/** The sources an answer consulted, as chips: "History · 12 lines". A chip opens the exact calls behind it. */
export function SourceChips({ sources }: { sources: readonly SourceChip[] }) {
  const [open, setOpen] = useState<SourceChip | null>(null);
  if (sources.length === 0) return null;
  return (
    <div className="ask-sources" data-testid="ask-sources" aria-label="Sources consulted">
      <span className="ask-sources-label">Consulted</span>
      {/* fixed-list: one chip per ax tool consulted, a handful */}
      {sources.map((s) => (
        <button type="button" key={`${s.label}|${s.unit}`} className={`ask-chip${s.error ? ' ask-chip--off' : ''}`} title={s.calls.map((c) => `${c.tool} ${JSON.stringify(c.args)}`).join('\n')} onClick={() => setOpen(s)} data-testid="ask-chip">
          {chipText(s)}
          <span className="ask-chip-tools mono">{[...new Set(s.calls.map((c) => c.tool))].join(' · ')}</span>
        </button>
      ))}
      {open && <CallsBlade chip={open} onClose={() => setOpen(null)} />}
    </div>
  );
}

/** The exact calls behind a source: tool, arguments, the CLI form and what it returned. */
function CallsBlade({ chip, onClose }: { chip: SourceChip; onClose: () => void }) {
  const nav = useNavigation();
  return (
    <Blade title={`${chip.label}: the calls ax made`} subtitle={chipText(chip)} onClose={onClose} width="lg" testId="ask-calls-blade">
      <div className="ask-calls">
        {/* fixed-list: the calls behind one source, one to three */}
        {chip.calls.map((c, i) => {
          const cli = cliFor(c.tool, c.args);
          return (
            <section key={i} className="ask-call">
              <h3 className="ask-call-title mono">{c.tool}</h3>
              <p className="hint">{catalogTool(c.tool)?.answers ? `Answers questions about ${catalogTool(c.tool)!.answers}.` : ''}</p>
              <h4>Arguments</h4>
              <Code language="json" text={JSON.stringify(c.args, null, 2)} />
              <h4>On the command line</h4>
              <Code language="shell" text={cli.command ? `# also: ${cli.command}\n${cli.tool}` : cli.tool} />
              <h4>{c.error ? 'Refused' : 'What it returned'}</h4>
              {c.error ? <p className="ask-call-error">{c.error}</p> : <Code language="markdown" text={c.text || '(nothing)'} />}
            </section>
          );
        })}
        <p className="hint ask-call-log">
          <Icon name="info" /> AX Admin's own reads are not written to the call log, so these calls are shown here.{' '}
          <button type="button" className="ga-link" onClick={() => { onClose(); nav.go('activity-logs'); }}>Open the call log</button> for the calls agents made.
        </p>
      </div>
    </Blade>
  );
}

/** Hook: the routed evidence of a question, gathered once per question. */
export function useAskAx(question: string): { evidence: AskAxEvidence | null; loading: boolean } {
  const { id: connectionId } = useActiveConnection();
  const [state, setState] = useState<{ q: string; evidence: AskAxEvidence } | null>(null);
  useEffect(() => {
    const abort = new AbortController();
    void gatherAskAx(connectionId, question, Date.now(), abort.signal).then((evidence) => { if (!abort.signal.aborted) setState({ q: question, evidence }); });
    return () => abort.abort();
  }, [connectionId, question]);
  const evidence = state && state.q === question ? state.evidence : null;
  return { evidence, loading: evidence === null };
}

/**
 * Ask ax anything about the project: the question is routed to what ax can
 * really answer, the evidence comes from ax's own tools, and the model only
 * words it; what the evidence does not hold is dropped. A question ax has no
 * data for gets the list of what it can answer, never a guess.
 */
export default function AskAxAnswer({ question, onAsk }: { question: string; onAsk?: (question: string) => void }) {
  const lang = languageOf(question);
  const { evidence, loading } = useAskAx(question);
  const facts = evidence?.facts ?? [];
  const model = useModelReply(question, facts.length > 0, evidence ? factsForModel(question, facts) : null, null);
  const checked = useMemo(() => (model.phase === 'done' && model.text ? checkAnswer(model.text, factsText(facts), question, lang) : null), [model.phase, model.text, facts, question, lang]);
  if (loading || !evidence) return <Thinking label="ax is looking it up" />;
  if (evidence.intents.length === 0 || facts.length === 0) {
    const help = whatAxCanAnswer(lang);
    return (
      <div className="ask-answer" data-testid="ask-answer" data-done="true">
        <p>{evidence.intents.length === 0 ? help.intro : (lang === 'nl' ? `Ik vond niets over “${question}”. Dit kun je wel vragen:` : `Nothing found for “${question}”. You can ask:`)}</p>
        <ul className="ask-examples" data-testid="ask-examples">
          {/* fixed-list: one example per kind of question ax answers */}
          {help.examples.map((e) => <li key={e}>{onAsk ? <button type="button" className="ask-example" onClick={() => onAsk(e)}>{e}</button> : e}</li>)}
        </ul>
        <SourceChips sources={evidence.sources} />
      </div>
    );
  }
  const kinds = evidence.intents.map((id) => INTENTS.find((i) => i.id === id)!.about);
  const writing = model.phase === 'thinking' || model.phase === 'streaming' || model.phase === 'checking';
  return (
    <div className="ask-answer" data-testid="ask-answer" data-done={!writing}>
      <p className="ask-kinds hint"><Icon name="compass" /> {lang === 'nl' ? 'Gezocht naar' : 'Looked up'}: {kinds.join(' · ')}{evidence.byModel ? (lang === 'nl' ? ' (gekozen door het model)' : ' (chosen by the model)') : ''}</p>
      {writing ? <Thinking label="ax's model is writing" />
        : checked && !checked.empty ? (
          <div className="ask-model" data-testid="ask-model">
            <Markdown text={checked.text} urls />
            <p className="hint ask-check"><Icon name="shield" /> {model.by && model.by !== "ax's local model" ? (lang === 'nl' ? `Geschreven door ${model.by}, gecontroleerd tegen de bronnen hieronder` : `Worded by ${model.by}, checked against the sources below`) : (lang === 'nl' ? 'Geschreven door ax\'s lokale model, gecontroleerd tegen de bronnen hieronder' : 'Worded by ax\'s local model, checked against the sources below')}{checked.dropped > 0 ? (lang === 'nl' ? `; ${checked.dropped} regel(s) zonder bron weggelaten` : `; ${checked.dropped} line(s) without a source left out`) : ''}.</p>
          </div>
        ) : null}
      <details className="ask-facts" open={!checked || checked.empty}>
        <summary>{lang === 'nl' ? `Wat ax vond (${facts.length})` : `What ax found (${facts.length})`}</summary>
        <ol className="ask-fact-list">
          {/* fixed-list: the numbered facts, capped per source */}
          {facts.map((f) => <li key={f.n} value={f.n}><span className="ask-fact-source">{f.source}</span> {f.text}</li>)}
        </ol>
      </details>
      <SourceChips sources={evidence.sources} />
    </div>
  );
}
