# Evidence: phase 1, first part

What was checked for the first part of phase 1, and what was not.

## The fault, in the owner's data

Read-only, in `~/io/ax/.ax/intel/turns.jsonl` on 2026-12-21:

| | Lines | Distinct turn ids | Distinct session + turn id |
|---|---|---|---|
| The whole file | 978 | 129 | 967 |
| The last 256 KB (what a preflight read) | 173 | 60 | 170 |

619 sessions had a turn with id `1`. Read by id alone, they were one turn.

## Tests

Run in the cloud sandbox, not on the owner's Mac.

| Command | Result |
|---|---|
| `cargo test -p ax-memory --lib intel::` | 11 passed |
| `cargo test -p ax-usage --lib envelope::` | 8 passed |
| `cargo test -p ax-mcp --lib topic_promote::` | 5 passed |
| `cargo test -p ax-mcp --test earlier_work_preflight` | 1 passed |
| `cargo test -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication" turn_hook` | 50 unit tests and 1 integration test passed |
| `cargo clippy -p ax-memory -p ax-usage -p ax-mcp --all-targets -- -D warnings` | clean |
| `cargo fmt --all` | no change left |

New tests, each named for the behavior:

- `the_first_turn_of_every_chat_is_its_own_turn`
- `a_model_summary_belongs_to_the_turn_of_its_session`
- `a_long_request_keeps_its_second_half`
- `earlier_work_counts_a_repeated_question_once_and_skips_notifications`
- `a_short_request_asked_again_is_different_work_every_time`
- `a_turn_keeps_who_sent_its_request`
- `a_plain_message_is_human_and_a_notification_or_report_is_not`
- `a_directive_in_a_relayed_message_is_not_the_persons_convention`

## Cost of the larger window

Earlier work with 5,000 kept turns of 1.1 KB each (a 5.5 MB file); the 1 MB window held the newest 949 turns. Seven runs, best to worst:

| Build | Time |
|---|---|
| release | 6.2 to 8.2 ms |
| debug | 55.6 to 79.9 ms |

## Not checked

- No build of the headless ax or of ax-admin on the owner's Mac, and no run against the owner's real `turns.jsonl` with the new build.
- The replay of the owner's sessions described in the spec does not exist yet; phase 0 builds it.
- A relay that arrives as plain text ("Relay from …") carries no envelope and is still read as the person's own words.

# Evidence: phase 1 on the owner's turns, and phase 3, first part

## Phase 1 on a copy of the owner's turns

The owner's `turns.jsonl` of 2026-12-20 (978 lines), copied to the cloud sandbox, read by a headless ax built before and after #742:

| | Before | After |
|---|---|---|
| Turns read (`ax intel turns`) | 129 | 967 |
| The same test question in 21 chats, in Earlier work | counted 21 times | counted twice (two wordings) |

Earlier work for eight prompts: clearly better for two (the question on resilient memory got "ja, verwijder de branch" before and the turns about it after), different without being clearly better for three, the same for three. A prompt on token savings still gets turns that have nothing to do with it: turns are matched on shared words.

## Phase 3, first part

On the same copy, `ax intel resume` of the new build listed five sessions of real work with how each ended (one of them: AX Admin on port 7080 stays at "Connecting"), no test run among them, and the four project notes. The lines carry no branch: turns kept before this change have none.

Run in the cloud sandbox, not on the owner's Mac.

| Command | Result |
|---|---|
| `cargo test -p ax-mcp` | all passed: 605 unit tests and the integration tests, `resume_preflight` among them |
| `cargo test -p ax-memory --lib` | 114 passed |
| `cargo test -p ax-policy --lib` | 555 passed, 1 failed: `a_policy_file_that_cannot_be_removed_is_named` makes a folder read-only, which does not stop the root user the sandbox runs as |
| `cargo test -p ax-usage --lib envelope::` | 8 passed |
| `cargo test -p ax-cli` (headless features) `turn_hook` | 50 unit tests and 1 integration test passed |
| `npm test` in `site/` | 163 passed, 0 failed, 2 skipped |

New tests:

- `a_new_chat_gets_the_sessions_of_its_branch_first_then_the_newest`
- `a_session_that_changed_a_file_changed_now_comes_first_too`
- `test_runs_old_sessions_and_sessions_without_an_outcome_are_not_where_work_was_left`
- `a_new_chat_gets_the_index_of_the_project_notes_even_without_an_earlier_session`
- `a_turn_keeps_its_branch`
- `a_short_prompt_that_fits_two_topics_names_both_and_a_clear_one_names_none`
- `a_hedged_suggestion_is_not_a_directive`
- `a_new_chat_gets_where_work_was_left_once` (a preflight through the MCP server)

## Not checked

- Whether an agent that gets `where_you_left_off` builds better with it. No measured round has run with the section yet.
- Its cost in a preflight: two git calls and one read of the last 1 MB of `turns.jsonl`. Not timed on the owner's project.
- No build on the owner's Mac or on Windows.

## Replay of one session, 2026-12-22

One session of the owner's Mac, 23 prompts he typed himself, each run against the history from before it, on a copy. `main` is the code before this change; both were debug builds of the same feature set. "About the subject" is judged by a keyword per prompt, so it is an approximation.

| Measure | 2026.13.11 | main (2026.13.14) | this change |
|---|---|---|---|
| Earlier work: hits | 25 | 44 | 16 |
| of them about the subject | 18 | 20 | 16 |
| of them from test runs | 0 | 15 | 0 |
| prompts with a hit that is about the subject | 8 | 6 | 8 |
| prompts with a hit that is not | 4 | 8 | 0 |
| prompt hook: characters sent, all 23 prompts | 163,545 | 163,545 | 53,900 |
| prompt hook: largest reply | 24,462 | 24,462 | 5,107 |
| prompt hook: prompts that got history | 0 | 0 | 6 |
| search time, median (debug) | not measured | 642 ms | 610 ms |
| hook time, median (debug) | not measured | 88 ms | 159 ms |

A second set, 39 prompts of nine other sessions that were not used to tune the search: 68 hits with 2 from test runs (2026.13.11), 95 with 26 (2026.13.14), 20 with 0 (this change). Read by hand, 16 of the 20 are about the prompt; the other 4 came with one long pasted message.

What got worse: the hook takes longer, because it now reads the history. Fewer hits is intended, but three prompts that had a useful hit in 2026.13.11 have none now (two of them replies), and three others gained one.

# Evidence: phase 3, third part: enough to go on (2026-12-22)

The figures are counts. What the owner's sessions say is not in this file.

## What a new chat got from ax 2026.13.14, on the owner's data

The released headless ax 2026.13.14 (linux-arm64 asset, checksum verified) ran against a copy of the owner's project store (the 2.3 GB database included) and machine store, at the Mac's own paths in a sandbox without network, on the branch that was checked out on the Mac. The Mac itself ran 2026.13.14. Nothing was written to the owner's folders.

The first preflight of a new chat, with a prompt that only asks to go on:

| | Measured |
|---|---|
| The whole preflight | 4,741 characters |
| `where_you_left_off` | 887 characters, 3 sessions, one sentence each |
| Notes in the section | 0 of 4 (the 900-character budget was used up) |
| `ax_sessions action=get` on the first session, the text an agent reads | 1,525 characters: a header and ten warnings, no turn |
| The same call as JSON | 439 KB |

The kept turns (987 lines, 626 sessions, eleven days):

| | Count |
|---|---|
| Outcomes at the 1,200-character cut | 232 of 778 turns with an outcome |
| Turns without an outcome | 209 of 987 |
| Turns without files / without commits | 868 / 900 |
| Turns that name a branch | 3 (kept since 2026.13.14) |
| Sessions with a turn that started and never ended (`.ax/turns`) | 2 of 626 |
| Turns kept on the one day all work ran in cloud sessions | 0, while git has 29 commits of that day; no hook sees a cloud session |
| Requests that start with `Background command "` and carry no speaker | 141 of 987 |

## Before and after, on the same turns

The owner's `turns.jsonl`, the four notes and seven turn-start files, copied to the cloud sandbox next to a checkout of the same branch. `ax init` there by 2026.13.14, then one new-chat preflight by 2026.13.14 (linux-x64 asset) and one by this change, built with the release profile and the feature set of the shipped headless ax (`--profile release-slim`). The section of 2026.13.14 was the same 887 characters as on the copy of the Mac.

Sixteen facts were checked, each a literal string from the last turns of the three sessions the section shows: what is installed, what waits for the owner, what was not checked, the order a session stopped at and its date, the branch, what the owner asked last. The agent that made this change chose them after reading those turns, so this is a check and not an independent benchmark. A script confirmed that each string stands in the kept turn it was taken from.

| | 2026.13.14 | This change |
|---|---|---|
| Facts in the section | 3 of 16 | 16 of 16 |
| `where_you_left_off` | 887 characters | 3,680 characters |
| The whole preflight in the sandbox | 3,207 characters | 5,998 characters |
| Newest outcome delivered, first session (1,196 characters kept) | 66 | 1,196 |
| The same, second session (382 kept) | 126 | 382 |
| The same, third session (242 kept) | 102 | 242 |
| Notes in the section | 0 of 4 | 4 of 4 |
| The request a session stopped at | not given | given |
| `ax intel resume`, the whole process, median of 10 runs | 233 ms | 219 ms |

`ax intel resume --session-id` on the first session gave the last 6 of its 80 kept turns in 5,103 characters.

With a first-session room of 1,000 characters and the middle of a longer outcome left out, the section held 13 of the 16 facts: three stood in the part that was left out. The room is 1,200 characters for that reason, which is what an outcome kept before this change holds at most.

Twelve checks on the same build passed: one session in full through the CLI and through the MCP tool, an unknown session id (an error), a session does not get itself, the section within 4,000 characters and `ax intel resume` within 8,000, no section on the second turn of a chat, `--limit`, `--branch`, a turn ended through `ax turn finish` keeps an outcome of 3,459 characters whole, a new chat gets that session with the start and the end of its outcome, and the cloud session below.

## A cloud session as a new chat sees it

The turn of the chat that made this change, written as two offline events (`turn.started`, `turn.completed`) into the spool of a copy of the replay project, then one new-chat preflight:

| | 2026.13.14 | This change |
|---|---|---|
| Events accepted (receipts) | 2 | 2 |
| Lines added to `turns.jsonl` | 0 | 1 |
| The session in `where_you_left_off` | no | yes: request, outcome and both files |

## Tests

Run in the cloud sandbox (linux-x64), not on the owner's Mac.

| Command | Result |
|---|---|
| `cargo test -p ax-memory --lib` | 121 passed |
| `cargo test -p ax-memory --test offline_import` | 14 passed |
| `cargo test -p ax-mcp --test resume_preflight` | 1 passed |
| `cargo test -p ax-mcp --lib tool_catalog` | 3 passed, after regenerating the catalogue |
| `cargo clippy -p ax-memory -p ax-mcp --all-targets -- -D warnings` | clean |
| `cargo fmt --all` | no change left |

New tests:

- `a_new_chat_gets_the_request_a_session_stopped_at_and_what_it_did`
- `a_turn_that_started_and_never_ended_is_where_the_session_stopped`
- `long_sessions_do_not_push_the_notes_index_out_and_the_block_keeps_its_budget`
- `a_finished_background_task_is_not_what_the_person_asked`
- `an_outcome_keeps_its_end`
- `a_long_outcome_is_shown_with_its_start_and_its_end`
- `the_last_turns_of_one_session_come_in_full_oldest_first`
- `a_turn_that_ended_offline_is_where_work_was_left`

## Not checked

- No build on the owner's Mac or on Windows; the new build was not installed anywhere. The after-figures come from a linux-x64 build with the release profile.
- The new build did not run against the copy of the owner's database: that copy sits in a linux-arm64 sandbox and the build is linux-x64. The section reads `turns.jsonl`, the notes, `.ax/turns` and git, not the database.
- Whether an agent that gets the larger section goes on better. No measured round has run with it.
- The other test suites of `ax-mcp` and `ax-cli` were left to CI: building them all filled the sandbox's disk.
- A relay, a subagent hand-back or an agent report kept without a speaker is still read as the person's words; only `Background command "…` is told apart.
- Outcomes kept before this change stay cut at 1,200 characters: what a session said after that is not in ax.

