# 12-H: redaction call-site mutation

cargo-mutants mutates function bodies. It does not remove a call, so the redaction call sites were mutated with `redaction-sites.sh`, run in a separate worktree. For each site in `crates/ax-orchestrator/src`, the script:

1. Replaces that one call, `crate::redact(x)` or `ax_utils::redact::redact_json(v)`, with an identity.
2. Builds and runs `cargo test -p ax-orchestrator`.
3. Records CAUGHT (with the first failing tests) or SURVIVED.

## Before (`redaction-sites-before.txt`)

9 of 22 sites caught and 13 survived. A survivor means that removing the redaction there would let a secret into the store with no test failing. These were missing tests on a security path.

## Fix

`crates/ax-orchestrator/tests/redaction_sites.rs` adds 10 tests. Each one drives the public API so that a secret-shaped value passes through one site. It then reads the stored row and checks that the secret body is gone and `[redacted]` is present. Each test is named after the site's behaviour.

## After (`redaction-sites-after.txt`)

19 of 22 sites caught. No production code changed, and no site stored a secret before or after. The 3 survivors are equivalent mutants: no input can tell the mutation apart.

| Site | Why no test can see it |
|---|---|
| `workflow.rs:1965` (`record_output`, the output-check message) | The message never quotes the result's value. It names property paths only, and those pass `valid_name` and appear as one `$.name` token, which no redaction rule matches. |
| `workflow.rs:2130` (`step_attempt`) | The message is built from counts, the run id and state, and the run's last event message. `add_event` already redacted that event message (`runs.rs:749`, caught), and redaction is idempotent. |
| `workflow.rs:2431` (`block`, comparison `mine.message == redact(reason)`) | Checked with a temporary probe test, since removed. Blocking the same node again with a secret-bearing reason gave identical node, audit, event and run rows, and identical returned statuses, with and without the mutation. The mutation only adds a `blocked` to `blocked` UPDATE that writes the same values. |

## Note, not a defect

The actor of an operation is stored as is in `orch_audit.actor`. It is an identity (the OS user or the MCP client name), not content, so it is outside these sites. A client that names itself with a secret-shaped string would have that name stored.
