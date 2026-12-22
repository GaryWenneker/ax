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
