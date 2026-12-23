# A turn knows its feature; the handoff belongs to the feature

Status: **APPROVED** by the owner on 2026-12-22 ("Akkoord, ga bouwen"), as a plan in eight phases. The five decisions at the end were put to him with a proposal each and not answered one by one; each proposal holds until he decides otherwise.

Spec approval: obtained (owner: "Akkoord, ga bouwen").

Goal: every kept turn knows which feature, plan and step it belongs to. The handoff a new chat gets is kept per feature, not per session. A new chat gets the handoff of the feature it starts on in its first preflight, and the turns a plan or a feature took can be counted.

This spec follows `specs/2026-12-21-session-aware-preflight` (phase 3: how a new chat starts). It replaces the per-session new-chat section once phase 4 is no worse on any measure of the replay.

## Current state

Read on `main` at `377fc1592` and, read-only, in a copy of the owner's project store on 2026-12-22.

- A spec is bound to a whole session, and the last binding wins (`spec_bindings`, one row per session; `bind_session`, `bind_session_implicit` in `crates/ax-usage/src/spec_registry.rs`). One session often does ten features in a row. All 210 bound sessions with a kept turn hang on one spec.
- 36 plan revisions name the session that wrote them. None of those six sessions has a kept turn.
- A kept turn names its branch since 2026.13.14: 3 of 987 kept turns. It names no pull request, plan or step.
- The vault holds 2,057 turn memories since 2026-09-24; 293 name commits. Through commit and merge commit, 70 of the 147 pull requests merged since 2026-12-01 can be traced to turns. Only the turns that committed can be counted: where the work on a feature began and ended in a session cannot be told.
- The new-chat section shows the latest three sessions, whatever they worked on.
- `ax replay-pilot-prepare`, `ax replay-run` and `ax replay-pilot-score` exist; no run was ever stored, and the only adapter is a fixture.

## Principles

1. A label is written when the turn happens. Nothing is reconstructed afterwards, except for turns kept before this spec, and those say that their label is derived.
2. A feature is a branch, with its pull request once that exists.
3. The handoff is deterministic: what was asked, how it ended, what is open, what was decided, what changed. A model may shorten it later; it never invents it.
4. Every change to what a new chat gets is measured on a replay of real session starts, by the rule `measure-on-real-sessions`.

## Phases

Each phase is its own pull request.

| Phase | Delivers | Measured by |
|---|---|---|
| 0. Baseline | The measures below, fixed on the real session starts and per pull request | The figures, in EVIDENCE.md |
| 1. A label per turn | Every kept turn names its feature (its branch) on every route. Turns kept before get a derived feature from their commits. The turns of a feature can be counted | Share of kept turns with a feature |
| 2. Binding per turn | Preflight binds the turn, not the session, to a plan and its step; a session moves between plans | Specs that sessions hang on (now 1) |
| 3. A handoff per feature | One record per feature, updated at the end of every turn: where it stands, the request it stopped at, what is open, decisions, commits, files, the state of the pull request, the sessions that worked on it | Facts of the last turns that are in the record |
| 4. Preflight by feature | A new chat gets the handoff of its feature, told by branch, worktree or prompt; other open features get one line | New chats shown the feature they go on to work on |
| 5. Every route | Cloud sessions through the remote MCP server, offline events with labels, agents' chats imported at the first preflight | Days with commits and no kept turn |
| 6. Count and estimate | `ax intel feature <name>`: turns, the person's prompts, corrections, sessions, days; for a new plan what comparable work took, on request | Pull requests whose whole course can be counted |
| 7. Rebuild test | A feature that was built before is built again from the commit before it, once with the released ax and once with the new one; turns and corrections are counted | Turns and corrections, old against new, per release |

Phase 1 carries 2, 3, 4 and 6. Part of phase 5 is done: a turn that ended in an offline event is a kept turn (pull request 781).

### Phase 1: a label per turn

1. The feature of a turn is the branch it names (`branch`, kept by the IDE hook and `ax turn finish` since 2026.13.14). An offline turn names its own branch (`payload.branch`); the branch checked out where ax runs is never taken for it.
2. The pull request of a feature is read from the merge commit that merged its branch, when the list is made. Not from the work tracker: on the owner's Mac that holds nothing (0 entities on 2026-12-22). A squashed pull request leaves no merge commit and is not found.
3. A turn kept before turns named their branch gets a derived feature: the branch of the pull request that merged one of its commits. A turn that named no branch and made no commit is not placed.
4. `ax intel features` and `ax_intel action=features` list every feature with its turns, the turns the person asked for, sessions, commits, files and days, and say how many turns were placed by their commits.
5. Not in this phase: the spec or plan of a turn. The binding is per session today and all sessions hang on one spec; a label taken from it would be wrong on nearly every turn. That is phase 2.
6. No `follows` field: the turns of one feature are its thread.

## Tests

Every phase is replayed on the owner's real session starts: ax gets only the turns from before a session's first turn, and a new chat asks what that session really asked first, through the prompt hook, MCP and the CLI, on the released build and the new one. A second set of sessions that was not read while building is reported apart. No measure may get worse; one that does is fixed or named before the merge.

The rebuild test of phase 7 is the only one that shows whether an agent works better. Until it runs, the replay shows what was delivered, not what an agent did with it.

## Decisions put to the owner

| Decision | Holds until he decides |
|---|---|
| What a feature is | The branch, with its pull request once that exists |
| May turns kept before get a derived label | Yes, marked as derived |
| Does the handoff per feature replace the section per session | Yes, once phase 4 is no worse on any measure of the replay |
| The estimate for a new plan: in preflight or on request | On request only |
| May the rebuild test start an agent on the owner's Mac by itself | No; a run is started by hand |
