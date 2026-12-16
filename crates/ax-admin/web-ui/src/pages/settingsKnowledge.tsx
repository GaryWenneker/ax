import { useCallback, useEffect, useState } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import {
  exportAsk, exportSummary, parseExport, parseKnowledge, parsePublish, parseValidation, publishAsk, publishSummary, statusLine, validationSummary,
  type ExportResult, type KnowledgeStatus, type PublishResult, type Validation,
} from '../knowledgeModel';
import { useToast } from '../store/hooks';
import Icon from '../ui/Icon';
import { Head, Problem, useAccess, type Ask } from './settingsAccess';
import { VirtualItems } from '../ui/VirtualList';

export const KNOWLEDGE_SECTION = 'knowledge-export';

const TONE_ICON = { ok: 'check', idle: 'circle-outline', warn: 'warning', error: 'error' } as const;
const TONE = { ok: 'ok', idle: undefined, warn: 'warn', error: 'danger' } as const;

/** The Open Knowledge Format bundle of this project: `ax_knowledge_export`. */
export function KnowledgePanel() {
  const { call, busy, error, environment } = useAccess('ax_knowledge_export');
  const toast = useToast();
  const [status, setStatus] = useState<KnowledgeStatus | null>(null);
  const [exported, setExported] = useState<ExportResult | null>(null);
  const [checked, setChecked] = useState<Validation | null>(null);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [published, setPublished] = useState<PublishResult | null>(null);
  const [working, setWorking] = useState<'export' | 'validate' | 'publish' | 'preview' | null>(null);

  const refresh = useCallback(async () => {
    const parsed = parseKnowledge(await call({}));
    if (parsed) setStatus(parsed);
  }, [call]);
  useEffect(() => { void refresh(); }, [refresh]);

  const runExport = async () => {
    setWorking('export');
    setChecked(null);
    const result = parseExport(await call({ action: 'export' }));
    setWorking(null);
    if (result) {
      setExported(result);
      toast('ok', `${exportSummary(result)} On ${environment}.`);
    }
    await refresh();
  };
  const runValidate = async () => {
    setWorking('validate');
    const result = parseValidation(await call({ action: 'validate' }));
    setWorking(null);
    if (result) setChecked(result);
  };

  const runPublish = async (dryRun: boolean) => {
    setWorking(dryRun ? 'preview' : 'publish');
    const result = parsePublish(await call(dryRun ? { action: 'publish', dry_run: true } : { action: 'publish' }));
    setWorking(null);
    if (result) {
      setPublished(result);
      if (!dryRun) toast('ok', `${publishSummary(result)} From ${environment}.`);
    }
  };

  const line = status ? statusLine(status, Date.now()) : null;
  return (
    <section aria-label="Knowledge export">
      <Head icon="export" title="Knowledge export" about={`Writes what Ax knows about the code of ${environment} as a folder of linked pages (Open Knowledge Format), on the machine that runs Ax.`} />
      <Problem message={error} />
      {status && line && (
        <>
          <dl className="stg-server" data-testid="knowledge-status">
            <div><dt>Export folder</dt><dd><code>{status.outDir}</code> in the project</dd></div>
            <div><dt>Bundle</dt><dd><Badge icon={TONE_ICON[line.tone]} label={line.label} tone={TONE[line.tone]} /></dd></div>
          </dl>
          {status.problem && <p className="stg-panel-about">{status.problem}. Change <code>okf.outDir</code> in the project's <code>ax.json</code>.</p>}
          {!status.enabled && status.usable && <p className="stg-panel-about">Set <code>okf.enabled</code> to true in the project's <code>ax.json</code> to export again.</p>}
          <div className="acc-actions">
            <button
              type="button"
              className="stg-btn stg-btn--primary"
              disabled={busy || !line.canExport}
              onClick={() => {
                const question = exportAsk(environment, status.outDir, status.bundle);
                setAsk({ title: question.title, message: question.message, label: question.confirm, run: runExport });
              }}
            >
              {working === 'export' ? <><span className="stg-spinner" aria-hidden="true" /> Exporting…</> : <><Icon name="export" /> Export</>}
            </button>
            <button type="button" className="stg-btn" disabled={busy || !line.canValidate} onClick={() => void runValidate()}>
              {working === 'validate' ? <><span className="stg-spinner" aria-hidden="true" /> Checking…</> : <><Icon name="checklist" /> Check the bundle</>}
            </button>
          </div>
          <p className="stg-panel-about">The folder is the one the project configures; it cannot be chosen here, and the bundle is not downloaded through the admin.</p>
          <h3 className="stg-sub">Wiki</h3>
          {status.canPublish ? (
            <>
              <p className="stg-panel-about">Copies the bundle into the wiki remote the project names in <code>ax.json</code>, with git on the server machine.</p>
              <div className="acc-actions">
                <button type="button" className="stg-btn" disabled={busy || !status.bundle} onClick={() => void runPublish(true)}>
                  {working === 'preview' ? <><span className="stg-spinner" aria-hidden="true" /> Checking…</> : <><Icon name="eye" /> Preview</>}
                </button>
                <button
                  type="button"
                  className="stg-btn"
                  disabled={busy || !status.bundle}
                  onClick={() => {
                    const question = publishAsk(environment);
                    setAsk({ title: question.title, message: question.message, label: question.confirm, run: () => runPublish(false) });
                  }}
                >
                  {working === 'publish' ? <><span className="stg-spinner" aria-hidden="true" /> Publishing…</> : <><Icon name="cloud-upload" /> Publish to wiki</>}
                </button>
              </div>
            </>
          ) : (
            <p className="stg-panel-about" data-testid="wiki-off">Publishing is not set up for this project. Set <code>okf.azdoWiki.enabled</code> and <code>okf.azdoWiki.remote</code> in its <code>ax.json</code>.</p>
          )}
        </>
      )}
      {exported && (
        <div className="stg-result" data-testid="knowledge-exported" role="status">
          <strong>{exportSummary(exported)}</strong>
          {exported.byKind.length > 0 && (
            <ul className="stg-kinds">
              {/* fixed-list: one line per kind of note, a handful */}
              {exported.byKind.map(([kind, n]) => <li key={kind}><span className="chip mono">{kind}</span> {n}</li>)}
            </ul>
          )}
        </div>
      )}
      {checked && (
        <div className={`stg-result${checked.ok ? '' : ' stg-result--warn'}`} data-testid="knowledge-checked" role="status">
          <strong><Icon name={checked.ok ? 'check' : 'warning'} /> {validationSummary(checked)}</strong>
          {checked.danglingLinks.length > 0 && (
            <VirtualItems items={checked.danglingLinks} what="links">{(shown) => (<ul className="stg-links">
              {shown.map((link) => <li key={link}><code>{link}</code></li>)}
            </ul>)}</VirtualItems>
          )}
        </div>
      )}
      {published && (
        <div className="stg-result" data-testid="knowledge-published" role="status">
          <strong>{publishSummary(published)}</strong>
        </div>
      )}
      {ask && <ConfirmDialog title={ask.title} message={ask.message} confirmLabel={ask.label} onCancel={() => setAsk(null)} onConfirm={() => { const run = ask.run; setAsk(null); void run(); }} />}
    </section>
  );
}
