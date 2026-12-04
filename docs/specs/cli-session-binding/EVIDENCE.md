# CLI session binding — evidence

**Problem.** When an agent used the `ax` CLI instead of the MCP server, its work did
not reach Logging, Sessions or Memory: every `ax preflight` minted a throwaway chat
(registered as `mcp`, untitled), the call log, activity and verbose log carried no
session, no session events were indexed, `ax turn begin/finish` refused to run without
`--session`/`--turn`, and no turn memory was written unless the agent ran the full
`ax turn begin … ax turn finish` loop with ids.

**Why not seeding.** Seeding (`ax init --profile`, `ax configure`, `ax_policy::seeding`)
chooses which optional skills and rules a project gets. It can *ask* an agent to run
more commands, but it cannot make a CLI call record anything, and agents skip steps.
The IDE hooks that write turn memory over MCP (`UserPromptSubmit` → `ax turn-hook
start`, `Stop` → `ax stop-hook`) are deliberately not installed in CLI-only mode. So
the recording now lives in the CLI itself and works with whatever the agent already
does: one `ax preflight` per turn, as every instruction file asks.

**Fix.**

- `ax_usage::cli_session` binds every agent-facing CLI command to a registered session
  before it runs: `--session`, `AX_SESSION`, the turn a hook opened, the project's
  current CLI session (`.ax/cli-session.json`, reused while used in the last
  `AX_CLI_SESSION_IDLE_MINUTES`, default 240), else a new id. It is registered with
  source `cli` and the detected agent; the first preflight prompt becomes its title.
  The call log, activity, session events, durable transcript and verbose log use it.
- **`ax preflight` is the turn boundary** in CLI mode: it finishes the turn still open
  (writing its turn memory, also for research-only turns) and opens a turn for its
  prompt. `ax turn begin` does the same; `ax session end` and a session that idled out
  finish their open turn. `--turn` is optional everywhere. A turn an IDE hook opened is
  left to the hook; `AX_CLI_AUTO_TURN=0` switches the automatic turns off.
- `ax index` / `sync` / `status` join a session but never start one.
- **Spinner:** long actions show a spinner on a terminal with a verb from
  [this list](https://deepakness.com/raw/claude-spinner-verbs) (186 of its 187 words;
  the one product name is left out), what ax is doing and the elapsed time. The verb
  changes every 4 s. It is drawn on stderr only when stderr is a terminal, so agents
  and pipes never see it; `AX_NO_SPINNER=1` hides it.

## Reproduce

```sh
cargo build -p ax-cli --bin ax
docs/specs/cli-session-binding/proof.sh target-dev/debug/ax /tmp/ax-cli-proof
```

The script copies `test-smoke` into a scratch folder with its own `HOME` and
`usage.db`, then plays three agent turns **without any `--session` or `--turn`**:
turn 1 and 2 only run `ax preflight` plus a graph command (turn 1 also edits a file),
turn 3 uses `ax turn begin` / `ax turn finish`. `evidence.py` prints what ax recorded.

## Before (base commit 99855bae)

```text
== ax init/index
index exit=0
== Turn 1: ax preflight (no --session, no turn begin), explore, edit a file
<ax_chat session=axs_d66d0e73d5f342c8
explore exit=0
== Turn 2: ax preflight again (closes turn 1 and writes its memory), query
<ax_chat session=axs_dc03cc270863434b
query exit=0
== Turn 3: explicit ax turn begin / finish without --session or --turn (closes turn 2)
For more information, try '--help'.
For more information, try '--help'.

######## EVIDENCE ########
-- current CLI session file
(none)
-- Sessions registry (ax_session)
   session_id | status | source | agent | title
   axs_d66d0e73d5f342c8 | active | mcp |  | 
   axs_dc03cc270863434b | active | mcp |  | 
-- Turns registry (ax_session_turn)
   session_id | turn_id | seq | state | source
   (no rows)
-- Call log (mcp_call_log)
   id | tool | transport | ok | session_id
   1 | ax_index | cli | 1 | 
   2 | ax_preflight | cli | 1 | 
   3 | ax_explore | cli | 1 | 
   4 | ax_preflight | cli | 1 | 
   5 | ax_search | cli | 1 | 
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
   command.preflight | cli |  |  | 
   command.preflight | cli |  |  | 
   command.query | cli |  |  | 
   command.explore | cli |  |  | 
-- Verbose log: 5 inbound tool lines, 0 carry session=
   2026-12-04T17:46:46.240Z [ax] 🪓 inbound tool=ax_preflight args={"context_reset":false,"files":[],"prompt":"How does the smoke app start?"}
   2026-12-04T17:46:46.865Z [ax] 🪓 inbound tool=ax_explore args={"query":"main entry"}
   2026-12-04T17:46:47.375Z [ax] 🪓 inbound tool=ax_preflight args={"context_reset":false,"files":[],"prompt":"Now add a --verbose flag"}
   2026-12-04T17:46:48.058Z [ax] 🪓 inbound tool=ax_search args={"limit":null,"query":"main"}
   2026-12-04T17:46:48.679Z [ax] 🪓 inbound tool=ax_explore args={"query":"start flag"}
-- Memory (project ax.db: memories written by CLI turns)
   kind | source | title | body
   file_change | turn | changed App.tsx | changed App.tsx
```

## After

```text
== ax init/index
index exit=0
== Turn 1: ax preflight (no --session, no turn begin), explore, edit a file
<ax_chat session=axs_bddc39bdf02df40f
explore exit=0
== Turn 2: ax preflight again (closes turn 1 and writes its memory), query
<ax_chat session=axs_bddc39bdf02df40f
query exit=0
== Turn 3: explicit ax turn begin / finish without --session or --turn (closes turn 2)
turn=trn_f0a3c9c0e2fd819f session=axs_bddc39bdf02df40f state=open
turn=trn_f0a3c9c0e2fd819f finished memory=Some("turn-dd4b9f50bf9bafda") idempotent=false

######## EVIDENCE ########
-- current CLI session file
{
  "session_id": "axs_bddc39bdf02df40f",
  "agent": "claude",
  "updated_at_ms": 1796406701076
}
-- Sessions registry (ax_session)
   session_id | status | source | agent | title
   axs_bddc39bdf02df40f | active | cli | claude | How does the smoke app start?
-- Turns registry (ax_session_turn)
   session_id | turn_id | seq | state | source
   axs_bddc39bdf02df40f | trn_8bd04cf5fec2d1f1 | 1 | finished | cli
   axs_bddc39bdf02df40f | trn_a0ddab16344265fe | 2 | finished | cli
   axs_bddc39bdf02df40f | trn_f0a3c9c0e2fd819f | 3 | finished | cli
-- Call log (mcp_call_log)
   id | tool | transport | ok | session_id
   1 | ax_index | cli | 1 | 
   2 | ax_preflight | cli | 1 | axs_bddc39bdf02df40f
   3 | ax_explore | cli | 1 | axs_bddc39bdf02df40f
   4 | ax_preflight | cli | 1 | axs_bddc39bdf02df40f
   5 | ax_search | cli | 1 | axs_bddc39bdf02df40f
   6 | ax_preflight | cli | 1 | axs_bddc39bdf02df40f
   7 | ax_explore | cli | 1 | axs_bddc39bdf02df40f
-- Session events (mcp_session_index)
   session_id | tool | n
   axs_bddc39bdf02df40f | ax_preflight | 3
   axs_bddc39bdf02df40f | ax_explore | 2
   axs_bddc39bdf02df40f | ax_search | 1
-- Activity (ax_activity_event)
   operation | source | agent | session_id | turn_id
   command.init | cli | claude |  | 
   command.index | cli | claude |  | 
   turn.started | cli | claude | axs_bddc39bdf02df40f | trn_8bd04cf5fec2d1f1
   command.preflight | cli | claude | axs_bddc39bdf02df40f | trn_8bd04cf5fec2d1f1
   command.explore | cli | claude | axs_bddc39bdf02df40f | trn_8bd04cf5fec2d1f1
   turn.completed | cli |  | axs_bddc39bdf02df40f | trn_8bd04cf5fec2d1f1
   turn.started | cli | claude | axs_bddc39bdf02df40f | trn_a0ddab16344265fe
   command.preflight | cli | claude | axs_bddc39bdf02df40f | trn_a0ddab16344265fe
   command.query | cli | claude | axs_bddc39bdf02df40f | trn_a0ddab16344265fe
   turn.completed | cli |  | axs_bddc39bdf02df40f | trn_a0ddab16344265fe
   turn.started | cli | claude | axs_bddc39bdf02df40f | trn_f0a3c9c0e2fd819f
   context.loaded | cli |  | axs_bddc39bdf02df40f | trn_f0a3c9c0e2fd819f
   command.turn | cli | claude | axs_bddc39bdf02df40f | trn_f0a3c9c0e2fd819f
   command.explore | cli | claude | axs_bddc39bdf02df40f | trn_f0a3c9c0e2fd819f
   turn.completed | cli |  | axs_bddc39bdf02df40f | trn_f0a3c9c0e2fd819f
   command.turn | cli | claude | axs_bddc39bdf02df40f | 
-- Verbose log: 6 inbound tool lines, 6 carry session=
   2026-12-04T17:51:37.415Z [ax] 🪓 inbound tool=ax_preflight args={"context_reset":false,"files":[],"prompt":"How does the smoke app start?","session":"axs_bddc39bdf02df40f"} session=axs_bddc39bdf02df40f turn=trn_8bd04cf5fe
   2026-12-04T17:51:38.136Z [ax] 🪓 inbound tool=ax_explore args={"query":"main entry"} session=axs_bddc39bdf02df40f turn=trn_8bd04cf5fec2d1f1
   2026-12-04T17:51:38.748Z [ax] 🪓 inbound tool=ax_preflight args={"context_reset":false,"files":[],"prompt":"Now add a --verbose flag","session":"axs_bddc39bdf02df40f"} session=axs_bddc39bdf02df40f turn=trn_a0ddab16344265f
   2026-12-04T17:51:39.346Z [ax] 🪓 inbound tool=ax_search args={"limit":null,"query":"main"} session=axs_bddc39bdf02df40f turn=trn_a0ddab16344265fe
   2026-12-04T17:51:39.919Z [ax] 🪓 inbound tool=ax_preflight args={"prompt":"Fix the start flag","session":"axs_bddc39bdf02df40f"} session=axs_bddc39bdf02df40f turn=trn_f0a3c9c0e2fd819f
   2026-12-04T17:51:40.510Z [ax] 🪓 inbound tool=ax_explore args={"query":"start flag"} session=axs_bddc39bdf02df40f turn=trn_f0a3c9c0e2fd819f
-- Memory (project ax.db: memories written by CLI turns)
   kind | source | title | body
   turn | cli-turn | How does the smoke app start? | How does the smoke app start?  Files: App.tsx  Conversation: 779f2c02b7da  Outcome: Closed
   file_change | turn | changed App.tsx | changed App.tsx
   turn | cli-turn | Now add a --verbose flag | Now add a --verbose flag  Conversation: 779f2c02b7da  Outcome: Closed by ax: the next turn
   turn | cli-turn | Fix the start flag | Fix the start flag  Conversation: 779f2c02b7da  Outcome: Start flag fixed
```

`ax sessions list` on the same project:

```text
Sessions 1-1 of 1, most recently active first. Open one with action get.
- axs_bddc39bdf02df40f [active] How does the smoke app start? (3 turns, 0 decisions, 0 open questions, 3 memories)
```

## Spinner (recorded through a pseudo-terminal with `script`)

```text
$ ax index --force
  . Bunning… [########################################] 100% 0/0 00:00:00
  * Bunning… [########################################] 100% 0/0 00:00:00
$ ax preflight --prompt spinner-check
  * Gusting… loading rules, skills and context 0s
  + Gusting… loading rules, skills and context 0s
$ ax explore main entry
  * Flowing… exploring "main entry" 0s
$ ax recall flag
  * Unfurling… recalling memories 0s
$ ax explore main entry 2>err.txt   # stderr is a file, as for an agent
  stderr bytes: 0
```

## Tests

- `cargo test -p ax-usage --lib cli_session` — 8 tests: a new session is registered
  and reused by the next process; `--session` wins and becomes current; maintenance
  commands never start a session; an idle session is not reused and reports the turn
  it left open; the open turn is kept until finish and `end` forgets the session; a CLI
  call lands in the call log with its session and as a session event.
- `cargo test -p ax-cli --bin ax spinner` — every seed names a listed verb, seeds
  spread over the list, the detail reads after the verb.
- `cargo test -p ax-usage --lib` and `cargo test -p ax-cli` pass, except
  `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory` (and in
  `ax-policy`, `agents::tests::a_policy_file_that_cannot_be_removed_is_named`): both
  rely on read-only file permissions, which do not apply to root (this container), and
  neither touches the changed code.
- `cargo clippy -p ax-usage -p ax-cli --all-targets -- -D warnings` — clean.
