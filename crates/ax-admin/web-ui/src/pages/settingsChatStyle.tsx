import { useEffect, useId, useState } from 'react';
import {
  chatChanged, chatIsDefault, chatPayload, chatProblems, parseChatStyle, type ChatDraft, type ChatStyle,
} from '../chatStyleModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess } from './settingsAccess';

export const CHAT_STYLE_SECTION = 'chat-style';

const draftOf = (style: ChatStyle): ChatDraft => ({ mode: style.mode, moments: { ...style.moments } });

/**
 * Settings › Chat style: whether agents may put an emoji in an answer
 * (`chat.emoji`), and which emoji marks which moment (`chat.emojiMoments`).
 * Saved with `ax_settings` on its own, apart from the save bar of the page.
 */
export function ChatStylePanel({ style, onSaved }: { style: ChatStyle; onSaved: (next: ChatStyle) => void }) {
  const { call, busy, error, environment } = useAccess('ax_settings');
  const toast = useToast();
  const id = useId();
  const [draft, setDraft] = useState<ChatDraft>(() => draftOf(style));
  const [showProblems, setShowProblems] = useState(false);
  useEffect(() => { setDraft(draftOf(style)); }, [style]);

  const changed = chatChanged(style, draft);
  const problems = chatProblems(style, draft);
  const moments = draft.mode === 'moments';

  const save = async () => {
    setShowProblems(true);
    if (!changed || busy || Object.keys(problems).length > 0) return;
    const answer = await call({ action: 'set', values: chatPayload(style, draft) });
    if (answer === null) return;
    const next = parseChatStyle(answer);
    if (!next) return;
    setShowProblems(false);
    onSaved(next);
    toast('ok', `Saved the chat style of ${environment}.`);
  };

  return (
    <section aria-label="Chat style" data-testid="chat-style">
      <Head icon="smiley" title="Chat style" about={`How agents connected to ${environment} may use emoji in their answers.`} />
      <Problem message={error} />
      <fieldset className="stg-chat-modes" disabled={busy}>
        <legend className="stg-subtitle">Emoji in answers</legend>
        {style.about.mode && <p className="stg-panel-about">{style.about.mode}</p>}
        {/* fixed-list: the three emoji modes */}
        {style.modes.map((option) => (
          <label key={option.value} className={`stg-chat-mode${draft.mode === option.value ? ' stg-chat-mode--on' : ''}`} data-testid={`chat-mode-${option.value}`}>
            <input type="radio" name={`${id}-mode`} value={option.value} checked={draft.mode === option.value} onChange={() => setDraft((d) => ({ ...d, mode: option.value }))} />
            <span className="stg-chat-mode-name">{option.label}</span>
            <span className="stg-chat-mode-about">{option.about}</span>
          </label>
        ))}
      </fieldset>

      <fieldset className="stg-chat-moments" disabled={busy || !moments} data-testid="chat-moments">
        <legend className="stg-subtitle">Moment emoji</legend>
        <p className="stg-panel-about">{style.about.moments || 'One emoji per moment.'}{!moments && ' Used only while the mode is Moments.'}</p>
        <ul className="stg-chat-list">
          {/* fixed-list: the moments the server defines */}
          {style.list.map((moment) => {
            const problem = showProblems ? problems[moment.key] : undefined;
            const inputId = `${id}-${moment.key}`;
            return (
              <li key={moment.key} className="stg-chat-moment" data-moment={moment.key}>
                <label htmlFor={inputId}>{moment.label}</label>
                <input
                  id={inputId}
                  className="stg-input stg-chat-emoji"
                  type="text"
                  spellCheck={false}
                  autoComplete="off"
                  maxLength={16}
                  aria-invalid={problem ? true : undefined}
                  aria-describedby={problem ? `${inputId}-problem` : undefined}
                  value={draft.moments[moment.key] ?? ''}
                  onChange={(e) => { const value = e.target.value; setDraft((d) => ({ ...d, moments: { ...d.moments, [moment.key]: value } })); }}
                />
                {problem && <span className="stg-row-problem" id={`${inputId}-problem`} role="alert"><Icon name="error" /> {problem}</span>}
              </li>
            );
          })}
        </ul>
      </fieldset>

      <div className="acc-actions">
        <button type="button" className="stg-btn stg-btn--primary" disabled={busy || !changed} onClick={() => void save()}>
          {busy ? <><span className="stg-spinner" aria-hidden="true" /> Saving…</> : 'Save'}
        </button>
        <button type="button" className="stg-btn" disabled={busy || !changed} onClick={() => { setDraft(draftOf(style)); setShowProblems(false); }}>Discard</button>
        <button type="button" className="stg-btn" disabled={busy || chatIsDefault(style, draft)} onClick={() => setDraft({ mode: style.defaultMode, moments: { ...style.defaults } })}>
          <Icon name="discard" /> Reset to defaults
        </button>
      </div>
      <p className="stg-panel-about">Reset to defaults fills in the defaults; Save sends them.</p>
    </section>
  );
}
