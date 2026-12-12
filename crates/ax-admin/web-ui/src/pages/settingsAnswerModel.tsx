import { useCallback, useEffect, useState } from 'react';
import {
  choiceLabel, choosable, commandLanguage, needsSetup, parseBackends, parseTest, platformLine, stateLine,
  type BackendId, type Backends, type CliBackend, type InstallCommand, type TestResult,
} from '../answerBackendModel';
import Code from '../components/Code';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess } from './settingsAccess';
import '../styles/pages/answerBackend.css';

export const ANSWER_MODEL_SECTION = 'answer-model';
const TOOL = 'ax_answer';

function Commands({ list }: { list: readonly InstallCommand[] }) {
  return (
    <ul className="ab-commands">
      {/* fixed-list: a vendor's install commands for one system */}
      {list.map((c) => (
        <li key={c.command}>
          <span className="ab-command-label">{c.label}</span>
          <Code text={c.command} language={commandLanguage(c)} />
        </li>
      ))}
    </ul>
  );
}

/** How to install and sign in to a CLI on this machine; other systems folded away. */
function Setup({ b, machine }: { b: CliBackend; machine: string }) {
  const i = b.install;
  return (
    <div className="ab-setup" data-testid={`setup-${b.id}`}>
      {!b.installed && (
        <>
          <p className="ab-setup-title"><Icon name="desktop-download" /> Install {b.product} on this machine ({machine}), in a terminal:</p>
          <Commands list={i.commands} />
        </>
      )}
      <p className="ab-setup-title"><Icon name="sign-in" /> {b.installed ? 'Sign in' : 'Then sign in'} with your own account (no API key):</p>
      <Code text={i.login} language="bash" />
      <p className="ab-setup-foot">
        {i.docs && <a href={i.docs} target="_blank" rel="noreferrer"><Icon name="link-external" /> Docs</a>}
        <span className="hint">ax never runs these for you. Click Refresh when done.</span>
      </p>
      {!b.installed && i.other.length > 0 && (
        <details className="ab-other">
          <summary>Other systems</summary>
          <Commands list={i.other} />
        </details>
      )}
    </div>
  );
}

/**
 * Settings → Answer model: whether ax's local model or a vendor CLI (Claude Code, GitHub
 * Copilot CLI, Codex, Cursor) words ax's answers on this machine. A CLI uses its own
 * login, never an API key, with every tool off; ax still checks each line against what it
 * found.
 */
export function AnswerModelPanel() {
  const { call, busy, error } = useAccess(TOOL);
  const toast = useToast();
  const [data, setData] = useState<Backends | null>(null);
  const [loading, setLoading] = useState(false);
  const [tests, setTests] = useState<Record<string, TestResult | 'running'>>({});

  const load = useCallback(async () => {
    setLoading(true);
    const read = parseBackends(await call({ action: 'backends' }));
    setLoading(false);
    if (read) setData(read);
  }, [call]);
  useEffect(() => { void load(); }, [load]);

  const choose = async (id: BackendId) => {
    if (!data || id === data.chosen) return;
    const saved = await call({ action: 'backend', backend: id });
    if (saved) {
      setData({ ...data, chosen: id });
      toast('ok', `Answers now come from ${choiceLabel(id, data.backends)}.`);
    }
  };
  const runTest = async (b: CliBackend) => {
    setTests((t) => ({ ...t, [b.id]: 'running' }));
    const result = parseTest(await call({ action: 'test', backend: b.id }));
    setTests((t) => ({ ...t, [b.id]: result ?? { ok: false, text: 'The test did not answer.', ms: 0, error: null } }));
  };

  const machine = data ? platformLine(data.platform) : '';
  return (
    <section aria-label="Answer model" className="ab" data-testid="answer-model">
      <Head icon="comment-discussion" title="Answer model"
        about="Who words ax's answers on History, Search, Ask ax and Project memory on this machine. ax gathers the evidence, the writer only words it, and ax drops every line the evidence does not back."
        action={<button type="button" className="stg-btn" disabled={loading || busy} onClick={() => void load()}><Icon name={loading ? 'loading' : 'refresh'} className={loading ? 'sem-spin' : ''} /> Refresh</button>} />
      <Problem message={error} />
      <div className="stg-banner stg-banner--warn ab-note" role="note">
        <Icon name="info" />
        <span>A vendor CLI uses the login you made with that CLI; ax never asks for, passes or stores an API key, and switches off every tool of the CLI. ax sends the evidence it gathered for a question (chats, commits, memories, code snippets) to that vendor. A work Copilot falls under your employer's policy.</span>
      </div>
      {!data ? (
        <p className="hint">{loading ? 'Looking for vendor CLIs on this machine…' : 'This server does not offer answer backends.'}</p>
      ) : (
        <fieldset className="ab-choices" disabled={busy}>
          <legend className="sr-only">Answer model of this machine</legend>
          <p className="hint ab-machine"><Icon name="device-desktop" /> This machine: {machine}</p>
          <ul className="ab-list">
            <li className={`ab-item${data.chosen === 'local' ? ' ab-item--chosen' : ''}`} data-testid="backend-local">
              <label>
                <input type="radio" name="answer-backend" value="local" checked={data.chosen === 'local'} onChange={() => void choose('local')} />
                <span className="ab-name">ax's local model</span>
                <span className="sem-tag">Default</span>
              </label>
              <div className="ab-state">{data.localAvailable ? 'On; runs inside ax, nothing leaves this machine.' : 'No local answer model is on (Settings → Local models); ax answers on its own.'}</div>
            </li>
            {/* fixed-list: the four vendor CLIs ax knows */}
            {data.backends.map((b) => {
              const t = tests[b.id];
              return (
                <li key={b.id} className={`ab-item${data.chosen === b.id ? ' ab-item--chosen' : ''}`} data-testid={`backend-${b.id}`}>
                  <label>
                    <input type="radio" name="answer-backend" value={b.id} checked={data.chosen === b.id} disabled={!choosable(b) && data.chosen !== b.id} onChange={() => void choose(b.id)} />
                    <span className="ab-name">{b.label}</span>
                    <span className="hint">{b.product}</span>
                  </label>
                  <div className="ab-state" data-testid={`state-${b.id}`}>
                    <Icon name={!b.installed ? 'circle-slash' : b.signedIn === false ? 'warning' : b.signedIn ? 'pass-filled' : 'question'} /> {stateLine(b)}
                    {b.path && <code className="ab-path">{b.path}</code>}
                  </div>
                  {b.installed && (
                    <div className="ab-test">
                      <button type="button" className="stg-btn" disabled={t === 'running'} onClick={() => void runTest(b)} data-testid={`test-${b.id}`}>
                        {t === 'running' ? <><Icon name="loading" className="sem-spin" /> Testing…</> : <><Icon name="beaker" /> Test</>}
                      </button>
                      {t && t !== 'running' && (
                        <span className={t.ok ? 'ab-ok' : 'ab-fail'} role="status" data-testid={`test-result-${b.id}`}>
                          <Icon name={t.ok ? 'pass' : 'error'} /> {t.ok ? t.text : (t.error ?? t.text)}
                        </span>
                      )}
                      {!t && <span className="hint">Sends "Say OK" through the CLI with your login.</span>}
                    </div>
                  )}
                  {needsSetup(b) && <Setup b={b} machine={machine} />}
                </li>
              );
            })}
          </ul>
          <p className="hint">When the chosen CLI fails or takes longer than two minutes, ax's local model answers, and without one ax answers on its own. Each answer says who wrote it.</p>
        </fieldset>
      )}
    </section>
  );
}
