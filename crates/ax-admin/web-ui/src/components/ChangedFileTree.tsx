import { useEffect, useMemo, useState } from 'react';
import { buildChangedTree, folderListing, listingMatches, treeRows, type ChangedFile, type TreeRow } from '../chatMemoryModel';
import { filesFrom, FILES_TABLE_ARGS } from '../filesModel';
import { UI_LOCALE } from '../locale';
import { useQuery } from '../store/hooks';
import Icon from '../ui/Icon';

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
interface TreeState { closed: ReadonlySet<string>; othersOpen: ReadonlySet<string>; full: ReadonlySet<string>; wantListing: boolean }
const NO_STATE: TreeState = { closed: new Set(), othersOpen: new Set(), full: new Set(), wantListing: false };
// What was opened in each chat's tree, kept for the page's life: the chat list refreshes and remounts its rows.
const kept = new Map<string, TreeState>();

export default function ChangedFileTree({ files, onOpen, stateKey }: { files: readonly ChangedFile[]; onOpen: ((file: ChangedFile) => void) | null; /** Keeps what is open when the tree is shown again, such as the chat's session id. */ stateKey: string }) {
  const tree = useMemo(() => buildChangedTree(files), [files]);
  const [state, setState] = useState<TreeState>(() => kept.get(stateKey) ?? NO_STATE);
  useEffect(() => { kept.set(stateKey, state); }, [stateKey, state]);
  const { closed, othersOpen, full, wantListing } = state;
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

  const row = (r: TreeRow) => {
    const pad = { paddingLeft: `${r.depth * 16 + (r.kind === 'folder' ? 4 : 22)}px` };
    switch (r.kind) {
      case 'folder':
        return (
          <button type="button" className="ft-row ft-folder" style={pad} aria-expanded={r.open} onClick={() => setClosed(toggle(closed, r.folder.path))}>
            <Icon name={r.open ? 'chevron-down' : 'chevron-right'} className="ft-chevron" />
            <Icon name={r.open ? 'folder-opened' : 'folder'} className="ft-icon" />
            <span className="ft-name mono" title={r.folder.path}>{r.folder.label}</span>
            <span className="ft-count">{count(r.folder.changed)} changed</span>
          </button>
        );
      case 'file':
        return onOpen ? (
          <button type="button" className="ft-row ft-file ft-file--changed" style={pad} title={`${r.file.path}\nOpen the memory of this change`} onClick={() => onOpen(r.file)}>
            <Icon name="diff-modified" className="ft-icon" />
            <span className="ft-name mono">{r.name}</span>
          </button>
        ) : (
          <span className="ft-row ft-file ft-file--changed" style={pad} title={r.file.path}>
            <Icon name="diff-modified" className="ft-icon" />
            <span className="ft-name mono">{r.name}</span>
          </span>
        );
      case 'other':
        return (
          <span className="ft-row ft-file ft-file--other" style={pad} title={`${r.path}\nNot changed in this chat`}>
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

  return (
    <div className="ft" role="group" aria-label="Files changed in this chat">
      <p className="ft-summary hint">{count(files.length)} {files.length === 1 ? 'file' : 'files'} changed{failed ? ' · the other files of these folders are not known here' : ''}</p>
      {/* fixed-list: capped per folder with "Show N more"; the tree of one chat */}
      <ul className="ft-rows">{rows.map((r) => <li key={r.key}>{row(r)}</li>)}</ul>
    </div>
  );
}
