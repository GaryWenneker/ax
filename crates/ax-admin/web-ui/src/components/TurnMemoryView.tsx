import { useMemo } from 'react';
import { unwrapMessage, type Cited, type EnvelopeKind } from '../envelopeModel';
import { UI_LOCALE } from '../locale';
import { parseTurnBody } from '../turnMemoryModel';
import Icon from '../ui/Icon';
import Code from './Code';
import Markdown from './Markdown';
import '../styles/turnBlade.css';

const at = (iso: string | null) => {
  if (!iso) return null;
  const ms = Date.parse(iso);
  return Number.isFinite(ms) ? new Date(ms).toLocaleString(UI_LOCALE, { dateStyle: 'medium', timeStyle: 'short' }) : null;
};

/** The envelope a message came in, as a small chip. */
export function EnvelopeChip({ kind }: { kind: EnvelopeKind | null }) {
  if (!kind) return null;
  const icon = kind === 'Coordinator' ? 'broadcast' : kind === 'Task update' ? 'tasklist' : kind === 'Agent report' ? 'hubot' : kind === 'Continued' ? 'history' : 'bell';
  return <span className="tb-chip tb-kind" data-testid="envelope-chip"><Icon name={icon} />{kind}</span>;
}

function Quote({ c, testId }: { c: Cited; testId: string }) {
  const when = at(c.at);
  return (
    <figure className="tb-quote" data-testid={testId}>
      <figcaption className="tb-quote-head">
        <span className="tb-chip"><Icon name={c.author === 'user' ? 'account' : 'hubot'} />{c.name ?? (c.author === 'user' ? 'You' : c.author ? c.author[0]!.toUpperCase() + c.author.slice(1) : 'Coordinator')}</span>
        {when && <span className="tb-chip"><Icon name="calendar" /><time dateTime={c.at ?? undefined}>{when}</time></span>}
      </figcaption>
      <blockquote className="tb-request"><Markdown text={c.text} /></blockquote>
    </figure>
  );
}

/**
 * A request as people read it: the person's own message first, quoted with author and
 * time; a coordinator's context and note as labelled secondary sections; the raw form
 * only in a closed "Raw" section, in colour. A plain request shows as a quote alone.
 */
export function RequestView({ request }: { request: string }) {
  const u = useMemo(() => unwrapMessage(request), [request]);
  if (!u.kind) return <blockquote className="tb-request"><Markdown text={request} /></blockquote>;
  return (
    <div className="tb-envelope">
      <p className="tb-envelope-head"><EnvelopeChip kind={u.kind} /></p>
      {u.asks.length > 0
        ? u.asks.map((c, i) => <Quote key={i} c={c} testId="request-ask" />)
        : u.text ? <blockquote className="tb-request" data-testid="request-ask"><Markdown text={u.text} /></blockquote>
          : <p className="hint">This message holds no words of its own.</p>}
      {u.context.length > 0 && (
        <section className="tb-sub" aria-label="Coordinator context" data-testid="request-context">
          <h4 className="tb-subhead">Coordinator context</h4>
          {u.context.map((c, i) => <Quote key={i} c={c} testId="request-context-item" />)}
        </section>
      )}
      {u.note && u.asks.length > 0 && (
        <section className="tb-sub" aria-label="Coordinator note" data-testid="request-note">
          <h4 className="tb-subhead">Coordinator note</h4>
          <div className="tb-note"><Markdown text={u.note} /></div>
        </section>
      )}
      <details className="tb-raw" data-testid="request-raw">
        <summary>Raw</summary>
        <Code text={request} language="xml" />
      </details>
    </div>
  );
}

/** A turn memory in the Vault: the request, the outcome as Markdown, and the chat as a chip. */
export default function TurnMemoryView({ body, renderChat }: { body: string; renderChat?: (chat: string, turn: number | null) => React.ReactNode }) {
  const t = useMemo(() => parseTurnBody(body), [body]);
  const chat = t.chat && renderChat ? <span className="tb-heading-extra" data-testid="turn-chat-chip">{renderChat(t.chat.id, t.chat.turn)}</span> : null;
  return (
    <div className="tb tb--inline" data-testid="turn-memory-view">
      <section className="tb-section" aria-label="Request">
        <h3 className="tb-heading"><Icon name="account" />Request{chat}</h3>
        <RequestView request={t.request} />
      </section>
      {t.outcome && (
        <section className="tb-section" aria-label="Answer">
          <h3 className="tb-heading"><Icon name="comment" />Answer</h3>
          <div className="tb-outcome"><Markdown text={t.outcome} /></div>
        </section>
      )}
      {(t.commits.length > 0 || t.files.length > 0) && (
        <section className="tb-section" aria-label="Changes">
          <h3 className="tb-heading"><Icon name="git-commit" />Changes</h3>
          <ul className="tb-plain">
            {/* fixed-list: the commits and files of one turn */}
            {t.commits.map((c) => <li key={c.hash}><span className="mono">{c.hash.slice(0, 9)}</span> {c.subject}</li>)}
            {t.files.map((f) => <li key={f.path} className="mono">{f.status ? `${f.status} ` : ''}{f.path}</li>)}
          </ul>
        </section>
      )}
    </div>
  );
}
