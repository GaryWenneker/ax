import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { listFolders } from '../api';
import { crumbsOf, filterFolders, tilde, type FolderListing } from '../folderPickerModel';
import Dialog from '../ui/Dialog';
import Icon from '../ui/Icon';
import { VirtualItems } from '../ui/VirtualList';

const describe = (e: unknown) => (e instanceof Error ? e.message : 'Something went wrong');

/**
 * Choose a folder of this computer by clicking through it, the way a file dialog does: AX Admin
 * lists the folders (a browser page cannot see full paths). Recent and known folders are one
 * click away; a path can still be pasted for a folder far away.
 */
export default function FolderPicker({ start, shortcuts, onPick, onClose, title = 'Choose the project folder', subtitle = 'Click through the folders of this computer, then choose the one to initialize.', shortcutLabel }: {
  /** Where to open: the folder chosen before, else the home folder. */
  start: string | null;
  /** Recent and known folders, offered as shortcuts. */
  shortcuts: readonly string[];
  onPick: (folder: { path: string; ax: boolean }) => void;
  onClose: () => void;
  title?: string;
  subtitle?: string;
  /** A name for a shortcut instead of its path ("Google Drive"). */
  shortcutLabel?: (path: string) => string | null;
}) {
  const ids = useId();
  const [path, setPath] = useState<string | null>(start);
  const [listing, setListing] = useState<FolderListing | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [hidden, setHidden] = useState(false);
  const [filter, setFilter] = useState('');
  const [typing, setTyping] = useState(false);
  const [typed, setTyped] = useState('');
  const filterRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    let live = true;
    setLoading(true);
    listFolders(path, hidden)
      .then((l) => { if (!live) return; setListing(l); setProblem(null); setFilter(''); })
      .catch((e) => {
        if (!live) return;
        setProblem(describe(e));
        // A start folder that is gone: open the home folder instead.
        if (path !== null && listing === null) setPath(null);
      })
      .finally(() => { if (live) setLoading(false); });
    return () => { live = false; };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- reload on the folder and the hidden switch only
  }, [path, hidden]);
  useEffect(() => { filterRef.current?.focus(); }, [listing?.path]);

  const shown = useMemo(() => (listing ? filterFolders(listing.folders, filter) : []), [listing, filter]);
  const home = listing?.home ?? null;
  const go = (to: string) => { setProblem(null); setPath(to); };
  const choose = () => { if (listing) onPick({ path: listing.path, ax: listing.ax }); };

  return (
    <Dialog title={title} subtitle={subtitle} onClose={onClose} size="lg" testId="folder-picker"
      footer={(
        <div className="fp-footer">
          <span className="fp-current mono" title={listing?.path}>{listing ? tilde(listing.path, home) : '…'}</span>
          {listing?.ax && <span className="chip fp-chip--ax" title="This folder has .ax: ax init re-runs on it">ax project</span>}
          <button type="button" className="btn btn-sm btn-subtle" onClick={onClose}>Cancel</button>
          <button type="button" className="btn btn-sm primary" disabled={!listing || loading} onClick={choose} data-testid="folder-picker-choose"><Icon name="check" /> Choose this folder</button>
        </div>
      )}>
      <div className="fp">
        <nav className="fp-bar" aria-label="Where you are">
          <button type="button" className="btn btn-sm btn-subtle" disabled={!listing?.parent} onClick={() => listing?.parent && go(listing.parent)} title="Up one folder" aria-label="Up one folder"><Icon name="arrow-up" /></button>
          {home && <button type="button" className="btn btn-sm btn-subtle" onClick={() => go(home)} title="Home folder" aria-label="Home folder"><Icon name="home" /></button>}
          <ol className="fp-crumbs">
            {/* fixed-list: the steps of one path */}
            {listing && crumbsOf(listing.path, home).map((c, i, all) => (
              <li key={c.path}>
                {i === all.length - 1 ? <span aria-current="location" data-root={c.label === '/' || undefined}>{c.label}</span> : <button type="button" className="fp-crumb" data-root={c.label === '/' || undefined} onClick={() => go(c.path)}>{c.label}</button>}
              </li>
            ))}
          </ol>
          <button type="button" className="btn btn-sm btn-subtle fp-type" onClick={() => { setTyping((t) => !t); setTyped(listing?.path ?? ''); }} aria-expanded={typing}>Go to a path</button>
        </nav>
        {typing && (
          <form className="fp-goto" onSubmit={(e) => { e.preventDefault(); e.stopPropagation(); if (typed.trim()) { go(typed.trim()); setTyping(false); } }}>
            <label className="sr-only" htmlFor={`${ids}-goto`}>Path</label>
            <input id={`${ids}-goto`} className="settings-input settings-input--mono" value={typed} onChange={(e) => setTyped(e.target.value)} placeholder="/Users/me/project" spellCheck={false} autoComplete="off" autoFocus data-testid="folder-picker-path" />
            <button type="submit" className="btn btn-sm">Go</button>
          </form>
        )}
        {shortcuts.length > 0 && (
          <div className="fp-shortcuts" aria-label="Recent and known folders">
            {/* fixed-list: at most ten recent folders and the known ones */}
            {shortcuts.map((f) => <button key={f} type="button" className="chip fp-shortcut" title={f} onClick={() => go(f)}><Icon name={shortcutLabel?.(f) ? 'cloud' : 'history'} /> {shortcutLabel?.(f) ?? tilde(f, home)}</button>)}
          </div>
        )}
        <div className="fp-tools">
          <input ref={filterRef} className="settings-input fp-filter" value={filter} onChange={(e) => setFilter(e.target.value)} placeholder="Filter these folders" aria-label="Filter these folders" spellCheck={false} autoComplete="off"
            onKeyDown={(e) => { if (e.key === 'Enter' && shown.length === 1) go(shown[0]!.path); }} />
          <label className="init-check"><input type="checkbox" checked={hidden} onChange={(e) => setHidden(e.target.checked)} /> Hidden folders</label>
        </div>
        {problem && <p className="settings-toast settings-toast--err" role="alert">{problem}</p>}
        <div className="fp-list" data-testid="folder-picker-list" aria-busy={loading}>
          {loading && !listing ? <p className="hint">Reading the folders…</p> : shown.length === 0 ? (
            <p className="hint">{filter ? 'No folder here matches the filter.' : 'No folders inside this one. Choose it, or go up.'}</p>
          ) : (
            <VirtualItems items={shown} what="folders" estimate={36}>{(rows) => rows.map((f) => (
              <button key={f.path} type="button" className="fp-row" onClick={() => go(f.path)} onDoubleClick={() => onPick({ path: f.path, ax: f.ax })} data-testid="folder-picker-row" title={`Open ${f.path}; double-click to choose it`}>
                <Icon name={f.ax ? 'folder-active' : 'folder'} className="fp-icon" />
                <span className="fp-name">{f.name}</span>
                {f.ax && <span className="chip fp-chip--ax">ax project</span>}
                {f.git && <span className="chip">git</span>}
                <Icon name="chevron-right" className="fp-go" />
              </button>
            ))}</VirtualItems>
          )}
          {listing?.truncated && <p className="hint">Only the first 5,000 folders are listed: filter, or go to a path.</p>}
        </div>
      </div>
    </Dialog>
  );
}
