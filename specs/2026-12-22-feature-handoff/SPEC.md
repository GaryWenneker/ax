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

Each phase was planned as its own pull request. The owner changed that on 2026-12-23 (see "The owner's change of 2026-12-23"): phases 2 to 7 are built in one go and tested locally, and nothing is merged until he says so.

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

## The owner's change of 2026-12-23

The owner, on 2026-12-23, after phase 1 was put up as pull request 783: "Nee je moet doorgaan met aanpassen en ik wil een percentages hebben in de overzicht hoe goed het gaat. ook wil ik niet steeds meer mergen naar main op github, maar ik wil dat je gewoon behoorlijk wat turns maakt om in ieder geval alles lokaal te testen. en ik wil dat je alle fases bouwt in één keer."

So:

1. Phases 2 to 7 are built in one go, on the branch of phase 1.
2. Everything is tested locally over many turns before anything goes to GitHub.
3. Nothing is merged into `main` until the owner says so.
4. A report says how well it goes in percentages.

## Draft: phases 2 to 7 as built

Status of this section: **DRAFT**, written by the agent on 2026-12-23. The plan above is approved; how each phase was built is not reviewed yet. The figures are in `EVIDENCE.md`.

### Phase 2: binding per turn

1. A kept turn names its spec, plan and step and how it was bound (`spec`, `plan`, `step`, `boundBy`). A spec is a folder under `specs/` or `docs/specs/`, or a file under `docs/plans/`.
2. A turn is bound by what it says itself: the agent names the spec (`named`), the request names exactly one spec by a path that exists (`request`), the turn changed files of exactly one spec (`files`), or the newest earlier turn on its branch was bound (`feature`). The default branch carries nothing.
3. The step is the one the request names when it names exactly one and the spec's text has it; else the step before stays.
4. Preflight says the binding of the turn before it starts (section `turn_spec`), from the prompt, the files and the branch.
5. The session's binding is still delivered. When it came from a scanned plan file or is another live session's, the `spec` section says so. Taking it away changes what a bound chat is given and is left to the owner.
6. A turn kept before is bound by the same rule when the features are counted, and the count says how many.

### Phase 3: a handoff per feature

1. One record per feature in `.ax/intel/features/`: turns, the person's requests, corrections, sessions, days, spec and step, the newest turn with an outcome, a newer request without one, the three turns before, the last six requests of the person, commits and files.
2. A turn is taken into the record when it is kept, on every route (`record_turn` is the one place a turn is written). A turn kept twice is counted once.
3. The records are built from the turns file when there are none, and again when the features are listed; a record built so equals the one kept turn by turn.
4. The default branch has no record.
5. Decisions are not in the record: the memories a feature's turns left are read from the vault when the feature is shown.

### Phase 4: preflight by feature

1. The feature a new chat starts on: the one its prompt names (the branch, the number of its merged pull request, or a spec one feature is bound to), else the branch of the chat's folder, else the branch the agent names (`branch`).
2. Its handoff leads the new-chat section, in at most 45% of the room. The session it ended with is not said twice. A chat is not handed its own turns.
3. Other features under way get one line each, at most four.
4. Sessions that are about what the prompt asks come before the newest.
5. The section per session is not replaced: the feature leads it. The decision "replaces the section per session once phase 4 is no worse" is therefore still open.

### Phase 5: every route

1. An offline turn keeps its commits (`payload.commits`) and the spec, plan and step its event refers to.
2. An agent without hooks and without a shell keeps a turn with `ax_session action=turn`; over the remote server nothing is read from the server's checkout and the call needs memory write access.
3. `ax turn finish --input-stdin` takes the same fields.
4. An imported chat turn that has its answer is a kept turn; a Claude Code turn names the branch its transcript has.
5. The chats no hook saw are read when a new chat starts, for at most 0.4 seconds.
6. Not built: turns imported before this are not taken into the turns file.
7. A session that came in as offline events is a session of the session register (`source: offline`), with its turns and the times of its events; the sessions an earlier build imported are registered once per project, before the next import, and their finished turns are kept (added 2026-12-24 on the owner's word that a cloud chat must be seen in his session list).

### Phase 6: count and estimate

1. `ax intel feature <name>` shows one feature in full.
2. `ax intel features` counts corrections, the spec per feature, the share of turns with a feature and with a spec, and the features counted over their whole course.
3. `ax intel estimate "<plan>"` lists the features most like a plan by their words and what they took. On request only.
4. A correction is a request of the person that opens with a rejection or says that something does not work or has to be done again. It is a lower bound.

### Phase 7: rebuild test

1. `ax intel rebuild-prepare <feature> <dir>` writes the task (the commit before the feature, what the person asked then, what it took then) and a checkout of that commit per arm.
2. `ax intel rebuild-score <dir>` counts each arm: kept turns, the person's requests, corrections, commits, files, and how many of the feature's files it changed.
3. ax starts no agent. No run was done yet: the first one is the baseline.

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
