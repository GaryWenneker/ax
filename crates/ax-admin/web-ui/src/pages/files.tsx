import { useEffect, useLayoutEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import Badge from '../components/Badge';
import ToolResultView from '../components/ToolResult';
import { compact } from '../logModel';
import { ago } from '../memoryModel';
import {
  FILES_TABLE_ARGS, ancestors, buildTree, fileIcon, fileSymbolsFrom, filesFrom, filterFiles, languageCounts, languageSlot, listRows, rowWindow, visibleRows,
  type FileListSort, type IndexedFile, type TreeRow,
} from '../filesModel';
import { bytes, indexAge, indexStatsFrom, type IndexAge } from '../statsModel';
import { useModeAllows, useNavigation, usePersistentState, useQuery } from '../store/hooks';
import CountUp from '../ui/CountUp';
import Icon from '../ui/Icon';
import { useFirstRow } from '../useFirstRow';
import { PageCard, PageEmpty, PageHero, PageShell, Skeleton } from '../ui/Layout';
import '../styles/pages/environment.css';
import { VirtualItems } from '../ui/VirtualList';
import { UI_LOCALE } from '../locale.ts';
import TreeListToggle, { useTreeView } from '../components/TreeListToggle';

/** The height of one tree row until the first one is measured (its CSS min-height). */
const ROW_HEIGHT = 30;
/** Past this many matches a filter no longer opens every folder by itself. */
const AUTO_OPEN_LIMIT = 400;

const slotClass = (language: string) => {
  const slot = languageSlot(language);
  return slot < 0 ? 'env-c-none' : `env-c${slot}`;
};

const NO_ARGS = {};

/** The times behind the index age on the strip: the check, and the newest file indexed. */
function indexAgeTitle(age: IndexAge | null, newestFile: number | null): string | undefined {
  const at = (ms: number) => new Date(ms).toLocaleString(UI_LOCALE);
  const lines = [
    age ? `${age.checked ? 'Last checked against the files' : 'Last change in the index'}: ${at(age.at)}` : null,
    newestFile ? `Newest file indexed: ${at(newestFile)}` : null,
  ].filter(Boolean);
  return lines.length > 0 ? lines.join('\n') : undefined;
}

function LanguageDot({ language }: { language: string }) {
  return <span className={`env-lang-dot ${slotClass(language)}`} title={language} aria-hidden="true" />;
}

/** The indexed files as a folder tree, with the details of the chosen file. */
export function FilesPage() {
  const showRaw = useModeAllows('hardcore');
  const query = useQuery('ax_files', FILES_TABLE_ARGS as Record<string, unknown>, { maxAgeMs: 15_000, refreshMs: 60_000 });
  const files = useMemo(() => (query.result ? filesFrom(query.result.structuredContent) : null), [query.result]);
  // Same arguments as the Stats page, so both share one cached answer.
  const status = useQuery('ax_status', NO_ARGS, { maxAgeMs: 10_000, refreshMs: 30_000 });
  // When a sync last confirmed the index. The newest file's own index time stands
  // still while nobody edits a file, and reads as a stale index.
  const checked = useMemo(() => {
    const index = status.result ? indexStatsFrom(status.result.structuredContent) : null;
    return index ? indexAge(index) : null;
  }, [status.result]);
  const [filter, setFilter] = useState('');
  const [language, setLanguage] = useState('');
  const [openList, setOpenList] = usePersistentState<string[]>('files:open', []);
  const [selected, setSelected] = usePersistentState<string>('files:selected', '');
  const [focused, setFocused] = useState('');
  // Another page can open a file here (History, a commit): the address names its path.
  const pageNav = useNavigation();
  useEffect(() => {
    const path = pageNav.item;
    if (!path) return;
    setSelected(path);
    const parts = path.split('/').slice(0, -1);
    const dirs = parts.map((_, i) => parts.slice(0, i + 1).join('/'));
    setOpenList((open) => [...new Set([...open, ...dirs])]);
  }, [pageNav.item]); // eslint-disable-line react-hooks/exhaustive-deps
  const listRef = useRef<HTMLUListElement>(null);

  const open = useMemo(() => new Set(openList), [openList]);
  const matches = useMemo(() => (files ? filterFiles(files, filter, language) : []), [files, filter, language]);
  const tree = useMemo(() => buildTree(matches), [matches]);
  const filtering = filter.trim() !== '' || language !== '';
  const allOpen = filtering && matches.length <= AUTO_OPEN_LIMIT;
  const [mode, setMode] = useTreeView('files');
  const [sort, setSort] = usePersistentState<FileListSort>('tree-sort:files', 'path');
  const listing = mode === 'list';
  const rows = useMemo(() => (listing ? listRows(tree, sort) : visibleRows(tree, open, allOpen)), [listing, tree, sort, open, allOpen]);
  const languages = useMemo(() => languageCounts(files ?? []), [files]);
  const totals = useMemo(() => ({
    size: (files ?? []).reduce((sum, f) => sum + (f.size ?? 0), 0),
    symbols: (files ?? []).reduce((sum, f) => sum + (f.nodeCount ?? 0), 0),
    issues: (files ?? []).filter((f) => f.issues.length > 0).length,
    newest: Math.max(0, ...(files ?? []).map((f) => f.indexedAt ?? 0)) || null,
  }), [files]);
  const current = useMemo(() => files?.find((f) => f.path === selected) ?? null, [files, selected]);

  // A long tree (every folder open) shows only the rows on screen.
  const [view, setView] = useState({ top: 0, height: 600, row: ROW_HEIGHT });
  const shown = useMemo(() => rowWindow(rows.length, view.row, view.top, view.height), [rows.length, view]);
  const windowed = shown.end - shown.start < rows.length;
  useLayoutEffect(() => {
    const list = listRef.current;
    if (!list) return undefined;
    const read = () => {
      const row = list.querySelector<HTMLElement>('.env-tree-row')?.getBoundingClientRect().height || ROW_HEIGHT;
      setView((old) => (old.top === list.scrollTop && old.height === list.clientHeight && old.row === row ? old : { top: list.scrollTop, height: list.clientHeight, row }));
    };
    read();
    list.addEventListener('scroll', read, { passive: true });
    const resize = new ResizeObserver(read);
    resize.observe(list);
    return () => { list.removeEventListener('scroll', read); resize.disconnect(); };
  }, [rows.length]);

  // Arriving with no file open shows the first file in tree order; the effect below opens its folders.
  const firstFile = useMemo(() => visibleRows(tree, open, true).find((row) => row.node.kind === 'file')?.node.path ?? null, [tree, open]);
  useFirstRow(useMemo(() => (firstFile ? [firstFile] : []), [firstFile]), files !== null && !query.loading && !query.refreshing, current?.path ?? null, setSelected);
  // The remembered file is shown open in the tree once the list is there.
  const shownSelection = useRef('');
  useEffect(() => {
    if (!current || shownSelection.current === current.path) return;
    shownSelection.current = current.path;
    const need = ancestors(current.path).filter((p) => !open.has(p));
    if (need.length > 0) setOpenList((old) => [...new Set([...old, ...need])]);
  }, [current, open, setOpenList]);

  const toggle = (path: string, to?: boolean) => {
    setOpenList((old) => {
      const has = old.includes(path);
      const want = to ?? !has;
      if (want === has) return old;
      return want ? [...old, path] : old.filter((p) => p !== path);
    });
  };
  const focusRow = (path: string, index: number) => {
    setFocused(path);
    const list = listRef.current;
    const find = () => list?.querySelector<HTMLElement>(`[data-path="${CSS.escape(path)}"]`);
    if (list && windowed && !find()) {
      // The row is not on screen: bring it there, then focus it once it is drawn.
      list.scrollTop = Math.max(0, index * view.row - list.clientHeight / 2);
      window.requestAnimationFrame(() => window.requestAnimationFrame(() => find()?.focus()));
      return;
    }
    window.requestAnimationFrame(() => find()?.focus());
  };
  const choose = (row: TreeRow) => {
    setFocused(row.node.path);
    if (row.node.kind === 'dir') {
      if (!allOpen) toggle(row.node.path);
    } else {
      setSelected(row.node.path);
    }
  };
  const tabStop = rows.some((r) => r.node.path === focused) ? focused : (rows.find((r) => r.node.path === selected)?.node.path ?? rows[0]?.node.path ?? '');

  const onKey = (event: KeyboardEvent<HTMLLIElement>, index: number) => {
    const row = rows[index];
    if (!row) return;
    const move = (to: number) => {
      const at = Math.max(0, Math.min(rows.length - 1, to));
      const next = rows[at];
      if (next) focusRow(next.node.path, at);
    };
    switch (event.key) {
      case 'ArrowDown': event.preventDefault(); move(index + 1); break;
      case 'ArrowUp': event.preventDefault(); move(index - 1); break;
      case 'Home': event.preventDefault(); move(0); break;
      case 'End': event.preventDefault(); move(rows.length - 1); break;
      case 'ArrowRight':
        event.preventDefault();
        if (row.node.kind === 'dir') {
          if (!row.open && !allOpen) toggle(row.node.path, true);
          else move(index + 1);
        }
        break;
      case 'ArrowLeft': {
        event.preventDefault();
        if (row.node.kind === 'dir' && row.open && !allOpen) { toggle(row.node.path, false); break; }
        for (let i = index - 1; i >= 0; i -= 1) {
          if ((rows[i]?.depth ?? 0) < row.depth) { move(i); break; }
        }
        break;
      }
      case 'Enter':
      case ' ':
        event.preventDefault();
        choose(row);
        break;
      default:
    }
  };

  const expandAll = () => {
    const all: string[] = [];
    const walk = (node: typeof tree) => { for (const c of node.children) if (c.kind === 'dir') { all.push(c.path); walk(c); } };
    walk(tree);
    setOpenList((old) => [...new Set([...old, ...all])]);
  };

  return (
    <PageShell className="page--wide page--fill env-page">
      <PageHero eyebrow="Code" title="Files" subtitle="Every file this environment has indexed for the project, as a folder tree. Choose a file to see its language, size, symbols and any problems the parser met." />

      <div className="stat-strip" aria-label="Files in numbers">
        <span className="stat"><span className="stat-value num"><CountUp value={files?.length ?? 0} /></span><span className="stat-label">files</span></span>
        <span className="stat"><span className="stat-value num">{languages.filter((l) => l.language !== 'unknown').length}</span><span className="stat-label">languages</span></span>
        <span className="stat"><span className="stat-value num">{compact(totals.symbols)}</span><span className="stat-label">symbols</span></span>
        <span className="stat"><span className="stat-value num">{bytes(totals.size)}</span><span className="stat-label">source</span></span>
        <span className={`stat${totals.issues ? ' stat--danger' : ''}`}><span className="stat-value num">{totals.issues}</span><span className="stat-label">with problems</span></span>
        {(checked || totals.newest) && (
          <span className="stat" data-testid="files-index-age" title={indexAgeTitle(checked, totals.newest)}>
            <span className="stat-label">{checked ? `${checked.checked ? 'checked' : 'updated'} ${ago(checked.at)}` : `indexed ${ago(totals.newest)}`}</span>
          </span>
        )}
        {query.refreshing && <span className="stat-refresh"><span className="spinner" /> refreshing</span>}
      </div>

      <div className="master-detail env-files-layout">
        <PageCard
          className="master"
          title="Indexed files"
          description={filtering ? `${matches.length.toLocaleString(UI_LOCALE)} of ${(files?.length ?? 0).toLocaleString(UI_LOCALE)} files match.` : listing ? 'Every file on one line with its full path.' : 'Folders first; the number is the files inside.'}
          footer={
            <div className="admin-actions">
              <button type="button" className="btn btn-secondary btn-sm" disabled={listing || allOpen || !files} onClick={expandAll}>Expand all</button>
              <button type="button" className="btn btn-secondary btn-sm" disabled={listing || allOpen || openList.length === 0} onClick={() => setOpenList([])}>Collapse all</button>
            </div>
          }
        >
          <div className="filter-stack">
            <div className="filter-row" role="search">
              <div className="search-field search-field--grow">
                <Icon name="filter" />
                <input type="search" className="search-input" aria-label="Filter files" placeholder="Filter by path, for example src rs" value={filter} onChange={(e) => setFilter(e.target.value)} />
              </div>
              <select className="settings-input select-compact" aria-label="Language" value={language} onChange={(e) => setLanguage(e.target.value)}>
                <option value="">All languages</option>
                {languages.map((l) => <option key={l.language} value={l.language}>{`${l.language} (${l.files})`}</option>)}
              </select>
              <TreeListToggle
                mode={mode}
                onMode={setMode}
                label="Files"
                sorts={[{ key: 'path', label: 'By path' }, { key: 'symbols', label: 'By symbols' }, { key: 'size', label: 'By size' }, { key: 'problems', label: 'By problems' }]}
                sort={sort}
                onSort={setSort}
              />
            </div>
          </div>
          <div className="log-body" aria-busy={query.loading || query.refreshing}>
            {query.loading ? <Skeleton lines={10} /> : !files ? (
              <PageEmpty title="The file list could not be read">
                <span className="hint">
                  {query.result?.isError ? query.result.text.slice(0, 300) : query.error || 'The environment sent an answer this page does not understand.'}
                </span>
                <button type="button" className="btn btn-secondary btn-sm" onClick={() => void query.refetch()}><Icon name="refresh" /> Try again</button>
                {showRaw && query.result && <details className="admin-json detail-raw"><summary>Raw answer</summary><ToolResultView state={{ status: 'done', result: query.result }} /></details>}
              </PageEmpty>
            ) : rows.length === 0 ? (
              <PageEmpty title={filtering ? 'No file matches this filter.' : 'No files indexed yet'} />
            ) : (
              <ul
                ref={listRef}
                className={`policy-list env-tree${query.refreshing ? ' env-tree--stale' : ''}${windowed ? ' env-tree--windowed' : ''}`}
                role={listing ? 'listbox' : 'tree'}
                aria-label="Files"
                data-testid="tool-result"
                data-outcome={query.result?.isError ? 'error' : 'ok'}
              >
                {shown.before > 0 && <li role="presentation" aria-hidden="true" style={{ height: shown.before }} />}
                {rows.slice(shown.start, shown.end).map((row, offset) => {
                  const index = shown.start + offset;
                  const { node } = row;
                  const isDir = node.kind === 'dir';
                  return (
                    <li
                      key={node.path}
                      data-path={node.path}
                      role={listing ? 'option' : 'treeitem'}
                      aria-level={listing ? undefined : row.depth + 1}
                      aria-expanded={isDir ? row.open : undefined}
                      aria-selected={!isDir && node.path === selected}
                      tabIndex={node.path === tabStop ? 0 : -1}
                      className={`env-tree-row${isDir ? ' env-tree-row--dir' : ''}`}
                      style={{ paddingLeft: `${10 + row.depth * 16}px`, animationDelay: `${Math.min(index, 20) * 10}ms` }}
                      onClick={() => choose(row)}
                      onFocus={() => setFocused(node.path)}
                      onKeyDown={(e) => onKey(e, index)}
                    >
                      {isDir ? (
                        <>
                          <Icon name="chevron-right" className={`env-tree-chevron${row.open ? ' env-tree-chevron--open' : ''}`} />
                          <Icon name={row.open ? 'folder-opened' : 'folder'} className="env-tree-folder" />
                          <span className="env-tree-name">{node.name}</span>
                          {node.issueCount > 0 && <Icon name="warning" className="env-tree-warn" title={`${node.issueCount} with problems`} />}
                          <span className="env-tree-count num" title={`${node.fileCount} files`}>{node.fileCount.toLocaleString(UI_LOCALE)}</span>
                        </>
                      ) : (
                        <>
                          {!listing && <span className="env-tree-chevron-space" aria-hidden="true" />}
                          <span className={`env-tree-file ${slotClass(node.file?.language ?? '')}`}><Icon name={node.file ? fileIcon(node.file) : 'file'} /></span>
                          {listing ? (
                            <span className="env-tree-name env-tree-path" title={node.path}>
                              {node.path.includes('/') && <span className="env-tree-dir">{node.path.slice(0, node.path.lastIndexOf('/') + 1)}</span>}{node.name}
                            </span>
                          ) : <span className="env-tree-name">{node.name}</span>}
                          {node.issueCount > 0 && <Icon name="warning" className="env-tree-warn" title={`${node.issueCount} problems`} />}
                          {node.file && <LanguageDot language={node.file.language} />}
                          <span className="env-tree-meta num">{node.nodeCount > 0 ? `${node.nodeCount} sym` : bytes(node.size || null)}</span>
                        </>
                      )}
                    </li>
                  );
                })}
                {shown.after > 0 && <li role="presentation" aria-hidden="true" style={{ height: shown.after }} />}
              </ul>
            )}
          </div>
        </PageCard>

        <div className="detail">
          {current ? (
            <FileDetail key={current.path} file={current} onClose={() => setSelected('')} onFolder={(dir) => { setFilter(dir); setLanguage(''); }} />
          ) : (
            <PageCard className="detail-card">
              <div className="detail-placeholder">
                <Icon name="file-code" />
                <span>Choose a file to see what the index knows about it.</span>
              </div>
            </PageCard>
          )}
          <PageCard title="By language" description="Files per language. Choose one to show only those.">
            {languages.length === 0 ? <PageEmpty title="Nothing yet" /> : (
              <VirtualItems items={languages} what="languages">{(shown) => (<ul className="env-lang-bars">
                {shown.map((l, index) => {
                  const max = languages[0]?.files ?? 1;
                  return (
                    <li key={l.language} style={{ animationDelay: `${index * 30}ms` }}>
                      <button type="button" className={`env-lang-bar${language === l.language ? ' env-lang-bar--on' : ''}`} aria-pressed={language === l.language} onClick={() => setLanguage(language === l.language ? '' : l.language)}>
                        <LanguageDot language={l.language} />
                        <span className="env-lang-name mono">{l.language}</span>
                        <span className="env-bar-track" aria-hidden="true"><span className={`env-bar-fill ${slotClass(l.language)}`} style={{ width: `${Math.max(2, (l.files / max) * 100)}%` }} /></span>
                        <span className="num env-lang-num">{l.files.toLocaleString(UI_LOCALE)}</span>
                      </button>
                    </li>
                  );
                })}
              </ul>)}</VirtualItems>
            )}
          </PageCard>
        </div>
      </div>
    </PageShell>
  );
}

function FileDetail({ file, onClose, onFolder }: { file: IndexedFile; onClose: () => void; onFolder: (dir: string) => void }) {
  const nav = useNavigation();
  const args = useMemo(() => ({ module: file.path, limit: 200 }), [file.path]);
  const symbolsQ = useQuery('ax_api', args, { maxAgeMs: 60_000 });
  const symbols = useMemo(() => (symbolsQ.result && !symbolsQ.result.isError ? fileSymbolsFrom(symbolsQ.result.structuredContent, file.path) : null), [symbolsQ.result, file.path]);

  return (
    <PageCard className="detail-card env-file-detail">
      <div className="detail-head">
        <div className="detail-title-row">
          <div className="env-file-title">
            <span className="env-file-icon" aria-hidden="true"><Icon name={fileIcon(file)} /></span>
            <div>
              <h2 className="detail-title mono">{file.name}</h2>
              {file.dir && <button type="button" className="env-file-dir mono" onClick={() => onFolder(file.dir)} title="Show only this folder">{file.dir}/</button>}
            </div>
          </div>
          <button type="button" className="icon-btn" aria-label="Close details" onClick={onClose}><Icon name="close" /></button>
        </div>
        <div className="detail-badges">
          <span className="admin-badge"><LanguageDot language={file.language} />{file.language}</span>
          <Badge icon="file-binary" label={bytes(file.size)} />
          {file.nodeCount !== null && <Badge icon="symbol-class" label={`${file.nodeCount} ${file.nodeCount === 1 ? 'symbol' : 'symbols'}`} />}
          {file.issues.length > 0 ? <Badge icon="warning" label={`${file.issues.length} ${file.issues.length === 1 ? 'problem' : 'problems'}`} tone="warn" /> : <Badge icon="pass" label="parsed cleanly" tone="ok" />}
        </div>
        <dl className="detail-meta env-file-meta">
          <dt>Path</dt><dd className="mono env-break">{file.path}</dd>
          <dt>Changed</dt><dd>{file.modifiedAt ? <span title={new Date(file.modifiedAt).toLocaleString(UI_LOCALE)}>{ago(file.modifiedAt)}</span> : '–'}</dd>
          <dt>Indexed</dt><dd>{file.indexedAt ? <span title={new Date(file.indexedAt).toLocaleString(UI_LOCALE)}>{ago(file.indexedAt)}</span> : '–'}</dd>
          {file.contentHash && <><dt>Hash</dt><dd className="mono" title={file.contentHash}>{file.contentHash.slice(0, 16)}{file.contentHash.length > 16 ? '…' : ''}</dd></>}
        </dl>
      </div>

      {file.issues.length > 0 && (
        <div className="env-file-section">
          <h3 className="env-subtitle">Parser problems</h3>
          <VirtualItems items={file.issues} what="problems">{(shown, first) => (<ul className="env-issues">
            {shown.map((issue, index) => (
              <li key={`${issue.message}-${first + index}`} className={`env-issue env-issue--${issue.severity === 'warning' ? 'warn' : 'danger'}`}>
                <Icon name={issue.severity === 'warning' ? 'warning' : 'error'} />
                <span className="env-issue-text">{issue.message}</span>
                {issue.line !== null && <span className="mono hint">line {issue.line}{issue.column !== null ? `:${issue.column}` : ''}</span>}
              </li>
            ))}
          </ul>)}</VirtualItems>
        </div>
      )}

      <div className="env-file-section">
        <h3 className="env-subtitle">Public symbols</h3>
        {symbolsQ.loading ? <Skeleton lines={3} /> : symbols === null ? (
          <p className="hint">The symbols of this file could not be listed{symbolsQ.result?.text ? `: ${symbolsQ.result.text.slice(0, 160)}` : symbolsQ.error ? `: ${symbolsQ.error}` : '.'}</p>
        ) : symbols.length === 0 ? (
          <p className="hint">No public symbols. Private ones are still indexed and can be found in symbol search.</p>
        ) : (
          <VirtualItems items={symbols} what="symbols">{(shown, first) => (<ul className="env-symbols">
            {shown.map((s, index) => (
              <li key={`${s.qualifiedName || s.name}-${s.line ?? first + index}`} style={{ animationDelay: `${Math.min(index, 20) * 20}ms` }}>
                <button type="button" className="env-symbol" onClick={() => nav.go('code-symbol', s.qualifiedName || s.name)} title={s.signature || s.qualifiedName || s.name}>
                  <span className="env-symbol-kind mono">{s.kind || 'symbol'}</span>
                  <span className="env-symbol-name mono">{s.name}</span>
                  {s.line !== null && <span className="env-symbol-line mono">:{s.line}</span>}
                  <Icon name="arrow-right" className="env-symbol-go" />
                </button>
              </li>
            ))}
          </ul>)}</VirtualItems>
        )}
      </div>
    </PageCard>
  );
}
