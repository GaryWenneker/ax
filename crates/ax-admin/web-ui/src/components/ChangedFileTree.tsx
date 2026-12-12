import { useEffect, useMemo, useState } from 'react';
import { buildChangedTree, changedListRows, folderListing, listingMatches, treeRows, type ChangedFile, type ChangedListRow, type TreeRow } from '../chatMemoryModel';
import { filesFrom, FILES_TABLE_ARGS } from '../filesModel';
import { UI_LOCALE } from '../locale';
import { usePersistentState, useQuery } from '../store/hooks';
import Icon from '../ui/Icon';
import TreeListToggle, { useTreeView } from './TreeListToggle';
import '../styles/fileTree.css';

const count = (n: number) => n.toLocaleString(UI_LOCALE);

function toggle(set: ReadonlySet<string>, key: string): Set<string> {
  const next = new Set(set);
  if (next.has(key)) next.delete(key);
  else next.add(key);
  return next;
}

/**
 * The files a chat changed as a compact folder tree: changed files highlighted,
 * folders with counts, and per folder a switch that shows the folder's other
 * files greyed out as "not included". The folder listing is the Files page's
 * own (`ax_files`), asked for the first time a switch is opened; without it,
 * only the changed files are shown.
 */
interface TreeState { closed: ReadonlySet<string>; othersOpen: ReadonlySet<string>; full: ReadonlySet<string>; wantListing: boolean; listOthers: boolean; listAll: boolean }
const NO_STATE: TreeState = { closed: new Set(), othersOpen: new Set(), full: new Set(), wantListing: false, listOthers: false, listAll: false };
/** Rows the list shows before "Show all". */
const LIST_CAP = 100;

/** What the tree says; History speaks of a chat, the Vault of a memory. */
export interface FileTreeLabels {
  /** The accessible name of the whole tree. */
  heading: string;
  /** The tooltip of a file's action. */
  open: string;
  /** The word after a count: "changed" gives "3 files changed", "" gives "3 files". */
  changed: string;
  /** The tooltip of a file that is not included. */
  notIncluded: string;
}
const CHAT_LABELS: FileTreeLabels = { heading: 'Files changed in this chat', open: 'Open the memory of this change', changed: 'changed', notIncluded: 'Not changed in this chat' };

const STATUS_NAMES: Record<string, string> = { A: 'added', M: 'modified', D: 'deleted', R: 'renamed', C: 'copied', T: 'type changed' };

function Status({ file }: { file: ChangedFile }) {
  if (!file.status) return <Icon name="diff-modified" className="ft-icon" />;
  const letter = file.status.slice(0, 1).toUpperCase();
  const name = STATUS_NAMES[letter] ?? file.status;
  return <span className={`ft-status ft-status--${letter}`} title={name} aria-label={name}>{letter}</span>;
}

function Lines({ added, removed }: { added?: number | null | undefined; removed?: number | null | undefined }) {
  if (typeof added !== 'number' && typeof removed !== 'number') return null;
  return (
    <span className="ft-nums" aria-label={`${added ?? 0} lines added, ${removed ?? 0} removed`}>
      <span className="ft-add">+{count(added ?? 0)}</span>
      <span className="ft-del">−{count(removed ?? 0)}</span>
    </span>
  );
}

/** A path with its folder muted and its name bright; a long one is cut at the start. */
function FullPath({ path }: { path: string }) {
  const cut = path.lastIndexOf('/');
  return (
    <span className="ft-path ft-name mono" title={path}>
      <bdi>{cut >= 0 && <span className="ft-dir">{path.slice(0, cut + 1)}</span>}{path.slice(cut + 1)}</bdi>
    </span>
  );
}
// What was opened in each chat's tree, kept for the page's life: the chat list refreshes and remounts its rows.
const kept = new Map<string, TreeState>();

export default function ChangedFileTree({ files, onOpen, stateKey, view = 'history-chat', labels }: {
  files: readonly ChangedFile[];
  onOpen: ((file: ChangedFile) => void) | null;
  /** Keeps what is open when the tree is shown again, such as the chat's session id. */
  stateKey: string;
  /** Names the place for the remembered Tree | List choice: "history-chat", "vault-memory". */
  view?: string;
  labels?: Partial<FileTreeLabels>;
}) {
  const say: FileTreeLabels = { ...CHAT_LABELS, ...labels };
  const [mode, setMode] = useTreeView(view);
  const [sort, setSort] = usePersistentState<'path' | 'changes'>(`tree-sort:${view}`, 'path');
  const tree = useMemo(() => buildChangedTree(files), [files]);
  const [state, setState] = useState<TreeState>(() => kept.get(stateKey) ?? NO_STATE);
  useEffect(() => { kept.set(stateKey, state); }, [stateKey, state]);
  const { closed, othersOpen, full, wantListing, listOthers, listAll } = state;
  const setClosed = (next: ReadonlySet<string>) => setState((s) => ({ ...s, closed: next }));
  const setOthersOpen = (next: ReadonlySet<string>) => setState((s) => ({ ...s, othersOpen: next }));
  const setFull = (next: ReadonlySet<string>) => setState((s) => ({ ...s, full: next }));
  const setWantListing = (want: boolean) => setState((s) => ({ ...s, wantListing: want }));
  const listQ = useQuery('ax_files', wantListing ? (FILES_TABLE_ARGS as Record<string, unknown>) : null, { maxAgeMs: 60_000 });
  const listing = useMemo(() => {
    if (!listQ.result || listQ.result.isError) return null;
    const all = filesFrom(listQ.result.structuredContent);
    if (!all) return null;
    const byDir = folderListing(all.map((f) => f.path));
    // A chat in another project: its folders are not in this listing.
    return listingMatches(files, byDir) ? byDir : null;
  }, [listQ.result, files]);
  const failed = wantListing && !listQ.loading && listing === null && (listQ.result !== null || listQ.error !== null);
  const rows = useMemo(() => treeRows(tree, { closed, othersOpen, full, listing, canList: !failed }), [tree, closed, othersOpen, full, listing, failed]);
  const listRows = useMemo(() => (mode === 'list' ? changedListRows(files, listing, listOthers, sort) : []), [mode, files, listing, listOthers, sort]);
  const changedWord = say.changed ? ` ${say.changed}` : '';

  const fileRow = (file: ChangedFile, name: React.ReactNode, pad: React.CSSProperties | undefined) => {
    const cls = `ft-row ft-file ft-file--changed${file.status?.startsWith('D') ? ' ft-file--deleted' : ''}`;
    const body = <><Status file={file} />{name}<Lines added={file.added} removed={file.removed} /></>;
    return onOpen
      ? <button type="button" className={cls} style={pad} title={`${file.path}\n${say.open}`} onClick={() => onOpen(file)}>{body}</button>
      : <span className={cls} style={pad} title={file.path}>{body}</span>;
  };

  const row = (r: TreeRow) => {
    const pad = { paddingLeft: `${r.depth * 16 + (r.kind === 'folder' ? 4 : 22)}px` };
    switch (r.kind) {
      case 'folder':
        return (
          <button type="button" className="ft-row ft-folder" style={pad} aria-expanded={r.open} onClick={() => setClosed(toggle(closed, r.folder.path))}>
            <Icon name={r.open ? 'chevron-down' : 'chevron-right'} className="ft-chevron" />
            <Icon name={r.open ? 'folder-opened' : 'folder'} className="ft-icon" />
            <span className="ft-name mono" title={r.folder.path}>{r.folder.label}</span>
            {r.folder.lines && <Lines added={r.folder.lines.added} removed={r.folder.lines.removed} />}
            <span className="ft-count">{count(r.folder.changed)}{changedWord || ` ${r.folder.changed === 1 ? 'file' : 'files'}`}</span>
          </button>
        );
      case 'file':
        return fileRow(r.file, <span className="ft-name mono">{r.name}</span>, pad);
      case 'other':
        return (
          <span className="ft-row ft-file ft-file--other" style={pad} title={`${r.path}\n${say.notIncluded}`}>
            <Icon name="file" className="ft-icon" />
            <span className="ft-name mono">{r.name}</span>
            <span className="ft-tag">not included</span>
          </span>
        );
      case 'others': {
        const loading = r.open && r.count === null;
        const label = r.count === null
          ? (loading ? 'Loading the other files of this folder…' : 'Show the other files of this folder')
          : r.open ? `Hide ${count(r.count)} other ${r.count === 1 ? 'file' : 'files'}` : `Show ${count(r.count)} other ${r.count === 1 ? 'file' : 'files'}, not included`;
        return (
          <button type="button" className="ft-row ft-switch" style={pad} aria-expanded={r.open} onClick={() => { setWantListing(true); setOthersOpen(toggle(othersOpen, r.folder)); }}>
            <Icon name={loading ? 'loading' : r.open ? 'eye-closed' : 'eye'} className={`ft-icon${loading ? ' codicon-modifier-spin' : ''}`} />
            <span>{label}</span>
          </button>
        );
      }
      case 'more':
        return (
          <button type="button" className="ft-row ft-switch" style={pad} onClick={() => setFull(toggle(full, r.folder))}>
            <Icon name="unfold" className="ft-icon" />
            <span>Show {count(r.hidden)} more {r.what === 'changed' ? 'changed files' : 'files, not included'}</span>
          </button>
        );
      default: {
        const unknown: never = r;
        return unknown;
      }
    }
  };

  const listRow = (r: ChangedListRow) => (r.kind === 'file'
    ? fileRow(r.file, <FullPath path={r.path} />, undefined)
    : (
      <span className="ft-row ft-file ft-file--other" title={`${r.path}\n${say.notIncluded}`}>
        <Icon name="file" className="ft-icon" />
        <FullPath path={r.path} />
        <span className="ft-tag">not included</span>
      </span>
    ));
  const shownList = listAll ? listRows : listRows.slice(0, LIST_CAP);
  const others = listRows.length - files.length;

  return (
    <div className={`ft ft--${mode}`} role="group" aria-label={say.heading}>
      <div className="ft-head">
        <p className="ft-summary hint">{count(files.length)} {files.length === 1 ? 'file' : 'files'}{changedWord}{failed ? ' · the other files of these folders are not known here' : ''}</p>
        <TreeListToggle
          mode={mode}
          onMode={setMode}
          label="Files"
          sorts={[{ key: 'path', label: 'By path' }, { key: 'changes', label: 'By changes' }]}
          sort={sort}
          onSort={setSort}
        />
      </div>
      {mode === 'tree' ? (
        // fixed-list: capped per folder with "Show N more"; the tree of one chat or memory
        <ul className="ft-rows" aria-label={say.heading}>{rows.map((r) => <li key={r.key} role="none">{row(r)}</li>)}</ul>
      ) : (
        // fixed-list: capped at LIST_CAP rows with "Show all"; the files of one chat or memory
        <ul className="ft-rows ft-list" aria-label={say.heading}>
          {shownList.map((r) => <li key={r.key}>{listRow(r)}</li>)}
          {listRows.length > shownList.length && (
            <li><button type="button" className="ft-row ft-switch" onClick={() => setState((s) => ({ ...s, listAll: true }))}><Icon name="unfold" className="ft-icon" /><span>Show all {count(listRows.length)} files</span></button></li>
          )}
          {!failed && (
            <li>
              <button type="button" className="ft-row ft-switch" aria-expanded={listOthers} onClick={() => setState((s) => ({ ...s, wantListing: true, listOthers: !s.listOthers }))}>
                <Icon name={listOthers && !listing ? 'loading' : listOthers ? 'eye-closed' : 'eye'} className={`ft-icon${listOthers && !listing ? ' codicon-modifier-spin' : ''}`} />
                <span>{listOthers ? (listing ? `Hide ${count(others)} other ${others === 1 ? 'file' : 'files'} of these folders` : 'Loading the other files of these folders…') : 'Show the other files of these folders, not included'}</span>
              </button>
            </li>
          )}
        </ul>
      )}
    </div>
  );
}
