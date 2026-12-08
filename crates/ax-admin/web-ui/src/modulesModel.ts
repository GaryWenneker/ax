// Optional modules in the navigation: which ones the connected server has on.
// A page that belongs to a module is shown only while that module is on, so
// an off module has no pages, no routes and no calls.
//
// - `orchestration`: Agent orchestration, from the `module` action of `ax_orchestration`.
// - `learnedMemory`: Learned memory, from `status.modules.learnedMemory` of `ax_settings`
//   (P13 decision 8). Its Overview page is no part of the module and stays.
// - `governance`: the governance view of a project that opted in, from the `governance`
//   action of `ax_admin` (P13 decision 9; read in `governanceModel.ts`).

export type ModuleId = 'orchestration' | 'learnedMemory' | 'governance';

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
 * Whether Learned memory is on, from the answer of `ax_settings` (`get`):
 * `status.modules.learnedMemory.enabled`, the gate the knowledge code itself
 * reads. `null` when the answer does not say (an older server, or an error).
 */
export function learnedMemoryOn(raw: unknown): boolean | null {
  if (typeof raw !== 'object' || raw === null) return null;
  const status = (raw as { status?: unknown }).status;
  if (typeof status !== 'object' || status === null) return null;
  const modules = (status as { modules?: unknown }).modules;
  if (typeof modules !== 'object' || modules === null) return null;
  const learned = (modules as { learnedMemory?: unknown }).learnedMemory;
  if (typeof learned !== 'object' || learned === null) return null;
  const enabled = (learned as { enabled?: unknown }).enabled;
  return typeof enabled === 'boolean' ? enabled : null;
}

/**
 * Whether the Learned memory module pages are shown. They need
 * `ax_learned_memory`. A credential with `ax_settings` (an admin, who always
 * sees the tool) follows `status.modules.learnedMemory`; unknown is off. A
 * credential without it is no admin, and the remote server lists
 * `ax_learned_memory` to a non-admin only while learned memory is on.
 */
export function learnedMemoryModule(toolNames: readonly string[], settings: unknown): boolean {
  if (!toolNames.includes('ax_learned_memory')) return false;
  if (!toolNames.includes('ax_settings')) return true;
  return learnedMemoryOn(settings) === true;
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
