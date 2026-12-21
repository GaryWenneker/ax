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
