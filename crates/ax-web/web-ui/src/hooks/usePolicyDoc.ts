import { useCallback, useEffect, useRef, useState } from 'react';
import { loadedPolicyDoc, policyDocDirty, policyDocSnapshot } from '../lib/policyDoc';

interface Options<Raw, Fm> {
  /** Rule id or skill name; a change of id reveals the new item with an animation. */
  itemId: string;
  origin?: string;
  projectId?: number;
  load: () => Promise<{ frontmatter: Raw; body: string }>;
  normalize: (fm: Raw) => Fm;
  /** The chip lists edited apart from the frontmatter, in a fixed order. */
  listsOf: (fm: Fm) => string[][];
  onSaved?: () => void;
  onDirtyChange?: (dirty: boolean) => void;
}

/**
 * Load, edit, dirty tracking and save for one rule or skill in its inline
 * workspace. `save` takes the request to run; a string it resolves to is shown
 * as the error and leaves the editor dirty.
 */
export function usePolicyDoc<Raw, Fm>({
  itemId,
  origin,
  projectId,
  load,
  normalize,
  listsOf,
  onSaved,
  onDirtyChange,
}: Options<Raw, Fm>) {
  const [fm, setFm] = useState<Fm | null>(null);
  const [body, setBody] = useState('');
  const [lists, setLists] = useState<string[][]>([]);
  /** Bumped after each save so the links, which come from the saved body, load again. */
  const [savedTick, setSavedTick] = useState(0);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  /** Reveal content when switching rows; first open uses the blade slide-in only. */
  const [reveal, setReveal] = useState(false);
  const prevItemRef = useRef<string | null>(null);
  /** Snapshot of the editor right after load or save; differs once there are unsaved edits. */
  const [savedSnapshot, setSavedSnapshot] = useState<string | null>(null);
  const currentSnapshot = fm ? policyDocSnapshot(fm, body, lists) : null;
  const dirty = policyDocDirty(savedSnapshot, currentSnapshot);

  // The latest callbacks, so the load effect runs only when the item changes.
  const latest = useRef({ load, normalize, listsOf, onSaved });
  latest.current = { load, normalize, listsOf, onSaved };

  useEffect(() => {
    onDirtyChange?.(dirty);
  }, [dirty, onDirtyChange]);

  const apply = useCallback((doc: { frontmatter: Raw; body: string }) => {
    const state = loadedPolicyDoc(doc, latest.current.normalize, latest.current.listsOf);
    setFm(state.fm);
    setBody(state.body);
    setLists(state.lists);
    setSavedSnapshot(state.snapshot);
  }, []);

  useEffect(() => {
    let cancelled = false;
    const switching = prevItemRef.current !== null && prevItemRef.current !== itemId;
    prevItemRef.current = itemId;
    setReveal(switching);
    setLoading(true);
    setError('');
    setFm(null);
    setBody('');
    setSavedSnapshot(null);
    latest.current
      .load()
      .then((doc) => {
        if (!cancelled) apply(doc);
      })
      .catch((e: Error) => {
        if (!cancelled) setError(e.message);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [itemId, origin, projectId, apply]);

  /** Loads the item again after a revision was restored on the server. */
  function reload() {
    setLoading(true);
    latest.current
      .load()
      .then((doc) => {
        apply(doc);
        setSavedTick((t) => t + 1);
        latest.current.onSaved?.();
      })
      .catch((e: Error) => setError(e.message))
      .finally(() => setLoading(false));
  }

  async function save(run: (fm: Fm) => Promise<string | void>) {
    if (!fm) return;
    const snapshotAtSave = currentSnapshot;
    setSaving(true);
    setError('');
    try {
      const refused = await run(fm);
      if (typeof refused === 'string') {
        setError(refused);
        return;
      }
      setSavedSnapshot(snapshotAtSave);
      setSavedTick((t) => t + 1);
      latest.current.onSaved?.();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Save failed');
    } finally {
      setSaving(false);
    }
  }

  function setList(index: number, values: string[]) {
    setLists((prev) => prev.map((list, i) => (i === index ? values : list)));
  }

  return { fm, setFm, body, setBody, lists, setList, savedTick, loading, saving, error, reveal, save, reload };
}
