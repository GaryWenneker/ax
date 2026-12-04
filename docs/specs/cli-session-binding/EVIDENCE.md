# CLI session binding — evidence

**Problem.** When an agent uses the `ax` CLI instead of the MCP server, the calls were
not tied to a session: every `ax preflight` minted a throwaway chat (registered with
source `mcp`, no title, no agent), the call log and activity rows had no `session_id`,
no session events were indexed, verbose-log lines carried no `session=`, and
`ax turn begin` / `finish` refused to run without `--session` / `--turn`. Logging and
the Sessions page stayed empty for CLI-only work.

**Fix.** `ax_usage::cli_session` binds every agent-facing CLI command to a registered
session before it runs, in this order: `--session`, `AX_SESSION`, the turn a hook
opened, the project's current CLI session (`.ax/cli-session.json`, reused while used in
the last `AX_CLI_SESSION_IDLE_MINUTES`, default 240), else a new id. The session is
registered with source `cli` and the detected agent; the first preflight prompt becomes
its title. The CLI call log (`flush_cli_call`), activity (`record_cli_command`), session
events (`mcp_session_index`), the durable transcript and the verbose log all use the
binding, and the open `ax turn begin` turn is remembered so `--turn` is optional.
`ax index` / `sync` / `status` join an existing session but never start one;
`ax session start` makes its session current and `ax session end` forgets it.

## Reproduce

```sh
cargo build -p ax-cli --bin ax
docs/specs/cli-session-binding/proof.sh target-dev/debug/ax /tmp/ax-cli-proof
```

The script copies `test-smoke` into a scratch folder with its own `HOME` and
`usage.db`, runs the CLI-only loop **without any `--session` or `--turn`**
(`ax preflight`, `ax explore`, `ax query`, `ax preflight`, `ax turn begin`,
`ax explore`, `ax turn finish`) and prints what ax recorded (`evidence.py`).

## Before (base commit 99855bae)

```text
== ax init/index
index exit=0
== 1) ax preflight (no --session, like an agent following CLAUDE.md)
<ax_chat session=axs_314d80bc440e4e67
== 2) ax explore
exit=0
== 3) ax query
exit=0
== 4) second ax preflight (next turn)
<ax_chat session=axs_6384482fc2d54f65
== 5) ax turn begin / finish without ids
For more information, try '--help'.
For more information, try '--help'.

######## EVIDENCE ########
-- current CLI session file
(none)
-- Sessions registry (ax_session)
   session_id | status | source | agent | title
   axs_314d80bc440e4e67 | active | mcp |  | 
   axs_6384482fc2d54f65 | active | mcp |  | 
-- Turns registry (ax_session_turn)
   session_id | turn_id | seq | state | source
   (no rows)
-- Call log (mcp_call_log)
   id | tool | transport | ok | session_id
   1 | ax_index | cli | 1 | 
   2 | ax_preflight | cli | 1 | 
   3 | ax_explore | cli | 1 | 
   4 | ax_search | cli | 1 | 
   5 | ax_preflight | cli | 1 | 
   6 | ax_explore | cli | 1 | 
-- Session events (mcp_session_index)
   session_id | tool | n
   (no rows)
-- Activity (ax_activity_event)
   operation | source | agent | session_id | turn_id
   command.init | cli |  |  | 
   command.index | cli |  |  | 
   command.preflight | cli |  |  | 
   command.preflight | cli |  |  | 
   command.explore | cli |  |  | 
   command.query | cli |  |  | 
   command.preflight | cli |  |  | 
   command.preflight | cli |  |  | 
   command.explore | cli |  |  | 
-- Verbose log: 5 inbound tool lines, 0 carry session=
   2026-12-04T17:40:20.802Z [ax] 🪓 inbound tool=ax_preflight args={"context_reset":false,"files":[],"prompt":"How does the smoke app start?"}
   2026-12-04T17:40:21.461Z [ax] 🪓 inbound tool=ax_explore args={"query":"main entry"}
   2026-12-04T17:40:22.082Z [ax] 🪓 inbound tool=ax_search args={"limit":null,"query":"main"}
   2026-12-04T17:40:22.662Z [ax] 🪓 inbound tool=ax_preflight args={"context_reset":false,"files":[],"prompt":"Now add a flag"}
   2026-12-04T17:40:23.274Z [ax] 🪓 inbound tool=ax_explore args={"query":"start flag"}
```

## After

```text
== ax init/index
index exit=0
== 1) ax preflight (no --session, like an agent following CLAUDE.md)
<ax_chat session=axs_47bdf645a65f2b23
== 2) ax explore
exit=0
== 3) ax query
exit=0
== 4) second ax preflight (next turn)
<ax_chat session=axs_47bdf645a65f2b23
== 5) ax turn begin / finish without ids
turn=trn_cc1cb189fc94f346 session=axs_47bdf645a65f2b23 state=open
turn=trn_cc1cb189fc94f346 finished memory=Some("turn-63216c8dc21cbd6b") idempotent=false

######## EVIDENCE ########
-- current CLI session file
{
  "session_id": "axs_47bdf645a65f2b23",
  "agent": "claude",
  "updated_at_ms": 1796406028981
}
-- Sessions registry (ax_session)
   session_id | status | source | agent | title
   axs_47bdf645a65f2b23 | active | cli | claude | How does the smoke app start?
-- Turns registry (ax_session_turn)
   session_id | turn_id | seq | state | source
   axs_47bdf645a65f2b23 | trn_cc1cb189fc94f346 | 1 | finished | cli
-- Call log (mcp_call_log)
   id | tool | transport | ok | session_id
   1 | ax_index | cli | 1 | 
   2 | ax_preflight | cli | 1 | axs_47bdf645a65f2b23
   3 | ax_explore | cli | 1 | axs_47bdf645a65f2b23
   4 | ax_search | cli | 1 | axs_47bdf645a65f2b23
   5 | ax_preflight | cli | 1 | axs_47bdf645a65f2b23
   6 | ax_preflight | cli | 1 | axs_47bdf645a65f2b23
   7 | ax_explore | cli | 1 | axs_47bdf645a65f2b23
-- Session events (mcp_session_index)
   session_id | tool | n
   axs_47bdf645a65f2b23 | ax_preflight | 3
   axs_47bdf645a65f2b23 | ax_explore | 2
   axs_47bdf645a65f2b23 | ax_search | 1
-- Activity (ax_activity_event)
   operation | source | agent | session_id | turn_id
   command.init | cli | claude |  | 
   command.index | cli | claude |  | 
   command.preflight | cli | claude | axs_47bdf645a65f2b23 | 
   command.explore | cli | claude | axs_47bdf645a65f2b23 | 
   command.query | cli | claude | axs_47bdf645a65f2b23 | 
   command.preflight | cli | claude | axs_47bdf645a65f2b23 | 
   turn.started | cli | claude | axs_47bdf645a65f2b23 | trn_cc1cb189fc94f346
   context.loaded | cli |  | axs_47bdf645a65f2b23 | trn_cc1cb189fc94f346
   command.turn | cli | claude | axs_47bdf645a65f2b23 | trn_cc1cb189fc94f346
   command.explore | cli | claude | axs_47bdf645a65f2b23 | trn_cc1cb189fc94f346
   turn.completed | cli |  | axs_47bdf645a65f2b23 | trn_cc1cb189fc94f346
   command.turn | cli | claude | axs_47bdf645a65f2b23 | 
-- Verbose log: 6 inbound tool lines, 6 carry session=
   2026-12-04T17:40:25.458Z [ax] 🪓 inbound tool=ax_preflight args={"context_reset":false,"files":[],"prompt":"How does the smoke app start?","session":"axs_47bdf645a65f2b23"} session=axs_47bdf645a65f2b23
   2026-12-04T17:40:26.097Z [ax] 🪓 inbound tool=ax_explore args={"query":"main entry"} session=axs_47bdf645a65f2b23
   2026-12-04T17:40:26.643Z [ax] 🪓 inbound tool=ax_search args={"limit":null,"query":"main"} session=axs_47bdf645a65f2b23
   2026-12-04T17:40:27.181Z [ax] 🪓 inbound tool=ax_preflight args={"context_reset":false,"files":[],"prompt":"Now add a flag","session":"axs_47bdf645a65f2b23"} session=axs_47bdf645a65f2b23
   2026-12-04T17:40:27.795Z [ax] 🪓 inbound tool=ax_preflight args={"prompt":"Fix the start flag","session":"axs_47bdf645a65f2b23"} session=axs_47bdf645a65f2b23 turn=trn_cc1cb189fc94f346
   2026-12-04T17:40:28.355Z [ax] 🪓 inbound tool=ax_explore args={"query":"start flag"} session=axs_47bdf645a65f2b23 turn=trn_cc1cb189fc94f346
```

`ax sessions list` on the same project after the run:

```text
Sessions 1-1 of 1, most recently active first. Open one with action get.
- axs_47bdf645a65f2b23 [active] How does the smoke app start? (1 turns, 0 decisions, 0 open questions, 1 memories)

```

## Tests

- `cargo test -p ax-usage --lib cli_session` — 6 new tests: new session is
  registered and reused by the next process; `--session` wins and becomes current;
  maintenance commands never start a session; an idle session is not reused; the open
  turn is kept until finish and `end` forgets the session; a CLI call lands in the
  call log with its session and as a session event.
- `cargo test -p ax-usage --lib` — 615 passed.
- `cargo test -p ax-cli` — all pass except `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory`,
  and `cargo test -p ax-policy` except `agents::tests::a_policy_file_that_cannot_be_removed_is_named`:
  both rely on read-only file permissions, which do not apply when tests run as root
  (this container); neither touches the changed code.
- `cargo clippy -p ax-usage -p ax-cli --all-targets -- -D warnings` — clean.
