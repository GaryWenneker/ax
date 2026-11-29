import { useCallback, useEffect, useMemo, useState, type FormEvent } from 'react';
import Badge from '../components/Badge';
import ConfirmDialog from '../components/ConfirmDialog';
import Icon from '../ui/Icon';
import { PageCard, PageCardBody, PageEmpty, PageHero, PageLoading, PageShell, PageStack } from '../ui/Layout';
import {
  at, cell, factsOf, filterRows, formArgs, pageCount, pageOf, problemOf, rowsOf, sortRows, stateTone, viewOf,
  type Column, type FormAction, type Row, type Sort, type ViewId,
} from '../intelligenceModel';
import { Problem, useAccess } from './settingsAccess';
import '../styles/pages/settings.css';
import '../styles/pages/intelligence.css';

const TOOL = 'ax_intelligence';

interface Ask {
  title: string;
  message: string;
  label: string;
  run: () => void;
}

function Cell({ column, row }: { column: Column; row: Row }) {
  const value = at(row, column.key);
  if (column.kind === 'state' && typeof value === 'string' && value) {
    const tone = stateTone(value);
    return <Badge icon={tone === 'ok' ? 'check' : tone === 'danger' ? 'error' : tone === 'warn' ? 'warning' : 'info'} label={value.replace(/_/g, ' ')} tone={tone} />;
  }
  const shown = cell(value, column.kind);
  return column.kind === 'code' && shown !== '—' ? <code>{shown}</code> : <>{shown}</>;
}

function ActionForm({ form, busy, onRun }: { form: FormAction; busy: boolean; onRun: (args: Record<string, unknown>) => void }) {
  const [values, setValues] = useState<Record<string, string | boolean>>(() =>
    Object.fromEntries(form.fields.map((field) => [field.name, field.kind === 'checkbox' ? false : field.kind === 'select' ? field.options?.[0] ?? '' : ''])));
  const [problem, setProblem] = useState<string | null>(null);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const built = formArgs(form, values);
    if ('missing' in built) {
      setProblem(`${built.missing} is needed.`);
      return;
    }
    setProblem(null);
    onRun(built.args);
  };
  return (
    <form className="intel-form" onSubmit={submit} aria-label={form.label}>
      {form.fields.map((field) => field.kind === 'checkbox' ? (
        <label key={field.name} className="intel-check">
          <input type="checkbox" checked={values[field.name] === true} onChange={(e) => setValues((v) => ({ ...v, [field.name]: e.target.checked }))} />
          {field.label}
        </label>
      ) : (
        <label key={field.name}>
          {field.label}
          {field.kind === 'select' ? (
            <select className="stg-input" value={String(values[field.name] ?? '')} onChange={(e) => setValues((v) => ({ ...v, [field.name]: e.target.value }))}>
              {(field.options ?? []).map((option) => <option key={option} value={option}>{option}</option>)}
            </select>
          ) : (
            <input
              className={`stg-input${field.kind === 'number' ? ' stg-input--num' : ' stg-input--mono'}`}
              inputMode={field.kind === 'number' ? 'decimal' : undefined}
              value={String(values[field.name] ?? '')}
              placeholder={field.placeholder}
              required={field.required}
              spellCheck={false}
              autoComplete="off"
              onChange={(e) => setValues((v) => ({ ...v, [field.name]: e.target.value }))}
            />
          )}
        </label>
      ))}
      <button type="submit" className="stg-btn stg-btn--primary" aria-disabled={busy} disabled={busy}><Icon name={form.icon} /> {form.label}</button>
      {problem && <span className="stg-panel-about" role="alert">{problem}</span>}
    </form>
  );
}

/** One page of the Intelligence section: it reads one action and shows its answer. */
export function IntelligencePage({ view: id }: { view: ViewId }) {
  const view = viewOf(id);
  const { call, busy, error, setError, environment } = useAccess(TOOL);
  const [answer, setAnswer] = useState<unknown>(null);
  const [loaded, setLoaded] = useState(false);
  const [query, setQuery] = useState('');
  const [sort, setSort] = useState<Sort | null>(null);
  const [page, setPage] = useState(0);
  const [ask, setAsk] = useState<Ask | null>(null);
  const [done, setDone] = useState<string | null>(null);

  const load = useCallback(async () => {
    if (!view) return;
    const result = await call({ action: view.action, args: view.args ?? {} });
    if (result !== null) setAnswer(result);
    setLoaded(true);
  }, [call, view]);

  useEffect(() => {
    setAnswer(null);
    setLoaded(false);
    setQuery('');
    setSort(null);
    setPage(0);
    setDone(null);
    void load();
  }, [load]);

  const run = useCallback(async (action: string, args: Record<string, unknown>, label: string) => {
    setDone(null);
    const result = await call({ action, args });
    if (result !== null) {
      setDone(`${label}: done.`);
      await load();
    }
  }, [call, load]);

  const rows = useMemo(() => (view ? rowsOf(view, answer) : []), [view, answer]);
  const columns = view?.columns ?? [];
  const shown = useMemo(() => sortRows(filterRows(rows, columns, query), sort), [rows, columns, query, sort]);
  const pages = pageCount(shown.length);
  const visible = pageOf(shown, page);
  const facts = view ? factsOf(view, answer) : [];

  if (!view) return <PageShell><PageEmpty title="This page does not exist." /></PageShell>;

  const toggleSort = (key: string) => {
    setPage(0);
    setSort((current) => (current?.key === key ? (current.descending ? null : { key, descending: true }) : { key, descending: false }));
  };
  const ariaSort = (key: string): 'ascending' | 'descending' | 'none' => (sort?.key === key ? (sort.descending ? 'descending' : 'ascending') : 'none');

  return (
    <PageShell>
      <PageHero
        eyebrow="AX Intelligence"
        title={view.label}
        subtitle={view.about}
        actions={<button type="button" className="stg-btn" onClick={() => void load()} disabled={busy}><Icon name="refresh" /> Reload</button>}
      />
      <PageStack>
        <Problem message={error ? problemOf(error) : null} />
        {done && <div className="stg-banner" role="status"><Icon name="check" /><span>{done}</span></div>}
        {!loaded && <PageLoading label={`Asking ${environment}…`} />}

        {loaded && facts.length > 0 && (
          <PageCard title="State">
            <PageCardBody>
              <dl className="intel-facts" data-testid={`intel-facts-${view.id}`}>
                {facts.map((fact) => (
                  <div key={fact.label} className="intel-fact"><dt>{fact.label}</dt><dd>{fact.value}</dd></div>
                ))}
              </dl>
            </PageCardBody>
          </PageCard>
        )}

        {loaded && view.forms && view.forms.length > 0 && (
          <PageCard title="Change">
            <PageCardBody>
              {view.forms.filter((form) => form.fields.length === 0).length > 0 && (
                <div className="intel-actions">
                  {view.forms.filter((form) => form.fields.length === 0).map((form) => (
                    <button
                      key={form.label}
                      type="button"
                      className="stg-btn"
                      disabled={busy}
                      onClick={() => {
                        const go = () => void run(form.action, form.fixed ?? {}, form.label);
                        if (form.confirm) setAsk({ title: form.label, message: form.confirm, label: form.label, run: go });
                        else go();
                      }}
                    >
                      <Icon name={form.icon} /> {form.label}
                    </button>
                  ))}
                </div>
              )}
              {view.forms.filter((form) => form.fields.length > 0).map((form) => (
                <ActionForm key={form.label} form={form} busy={busy} onRun={(args) => void run(form.action, args, form.label)} />
              ))}
            </PageCardBody>
          </PageCard>
        )}

        {loaded && view.list && (
          <PageCard title={view.label}>
            <PageCardBody>
              {rows.length === 0 ? (
                <PageEmpty title={view.empty} />
              ) : (
                <>
                  <div className="intel-tools">
                    <input
                      className="stg-input"
                      type="search"
                      value={query}
                      placeholder="Search this list"
                      aria-label={`Search ${view.label}`}
                      onChange={(e) => { setQuery(e.target.value); setPage(0); }}
                    />
                    <span className="intel-count" aria-live="polite">{shown.length === rows.length ? `${rows.length} rows` : `${shown.length} of ${rows.length} rows`}</span>
                  </div>
                  <div className="intel-scroll" tabIndex={0} role="region" aria-label={`${view.label} list`}>
                    <table className="stg-table" data-testid={`intel-table-${view.id}`}>
                      <thead>
                        <tr>
                          {columns.map((column) => (
                            <th key={column.key} scope="col" aria-sort={ariaSort(column.key)}>
                              <button type="button" className="intel-sort" onClick={() => toggleSort(column.key)}>
                                {column.label}
                                {sort?.key === column.key && <Icon name={sort.descending ? 'arrow-down' : 'arrow-up'} />}
                              </button>
                            </th>
                          ))}
                          {view.rowActions && <th scope="col"><span className="sr-only">Actions</span></th>}
                        </tr>
                      </thead>
                      <tbody>
                        {visible.map((row, index) => (
                          <tr key={`${String(at(row, view.rowKey ?? ''))}-${index}`}>
                            {columns.map((column) => (
                              <td key={column.key} className={!column.kind || column.kind === 'text' || column.kind === 'json' ? 'intel-wide' : undefined}><Cell column={column} row={row} /></td>
                            ))}
                            {view.rowActions && (
                              <td>
                                <div className="intel-row-actions">
                                  {view.rowActions.filter((action) => !action.when || action.when(row)).map((action) => (
                                    <button
                                      key={action.action}
                                      type="button"
                                      className="stg-btn"
                                      disabled={busy}
                                      onClick={() => {
                                        const go = () => void run(action.action, action.args(row), action.label);
                                        if (action.confirm) setAsk({ title: action.label, message: action.confirm(row), label: action.label, run: go });
                                        else go();
                                      }}
                                    >
                                      <Icon name={action.icon} /> {action.label}
                                    </button>
                                  ))}
                                </div>
                              </td>
                            )}
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  {shown.length === 0 && <p className="stg-panel-about">Nothing matches “{query}”.</p>}
                  {pages > 1 && (
                    <div className="intel-pager">
                      <button type="button" className="stg-btn" disabled={page <= 0} onClick={() => setPage((p) => Math.max(0, p - 1))}><Icon name="chevron-left" /> Previous</button>
                      <span>Page {Math.min(page, pages - 1) + 1} of {pages}</span>
                      <button type="button" className="stg-btn" disabled={page >= pages - 1} onClick={() => setPage((p) => Math.min(pages - 1, p + 1))}>Next <Icon name="chevron-right" /></button>
                    </div>
                  )}
                </>
              )}
            </PageCardBody>
          </PageCard>
        )}

        {view.note && <p className="stg-panel-about">{view.note}</p>}
      </PageStack>
      {ask && (
        <ConfirmDialog
          title={ask.title}
          message={ask.message}
          confirmLabel={ask.label}
          onCancel={() => setAsk(null)}
          onConfirm={() => { const go = ask.run; setAsk(null); setError(null); go(); }}
        />
      )}
    </PageShell>
  );
}
