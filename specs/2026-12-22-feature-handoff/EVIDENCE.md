# Evidence: phase 0, the baseline (2026-12-22 and 2026-12-23)

The figures are counts. What the owner's sessions say is not in this file.

Measured on a copy of the owner's project store and on replays of his kept turns, in a cloud sandbox (linux-x64). Nothing was written to his folders for it.

## What ax keeps about what a turn belongs to

| | Count |
|---|---|
| Kept turns (987 lines, a turn ended twice counted once) | 975 |
| Kept turns that name their branch | 3 (kept since 2026.13.14) |
| Sessions with a kept turn that are bound to a spec | 210, all to the same spec |
| Plan revisions that name the session that wrote them | 36, in 6 sessions; none of those has a kept turn |
| Pull requests and work items in the work tracker | 0 |
| Kept turns without an outcome | 209 of 987 lines; 2 of them have one in the vault |

## What a new chat is given

From `specs/2026-12-21-session-aware-preflight/EVIDENCE.md`, the build that is on `main` since pull request 781: twelve sessions replayed as if each stopped before each of the person's own prompts, 173 moments.

| Measure, through MCP | On `main` |
|---|---|
| The stopped session is in the section | 149 of 173 |
| It is the first session | 74 of 173 |
| The end of its last answer is given | 100 of the 109 moments that have one |
| What it was asked last is given | 121 of 173 |

And from twelve real session starts: 7 of the 9 new chats that went on to change files were shown a session that had changed one of them. Phase 4 is measured against these.

## What the rebuild test starts from

`ax replay-pilot-prepare`, `ax replay-run` and `ax replay-pilot-score` exist. No run is stored (`replay_runs` is empty) and the only adapter is a fixture. Phase 7 has no baseline yet: the first run is it.

# Evidence: phase 1, a feature per turn (2026-12-23)

Built and run locally before anything was pushed, by the rule `local-build-before-commit`: the headless feature set with `--profile release-slim`, linux-x64, in a cloud sandbox.

## On the owner's kept turns

`ax intel features` on a copy of his turns file, next to a checkout with the default branch's history:

| | Count |
|---|---|
| Kept turns | 975 |
| Turns that name their branch | 3 |
| Turns placed by a commit a pull request merged | 55 |
| Turns with a feature | 58 (5.9%) |
| Turns that made a commit no merge commit brought in | 28 |
| Features | 35, of which 34 with their pull request |
| Turns per feature | 1 in the middle, 6 at most |
| Turns in a feature that the person asked for | 28 |

The share is low and stays low for these turns: 917 of the 975 named no branch and either made no commit or made one that was squashed or not merged. Nothing in such a turn says what it worked on. A turn kept from 2026.13.14 on names its branch, so the share of new turns is the one to watch after the next release.

The default branch has 300 merge commits of a pull request in the last 120 days, among 818 commits on its first-parent line.

## Speed

| How the merged pull requests are read | `ax intel features`, the whole process |
|---|---|
| One call of git per merge commit, and a file that kept the answer (the first form) | 12.9 s the first time, 0.22 s after |
| Two calls of git and a walk in memory, nothing kept | 0.38 s every time |

Both forms gave the same 35 features with the same pull requests and turn counts. The first form was dropped.

## An agent without the ax tools

One `turn.completed` offline event with `payload.branch`, imported by the release build: the turn is kept with that branch and `ax intel features` lists the feature with 1 turn. Without `payload.branch` the turn names no branch; the branch checked out where ax runs is not taken for it.

## What a new chat gets is unchanged

The replay of 173 moments, this build against `main`: the same result on every measure and the same size at 346 of 346 calls (MCP and the prompt hook). Phase 1 changes no section of the preflight.

## Tests

| Command | Result |
|---|---|
| `cargo test -p ax-memory --lib` | 135 passed |
| `cargo test -p ax-memory --test offline_import` | 15 passed |
| `cargo test -p ax-memory --test resume_whole_outcome` | 1 passed |
| `cargo test -p ax-offline --lib` | 74 passed |
| `cargo test -p ax-mcp --test features_intel` | 1 passed |
| `cargo test -p ax-mcp --test resume_preflight`, `--test earlier_work_preflight` | 1 and 1 passed |
| `cargo test -p ax-mcp --lib tool_catalog` | 3 passed, after regenerating the catalogue |
| `cargo clippy -p ax-memory -p ax-mcp -p ax-offline --all-targets -- -D warnings` | clean |
| `cargo clippy -p ax-cli` (headless features) `-- -D warnings` | clean |
| `npm test` in `site/` | 163 passed, 0 failed, 2 skipped |

New tests: `a_merge_commit_names_the_pull_request_and_its_branch`, `a_turn_belongs_to_the_feature_it_names_or_the_one_that_merged_its_commit`, `a_branch_built_on_another_gets_only_its_own_commits`, `a_project_without_git_has_turns_and_no_derived_feature`, `an_offline_turn_keeps_the_branch_it_names`, `the_turns_of_a_feature_are_counted_through_the_tool`.

## Not checked

- No build on macOS or Windows, and nothing installed on the owner's Mac.
- The other test suites of `ax-mcp` and `ax-cli`.
- The work a feature took before its first commit: a turn kept before 2026.13.14 that only talked is not placed, so the counts of older features are the turns that committed.
- A squashed pull request is not found.

# Evidence: phases 2 to 7 (2026-12-23)

Built in one go on the branch of phase 1 and run locally before anything was pushed, as the owner asked on 2026-12-23. A cloud sandbox, linux-x64: the headless feature set with `--profile release-slim`. Every figure below is from that one build unless it says otherwise. `main` is the build of `main` with pull request 781.

The data is a copy of the owner's turns file (975 kept turns in 626 sessions) next to a checkout with the repository's history. During the replays the checkout is on no branch: the earlier replays ran on the branch the copy happened to have checked out, and with a record per feature that branch would have led every moment.

## How well it goes

| Phase | Measure | `main` | Now |
|---|---|---|---|
| 1 | Kept turns that belong to a feature, turns kept before | 58 of 975 (5.9%) | 58 of 975 (5.9%) |
| 1 | The same, turns the new build keeps itself | no such turns | 56 of 56 (100%) through the CLI, 57 of 57 through offline events, 7 of 7 through the session tool |
| 2 | Session bindings that hang on one spec | 276 of 322 (85.7%); 229 of them implicit | the same bindings; the 229 are now marked in preflight |
| 2 | Kept turns bound to a spec by what the turn itself says | 0 | 3 of 975 (0.3%) of the turns kept before; 7 of 7 (100%) of a session kept with the new build |
| 3 | Facts of a feature's turns that its record holds | no record | 100% on every fact (table below) |
| 3 | Records kept turn by turn that equal a rebuild | no record | 35 of 35 (100%) |
| 4 | New chat at a stopped session: that session in the section | 149 of 173 (86.1%) | 150 of 173 (86.7%) |
| 4 | That session first | 74 of 173 (42.8%) | 79 of 173 (45.7%) |
| 4 | The end of its last answer given | 100 of 109 (91.7%) | 101 of 109 (92.7%) |
| 4 | New chat on a feature's branch: the feature named first | 0 of 8 (0%) | 8 of 8 (100%) |
| 4 | The end of that feature's last answer given | 2 of 6 (33.3%) | 6 of 6 (100%) |
| 5 | Real turns written again through the offline route that are kept | not run | 967 of 975 (99.2%) |
| 6 | Features counted over their whole course | 1 of 35 (2.9%) | 35 of 35 (100%) when every turn names its branch |
| 7 | Rebuild runs done | 0 | 0 (the commands exist; a run is started by hand) |

## Phase 2: binding per turn

From a read-only copy of the owner's project database:

| | Count |
|---|---|
| Session bindings | 322 |
| On one spec | 276 (85.7%) |
| Implicit (a scanned plan file bound the session) | 229 (71.1%) |
| Spec revisions and plan revisions | 66 and 36 |
| Of those, written in a kept turn | 0 |

So the registry holds no evidence of which turn worked on which spec. With the rule of this phase, on the turns kept before: 3 of 975 are bound (by their request or their files), to 1 spec, in 1 of 626 sessions. That is low because those turns rarely name a spec's path or change its files, and named no branch to carry one.

A session kept with the new build (test T2 below): 7 of 7 turns are bound, to 2 specs; 2 by the files they changed, 5 carried by their branch; the session is counted on both specs.

## Phase 3: the record of a feature

Test T1: every kept turn written again through the build's own write path as an offline event (validate, import, keep, bind, take into the record). A turn names the branch it kept; a turn that kept none names the branch of the pull request that merged its commit, as a build that names branches would have.

| | Count |
|---|---|
| Events sent | 975 |
| Turns kept | 967 (99.2%) |
| Refused by the offline path's credential check | 8 (5 in the outcome, 3 in the request) |
| Kept turns that name a branch | 57 |
| Feature records | 35 |
| Records that equal a rebuild from the turns file, apart from the pull request number | 35 (100%) |
| Time for all events | 15 s |

The events arrive per session, not in order of time. The first form of the record depended on that order: 28 of 35 records equalled a rebuild, then 31, then 33. The record is now ordered by when a turn was kept, and all 35 are equal.

Facts of a feature's turns that its record holds, same data:

| Fact | In the record |
|---|---|
| The feature has a record | 35 of 35 (100%) |
| Its turn count | 35 of 35 (100%) |
| How its last turn ended, whole | 18 of 18 (100%) |
| The turns before that one, at most three | 4 of 4 (100%) |
| The request it stopped at, or that there is none | 35 of 35 (100%) |
| The person's last requests, at most six | 25 of 25 (100%) |
| Its commits | 297 of 297 (100%) |
| Its files | 1,340 of 1,340 (100%) |
| Its sessions | 43 of 43 (100%) |

## Phase 4: preflight by feature

Test T3: the twelve sessions of three or more turns, replayed as if each stopped before each of the person's own prompts: 173 moments. ax gets only the turns from before the moment, and a new chat asks what the session asked next. Set A are the 3 sessions read while phase 3 of the earlier spec was built (76 moments), set B the 9 others (97).

| Measure, through MCP | `main` | Now | Set A | Set B |
|---|---|---|---|---|
| The stopped session is in the section | 149 of 173 (86.1%) | 150 (86.7%) | 92.1% → 93.4% | 81.4% → 81.4% |
| It is the first session | 74 of 173 (42.8%) | 79 (45.7%) | 60.5% → 65.8% | 28.9% → 29.9% |
| The end of its last answer is given | 100 of 109 (91.7%) | 101 (92.7%) | 93.2% → 94.6% | 88.6% → 88.6% |
| Its last answer is given whole | 61 of 109 (56.0%) | 63 (57.8%) | 71.6% → 74.3% | 22.9% → 22.9% |
| Its last request is given | 121 of 173 (69.9%) | 122 (70.5%) | 59.2% → 60.5% | 78.4% → 78.4% |
| What the person asked last is given | 147 of 168 (87.5%) | 149 (88.7%) | 93.3% → 94.7% | 82.8% → 83.9% |
| Characters of the section, the middle | 4,343 | 4,343 | | |
| The largest section | 6,309 | 6,309 | | |

- No moment got worse on any of the six measures, through MCP or the prompt hook (346 calls).
- Through the prompt hook the figures move the same way: in the section 84.4% → 85.0%, first 41.0% → 43.9%.
- Where the first prompt of the chat is a reply ("ja", "ga door"; 22 moments) nothing changed: 17 of 22 first (77.3%).
- A first form put every session with half of the prompt's words before the newest. It made 5 moments worse (a host's "Permission granted for this exact command" message matched the same message in an old session). Now a host's own message names nothing, and a session goes before the newest only when the newest has at most half of its share; both then get the room of a first session.
- In 64 of the 173 moments the stopped session has no turn with an outcome in the last 14 days, so it cannot be first among the sessions; it is named in the line of sessions without an outcome.
- Time on one and the same project copy, both builds taking turns, 36 calls each: MCP 715 ms on `main`, 704 ms now; the prompt hook 119 ms on `main`, 126 ms now (7 ms more).

Test T4: a new chat starts on a feature other sessions worked on. The turns are the real ones, each naming the branch a build that names branches would have kept. At the first turn a session spends on a feature, ax gets the turns from before it and a new chat asks what that turn asked. The copy has 8 such moments in 5 features.

| Measure | `main` | Now, the prompt only | Now, the chat names its branch |
|---|---|---|---|
| The feature is named first | 0 of 8 (0%) | 2 of 8 (25.0%) | 8 of 8 (100%) |
| The session that last worked on it is shown | 4 of 6 (66.7%) | 4 of 6 (66.7%) | 6 of 6 (100%) |
| The end of the feature's last answer is given | 2 of 6 (33.3%) | 2 of 6 (33.3%) | 6 of 6 (100%) |
| That answer is given whole | 2 of 6 (33.3%) | 2 of 6 (33.3%) | 4 of 6 (66.7%) |

Eight moments is few. The prompt alone tells the feature only when it names the branch, a merged pull request's number or a spec.

## Phase 5: every route

| Route | Test | Kept, with what the turn says of itself |
|---|---|---|
| Offline events | T1: 975 real turns | 967 kept (99.2%); branch and commits as the event names them |
| `ax turn begin` and `ax turn finish` | T5: the 58 feature turns, each in a checkout of its feature's branch | 56 made, 56 kept naming the branch of the checkout (100%); 343 of their 343 commits; 34 of 34 features with the expected turn count. 2 turns skipped: the tip of a branch that was never merged is not in the copy |
| `ax_session action=turn` | T2: 7 turns of the cloud session that built this, with its own branch, files and commits | 7 kept, 7 name their branch, 7 bound to a spec |
| The prompt hook | T3 reads through it | turns are not written through the hook in these tests: that needs a host's own transcript |
| Imported chats | a unit test with a transcript line that names its branch | not run on a real transcript: the sandbox has none that names a branch |

In T2 three new chats were then started and checked for 14 facts known from the session itself (the feature leads, how its last turn ended, what the person asked last, its commit, the spec it is bound to, the turn's own binding, a correction marked, the session listed, the other branch named): 14 of 14 given. The outcomes in T2 are the start and the end of each reply as the session still had them; the middle is left out.

The owner's session registry holds 2,788 turns of the project, 2,027 of them imported from agents' chats; 369 (13.2%) are in the turns file. This phase keeps imported turns from now on. The ones imported before are not taken into the turns file.

Days with commits and no kept turn: not measured again. On the copy it is 1 day (2026-12-21), a day of cloud sessions whose offline events are in the owner's spool and not in the copy.

## Phase 6: count and estimate

| | Count |
|---|---|
| Features on the owner's turns | 35, of which 34 with a pull request |
| Counted over their whole course, turns kept before | 1 of 35 (2.9%) |
| The same when every turn names its branch (T1) | 35 of 35 (100%) |
| Requests of the person in those features | 28 |
| Of those, a correction by the rule | 1 |
| Features like the plan of this spec by their words (`ax intel estimate`) | 0 of 35 |

The estimate answers "none" for this plan: no earlier feature shares three of its words and a quarter of them by weight. With 35 features of mostly one turn each, that is what the data holds.

## Phase 7: rebuild test

`ax intel rebuild-prepare 726 <dir>` on the copy: the task of pull request 726 from the commit before it, 3 requests of the person, and what it took then (3 turns, 3 asked by the person, 0 corrections, 1 commit, 4 files; all three turns placed by their commits, so at least that). Both arms are a checkout of that commit. `ax intel rebuild-score <dir>`: both arms "not run".

No rebuild was run. A run needs an agent started by hand in each arm, one with the released ax and one with the new build.

## Tests

| Command | Result |
|---|---|
| `cargo test -p ax-memory --lib` | 148 passed |
| `cargo test -p ax-memory --test offline_import`, `--test resume_whole_outcome` | 15 and 1 passed |
| `cargo test -p ax-offline --lib` | 74 passed |
| `cargo test -p ax-usage --lib chat_sources`, `spec_registry`, `turn_lifecycle` | 34, 31 and 15 passed |
| `cargo test -p ax-mcp --test features_intel`, `--test resume_preflight`, `--test earlier_work_preflight` | 2, 1 and 1 passed |
| `cargo test -p ax-mcp --lib tool_catalog`, `remote::server`, `intel_tool` | 3, 15 and 5 passed |
| `cargo test -p ax-cli --test prompt_hook_history`, `--test cli_parity_turn` (headless features) | 1 and 1 passed |
| `cargo clippy -p ax-memory -p ax-mcp -p ax-offline -p ax-usage --all-targets -- -D warnings` | clean |
| `cargo clippy -p ax-cli` (headless features) `--all-targets -- -D warnings` | clean |
| `cargo fmt --all --check` | clean |
| `npm test` in `site/` | 163 passed, 0 failed, 2 skipped |

New tests: `a_text_names_specs_by_their_path_and_one_step`, `a_turn_is_bound_by_its_request_its_files_or_the_turns_before_it_on_its_branch`, `a_session_that_moves_between_specs_is_counted_on_both`, `the_record_of_a_feature_follows_its_turns`, `a_record_does_not_depend_on_the_order_its_turns_arrive_in`, `the_feature_of_a_new_chat_is_told_by_its_prompt_or_its_branch`, `a_chat_does_not_get_its_own_turns_handed_over`, `what_comparable_features_took_is_counted_not_forecast`, `a_correction_rejects_or_redoes_the_answer_before_it`, `a_merged_feature_is_prepared_from_the_commit_before_it_and_each_arm_is_counted`, `a_feature_of_several_sessions_leads_with_its_own_block`, `a_feature_whose_session_went_on_to_another_keeps_its_own_block`, `a_session_about_the_prompt_comes_before_the_newest_on_a_clear_match_only`, `a_turn_names_the_branch_its_request_was_sent_on`, `an_agent_keeps_its_turns_and_a_new_chat_gets_the_handoff_of_its_feature`.

## Not checked

- No build on macOS or Windows, and nothing installed on the owner's Mac.
- The other test suites of `ax-mcp`, `ax-cli` and `ax-usage`.
- The remote server's two new rules (memory write access for `ax_session action=turn`, the rebuild test refused) have no test of their own and were not run against a remote server.
- Reading other agents' chats when a new chat starts: what it costs on a machine with many chats. In the replays it was off.
- A Claude Code transcript that names a real branch.
- Whether an agent works better with any of this: that is the rebuild test, and no run was done.

# Evidence: an imported chat in the session register (2026-12-24)

Phase 5, the offline route. The owner asked why a cloud chat was not to be seen in his session list. It was in the list, as an unregistered session without turns, under the objective of its working notes (its `context.updated` event) and not under what he asked, and none of its turns was kept for a new chat.

In a cloud sandbox (linux-x64, the headless feature set, `--profile release-slim`), on a copy of the owner's project with the 52 offline events that cloud chat wrote: one session, five turns. "Released" is ax 2026.13.14. The figures of the new build are of one binary, built from this change on `main` at pull request 794: 72,289,944 bytes, sha256 `586a9db27d23b147391ecb78c02cce373dc69479b2afd8d25b5745f621e81db2`; `ax version` of it names the local commit `58316aa4b`. The commit that holds this text has the same files except this one, on `main` at pull request 795, which changes one end-to-end test of the admin's web UI and nothing the build or these tests read. Pull request 791 put the first commit of this change on `main`, the registering and the catch-up; what is left here is the session view, the picture and this text. Only the times are of an earlier build of it, on `main` with pull request 789 (sha256 `2386975c…`); they were not measured again, also not after pull request 792, which made the prompt hook faster.

| What imported the events | In `ax sessions list` | Turns | Named by its first request | Turns kept for a new chat |
|---|---|---|---|---|
| Released, all 52 | listed, `registered: false` | 0 of 5 | no | 0 of 5 |
| New build, all 52 | registered, `source: offline` | 5 of 5, in order | yes | 5 of 5 |
| Released the first 20, the new build the other 32 | registered, `source: offline` | 5 of 5, in order | yes | 5 of 5, two of them by the catch-up |
| Released all 52, then one sync of the new build | registered, `source: offline` | 5 of 5, in order | yes | 5 of 5, all by the catch-up |

- **Times.** Each turn begins and ends at the time of its event, and the session begins at the time of its first one. The list shows the import as the session's last activity: the working notes the events brought are dated then.
- **A new chat.** After the catch-up a new chat that says "ga verder" is told of the chat in one line of `where_you_left_off`, through the prompt hook. On the released build it is told nothing of it, over MCP and through the hook.
- **A repeated request and a period.** A new chat that asks what the chat first asked is told of it in `earlier_work` and in `where_you_left_off`, one line each. A question about a day of the chat gets the chat's two requests of that day, with the chat named.
- **The session view.** `ax sessions get` shows the chat with no warning, in text and in JSON, and its five turns each with what was asked.
- **Events.** Both builds accept 51 of the 52 events. Both refuse the same one: a `test.result` whose `status` is a sentence, written by the agent of that chat.
- **The doctor.** `ax sessions doctor` of the new build has no finding about the chat, and `ax sessions list --source offline` gives it alone.
- **The released build's own repair.** `ax sessions repair` registers the chat too, without turns, and with it every other session the doctor finds: 604 actions on the copy.
- **When it runs.** `ax_preflight`, `ax preflight` and `ax offline sync` import and catch up, also when no event is waiting. A local MCP server imports when it starts and every 30 seconds only while events are waiting, and catches up then (read in the code, not run). The prompt hook does not import, so a project whose chats only use the hook is caught up at the first of the others. Replayed on a copy where the released build had imported all 52: a prompt through the hook of the new build leaves the chat unregistered, and the first `ax_preflight` after it, or the first `ax preflight`, registers the chat with its five turns and keeps them.
- **The owner's own import history.** Replayed too: the released build imported events 0 to 39, the build of `main` at pull request 789 the other 12 and the 21 events of a sixth turn, and that build kept two of the six turns. After the first `ax_preflight` of the new build the chat is registered with 6 of 6 turns in order, the catch-up kept the other four, no turn is kept twice, and the session view has no warning.

Two forms were measured and changed:

- **Earlier imports after the new events.** The turns that came in now got the first numbers and the chat was named by a later request. The catch-up runs before the import.
- **The end of a turn without what was asked.** A turn whose start an earlier build imported got an empty request. The importer reads it from the turn.
- **Warnings of a repair.** The session view said "Recovered by ax sessions repair" of the chat and told the reader to run the doctor for each of its five turns, since an imported turn has no turn memory. It says neither of a session or a turn whose source is `offline`. The picture taken for the docs showed it; the JSON the lab read did not.

## Time

Median ms, six rounds of 8, 6 and 8 prompts on the same state, the two binaries taking turns; `main` is the build of `main` with pull request 789.

| | `main` | Now |
|---|---|---|
| Prompt hook, a prompt that names a subject | 312 | 315 |
| Prompt hook, a period question | 464 | 462 |
| Prompt hook, neither | 308 | 304 |
| `ax_preflight`, a prompt that names a subject | 804 | 818 |
| `ax_preflight`, a period question | 857 | 862 |
| `ax_preflight`, neither | 793 | 798 |

The prompt hook does not sync, so nothing of this runs in it; its figures say how much one run differs from the next: within 4 ms here, and 2 to 19 ms over `main` in two earlier runs. Those earlier runs were of a first form that asked the usage store at every sync whether the catch-up had run; its medians for `ax_preflight` were between 20 ms under and 21 ms over `main`, so whether it cost anything cannot be told from them. The catch-up now asks for a file in the spool folder, which needs no store. The figures of `ax_preflight` above are 5 to 14 ms over `main`, within that same difference between runs.

## Tests

The Rust tests of all five crates ran on this change merged with `main` at pull request 792 (local commit `3165592c5`); pull request 793 after it changes the admin's web UI and docs and no Rust source or Cargo file. Pull request 794 changes the benchmark module of ax-memory. On top of it the shipping binary was built again and these ran again, in UTC: all of ax-memory (425 pass; `folder_sync` s7 fails as root), `offline_continuity` (17), the unit tests of `offline_sessions` (3) and of ax-mcp (606), clippy for ax-memory, ax-usage and ax-mcp, the format check, the script tests, the home-dir check and the site tests. The other suites were not run again after pull request 794.

- `crates/ax-usage/tests/offline_continuity.rs`: 11 new tests (17 in the file), 3 unit tests in `offline_sessions.rs` and 1 in `ax-mcp` for the session view. With each of the four parts of the importer's change taken out in turn (the importer's registration, the request read from the turn, the catch-up before an import, the one after), one test fails.
- `cargo test --no-fail-fast` in UTC, the zone CI runs in, before pull request 794: ax-offline, ax-memory and ax-usage 1,448 pass, ax-mcp 878, ax-cli with the headless features 500. The first three were also run in Europe/Amsterdam, the sandbox's own zone: 1,448 pass.
- Three tests fail in the sandbox because it runs as root (`folder_sync` s7, the read-only spool and `uninit_confirm`), as before this change. Run as a user without root rights those three test binaries pass (10, 19 and 3 tests).
- In one of four runs of the ax-cli suite two unit tests this change does not touch failed (`ui::progress` and `version_check`). They pass alone, three times, and in two more runs of the whole unit suite.
- The script tests CI runs first (`python -m unittest discover -s scripts`: 254 run, 22 skipped) and `scripts/check-home-dir.sh` pass.
- `cargo fmt --all --check`, and `cargo clippy -D warnings` for ax-memory, ax-usage and ax-mcp with all targets: clean. The site tests: 163 pass, 2 skipped.
- The docs show an imported chat listed and opened (`cli-offline-session.png`), taken from the sample project with this build.

## Not checked

- No build on macOS or Windows, and nothing installed on the owner's Mac: his session list was not looked at with this build.
- AX Admin's own pages. They read `ax_sessions`; the pages were not opened.
- The native window (`ax desktop`). Its Agent page asks the embedded server for `/api/agent/sessions`, a route `ax-web` does not have, so it lists no chat of any kind; this change does not touch it.
- An upload to a running remote server. The test imports uploaded events in-process (`import_submitted`).
- A project with thousands of offline sessions: what the catch-up costs there.
- `cargo clippy` for the whole workspace and the test matrix of CI on Windows and macOS: CI runs on request, and no run was asked for.

