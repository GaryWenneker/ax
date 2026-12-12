// The Schedules and Events pages (SPEC-09 09-D): what a schedule does in words, why it does
// not fire, its history, a duplicate, the upcoming times of every schedule in a list and a
// week calendar, and the event log with what each listening schedule did with an event.

import { Fragment, useRef, useState, type ReactNode } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import Badge from '../components/Badge';
import { Frame } from '../components/cards';
import DataTable, { type DataColumn } from '../components/DataTable';
import { ErrorState, QueryView } from '../components/QueryView';
import {
  agentRows, heldBack, OVERDUE_TEXT, keptRead, nextTimesOf, noFireTimeText, refusedFire, runRows, saveRefusal, scheduleRows, upcomingCappedInWeek, upcomingDays, upcomingInWeek, upcomingOf, NOT_FIRING, viewerZone, weekDays, when, eventTypesOf, FINISHED, finishedStatus, finishedText, planningNotFiring, nextRunNote,
  scheduleHistoryArgs, scheduleTargetOf, scheduleWorkflowRuns,
  type LastFire, type Row,
} from '../orchestrationModel';
import { eventDetailOf, eventQuery, eventRows, EVENT_OUTCOMES, listeningRunTarget, withScheduleTargets, type EventDetailRow, type EventFilters } from '../orchestrationPagesModel';
import { hashFor } from '../pages';
import { useQuery, useStore, useToast } from '../store/hooks';
import { Segmented } from '../ui/Controls';
import Dialog from '../ui/Dialog';
import { EmptyState, HelpNote, PageCard, Skeleton, Unknown } from '../ui/Layout';
import Codicon from '../ui/Icon';
import { useOnce } from '../useOnce';
import { failureOf } from '../viewState';
import { Act, Listing, short, State, time, UnplannedNote, UpcomingItem, useAction, useHostDegraded, useTruthfulSchedules, useUpcoming } from './orchestration';
import { Facts, FireTime, ScheduleDialog } from './orchestrationEditors';
import Code from '../components/Code';
import { VirtualItems } from '../ui/VirtualList';

const TOOL = 'ax_orchestration';

/** A link to one run on the Runs page. */
export function RunLink({ id }: { id: string }) {
  return <a className="mono" href={hashFor('agent-runs', `run:${id}`)}>run {short(id)}</a>;
}

/** A workflow by name, linked to the Workflows page, which opens it in the designer (SPEC-10 U2, review 10-R8 F3). */
export function WorkflowLink({ id }: { id: string }) {
  return <a className="mono" href={hashFor('agent-workflows', `workflow:${id}`)} aria-label={`Open workflow ${id} in the designer`}>{id}</a>;
}

/** A workflow run on the Workflows page, which opens it on its graph, read by its id (review 10-R8 F3). */
export function WorkflowRunLink({ id, workflow }: { id: string; workflow: string }) {
  return <a className="mono" href={hashFor('agent-workflows', `run:${id}`)} aria-label={`workflow run ${short(id)} of ${workflow}`}>workflow run {short(id)}</a>;
}

/** A run a schedule started: an agent run on the Runs page, or a workflow run on the Workflows page. */
export function TargetRunLink({ id, workflow }: { id: string; workflow: string | null }) {
  return workflow ? <WorkflowRunLink id={id} workflow={workflow} /> : <RunLink id={id} />;
}

/**
 * The run a listening schedule started (review 10-R8 F3): linked as a workflow run or an agent run by
 * what the schedule starts; when that is not known (the schedule was deleted, or the schedules could
 * not be read) the id is plain text, since it may be either.
 */
function ListeningRun({ row }: { row: EventDetailRow }) {
  const target = listeningRunTarget(row);
  if (target === 'unknown' || !row.runId) return row.runId ? <span className="mono" data-field="unlinked-run" title="What this schedule starts is not known, so the run is not linked">run {short(row.runId)}</span> : null;
  return target === 'workflow' ? <WorkflowRunLink id={row.runId} workflow={row.workflow ?? ''} /> : <RunLink id={row.runId} />;
}

/** What a schedule starts, in its table cell and its drawer: the agent, or the workflow as a link. */
export function ScheduleTarget({ row }: { row: Row }) {
  const target = scheduleTargetOf(row);
  return target.kind === 'workflow'
    ? <span data-field="target"><span className="hint">workflow </span><WorkflowLink id={target.id} /></span>
    : <span data-field="target"><span className="hint">agent </span>{target.id}</span>;
}

const lastFireOfRow = (row: Row): LastFire | null => (row.lastOutcome
  ? { at: typeof row.lastFireAt === 'number' ? row.lastFireAt : null, outcome: String(row.lastOutcome), reason: String(row.lastReason ?? ''), runId: row.lastRunId ? String(row.lastRunId) : null, notFiring: row.lastNotFiring ? String(row.lastNotFiring) : null }
  : null);

const endAtOf = (row: Row): number | null => (typeof row.endAt === 'number' ? row.endAt : null);

/** A once's own time and the start of its window (review 09-14), for `finishedText`. */
const onceOf = (row: Row): { at: number | null; startAt: number | null } => ({
  at: typeof row.onceAt === 'number' ? row.onceAt : null,
  startAt: typeof row.startAt === 'number' ? row.startAt : null,
});

/** The "Not firing" sentence of a row whose next fire the server cannot work out (review 09-13), or null. */
const planningOf = (row: Row): string | null => (typeof row.nextFireError === 'string' && row.nextFireError ? planningNotFiring(row.nextFireError) : null);

/**
 * What a schedule's next-fire lines say when it lists no time: for a finished row the Status cell's
 * sentence (`finishedText`, review 09-13), so they agree whatever the browser clock says; otherwise by
 * its trigger kind and end (`noFireTimeText`).
 */
const noTimeText = (row: Row): string => (row.finished === 1 ? finishedText(String(row.kind ?? ''), endAtOf(row), onceOf(row)) : noFireTimeText(String(row.kind ?? ''), endAtOf(row)));

/**
 * A schedule's status: "Not firing" is said in words with a warning mark, not by colour alone, with
 * the server's sentence on a second line; the status value stays "Not firing", so the Status column
 * filters on it (SPEC-09 U7; reviews 09-2 finding 6, 09-3).
 */
export function ScheduleStatus({ row }: { row: Row }) {
  if (row.status === NOT_FIRING) {
    const refused = refusedFire(lastFireOfRow(row));
    // Review 09-13: a next fire the server cannot work out is said too.
    const planning = planningOf(row);
    return (
      <span className="orch-status-refused">
        <Badge icon="warning" label={NOT_FIRING} tone="danger" />
        {refused && <span className="hint" data-field="refused-detail">{refused.sentence}</span>}
        {planning && <span className="hint" data-field="planning-detail">{planning}</span>}
      </span>
    );
  }
  if (row.status === FINISHED) {
    // Review 09-12, 09-13: no fire time left, said as the next-fire lines say it.
    const { sentence } = finishedStatus(String(row.kind ?? ''), endAtOf(row), onceOf(row));
    return (
      <span className="orch-status-finished">
        <State value={row.status} />
        <span className="hint" data-field="finished-detail">{sentence}</span>
      </span>
    );
  }
  return <State value={row.status} />;
}

/** The Next run cell: the server's planned next fire, with "(overdue)" when it passed without a fire (review 09-12). */
export function NextRunCell({ row }: { row: Row }) {
  const note = nextRunNote(row);
  return (
    <>
      {when(typeof row.nextRun === 'number' ? row.nextRun : null)}
      {note && <> <span className="hint" data-field="next-run-overdue" title={note.title} aria-description={note.title}>{note.text}</span></>}
    </>
  );
}

/** How often a schedule's next fire times are read again: a shown time passes within a minute. */
const NEXT_FIRE_REFRESH_MS = 60_000;
/** How often the Events list and an open event are read again. */
const EVENT_REFRESH_MS = 10_000;
/** How often the schedules, an agent's schedules and a schedule's history are read again (review 09-8). */
export const SCHEDULE_REFRESH_MS = 15_000;
/** What a paused schedule says instead of fire times: it does not fire. */
const PAUSED_TEXT = 'Paused: it does not fire until it is resumed.';

/**
 * The next fire times of one schedule: the viewer's time and the schedule's own clock (SPEC-09 G8).
 * None is said as the row's status says it (review 09-1 finding 5, review 09-13): a finished row by
 * `finishedText`, one whose next fire cannot be worked out by its "Not firing" sentence.
 */
export function NextTimes({ row }: { row: Row }) {
  const planning = planningOf(row);
  // Read again each minute, so a time that has passed leaves the list (review 09-7).
  const query = useQuery(TOOL, planning ? null : { action: 'scheduleNext', id: row.id }, { refreshMs: NEXT_FIRE_REFRESH_MS });
  if (planning) {
    return (
      <section className="sched-panel" aria-label={`Next fire times of ${row.id}`}>
        <h3>Next fire times</h3>
        <p className="hint" data-field="next-fire">{planning}</p>
      </section>
    );
  }
  return (
    <section className="sched-panel" aria-label={`Next fire times of ${row.id}`}>
      <h3>Next fire times</h3>
      <QueryView query={query} what="the fire times" lines={3} options={{ isEmpty: (data) => nextTimesOf(data).length === 0 }}
        empty={<p className="hint">{noTimeText(row)}</p>}>
        {(data) => (
          <ol className="orch-times">
            {nextTimesOf(data).map((entry) => <FireTime key={entry.at} at={entry.at} local={entry.local} overdue={entry.overdue} />)}
          </ol>
        )}
      </QueryView>
    </section>
  );
}

/**
 * One schedule's next fire in one line, as the agent editor's Scheduling section lists it (SPEC-09 09-E):
 * the viewer's time and the schedule's own clock. A paused schedule says it does not fire; a failed read is an error.
 */
export function NextFire({ row }: { row: Row }) {
  const paused = row.enabled === 'paused';
  const planning = planningOf(row);
  const query = useQuery(TOOL, paused || planning ? null : { action: 'scheduleNext', id: row.id, count: 1 }, { refreshMs: NEXT_FIRE_REFRESH_MS });
  if (paused) return <p className="hint" data-field="next-fire">{PAUSED_TEXT}</p>;
  if (planning) return <p className="hint" data-field="next-fire">{planning}</p>;
  return (
    <div data-field="next-fire">
      <QueryView query={query} what={`the next fire of ${row.id}`} lines={1} options={{ isEmpty: (data) => nextTimesOf(data).length === 0 }}
        empty={<p className="hint">{noTimeText(row)}</p>}>
        {(data) => {
          const next = nextTimesOf(data)[0]!;
          return <p>Next fire: {when(next.at)} <span className="hint">your time</span>{next.local && <> · <span className="mono">{next.local}</span></>}{next.overdue && <span className="hint" data-field="overdue"> ({OVERDUE_TEXT})</span>}</p>;
        }}
      </QueryView>
    </div>
  );
}

/** Asks for the new id and stores a paused copy (SPEC-09 U1, scenario 2). The dialog stays while the copy is in flight. */
export function DuplicateDialog({ id, onClose }: { id: string; onClose: () => void }) {
  const connection = useActiveConnection();
  const store = useStore();
  const toast = useToast();
  const once = useOnce();
  const [newId, setNewId] = useState(`${id}-copy`);
  const [refused, setRefused] = useState<ReturnType<typeof saveRefusal> | null>(null);
  const valid = /^[a-z0-9][a-z0-9-]{0,63}$/.test(newId.trim());
  const run = () => once.run(async () => {
    setRefused(null);
    try {
      const result = await callTool(connection.id, TOOL, { action: 'scheduleDuplicate', id, newId: newId.trim() });
      if (result.isError) throw new Error(result.text || 'The environment refused the copy');
      toast('ok', result.text || `${newId.trim()} is a paused copy of ${id}`);
      store.invalidate([TOOL]);
      onClose();
    } catch (e) {
      setRefused(saveRefusal(e instanceof Error ? e.message : 'The copy was refused'));
    }
  });
  return (
    <Dialog title={`Duplicate ${id}`} subtitle="The copy has every field of this schedule and its own id. It is stored paused." onClose={() => { if (!once.busy) onClose(); }}
      footer={
        <div className="admin-actions admin-actions--end">
          <button type="button" className="btn btn-subtle" onClick={onClose} disabled={once.busy}>Cancel</button>
          <button type="submit" form="duplicate-schedule" className="btn" disabled={once.busy || !valid} aria-busy={once.busy}>{once.busy ? 'Duplicating…' : 'Duplicate'}</button>
        </div>
      }>
      <form id="duplicate-schedule" onSubmit={(e) => { e.preventDefault(); if (valid) void run(); }}>
        <label className="admin-field">
          <span className="admin-field-label">New id</span>
          <input className="settings-input mono" value={newId} onChange={(e) => { setNewId(e.target.value); setRefused(null); }} autoFocus />
          <span className="admin-field-hint">{valid ? 'The copy starts paused: resume it when it is right.' : 'The id is 1 to 64 of a-z, 0-9 and -.'}</span>
        </label>
      </form>
      {refused && (
        <div className="orch-error" role="alert">
          <strong>{refused.kind === 'exists' ? 'That id is taken' : 'The copy was not made'}</strong>
          <p>{refused.message}</p>
          {refused.advice && <p>{refused.advice}</p>}
        </div>
      )}
    </Dialog>
  );
}

/** The row buttons of a schedule: pause or resume, run now, edit, duplicate, and delete (which asks first). */
export function ScheduleActions({ row, onEdit }: { row: Row; onEdit: () => void }) {
  const act = useAction();
  const enabled = row.enabled === 'active';
  const [duplicating, setDuplicating] = useState(false);
  return (
    <>
      <Act label={enabled ? 'Pause' : 'Resume'} of={row.id} run={() => act({ action: enabled ? 'schedulePause' : 'scheduleResume', id: row.id })} />
      <Act label="Run now" of={row.id} run={() => act({ action: 'scheduleTrigger', id: row.id })} />
      <button type="button" className="btn btn-subtle btn-sm" aria-label={`Edit ${row.id}`} onClick={onEdit}>Edit</button>
      <button type="button" className="btn btn-subtle btn-sm" aria-label={`Duplicate ${row.id}`} onClick={() => setDuplicating(true)}>Duplicate</button>
      <Act label="Delete" danger of={row.id} run={() => act({ action: 'scheduleDelete', id: row.id })}
        confirm={{ title: `Delete ${row.id}?`, message: 'The schedule stops starting runs and is removed. Runs it started stay.', confirmLabel: 'Delete' }} />
      {duplicating && <DuplicateDialog id={row.id} onClose={() => setDuplicating(false)} />}
    </>
  );
}

/**
 * The last fire: a refusal with what to do (SPEC-09 U7, G20), or a neutral note when a cooldown or
 * maxRunsPerHour held it back (review 09-1 finding 3); then its facts.
 */
function LastFireFacts({ row }: { row: Row }) {
  const fire = lastFireOfRow(row);
  if (!fire) return <p className="hint">It has not fired yet.</p>;
  const refused = refusedFire(fire);
  const held = heldBack(fire);
  return (
    <>
      {refused && row.enabled === 'active' && (
        <div className="orch-error" role="status">
          <strong>{refused.sentence}</strong>
          {fire.at !== null && fire.at > 0 && <p data-field="refused-at">Refused at {when(fire.at)}.</p>}
          {refused.advice && <p>{refused.advice}</p>}
        </div>
      )}
      {held && <p className="hint" role="status" data-field="held-back">{held}</p>}
      <dl className="orch-dl">
        <div><dt>When</dt><dd>{when(fire.at)}</dd></div>
        <div><dt>Outcome</dt><dd>{fire.outcome.replace(/_/g, ' ')}</dd></div>
        <div><dt>Reason</dt><dd>{fire.reason || '-'}</dd></div>
        <div><dt>Run</dt><dd>{fire.runId ? <TargetRunLink id={fire.runId} workflow={scheduleTargetOf(row).kind === 'workflow' ? scheduleTargetOf(row).id : null} /> : 'none was started'}</dd></div>
      </dl>
    </>
  );
}

/** The workflow runs a schedule that starts a workflow started, newest first (SPEC-10 U2). */
/**
 * The workflow runs a workflow schedule started (review 10-R8 F1): the server's `scheduleHistory`
 * reads them by the schedule's id, so another schedule of the same workflow does not push them out.
 * An answer without them (an older server) says so; it never reads as "no workflow run yet".
 */
function WorkflowScheduleHistory({ id, workflow }: { id: string; workflow: string }) {
  const query = useQuery(TOOL, scheduleHistoryArgs(id), { refreshMs: SCHEDULE_REFRESH_MS });
  return (
    <section className="sched-panel" aria-label={`History of ${id}`}>
      <h3>History</h3>
      <QueryView query={query} what="the history" lines={3} options={{ isEmpty: (data) => scheduleWorkflowRuns(data)?.length === 0 }}
        empty={<p className="hint">This schedule has started no workflow run yet.</p>}>
        {(data) => {
          const started = scheduleWorkflowRuns(data);
          if (started === null) {
            return <p className="orch-degraded" role="alert">This server does not list the workflow runs a schedule started. Update ax on it, or find them under Workflow runs on the Workflows page.</p>;
          }
          return (
            <VirtualItems items={started} what="runs">{(shown) => (<ol className="orch-times">
              {shown.map((run) => <li key={run.id}>{when(run.created)} <WorkflowRunLink id={run.id} workflow={workflow} /> <State value={run.state} /></li>)}
            </ol>)}</VirtualItems>
          );
        }}
      </QueryView>
    </section>
  );
}

/** The runs of one schedule, newest first (`scheduleHistory`). */
function ScheduleHistory({ id }: { id: string }) {
  // Read again like the list, so a run started while the drawer is open is shown (review 09-8 F1).
  const query = useQuery(TOOL, scheduleHistoryArgs(id), { refreshMs: SCHEDULE_REFRESH_MS });
  return (
    <section className="sched-panel" aria-label={`History of ${id}`}>
      <h3>History</h3>
      <QueryView query={query} what="the history" lines={3} options={{ isEmpty: (data) => runRows(data).length === 0 }}
        empty={<p className="hint">This schedule has started no run yet.</p>}>
        {(data) => (
          <VirtualItems items={runRows(data)} what="runs">{(shown) => (<ol className="orch-times">
            {shown.map((run) => <li key={run.id}>{when(run.created ?? null)} <RunLink id={run.id} /> <State value={run.state} />{run.error ? <span className="hint"> {String(run.error)}</span> : null}</li>)}
          </ol>)}</VirtualItems>
        )}
      </QueryView>
    </section>
  );
}

/** One schedule in its drawer: in words, its last fire, its next times and its history. */
export function ScheduleDetail({ row }: { row: Row }) {
  const [duplicating, setDuplicating] = useState(false);
  return (
    <div className="orch-tab sched-stack">
      <div className="sched-head">
        <ScheduleStatus row={row} />
        <button type="button" className="btn btn-secondary btn-sm sched-head-action" onClick={() => setDuplicating(true)}><Codicon name="copy" /> Duplicate</button>
      </div>
      <section className="sched-panel" aria-label={`What ${row.id} does`}>
        <h3>What it does</h3>
        <p data-field="description">{String(row.description ?? row.trigger ?? '')}</p>
        <p>Starts: <ScheduleTarget row={row} /></p>
      </section>
      <div className="sched-grid">
        <section className="sched-panel" aria-label={`Last fire of ${row.id}`}>
          <h3>Last fire</h3>
          <LastFireFacts row={row} />
        </section>
        {/* A paused schedule does not fire: its times are not listed as if it will (review 09-8 F5). */}
        {row.enabled === 'paused' ? (
          <section className="sched-panel" aria-label={`Next fire times of ${row.id}`}>
            <h3>Next fire times</h3>
            <p className="hint" data-field="next-fire">{PAUSED_TEXT}</p>
          </section>
        ) : <NextTimes row={row} />}
      </div>
      {scheduleTargetOf(row).kind === 'workflow' ? <WorkflowScheduleHistory id={row.id} workflow={scheduleTargetOf(row).id} /> : <ScheduleHistory id={row.id} />}
      {duplicating && <DuplicateDialog id={row.id} onClose={() => setDuplicating(false)} />}
    </div>
  );
}

export const SCHEDULE_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'id', label: 'Schedule', search: true },
  { key: 'starts', label: 'Starts', filter: true, search: true, render: (row) => <ScheduleTarget row={row} /> },
  { key: 'trigger', label: 'Fires', search: true, wrap: true },
  { key: 'status', label: 'Status', filter: true, render: (row) => <ScheduleStatus row={row} /> },
  { key: 'nextRun', label: 'Next run', render: (row) => <NextRunCell row={row} /> },
  { key: 'lastRun', label: 'Last run', render: time('lastRun') },
];

/** SPEC-09 U3: the fire times of every enabled schedule for a week, as a list and as a calendar. */
export function UpcomingCard() {
  // One read; its times trimmed to now until the end of the seventh day, so the list and the week agree (review 09-2).
  const { query, now } = useUpcoming();
  const [view, setView] = useState<'List' | 'Week'>('List');
  const zone = viewerZone();
  const shown = (data: unknown) => upcomingInWeek(upcomingOf(data).entries, now, zone);
  return (
    <PageCard title="Upcoming" body description={`Every enabled schedule's fire times for the next seven days. Each time is shown in your zone (${zone}) and on the schedule's own clock.`}
      actions={<Segmented label="Upcoming view" value={view} options={['List', 'Week'] as const} onChange={setView} />}>
      <QueryView query={query} what="the upcoming times" lines={4} options={{ isEmpty: (data) => shown(data).length === 0 && upcomingOf(data).unplanned.length === 0 }}
        empty={<EmptyState icon="calendar" title="Nothing fires this week" compact>Paused schedules and event, startup and manual triggers have no fire times.</EmptyState>}>
        {(data) => {
          const read = upcomingOf(data);
          const entries = shown(data);
          return (
            <>
              {/* Review 09-14: a schedule the server cannot plan is named; the listed times stay. */}
              <UnplannedNote unplanned={read.unplanned} />
              {entries.length === 0 && <p className="hint">No schedule fires in the next seven days. Paused schedules and event, startup and manual triggers have no fire times.</p>}
              {/* Said only when the cap cut inside this week; the server's window reaches past it (review 09-8 F4). */}
              {upcomingCappedInWeek(read, now, zone) && <p className="orch-degraded" role="status">More times fall in this week; the first {read.cap} are shown.</p>}
              {view === 'List' ? (
                <div aria-label="Upcoming times" role="region">
                  {upcomingDays(entries, zone).map((day) => (
                    <section key={day.key} aria-label={day.label}>
                      <h3>{day.label}</h3>
                      <ol className="orch-upcoming">{day.times.map((t) => <UpcomingItem key={t.key} time={t} />)}</ol>
                    </section>
                  ))}
                </div>
              ) : (
                <div className="orch-week" role="region" aria-label="Week calendar">
                  {weekDays(now, entries, zone).map((day) => (
                    <section key={day.key} className="orch-week-day" aria-label={day.label}>
                      <h3>{day.label}</h3>
                      {day.times.length === 0 ? <p className="hint">Nothing</p> : <ol className="orch-upcoming">{day.times.map((t) => <UpcomingItem key={t.key} time={t} compact />)}</ol>}
                    </section>
                  ))}
                </div>
              )}
            </>
          );
        }}
      </QueryView>
    </PageCard>
  );
}

export function SchedulesPage() {
  const query = useQuery(TOOL, { action: 'schedules' }, { refreshMs: SCHEDULE_REFRESH_MS });
  const degraded = useHostDegraded();
  const [creating, setCreating] = useState(false);
  const [editing, setEditing] = useState<string | null>(null);
  const truthful = useTruthfulSchedules();
  // Read again while the form is open: an agent made meanwhile can be chosen without closing the draft.
  const agents = useQuery(TOOL, creating ? { action: 'agents' } : null, { refreshMs: 10_000 });
  // The last good agents read: a row action reads it again, and a refused or changed
  // answer must not replace an open draft (the editor stays mounted; a failure is said in it).
  const goodAgents = useRef<unknown>(null);
  if (!creating) goodAgents.current = null;
  else goodAgents.current = keptRead(goodAgents.current, agents.result);
  const names = agentRows((goodAgents.current ?? null) as Parameters<typeof agentRows>[0]).filter((row) => row.status !== 'archived').map((row) => row.id);
  return (
    <Frame title="Schedules" about="When agents and workflows run. A schedule is its own record and starts one agent or one workflow; an agent can have several. New and duplicated schedules are paused.">
      <PageCard title="Schedules" body actions={<button type="button" className="btn btn-sm" onClick={() => setCreating(true)}><Codicon name="add" /> New schedule</button>}>
        <Listing query={query} what="the schedules" degraded={degraded} rows={scheduleRows}
          empty={<EmptyState icon="calendar" title="No schedules yet" action={<button type="button" className="btn btn-sm" onClick={() => setCreating(true)}><Codicon name="add" /> Create the first schedule</button>}>A schedule starts an agent or a workflow at set times, on an event, at startup or by hand.</EmptyState>}>
          {(data) => (
            <DataTable label="Schedules" what="schedules" rows={truthful(scheduleRows(data))} columns={SCHEDULE_COLUMNS} initialSort="id" rowName={(row) => row.id}
              detail={(row) => <ScheduleDetail row={row} />}
              actions={(row) => <ScheduleActions row={row} onEdit={() => { setEditing(row.id); setCreating(false); }} />} />
          )}
        </Listing>
      </PageCard>
      {creating && (goodAgents.current !== null
        ? <ScheduleDialog agents={names} agentsFailed={failureOf(agents)} workflowTarget onClose={() => setCreating(false)} />
        : failureOf(agents) ? <ErrorState title="The agents could not be read, so no schedule can be made" message={failureOf(agents)} onRetry={agents.refetch} />
        : <Skeleton lines={4} />)}
      {editing && <ScheduleDialog key={editing} agents={[]} editId={editing} workflowTarget onClose={() => setEditing(null)} />}
      <UpcomingCard />
    </Frame>
  );
}

// ---- Events (SPEC-09 U5, G12, G13) ----

const EVENT_LIMIT = 200;

const EVENT_COLUMNS: readonly DataColumn<Row>[] = [
  { key: 'at', label: 'At', render: time('at') },
  { key: 'type', label: 'Type', search: true },
  { key: 'source', label: 'Source', search: true },
  { key: 'correlation', label: 'Correlation', search: true, render: (row) => (row.correlation ? <span className="mono" title={String(row.correlation)}>{short(String(row.correlation))}</span> : <Unknown why="No correlation" />) },
  { key: 'origin', label: 'Cause', search: true, wrap: true },
  { key: 'depth', label: 'Depth', numeric: true },
  { key: 'outcome', label: 'Outcome', search: true, wrap: true },
  { key: 'payload', label: 'Payload', search: true, render: (row) => (String(row.payload ?? '') ? <span className="mono orch-clip" title={String(row.payload)}>{String(row.payload)}</span> : <Unknown why="No payload" />) },
];

const NO_FILTERS: EventFilters = { type: '', outcome: '', correlation: '', fromRun: '' };

/** One event with what every listening schedule did with it, each with its run. */
export function EventDetail({ id }: { id: string }) {
  // Read again as often as the list, so an open detail follows the event once it is handled (review 09-7).
  const query = useQuery(TOOL, { action: 'event', id }, { refreshMs: EVENT_REFRESH_MS });
  // The event row names the workflow a schedule starts (10-R11 S3); the schedules read stays as a fallback for a
  // server from before that, which named a schedule's agent only (SPEC-10 U2).
  // Read afresh when the detail opens: a list read earlier may predate a schedule the event names.
  const schedules = useQuery(TOOL, { action: 'schedules' }, { maxAgeMs: 0, refreshMs: EVENT_REFRESH_MS });
  const schedulesFailed = failureOf(schedules);
  return (
    <QueryView query={query} what="the event" empty="" lines={5}>
      {(data) => {
        const event = eventDetailOf(data);
        const rows = withScheduleTargets(event.rows, schedules.result && !schedules.result.isError ? schedules.result.structuredContent : null);
        return (
          <div className="orch-tab">
            <dl className="orch-dl">
              <div><dt>Type</dt><dd className="mono">{event.type}</dd></div>
              <div><dt>Source</dt><dd>{event.source}</dd></div>
              <div><dt>At</dt><dd>{when(event.at)}</dd></div>
              <div><dt>Correlation</dt><dd className="mono">{event.correlation ?? '-'}</dd></div>
              <div><dt>Cause</dt><dd>{event.causeRun ? <><RunLink id={event.causeRun} />{event.originAgent ? ` of ${event.originAgent}` : ''}</> : 'none: the first event of its chain'}</dd></div>
              <div><dt>Depth</dt><dd>{event.depth ?? '-'}</dd></div>
              <div><dt>Handled</dt><dd>{event.processed ? 'yes' : 'not yet: the scheduler handles it on its next pass'}</dd></div>
            </dl>
            <p className="orch-facts">
              <a href={hashFor('agent-runs', `event:${event.id}`)}>Runs this event started</a>
              {event.correlation && <a href={hashFor('agent-runs', `correlation:${event.correlation}`)}>Runs with this correlation</a>}
            </p>
            <section aria-label="Listening schedules">
              <h3>Listening schedules</h3>
              {schedulesFailed && rows.some((row) => !row.agent && !row.workflow) && (
                <p className="orch-degraded" role="alert">The schedules could not be read, so a schedule that starts a workflow is not named with it: {schedulesFailed.replace(/[.\s]+$/, '')}.</p>
              )}
              {rows.length === 0 ? <p className="hint">No schedule listens for {event.type}.</p> : (
                <VirtualItems items={rows} what="schedules">{(shown) => (<ul className="orch-flows">
                  {shown.map((row) => (
                    <li key={row.schedule} data-schedule={row.schedule}>
                      <span className="mono">{row.schedule}</span>{row.workflow ? <span className="hint"> (workflow <WorkflowLink id={row.workflow} />)</span> : row.agent ? <span className="hint"> ({row.agent})</span> : null}{' '}
                      <State value={row.outcome} /> <span>{row.reason}</span>{row.runId ? <> <ListeningRun row={row} /></> : null}
                    </li>
                  ))}
                </ul>)}</VirtualItems>
              )}
            </section>
            <h3>Payload</h3>
            <p className="hint">Redacted when it was stored.</p>
            <Code className="orch-log" aria-label="Payload" text={event.payload || 'No payload.'} />
          </div>
        );
      }}
    </QueryView>
  );
}

/** Which events exist (G13): the types ax records with what records each, and the custom rule. */
function EventSources() {
  const query = useQuery(TOOL, { action: 'eventTypes' }, { maxAgeMs: 300_000 });
  return (
    <QueryView query={query} what="the event types" empty="" lines={2}>
      {(data) => {
        const types = eventTypesOf(data);
        return (
          <HelpNote summary={`Which events exist: ${types.types.length} types ax records, and custom ones`}>
            <dl>
              {/* fixed-list: the event types ax records, a fixed set */}
              {types.types.map((t) => <Fragment key={t.type}><dt className="mono">{t.type}</dt><dd>{t.description}</dd></Fragment>)}
              <dt className="mono">custom.*</dt><dd>{types.custom}</dd>
            </dl>
          </HelpNote>
        );
      }}
    </QueryView>
  );
}

function FilterField({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return <label className="orch-filter-field" title={hint}><span>{label}</span>{children}</label>;
}

/** The event log: newest first, filtered by the server, each with what its schedules did. */
export function EventsPage() {
  const [draft, setDraft] = useState<EventFilters>(NO_FILTERS);
  const [applied, setApplied] = useState<EventFilters>(NO_FILTERS);
  const query = useQuery(TOOL, eventQuery(applied, EVENT_LIMIT), { refreshMs: EVENT_REFRESH_MS });
  const filtered = JSON.stringify(applied) !== JSON.stringify(NO_FILTERS);
  const change = (key: keyof EventFilters) => (e: { target: { value: string } }) => setDraft((old) => ({ ...old, [key]: e.target.value }));
  return (
    <Frame title="Events" about="Events that can start schedules: recorded by ax itself (runs, specs, plans, memory and Git commits) or from outside with `ax event emit custom.<name>`, shown as external. Each says what every listening schedule did with it.">
      <PageCard title="Events" body>
        <form className="orch-filters" aria-label="Filter events" onSubmit={(e) => { e.preventDefault(); setApplied(draft); }}>
          <FilterField label="Type"><input className="settings-input mono" value={draft.type} onChange={change('type')} placeholder="custom.deploy" /></FilterField>
          <FilterField label="Outcome">
            <select className="settings-input" value={draft.outcome} onChange={change('outcome')}>
              <option value="">any</option>
              {EVENT_OUTCOMES.map((outcome) => <option key={outcome} value={outcome}>{outcome.replace(/_/g, ' ')}</option>)}
            </select>
          </FilterField>
          <FilterField label="Correlation" hint="A full id or its first 8 characters."><input className="settings-input mono" value={draft.correlation} onChange={change('correlation')} placeholder="id or first 8" /></FilterField>
          <FilterField label="From run" hint="A full run id or its first 8 characters."><input className="settings-input mono" value={draft.fromRun} onChange={change('fromRun')} placeholder="run id or first 8" /></FilterField>
          <span className="orch-filter-buttons">
            {filtered && <button type="button" className="btn btn-subtle" onClick={() => { setDraft(NO_FILTERS); setApplied(NO_FILTERS); }}>Clear filters</button>}
            <button type="submit" className="btn btn-secondary"><Codicon name="filter" /> Apply filters</button>
          </span>
        </form>
        <EventSources />
        <Listing query={query} what="the events" rows={eventRows}
          empty={filtered
            ? <EmptyState variant="nomatch" title="Nothing matches" compact action={<button type="button" className="btn btn-secondary btn-sm" onClick={() => { setDraft(NO_FILTERS); setApplied(NO_FILTERS); }}>Show all events</button>}>No events match these filters.</EmptyState>
            : <EmptyState icon="pulse" title="No events yet">ax records run, spec, plan, memory and Git commit events; record a custom one with <code>ax event emit custom.&lt;name&gt;</code>.</EmptyState>}>
          {(data) => (
            <DataTable label="Events" what="events" rows={eventRows(data)} columns={EVENT_COLUMNS} initialSort="at" initialDescending limit={EVENT_LIMIT}
              rowName={(row) => `event ${String(row.type)} ${short(row.id)}`}
              detail={(row) => <EventDetail id={row.id} />} />
          )}
        </Listing>
      </PageCard>
    </Frame>
  );
}
