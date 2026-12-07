// Optional modules in the navigation: which ones the connected server has on.
// A page that belongs to a module is shown only while that module is on, so
// an off module has no pages, no routes and no calls.

export type ModuleId = 'orchestration';

/** Known module states. A module that is missing is treated as off. */
export type Modules = Readonly<Partial<Record<ModuleId, boolean>>>;

/** Sent on `window` after a save that changed a module setting. */
export const MODULES_CHANGED = 'ax-admin:modules-changed';

/**
 * Whether Agent orchestration is on, from the answer of the `module` action
 * of `ax_orchestration`. `null` when the answer is not one (an older server,
 * or an error): the pages stay hidden.
 */
export function orchestrationOn(raw: unknown): boolean | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const module = (raw as { module?: unknown }).module;
  if (typeof module !== 'object' || module === null) return null;
  const enabled = (module as { enabled?: unknown }).enabled;
  return typeof enabled === 'boolean' ? enabled : null;
}

/**
 * Whether the connected server was built without Agent orchestration
 * (SPEC-12 V8): it lists no `ax_orchestration` and its settings say the
 * module is not built in. A credential that only does not see the tool, or a
 * server that does not say, is not taken for one.
 */
export function orchestrationNotBuiltIn(toolNames: readonly string[], facts: { builtIn?: boolean } | null): boolean {
  return !toolNames.includes('ax_orchestration') && facts?.builtIn === false;
}

/** Tell the shell to read the module states again. */
export function announceModulesChanged(): void {
  if (typeof window !== 'undefined') window.dispatchEvent(new Event(MODULES_CHANGED));
}
