import { useMemo } from 'react';
import { commandParts, terminalBlocks, type Tone } from '../terminalModel';
import Icon from '../ui/Icon';
import Code from './Code';

const MARK: Record<Tone, string> = { ok: 'pass-filled', changed: 'diff-modified', info: 'info', warn: 'warning', error: 'error', plain: 'circle-small' };

/**
 * The output of an ax command drawn as a terminal should look: each step with a coloured mark,
 * the note boxes as cards with their commands in colour, the result at the end. The raw text
 * can still be copied whole.
 */
export default function TerminalOutput({ lines, running, title = 'Output' }: { lines: readonly string[]; running: boolean; title?: string }) {
  const blocks = useMemo(() => terminalBlocks(lines), [lines]);
  return (
    <div className="term" data-testid="term">
      <div className="term-head">
        <span className="term-dots" aria-hidden="true"><i /><i /><i /></span>
        <span className="term-title">{running ? `${title} · running` : title}</span>
        {lines.length > 0 && <button type="button" className="btn btn-sm btn-subtle term-copy" onClick={() => void navigator.clipboard?.writeText(lines.join('\n'))}><Icon name="copy" /> Copy</button>}
      </div>
      <ol className="term-body">
        {blocks.length === 0 && <li className="term-line term-line--plain"><span className="term-spin" aria-hidden="true" /> Starting…</li>}
        {/* fixed-list: the lines of one command's output (capped by AX Admin) */}
        {blocks.map((b, i) => {
          switch (b.kind) {
            case 'title':
              return <li key={i} className="term-line term-line--title"><Icon name="terminal" /> <strong>{b.text}</strong></li>;
            case 'step':
              return <li key={i} className={`term-line term-line--${b.tone}`}><Icon name={MARK[b.tone]} className="term-mark" /> <span>{b.text}</span></li>;
            case 'note':
              return (
                <li key={i} className="term-note">
                  <div className="term-note-title"><Icon name="lightbulb" /> {b.title}</div>
                  <div className="term-note-body">
                    {/* fixed-list: the few lines of one note */}
                    {b.lines.map((l, k) => {
                      const { command, comment } = commandParts(l);
                      return /^(cd|ax|git|npm|cargo)\b/.test(command)
                        ? <div key={k} className="term-cmd"><Code text={command} language="shell" copy={false} />{comment && <span className="term-comment">{comment}</span>}</div>
                        : <p key={k} className="term-note-text">{l}</p>;
                    })}
                  </div>
                </li>
              );
            case 'command':
              return <li key={i} className="term-prompt"><span className="term-ps" aria-hidden="true">$</span><Code text={b.text} language="shell" copy={false} /></li>;
            case 'log':
              return <li key={i} className={`term-line term-log term-log--${b.level}`}><span className="term-level">{b.level}</span><span>{b.text}</span></li>;
            case 'done':
              return <li key={i} className={`term-done${b.ok ? '' : ' term-done--fail'}`}><Icon name={b.ok ? 'check-all' : 'error'} /> {b.text}</li>;
            default:
              return <li key={i} className="term-line term-line--plain"><span className="term-mark-space" aria-hidden="true" />{b.text}</li>;
          }
        })}
        {running && blocks.length > 0 && <li className="term-line term-line--plain"><span className="term-spin" aria-hidden="true" /></li>}
      </ol>
    </div>
  );
}
