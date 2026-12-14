// What a context menu holds and where it opens, without React: the entries of
// a rule, a skill and an agent, and the place of the menu on screen.
// docs/specs/admin-context-menus/SPEC.md, part B.

export interface MenuEntry {
  id: string;
  label: string;
  /** A codicon name. */
  icon: string;
  danger?: boolean;
  /** Why the action cannot run on this row. The entry is shown, disabled, with this sentence. */
  blocked?: string;
  /** Entries of one group stand together; a line separates two groups. */
  group: number;
}

export interface Point { x: number; y: number }
export interface Size { width: number; height: number }

/**
 * The top left corner of a menu opened at `at`: the menu opens down and to the
 * right, flips to the other side of the pointer where it would leave the
 * window, and never comes closer to an edge than `margin`.
 */
export function placeMenu(at: Point, menu: Size, viewport: Size, margin = 8): { left: number; top: number } {
  const fit = (start: number, size: number, room: number): number => {
    const forward = start + size + margin <= room ? start : start - size;
    return Math.max(margin, Math.min(forward, room - size - margin));
  };
  return { left: fit(at.x, menu.width, viewport.width), top: fit(at.y, menu.height, viewport.height) };
}

/** The entry the arrow keys reach from `from`: it wraps, and a disabled entry can be reached to read why. */
export function stepIndex(count: number, from: number, key: 'ArrowDown' | 'ArrowUp' | 'Home' | 'End'): number {
  if (count <= 0) return -1;
  if (key === 'Home') return 0;
  if (key === 'End') return count - 1;
  if (from < 0) return key === 'ArrowDown' ? 0 : count - 1;
  return (from + (key === 'ArrowDown' ? 1 : -1) + count) % count;
}

/** The first entry whose label starts with the typed letter, looking after `from` first. */
export function typeAhead(entries: readonly MenuEntry[], from: number, letter: string): number {
  const want = letter.toLowerCase();
  for (let step = 1; step <= entries.length; step += 1) {
    const at = (from + step + entries.length) % entries.length;
    if (entries[at]?.label.toLowerCase().startsWith(want)) return at;
  }
  return -1;
}

const blockedBy = (...reasons: (string | null | undefined)[]): { blocked?: string } => {
  const reason = reasons.find((r) => typeof r === 'string' && r !== '');
  return reason ? { blocked: reason } : {};
};

export interface PolicyMenuContext {
  /** 'rule' or 'skill', for the labels. */
  one: string;
  enabled: boolean;
  /** The connection may switch rules and skills on and off. */
  canManage: boolean;
  /** Why editing, adding and deleting are not offered on this connection or in this mode, or null. */
  editBlocked: string | null;
  /** Why this item cannot be changed from here (its scope), or null. */
  readOnly: string | null;
  /** Why a link cannot be made right now, or null. */
  linkBlocked: string | null;
  /** The row is ticked for a bulk action. */
  picked: boolean;
  /** A bulk action is running. */
  busy: boolean;
}

/** The menu of one rule or skill. Every action is listed; one that cannot run says why. */
export function policyMenu(ctx: PolicyMenuContext): MenuEntry[] {
  const busy = ctx.busy ? 'Wait for the running action to finish.' : null;
  const manage = ctx.canManage ? null : ctx.editBlocked ?? 'This connection can read, not change.';
  const entries: MenuEntry[] = [
    { id: 'open', label: 'Open', icon: 'go-to-file', group: 0 },
    { id: 'edit', label: 'Edit', icon: 'edit', group: 1, ...blockedBy(ctx.editBlocked, ctx.readOnly) },
    { id: 'toggle', label: ctx.enabled ? 'Switch off' : 'Switch on', icon: ctx.enabled ? 'circle-slash' : 'pass', group: 1, ...blockedBy(manage, ctx.readOnly, busy) },
    { id: 'duplicate', label: 'Duplicate', icon: 'copy', group: 1, ...blockedBy(ctx.editBlocked) },
    { id: 'link', label: `Link to another rule or skill`, icon: 'link', group: 1, ...blockedBy(ctx.editBlocked, ctx.readOnly, ctx.linkBlocked) },
  ];
  if (ctx.canManage) {
    entries.push({ id: 'select', label: ctx.picked ? 'Deselect' : 'Select', icon: ctx.picked ? 'close' : 'check', group: 2, ...blockedBy(ctx.readOnly, busy) });
  }
  entries.push(
    { id: 'copy-name', label: 'Copy name', icon: 'symbol-key', group: 3 },
    { id: 'copy-link', label: 'Copy link', icon: 'link-external', group: 3 },
    { id: 'copy-text', label: `Copy ${ctx.one} text`, icon: 'clippy', group: 3 },
    { id: 'delete', label: 'Delete', icon: 'trash', danger: true, group: 4, ...blockedBy(ctx.editBlocked, ctx.readOnly, busy) },
  );
  return entries;
}

export interface AgentMenuContext {
  enabled: boolean;
  /** The connection may change agents. */
  canManage: boolean;
  /** Why changing agents is not offered on this connection, or null. */
  editBlocked: string | null;
  /** A copy is an orchestration action: offered while that module is on. */
  canDuplicate: boolean;
}

/** The menu of one agent of the project. */
export function agentMenu(ctx: AgentMenuContext): MenuEntry[] {
  const manage = ctx.canManage ? null : ctx.editBlocked ?? 'This connection can read, not change.';
  return [
    { id: 'open', label: 'Open', icon: 'go-to-file', group: 0 },
    { id: 'edit', label: 'Edit', icon: 'edit', group: 1, ...blockedBy(manage) },
    { id: 'toggle', label: ctx.enabled ? 'Switch off' : 'Switch on', icon: ctx.enabled ? 'circle-slash' : 'pass', group: 1, ...blockedBy(manage) },
    { id: 'duplicate', label: 'Duplicate', icon: 'copy', group: 1, ...blockedBy(manage, ctx.canDuplicate ? null : 'Copying an agent needs the orchestration module. Switch it on in Settings.') },
    { id: 'copy-name', label: 'Copy name', icon: 'symbol-key', group: 3 },
    { id: 'copy-link', label: 'Copy link', icon: 'link-external', group: 3 },
    { id: 'copy-text', label: 'Copy agent text', icon: 'clippy', group: 3 },
    { id: 'delete', label: 'Delete', icon: 'trash', danger: true, group: 4, ...blockedBy(manage) },
  ];
}

/** A name for the copy of `id` that no item in `taken` has: `id-copy`, then `id-copy-2`, and so on. */
export function copyName(id: string, taken: readonly string[]): string {
  const used = new Set(taken);
  const base = `${id}-copy`;
  if (!used.has(base)) return base;
  for (let n = 2; ; n += 1) {
    const name = `${base}-${n}`;
    if (!used.has(name)) return name;
  }
}

/** The address of an item, to paste elsewhere: the page's address with the item's own hash. */
export function linkOf(href: string, hash: string): string {
  const at = href.indexOf('#');
  return `${at < 0 ? href : href.slice(0, at)}${hash}`;
}
