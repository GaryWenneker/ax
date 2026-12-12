import { memo, useMemo, useState, type ReactNode } from 'react';
import { preflightParts, sectionLabel, type Audit, type PolicyChip, type PolicyItem, type PolicyNote, type PolicySection, type PreflightPart } from '../preflightViewModel';
import { FOLD_LINES } from '../taggedTextModel';
import { useNavigation } from '../store/hooks';
import Icon from '../ui/Icon';
import Badge from './Badge';
import Code from './Code';
import Markdown from './Markdown';
import SessionLink from './SessionLink';
import TaggedText from './TaggedText';

const LEVEL_TONE = { CRITICAL: 'danger', WARNING: 'warn', INFO: 'info' } as const;
const LEVEL_ICON = { CRITICAL: 'flame', WARNING: 'warning', INFO: 'info' } as const;

/** A rule or skill named in the answer: opens it on the Rules or Skills page, in its blade. */
function Chip({ chip, open }: { chip: PolicyChip; open: ((chip: PolicyChip) => void) | null }) {
  const tone = chip.level ? LEVEL_TONE[chip.level] : 'muted';
  const label = chip.redacted ? 'redacted' : chip.id;
  const title = chip.redacted
    ? 'A private rule: its name is not shown'
    : `${chip.kind === 'skill' ? 'Skill' : 'Rule'} ${chip.id}${chip.level ? ` (${chip.level.toLowerCase()})` : ''}`;
  const body = (
    <>
      {chip.level && <Icon name={LEVEL_ICON[chip.level]} className="pf-chip-icon" />}
      {chip.kind === 'skill' && <Icon name="book" className="pf-chip-icon" />}
      <span className="pf-chip-name mono">{label}</span>
    </>
  );
  const cls = `pf-chip pf-chip--${chip.redacted ? 'redacted' : tone}`;
  if (!open || chip.redacted) return <span className={cls} title={title}>{body}</span>;
  return <button type="button" className={`${cls} pf-chip--button`} title={`${title}\nOpen it`} onClick={() => open(chip)}>{body}</button>;
}

function Note({ note, open }: { note: PolicyNote; open: ((chip: PolicyChip) => void) | null }) {
  return (
    <div className="pf-note">
      <p className="pf-note-label">{note.label}</p>
      {/* fixed-list: the rules one answer names */}
      <ul className="pf-chips">{note.chips.map((chip, i) => <li key={`${chip.id}-${i}`}><Chip chip={chip} open={open} /></li>)}</ul>
      {note.after && <Markdown className="pf-note-after" text={note.after} />}
    </div>
  );
}

function Item({ item, open }: { item: PolicyItem; open: ((chip: PolicyChip) => void) | null }) {
  const long = item.body.split('\n').length >= FOLD_LINES * 3;
  const head = (
    <>
      <Chip chip={{ id: item.id, kind: item.kind, level: item.level, redacted: false }} open={open} />
      {item.summary && <span className="hint">summary</span>}
    </>
  );
  return (
    <details className="pf-item" open={!long}>
      <summary className="pf-item-head"><Icon name="chevron-right" className="pf-chevron" />{head}</summary>
      {item.body && <Markdown className="pf-item-body" text={item.body} />}
    </details>
  );
}

function Section({ section, open }: { section: PolicySection; open: ((chip: PolicyChip) => void) | null }) {
  const empty = section.items.length === 0 && section.notes.length === 0 && !section.text;
  return (
    <div className="pf-policy-section">
      {section.heading && <h5 className={`pf-subhead${empty ? ' pf-subhead--empty' : ''}`} title={empty ? 'Nothing new in this section for this prompt' : undefined}>{section.heading}</h5>}
      {/* fixed-list: the rules and skills of one answer */}
      {section.items.map((item) => <Item key={`${item.kind}:${item.id}`} item={item} open={open} />)}
      {section.notes.map((note, i) => <Note key={i} note={note} open={open} />)}
      {section.text && <Markdown className="pf-section-text" text={section.text} />}
    </div>
  );
}

function AuditCard({ audit }: { audit: Audit }) {
  return (
    <div className="pf-audit">
      <div className="pf-audit-head">
        <Badge icon={audit.kind === 'rule' ? 'law' : 'book'} label={audit.kind} tone="warn" />
        <strong className="pf-audit-name mono">{audit.name}</strong>
        {audit.file && <code className="pf-path" title={audit.file}><Icon name="file" /> {audit.file}</code>}
      </div>
      {audit.message && <p className="pf-audit-message">{audit.message}</p>}
      {audit.findings.length > 0 && (
        // fixed-list: the findings of one audit
        <ul className="pf-findings">{audit.findings.map((f, i) => (
          <li key={i} className={`pf-finding pf-finding--${f.severity === 'error' ? 'error' : f.severity === 'warn' ? 'warn' : 'info'}`}>
            <Icon name={f.severity === 'error' ? 'error' : f.severity === 'warn' ? 'warning' : 'info'} className="pf-finding-icon" />
            <span className="pf-finding-check mono">{f.check}</span>
            <span className="pf-finding-text">{f.text}</span>
          </li>
        ))}</ul>
      )}
    </div>
  );
}

function Card({ icon, title, note, tag, children, fold = false, startOpen = true }: { icon: string; title: string; note?: string; tag: string; children: ReactNode; fold?: boolean; startOpen?: boolean }) {
  const head = (
    <>
      <Icon name={icon} className="pf-card-icon" />
      <span className="pf-card-title">{title}</span>
      {note && <span className="pf-card-note">{note}</span>}
      {tag && <span className="pf-card-tag mono" title={`<${tag}>`}>{tag}</span>}
    </>
  );
  if (!fold) return <section className="pf-card" data-tag={tag || undefined}><header className="pf-card-head">{head}</header><div className="pf-card-body">{children}</div></section>;
  return (
    <details className="pf-card pf-card--fold" data-tag={tag || undefined} open={startOpen}>
      <summary className="pf-card-head"><Icon name="chevron-right" className="pf-chevron" />{head}</summary>
      <div className="pf-card-body">{children}</div>
    </details>
  );
}

function Part({ part, open }: { part: PreflightPart; open: ((chip: PolicyChip) => void) | null }) {
  switch (part.kind) {
    case 'header':
      return (
        <header className="pf-header">
          <span className="pf-title">{part.title}</span>
          {part.project && <code className="pf-path" title={part.project}><Icon name="folder" /> {part.project}</code>}
          {part.text && <Markdown className="pf-header-text" text={part.text} />}
        </header>
      );
    case 'policy':
      return (
        <Card icon="law" title="Policy" note={part.note} tag={part.tagged ? 'ax_policy' : ''}>
          {part.intro && <Markdown text={part.intro} />}
          {part.sections.map((s, i) => <Section key={i} section={s} open={open} />)}
        </Card>
      );
    case 'audits':
      return (
        <Card icon="warning" title={`Audits · ${part.audits.length}`} note={part.note} tag="ax_audits">
          {part.audits.map((a, i) => <AuditCard key={`${a.name}-${i}`} audit={a} />)}
        </Card>
      );
    case 'chat':
      return (
        <div className="pf-chat">
          <Icon name="comment-discussion" className="pf-card-icon" />
          <span className="pf-chat-label">Chat</span>
          {part.session && <SessionLink id={part.session} max={48} />}
          {part.text && <span className="pf-chat-text hint">{part.text}</span>}
        </div>
      );
    case 'section':
      return (
        <Card icon={part.heading ? 'list-flat' : 'symbol-namespace'} title={sectionLabel(part.name)} tag={part.heading ? '' : `ax_section ${part.name}`} fold startOpen={part.lines < 30}>
          <TaggedText nodes={part.nodes} />
        </Card>
      );
    case 'markdown':
      return <Markdown text={part.text} urls />;
    case 'node':
      return <TaggedText nodes={[part.node]} urls />;
    default: {
      const unknown: never = part;
      return unknown;
    }
  }
}

/**
 * An ax_preflight answer as a structured view: the context header with the
 * project, the policy with its rules as level-coloured chips (a click opens
 * the rule), each audit as a warning card, the chat line and the other
 * sections as folding cards. Raw shows the text as ax sent it, in colour.
 */
function PreflightView({ text }: { text: string }) {
  const parts = useMemo(() => preflightParts(text), [text]);
  const [raw, setRaw] = useState(false);
  const nav = useNavigation();
  const open = (chip: PolicyChip) => nav.go(chip.kind === 'skill' ? 'shared-skills' : 'shared-rules', chip.id);
  return (
    <div className="pf" data-testid="preflight-view">
      <div className="pf-toolbar" role="group" aria-label="How to show the answer">
        <button type="button" className={`pf-toggle${raw ? '' : ' pf-toggle--on'}`} aria-pressed={!raw} onClick={() => setRaw(false)}>Structured</button>
        <button type="button" className={`pf-toggle${raw ? ' pf-toggle--on' : ''}`} aria-pressed={raw} onClick={() => setRaw(true)}>Raw</button>
      </div>
      {raw ? <Code text={text} language="markdown" className="pf-raw" tabIndex={0} aria-label="The answer as ax sent it" /> : (
        // fixed-list: the parts of one answer
        <div className="pf-parts">{parts.map((part, i) => <Part key={i} part={part} open={open} />)}</div>
      )}
    </div>
  );
}

export default memo(PreflightView);
