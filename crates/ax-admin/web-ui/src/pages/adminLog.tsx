import { useMemo, useState, type FormEvent } from 'react';
import {
  ADMIN_LOG_LIMIT, ADMIN_LOG_SUBJECTS, ADMIN_TOOL, NO_ADMIN_LOG_FILTER, adminLogArgs, adminLogFilterProblem, adminLogPageFrom, subjectLabel,
  type AdminLogFilter, type AdminLogRow,
} from '../adminLogModel';
import type { Tool } from '../api';
import Badge from '../components/Badge';
import DataTable, { type DataColumn } from '../components/DataTable';
import { ErrorState, QueryView } from '../components/QueryView';
import type { PageId } from '../pages';
import { useNavigation, useQuery } from '../store/hooks';
import Icon from '../ui/Icon';
import { PageCard, PageHero, PageShell, PageStack } from '../ui/Layout';

// The Admin log page (P13 decision 9): AX administrative actions of this
// project from `ax_admin` `log`, beside the operational Call log and apart from
// the orchestration audit trail. A row shows what was done and to what, by whom
// and when; never an argument or a stored detail. Older rows come page by page
// with `before`; the filters are the two the server takes.

/** One table row: text cells only, read from the model's row. */
type LogTableRow = { id: string; at: string; action: string; subject: string; who: string; outcome: string };

const tableRow = (row: AdminLogRow): LogTableRow => ({
  id: row.id,
  at: row.at,
  action: row.action.replace(/_/g, ' '),
  subject: subjectLabel(row.subjectType),
  who: row.who,
  outcome: row.denied ? 'refused' : 'done',
});

const COLUMNS: readonly DataColumn<LogTableRow>[] = [
  { key: 'at', label: 'At', render: (row) => row.at || '-' },
  { key: 'action', label: 'Action', filter: true, search: true },
  { key: 'subject', label: 'Subject', filter: true, search: true },
  { key: 'who', label: 'Who', search: true, render: (row) => row.who || '-' },
  { key: 'outcome', label: 'Outcome', filter: true, render: (row) => <Badge icon={row.outcome === 'refused' ? 'circle-slash' : 'check'} label={row.outcome} tone={row.outcome === 'refused' ? 'warn' : 'ok'} /> },
];

export function AdminLogPage({ tools, pages }: { tools: readonly Tool[]; pages: readonly PageId[] }) {
  const nav = useNavigation();
  const [filter, setFilter] = useState<AdminLogFilter>(NO_ADMIN_LOG_FILTER);
  const [draft, setDraft] = useState<AdminLogFilter>(NO_ADMIN_LOG_FILTER);
  // The `before` of every page shown after the newest one; the last is the page on screen.
  const [before, setBefore] = useState<number[]>([]);
  const cursor = before[before.length - 1] ?? null;
  const args = useMemo(() => adminLogArgs(filter, cursor), [filter, cursor]);
  // Only the newest page is read again; an older page stays as it was read.
  const query = useQuery(ADMIN_TOOL, args, { maxAgeMs: 10_000, ...(cursor === null ? { refreshMs: 30_000 } : {}) });
  const answer = query.result && !query.result.isError ? query.result.structuredContent : null;
  const page = useMemo(() => adminLogPageFrom(answer), [answer]);
  const rows = useMemo(() => (page ? page.rows.map(tableRow) : []), [page]);
  const problem = adminLogFilterProblem(draft);
  const filtered = filter.subjectType !== '' || filter.event.trim() !== '';

  const apply = (next: AdminLogFilter) => {
    setDraft(next);
    setFilter(next);
    setBefore([]);
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (problem) return;
    apply({ subjectType: draft.subjectType, event: draft.event.trim() });
  };

  return (
    <PageShell>
      <PageHero eyebrow="Environment" title="Admin log" subtitle="Administrative actions in this project: settings, seeding and learned memory, and refused admin calls. What was done and to what, never the values or arguments. Calls of agents are in the Call log." />
      <PageStack>
        <PageCard
          title="Admin log"
          description={`${filtered ? 'The actions that match the filters' : 'The latest actions'}, newest first${cursor === null ? '' : ', an older page'}.`}
          {...(pages.includes('activity-logs') ? {
            actions: <button type="button" className="btn btn-subtle btn-sm" onClick={() => nav.go('activity-logs')}><Icon name="output" /> Open the Call log</button>,
          } : {})}
          footer={
            <div className="admin-actions">
              <button type="button" className="btn btn-secondary btn-sm" disabled={before.length === 0} onClick={() => setBefore([])}>Newest</button>
              <button type="button" className="btn btn-secondary btn-sm" disabled={!page || page.next === null || query.loading}
                onClick={() => { const next = page?.next ?? null; if (next !== null) setBefore((b) => [...b, next]); }}>Older</button>
            </div>
          }
        >
          <div className="filter-stack">
            <form className="filter-row" onSubmit={submit} role="search" aria-label="Filter the admin log">
              <select className="stg-input" aria-label="Subject" value={draft.subjectType} onChange={(e) => setDraft({ ...draft, subjectType: e.target.value })}>
                <option value="">Every subject</option>
                {ADMIN_LOG_SUBJECTS.map((subject) => <option key={subject.id} value={subject.id}>{subject.label}</option>)}
              </select>
              <div className="search-field search-field--grow">
                <Icon name="search" />
                <input type="search" className="search-input" aria-label="Event" placeholder="Only this event, for example settings.set" value={draft.event}
                  aria-invalid={problem ? true : undefined} onChange={(e) => setDraft({ ...draft, event: e.target.value })} />
              </div>
              <button type="submit" className="btn btn-sm" disabled={problem !== null}>Show</button>
              {filtered && <button type="button" className="btn btn-subtle btn-sm" onClick={() => apply(NO_ADMIN_LOG_FILTER)}>Every action</button>}
            </form>
            {problem && <p className="hint" role="alert">{problem}</p>}
          </div>
          <QueryView query={query} what="the admin log" lines={6}
            empty={filtered ? 'No administrative actions match these filters.' : cursor === null ? 'No administrative actions recorded for this project yet.' : 'No older administrative actions.'}
            options={{ isEmpty: (data) => adminLogPageFrom(data)?.rows.length === 0 }}>
            {(data) => adminLogPageFrom(data) === null ? (
              <ErrorState title="The admin log could not be read" message="The environment answered, but not with an admin log." onRetry={query.refetch} />
            ) : (
              <DataTable label="Admin log" what="actions" rows={rows} columns={COLUMNS} initialSort="at" initialDescending pageSize={ADMIN_LOG_LIMIT}
                rowName={(row) => `${row.action} of ${row.subject}`} />
            )}
          </QueryView>
        </PageCard>
      </PageStack>
    </PageShell>
  );
}
