import { useMemo, useState, type CSSProperties, type ReactNode } from 'react';
import { callTool } from '../api';
import { useActiveConnection } from '../activeConnection';
import { highlightLine } from '../graph/sourceHighlight';
import {
  blocksOf, foldOf, hunkChoice, lineKey, mergeText, pickSide, resolveCall, saveBlocker, setHunk, statsOf, toggleLine, wordDiff,
  type Block, type Change, type FileAction, type Line, type Pick, type Segment,
} from '../conflictMergeModel';
import { dateText, shortCommit, type ConflictSide, type SharedConflict } from '../sharedPolicyModel';
import Badge from './Badge';
import Code, { useLanguageReady } from './Code';
import ConfirmDialog from './ConfirmDialog';
import Blade from '../ui/Blade';
import Icon from '../ui/Icon';
import { Checkbox, Segmented } from '../ui/Controls';
import '../styles/conflict-merge.css';

type View = 'split' | 'unified';

const VIEW_LABEL: Record<View, string> = { split: 'Side by side', unified: 'Unified' };
const ACTION_LABEL: Record<FileAction, string> = { keep: 'Keep', trash: 'Trash', leave: 'Leave' };

function languageOf(path: string): string {
  return path.endsWith('.toml') ? 'toml' : 'markdown';
}

/** Only this project's own files can be written or trashed; shared copies are read-only here. */
export function editable(side: ConflictSide): boolean {
  return side.route === 'repo';
}

function initialActions(sides: readonly ConflictSide[]): Map<string, FileAction> {
  const out = new Map<string, FileAction>();
  const keep = sides.find((s) => s.inEffect && editable(s)) ?? sides.find(editable);
  for (const s of sides) if (editable(s)) out.set(s.path, s === keep ? 'keep' : 'leave');
  return out;
}

function Segments({ parts, lang, tone }: { parts: Segment[]; lang: string; tone: 'add' | 'del' }) {
  return (
    <>
      {parts.map((p, i) => (p.changed
        ? <mark key={i} className={`mrg-word mrg-word--${tone}`} dangerouslySetInnerHTML={{ __html: highlightLine(p.text, lang) }} />
        : <span key={i} dangerouslySetInnerHTML={{ __html: highlightLine(p.text, lang) }} />))}
    </>
  );
}

/** One code cell: the line coloured in its language, with changed words marked when paired. */
function Cell({ line, words, lang, tone }: { line: Line | undefined; words?: Segment[] | undefined; lang: string; tone?: 'add' | 'del' }) {
  if (!line) return <code className="mrg-code mrg-code--empty" />;
  if (words && tone) return <code className="mrg-code"><Segments parts={words} lang={lang} tone={tone} /></code>;
  return <code className="mrg-code" dangerouslySetInnerHTML={{ __html: highlightLine(line.text, lang) || ' ' }} />;
}

function LineCheck({ on, label, onToggle }: { on: boolean; label: string; onToggle: () => void }) {
  return <input type="checkbox" className="mrg-take" checked={on} aria-label={label} title={label} onChange={onToggle} />;
}

function HunkBar({ block, pick, onSet, leftName, rightName }: { block: Change; pick: Pick; onSet: (c: 'left' | 'right' | 'both' | 'none') => void; leftName: string; rightName: string }) {
  const now = hunkChoice(pick, block);
  const btn = (c: 'left' | 'right' | 'both' | 'none', label: string, title: string) => (
    <button type="button" className={`mrg-hunk-btn${now === c ? ' is-on' : ''}`} aria-pressed={now === c} title={title} onClick={() => onSet(c)}>{label}</button>
  );
  const from = block.left.length > 0 ? block.leftAt : block.leftAt - 1;
  const to = block.right.length > 0 ? block.rightAt : block.rightAt - 1;
  return (
    <div className="mrg-hunk" data-testid="conflict-hunk">
      <span className="mrg-hunk-range">@@ −{from},{block.left.length} +{to},{block.right.length} @@</span>
      {now === 'mixed' && <span className="mrg-hunk-mixed">Some lines</span>}
      <span className="mrg-hunk-actions" role="group" aria-label={`Hunk ${block.id + 1}`}>
        {btn('left', 'Take left', `Take ${leftName}`)}
        {btn('right', 'Take right', `Take ${rightName}`)}
        {btn('both', 'Take both', 'Left lines, then right lines')}
        {btn('none', 'Take none', 'Leave out both')}
      </span>
    </div>
  );
}

function Folded({ count, onOpen }: { count: number; onOpen: () => void }) {
  return (
    <button type="button" className="mrg-fold" onClick={onOpen}>
      <Icon name="unfold" /> Show {count} unchanged {count === 1 ? 'line' : 'lines'}
    </button>
  );
}

interface DiffProps {
  blocks: Block[];
  pick: Pick;
  setPick: (p: Pick) => void;
  view: View;
  wrap: boolean;
  lang: string;
  leftName: string;
  rightName: string;
}

/**
 * The diff, GitHub style: line numbers on both sides, changed words marked, long
 * unchanged runs folded. Every changed line has a checkbox and every hunk a bar to
 * take the left side, the right side, both or neither.
 */
function MergeDiff({ blocks, pick, setPick, view, wrap, lang, leftName, rightName }: DiffProps) {
  const [open, setOpen] = useState<ReadonlySet<number>>(new Set());
  const width = useMemo(() => String(blocks.reduce((m, b) => Math.max(m, b.left.length + (b.left[0]?.no ?? 0), b.right.length + (b.right[0]?.no ?? 0)), 1)).length, [blocks]);
  const style = { '--mrg-num': `${width}ch` } as CSSProperties;
  const rows: ReactNode[] = [];
  blocks.forEach((block, bi) => {
    if (block.kind === 'same') {
      const fold = open.has(bi) ? { head: block.left.length, tail: 0, hidden: 0 } : foldOf(block.left.length, bi === 0, bi === blocks.length - 1);
      const sameRow = (i: number) => {
        const l = block.left[i];
        const r = block.right[i];
        if (!l || !r) return null;
        return view === 'split' ? (
          <div key={`${bi}:${i}`} className="mrg-row mrg-row--split mrg-row--ctx">
            <span className="mrg-num" data-n={l.no} /><span className="mrg-take-slot" /><Cell line={l} lang={lang} />
            <span className="mrg-num" data-n={r.no} /><span className="mrg-take-slot" /><Cell line={r} lang={lang} />
          </div>
        ) : (
          <div key={`${bi}:${i}`} className="mrg-row mrg-row--unified mrg-row--ctx">
            <span className="mrg-num" data-n={l.no} /><span className="mrg-num" data-n={r.no} /><span className="mrg-take-slot" /><Cell line={l} lang={lang} />
          </div>
        );
      };
      for (let i = 0; i < fold.head; i++) rows.push(sameRow(i));
      if (fold.hidden > 0) rows.push(<Folded key={`${bi}:fold`} count={fold.hidden} onOpen={() => setOpen(new Set([...open, bi]))} />);
      for (let i = block.left.length - fold.tail; i < block.left.length; i++) if (i >= fold.head) rows.push(sameRow(i));
      return;
    }
    rows.push(<HunkBar key={`${bi}:bar`} block={block} pick={pick} onSet={(c) => setPick(setHunk(pick, block, c))} leftName={leftName} rightName={rightName} />);
    const lk = (i: number) => lineKey(block.id, 'L', i);
    const rk = (i: number) => lineKey(block.id, 'R', i);
    if (view === 'split') {
      const n = Math.max(block.left.length, block.right.length);
      for (let i = 0; i < n; i++) {
        const l = block.left[i];
        const r = block.right[i];
        const words = l && r ? wordDiff(l.text, r.text) : null;
        rows.push(
          <div key={`${bi}:${i}`} className="mrg-row mrg-row--split">
            <span className={`mrg-num${l ? ' mrg-side--del' : ' mrg-side--empty'}`} data-n={l?.no ?? ''} />
            <span className={`mrg-take-slot${l ? ' mrg-side--del' : ' mrg-side--empty'}${l && pick.has(lk(i)) ? ' is-taken' : ''}`}>{l && <LineCheck on={pick.has(lk(i))} label={`Take left line ${l.no}`} onToggle={() => setPick(toggleLine(pick, lk(i)))} />}</span>
            <span className={l ? `mrg-side--del${pick.has(lk(i)) ? ' is-taken' : ''}` : 'mrg-side--empty'}><Cell line={l} words={words?.left} lang={lang} tone="del" /></span>
            <span className={`mrg-num${r ? ' mrg-side--add' : ' mrg-side--empty'}`} data-n={r?.no ?? ''} />
            <span className={`mrg-take-slot${r ? ' mrg-side--add' : ' mrg-side--empty'}${r && pick.has(rk(i)) ? ' is-taken' : ''}`}>{r && <LineCheck on={pick.has(rk(i))} label={`Take right line ${r.no}`} onToggle={() => setPick(toggleLine(pick, rk(i)))} />}</span>
            <span className={r ? `mrg-side--add${pick.has(rk(i)) ? ' is-taken' : ''}` : 'mrg-side--empty'}><Cell line={r} words={words?.right} lang={lang} tone="add" /></span>
          </div>,
        );
      }
    } else {
      const paired = (i: number, side: 'L' | 'R') => {
        const l = block.left[i];
        const r = block.right[i];
        if (!l || !r) return undefined;
        const w = wordDiff(l.text, r.text);
        return side === 'L' ? w.left : w.right;
      };
      block.left.forEach((l, i) => rows.push(
        <div key={`${bi}:L${i}`} className={`mrg-row mrg-row--unified mrg-side--del${pick.has(lk(i)) ? ' is-taken' : ''}`}>
          <span className="mrg-num" data-n={l.no} /><span className="mrg-num" data-n="" />
          <span className="mrg-take-slot"><LineCheck on={pick.has(lk(i))} label={`Take left line ${l.no}`} onToggle={() => setPick(toggleLine(pick, lk(i)))} /></span>
          <Cell line={l} words={paired(i, 'L')} lang={lang} tone="del" />
        </div>,
      ));
      block.right.forEach((r, i) => rows.push(
        <div key={`${bi}:R${i}`} className={`mrg-row mrg-row--unified mrg-side--add${pick.has(rk(i)) ? ' is-taken' : ''}`}>
          <span className="mrg-num" data-n="" /><span className="mrg-num" data-n={r.no} />
          <span className="mrg-take-slot"><LineCheck on={pick.has(rk(i))} label={`Take right line ${r.no}`} onToggle={() => setPick(toggleLine(pick, rk(i)))} /></span>
          <Cell line={r} words={paired(i, 'R')} lang={lang} tone="add" />
        </div>,
      ));
    }
  });
  return (
    <div className={`mrg-diff hl${wrap ? ' mrg-diff--wrap' : ''}`} style={style} role="group" aria-label="Differences" data-testid="conflict-diff" tabIndex={0}>
      {view === 'split' && (
        <div className="mrg-row mrg-row--split mrg-row--head">
          <span className="mrg-head-name" title={leftName}>{leftName}</span>
          <span className="mrg-head-name" title={rightName}>{rightName}</span>
        </div>
      )}
      <div className="mrg-rows">{rows.length > 0 ? rows : <p className="hint mrg-same">The two texts are the same.</p>}</div>
    </div>
  );
}

function sideName(side: ConflictSide): string {
  return side.label || side.path;
}

/**
 * A conflict between texts of one rule, skill or agent: the files, a GitHub-style
 * diff of two of them, a merge built line by line or hunk by hunk, and a save
 * that writes the merged text to the kept files and moves the others to the trash.
 */
export default function ConflictResolver({ conflict, onClose, onResolved }: {
  conflict: SharedConflict;
  onClose: () => void;
  onResolved: (message: string) => void;
}) {
  const connection = useActiveConnection();
  const sides = conflict.sides;
  const inEffect = Math.max(0, sides.findIndex((s) => s.inEffect));
  const [leftIx, setLeftIx] = useState(inEffect);
  const [rightIx, setRightIx] = useState(() => Math.max(0, sides.findIndex((_, i) => i !== inEffect)));
  const left = sides[leftIx] ?? sides[0];
  const right = sides[rightIx] ?? sides[1] ?? sides[0];
  const blocks = useMemo(() => blocksOf(left?.body ?? '', right?.body ?? ''), [left, right]);
  const stats = useMemo(() => statsOf(blocks), [blocks]);
  const [pick, setPick] = useState<Pick>(() => pickSide(blocks, 'left'));
  const [view, setView] = useState<View>('split');
  const [wrap, setWrap] = useState(true);
  const [edited, setEdited] = useState<string | null>(null);
  const [actions, setActions] = useState(() => initialActions(sides));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [confirm, setConfirm] = useState<'save' | 'ignore' | null>(null);
  const lang = languageOf(left?.path ?? '');
  const ready = useLanguageReady(lang);
  const merged = edited ?? mergeText(blocks, pick);
  const truncated = sides.some((s) => s.truncated);
  const blocker = saveBlocker(actions, merged, truncated);
  const keepCount = [...actions.values()].filter((a) => a === 'keep').length;
  const trashCount = [...actions.values()].filter((a) => a === 'trash').length;
  const dirty = edited !== null || [...actions.values()].some((a) => a === 'trash');

  const choosePair = (l: number, r: number) => {
    setLeftIx(l);
    setRightIx(r);
    const next = blocksOf(sides[l]?.body ?? '', sides[r]?.body ?? '');
    setPick(pickSide(next, 'left'));
    setEdited(null);
  };
  const setAll = (action: FileAction, paths: readonly string[]) => {
    const next = new Map(actions);
    paths.forEach((p) => next.set(p, action));
    setActions(next);
  };
  const [checked, setChecked] = useState<ReadonlySet<string>>(new Set());
  const editablePaths = sides.filter(editable).map((s) => s.path);
  const allState: boolean | 'mixed' = checked.size === 0 ? false : checked.size === editablePaths.length ? true : 'mixed';

  const run = async (args: Record<string, unknown>, done: (r: Record<string, unknown>) => string) => {
    setBusy(true);
    setError(null);
    try {
      const result = await callTool(connection.id, 'ax_policy_index', args);
      if (result.isError) throw new Error(result.text || 'Saving failed');
      onResolved(done((result.structuredContent ?? {}) as Record<string, unknown>));
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Saving failed');
    } finally {
      setBusy(false);
      setConfirm(null);
    }
  };
  const save = () => run(resolveCall(conflict.kind, conflict.id, merged, actions) as unknown as Record<string, unknown>, (r) => {
    const written = Array.isArray(r.written) ? r.written.length : 0;
    const trashed = Array.isArray(r.trashed) ? r.trashed.length : 0;
    const parts = [written > 0 && `${written} ${written === 1 ? 'file' : 'files'} written`, trashed > 0 && `${trashed} moved to the trash`].filter(Boolean).join(', ');
    return r.resolved === true ? `${conflict.id}: conflict resolved. ${parts}.` : `${conflict.id}: ${parts || 'saved'}. A conflict is left with a text you did not change here.`;
  });
  const ignore = () => run({ action: 'resolve', kind: conflict.kind, id: conflict.id, ignore: sides.map((s) => s.hash) }, () => `${conflict.id}: conflict ignored until one of its texts changes.`);

  return (
    <Blade
      title={`Conflict: ${conflict.id}`}
      subtitle={conflict.summary}
      meta={<Badge icon="warning" label={conflict.reason === 'same-id' ? 'Same id in two files' : 'Differs from ax policy'} tone="warn" />}
      width="xl"
      dirty={dirty}
      busy={busy}
      what={`the merge of ${conflict.id}`}
      testId="shared-conflict-blade"
      onClose={onClose}
      footer={(close) => (
        <div className="mrg-footer">
          {error && <span className="mrg-error" role="alert">{error}</span>}
          {!error && blocker && <span className="hint mrg-blocker">{blocker}</span>}
          <button type="button" className="btn btn-subtle" disabled={busy} onClick={() => setConfirm('ignore')} data-testid="conflict-ignore"><Icon name="eye-closed" /> Ignore conflict</button>
          <button type="button" className="btn" disabled={busy} onClick={close}>Cancel</button>
          <button type="button" className="btn btn-primary" disabled={busy || blocker !== null} onClick={() => (trashCount > 0 ? setConfirm('save') : void save())} data-testid="conflict-save">
            <Icon name="save" /> {busy ? 'Saving…' : `Save${keepCount > 0 ? ` to ${keepCount} ${keepCount === 1 ? 'file' : 'files'}` : ''}${trashCount > 0 ? `, trash ${trashCount}` : ''}`}
          </button>
        </div>
      )}
    >
      <div className="mrg-body">
        <section className="mrg-files" aria-label="Files">
          <div className="mrg-section-head">
            <h3>Files</h3>
            <span className="hint">Keep gets the merged text below; Trash moves the file (a skill's whole folder) to the policy trash, where it can be put back.</span>
          </div>
          {editablePaths.length > 1 && (
            <div className="mrg-bulk">
              <Checkbox state={allState} label="Select all files" onChange={() => setChecked(allState === true ? new Set() : new Set(editablePaths))} />
              <span className="hint">{checked.size > 0 ? `${checked.size} selected` : 'Select files to act on several at once'}</span>
              <button type="button" className="btn btn-secondary btn-sm" disabled={checked.size === 0} onClick={() => setAll('keep', [...checked])}><Icon name="check" /> Keep</button>
              <button type="button" className="btn btn-secondary btn-sm" disabled={checked.size === 0} onClick={() => setAll('trash', [...checked])}><Icon name="trash" /> Trash</button>
              <button type="button" className="btn btn-secondary btn-sm" disabled={checked.size === 0} onClick={() => setAll('leave', [...checked])}>Leave</button>
            </div>
          )}
          <ul className="mrg-file-list">
            {/* fixed-list: the files of one conflict, two or three */}
            {sides.map((s, i) => {
              const action = actions.get(s.path);
              return (
                <li key={`${s.path}:${s.label}`} className={`mrg-file${action ? ` mrg-file--${action}` : ''}`}>
                  {editable(s) ? <Checkbox state={checked.has(s.path)} label={`Select ${s.path}`} onChange={() => { const n = new Set(checked); if (n.has(s.path)) n.delete(s.path); else n.add(s.path); setChecked(n); }} /> : <span className="mrg-file-lock" title="Shared from elsewhere: read-only here"><Icon name="lock" /></span>}
                  <span className="mrg-file-main">
                    <span className="mrg-file-title">
                      <strong>{s.label}</strong>
                      {s.inEffect && <Badge icon="check" label="In effect" tone="ok" />}
                      {i === leftIx && <Badge icon="arrow-left" label="Left" tone="info" />}
                      {i === rightIx && <Badge icon="arrow-right" label="Right" tone="info" />}
                      {s.truncated && <Badge icon="warning" label="Too long to merge" tone="warn" />}
                    </span>
                    <span className="shared-row-path">{s.path}{s.date ? ` · ${dateText(s.date)}` : ''}{s.commit ? ` · ${shortCommit(s.commit)}` : ''}</span>
                  </span>
                  {action ? (
                    <Segmented label={`What to do with ${s.path}`} value={action} options={['keep', 'trash', 'leave'] as const} render={(v) => ACTION_LABEL[v]} onChange={(v) => setAll(v, [s.path])} />
                  ) : <span className="hint">{s.route === 'local' ? 'Follows the kept ax file' : 'Read-only'}</span>}
                </li>
              );
            })}
          </ul>
        </section>

        <section className="mrg-compare" aria-label="Compare">
          <div className="mrg-toolbar">
            <label className="mrg-pick">Left
              <select value={leftIx} onChange={(e) => choosePair(Number(e.target.value), rightIx === Number(e.target.value) ? leftIx : rightIx)}>
                {sides.map((s, i) => <option key={i} value={i}>{sideName(s)}</option>)}
              </select>
            </label>
            <button type="button" className="btn btn-subtle btn-sm" title="Swap left and right" aria-label="Swap left and right" onClick={() => choosePair(rightIx, leftIx)}><Icon name="arrow-swap" /></button>
            <label className="mrg-pick">Right
              <select value={rightIx} onChange={(e) => choosePair(leftIx === Number(e.target.value) ? rightIx : leftIx, Number(e.target.value))}>
                {sides.map((s, i) => <option key={i} value={i}>{sideName(s)}</option>)}
              </select>
            </label>
            <span className="mrg-stats" aria-label="Changes">
              <span className="mrg-stat mrg-stat--del">−{stats.removed}</span>
              <span className="mrg-stat mrg-stat--add">+{stats.added}</span>
              <span className="hint">{stats.hunks} {stats.hunks === 1 ? 'hunk' : 'hunks'}</span>
            </span>
            <span className="mrg-toolbar-end">
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => { setPick(pickSide(blocks, 'left')); setEdited(null); }}>All left</button>
              <button type="button" className="btn btn-secondary btn-sm" onClick={() => { setPick(pickSide(blocks, 'right')); setEdited(null); }}>All right</button>
              <Segmented label="Diff view" value={view} options={['split', 'unified'] as const} render={(v) => VIEW_LABEL[v]} onChange={setView} />
              <label className="mrg-wrap"><input type="checkbox" checked={wrap} onChange={(e) => setWrap(e.target.checked)} /> Wrap lines</label>
            </span>
          </div>
          {ready || !lang ? (
            <MergeDiff key={`${leftIx}:${rightIx}`} blocks={blocks} pick={pick} setPick={(p) => { setPick(p); setEdited(null); }} view={view} wrap={wrap} lang={lang} leftName={left ? sideName(left) : ''} rightName={right ? sideName(right) : ''} />
          ) : <p className="hint">Loading colours…</p>}
        </section>

        <section className="mrg-result" aria-label="Merged result">
          <div className="mrg-section-head">
            <h3>Merged result</h3>
            <span className="hint">{edited !== null ? 'Edited by hand; changing a checkbox starts again from the diff.' : 'Built from the lines you take above.'}</span>
            <span className="mrg-toolbar-end">
              {edited === null
                ? <button type="button" className="btn btn-secondary btn-sm" onClick={() => setEdited(merged)}><Icon name="edit" /> Edit by hand</button>
                : <button type="button" className="btn btn-secondary btn-sm" onClick={() => setEdited(null)}><Icon name="discard" /> Back to the diff</button>}
            </span>
          </div>
          {edited !== null
            ? <textarea className="mrg-edit" value={edited} spellCheck={false} aria-label="Merged text" onChange={(e) => setEdited(e.target.value)} />
            : <div className="mrg-result-code"><Code text={merged || '(empty)'} language={lang} /></div>}
        </section>
      </div>
      {confirm === 'save' && (
        <ConfirmDialog
          title={`Move ${trashCount} ${trashCount === 1 ? 'file' : 'files'} to the trash?`}
          message={`${[...actions].filter(([, a]) => a === 'trash').map(([p]) => p).join(', ')} ${trashCount === 1 ? 'goes' : 'go'} to .ax/trash/policy. You can put ${trashCount === 1 ? 'it' : 'them'} back under Trash on this page.`}
          confirmLabel={keepCount > 0 ? 'Save and trash' : 'Trash'}
          busy={busy}
          onCancel={() => setConfirm(null)}
          onConfirm={() => void save()}
        />
      )}
      {confirm === 'ignore' && (
        <ConfirmDialog
          title={`Ignore the conflict ${conflict.id}?`}
          message="No file changes. The conflict is hidden until one of these texts changes; you can show it again under Ignored on this page."
          confirmLabel="Ignore"
          busy={busy}
          onCancel={() => setConfirm(null)}
          onConfirm={() => void ignore()}
        />
      )}
    </Blade>
  );
}

