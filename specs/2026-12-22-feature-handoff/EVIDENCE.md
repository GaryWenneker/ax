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
