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
python3 docs/specs/cli-session-binding/parity.py target-dev/debug/ax /tmp/ax-parity   # MCP vs CLI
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

## Everything MCP has, from the CLI

### `ax tool`: every MCP tool through the MCP server's own pipeline

`ax tool <name> --args '<json>'` sends a real `tools/call` to
`ax_mcp::server::handle_request` in the CLI process: argument checks, chat
resolution, the conversation reuse cache (`[ax cache hit]`), context cache stubs,
policy delivery, the call log with its savings estimate, session events, the durable
transcript and the verbose trace. The call log row carries transport `cli`. The
per-chat connection state an MCP server keeps in memory (policy bodies already
delivered, graph namespace, turn counter) is saved in
`.ax/cli-state/<session>.json`. That way the next process continues where the last one stopped.
`ax tool --list` prints the same tools as MCP `tools/list`.

`parity.py <ax> <scratch>` makes two copies of `test-smoke`, each with its own HOME
and usage.db. It plays one agent turn through a real stdio MCP server
(`ax serve --mcp`) on one copy and through `ax tool` on the other, then calls every
listed tool with `{}` through both paths. Replies are compared after masking ids,
timings, the project path and the lines added by the MCP server's file watcher
(staleness banner, the "files pending sync" list, `stale=` on working notes).

```text
## A. One agent turn, MCP stdio server vs `ax tool`

DIFF  ax_preflight   mcp= 1880 chars  cli=  867 chars  
      first difference, line 5:
        mcp: database incident recorded. Run `ax db repair`.
        cli: 
SAME  ax_explore     mcp= 1857 chars  cli= 1271 chars  
SAME  ax_explore     mcp=  254 chars  cli=  254 chars  cache hit
SAME  ax_search      mcp= 1094 chars  cli=  468 chars  
SAME  ax_node        mcp= 1247 chars  cli=  753 chars  
SAME  ax_remember    mcp=  311 chars  cli=  128 chars  
SAME  ax_recall      mcp=  348 chars  cli=  167 chars  
SAME  ax_session     mcp=  297 chars  cli=  116 chars  
DIFF  ax_preflight   mcp= 2074 chars  cli=  908 chars  cache hit
      first difference, line 5:
        mcp: database incident recorded. Run `ax db repair`.
        cli: 

7/9 replies identical after normalising ids and timings.
```

The two `ax_preflight` differences come from the MCP server process. In this
run, its file watcher re-indexed the copy while the calls ran. It saw files written
by `ax init`, then reported "database incident recorded" (orphan file contents) and
a smaller graph (81 vs 83 nodes). This happens on the MCP side only, and only
sometimes: it occurred in 2 of 9 runs with this build's server. A server from the
base commit did not show it in 7 runs, and that difference is not significant.
None of the changed code touches indexing. The CLI side has no watcher;
`ax sync` does that work.

```text
## B. What ax recorded

-- call log (tool, transport, session)
   mcp: [('ax_preflight', 'mcp', 'parity-chat'), ('ax_explore', 'mcp', 'parity-chat'), ('ax_explore', 'mcp', 'parity-chat'), ('ax_search', 'mcp', 'parity-chat'), ('ax_node', 'mcp', 'parity-chat'), ('ax_remember', 'mcp', 'parity-chat'), ('ax_recall', 'mcp', 'parity-chat'), ('ax_session', 'mcp', 'parity-chat'), ('ax_preflight', 'mcp', 'parity-chat')]
   cli: [('ax_preflight', 'cli', 'parity-chat'), ('ax_explore', 'cli', 'parity-chat'), ('ax_explore', 'cli', 'parity-chat'), ('ax_search', 'cli', 'parity-chat'), ('ax_node', 'cli', 'parity-chat'), ('ax_remember', 'cli', 'parity-chat'), ('ax_recall', 'cli', 'parity-chat'), ('ax_session', 'cli', 'parity-chat'), ('ax_preflight', 'cli', 'parity-chat')]
-- session events per tool
   mcp: [('ax_explore', 1), ('ax_node', 1), ('ax_preflight', 2), ('ax_recall', 1), ('ax_remember', 1), ('ax_search', 1), ('ax_session', 1)]
   cli: [('ax_explore', 1), ('ax_node', 1), ('ax_preflight', 2), ('ax_recall', 1), ('ax_remember', 1), ('ax_search', 1), ('ax_session', 1)]
-- session registry
   mcp: [('parity-chat', 'active')]
   cli: [('parity-chat', 'active')]
-- memories (non-policy) kinds
   mcp: [('note', 'Dashboard render'), ('file_change', 'changed server.ts'), ('graph_diff', 'removed doc package.json')]
   cli: [('note', 'Dashboard render')]
-- working-context notes
   mcp: n/a
   cli: n/a
```

The MCP-side `file_change`/`graph_diff` memories come from that same watcher.

```text
## C. Every tool in tools/list, called with {} through both

  SAME  ax_explore                   ok    / ok
  SAME  ax_preflight                 ok    / ok  text differs at line 5: mcp «database incident recorded. Run `ax db repair`.» cli «»
  SAME  ax_policy_capture            ok    / ok
  SAME  ax_rules                     ok    / ok
  SAME  ax_skill                     ok    / ok
  SAME  ax_guard                     error / error
  SAME  ax_node                      ok    / ok
  SAME  ax_search                    ok    / ok
  SAME  ax_status                    ok    / ok  text differs at line 3: mcp «Nodes: 81 | Edges: 68 | Code files: 35» cli «Nodes: 83 | Edges: 73 | Code files: 37»
  skip  ax_sync
  SAME  ax_context                   ok    / ok
  SAME  ax_durable                   ok    / ok  text differs at line 1: mcp «<ax_durable total=0 offset=0 conversation=dcp_6e3faa3da80d575e>» cli «<ax_durable total=0 offset=0 conversation=dcp_f25000075d22d592>»
  SAME  ax_session                   ok    / ok  text differs at line 2: mcp «Index changed since these notes. Recheck code-dependent facts. ax_sess» cli «Facts:»
  SAME  ax_callers                   ok    / ok
  SAME  ax_callees                   ok    / ok
  SAME  ax_impact                    ok    / ok
  SAME  ax_cycles                    ok    / ok
  SAME  ax_path                      error / error
  SAME  ax_api                       error / error
  SAME  ax_insights                  ok    / ok  text differs at line 1: mcp «{"communities":[{"communityId":2,"keyNodes":["Home","App.tsx","Home.ts» cli «{"communities":[{"communityId":22,"keyNodes":["greet","greet.ts","main»
  SAME  ax_report                    ok    / ok  text differs at line 9: mcp «| Nodes | 81 |» cli «| Nodes | 83 |»
  SAME  ax_affected                  ok    / ok
  SAME  ax_remember                  error / error
  SAME  ax_expand                    error / error
  SAME  ax_cache_status              ok    / ok  text differs at line 1: mcp «cache group=parity-chat lane=context enabled=1 threshold=3000 rows=6 s» cli «cache group=parity-chat lane=context enabled=1 threshold=3000 rows=5 s»
  SAME  ax_stash                     error / error
  SAME  ax_history                   error / error
  SAME  ax_tool_economics            ok    / ok
  SAME  ax_optimization_advice       ok    / ok  text differs at line 16: mcp «   2,429 tokens» cli «   2,416 tokens»
  SAME  ax_cost                      ok    / ok
  SAME  ax_recall                    error / error
  SAME  ax_neural_status             ok    / ok  text differs at line 1: mcp «{"automaticModelPromotion":false,"automaticTraining":false,"backend":"» cli «{"automaticModelPromotion":false,"automaticTraining":false,"backend":"»
  SAME  ax_neural_search             ok    / ok
  SAME  ax_neural_rank               ok    / ok
  SAME  ax_neural_predict            ok    / ok
  SAME  ax_neural_explain            ok    / ok
  SAME  ax_neural_model_list         ok    / ok
  SAME  ax_neural_model_status       ok    / ok
  SAME  ax_neural_benchmark          ok    / ok  text differs at line 1: mcp «{"baseline":"hash-v1 with the locked fusion, scored by ax_memory::benc» cli «{"baseline":"hash-v1 with the locked fusion, scored by ax_memory::benc»

38/38 tools give the same ok/error outcome through MCP and `ax tool`; 39 tools listed.
```

Every tool gives the same ok/error result. The remaining text differences are
the watcher's graph (node counts, community ids, "Index changed since these
notes"), generated conversation ids (`dcp_…`) and token totals.

A repeated call in a new process is a cache hit, as it is over MCP
(`[ax cache hit] tool=ax_explore id=cc_…`). The second preflight in the same chat
does not resend the policy bodies (908 vs 867 chars, against 1,800+ for a fresh
chat with the same prompt).

### CLI-only install: the same agent hooks

`ax install --mode cli-only --target claude --target cursor --yes` in an empty HOME:

```text
claude hooks: {'PreToolUse': ['ax read-guard --ide claude'], 'Stop': ['ax stop-hook'], 'SubagentStop': ['ax stop-hook'], 'UserPromptSubmit': ['ax prompt-hook', 'ax turn-hook start']}
claude mcpServers in settings: False      ~/.claude.json: no file
cursor hooks: {'afterAgentResponse': ['ax turn-hook response'], 'beforeSubmitPrompt': ['ax turn-hook start'], 'preToolUse': ['ax read-guard --ide cursor'], 'stop': ['ax turn-hook end']}
cursor mcp.json: False
```

The hooks are the same as in a full install, and no MCP server is configured.
`AX_CLI_ONLY_NO_HOOKS=1` skips them.

A Claude turn played through these hooks: `UserPromptSubmit` (prompt-hook +
turn-hook start), then `ax preflight --prompt …` and `ax tool explore` as the
agent's calls, an edit to `Home.tsx`, and `Stop`:

```text
memories: [('file_change', 'claude-chat-4', '1', 'changed Dashboard.tsx'), ('file_change', 'claude-chat-4', '1', 'changed Home.tsx'), ('turn', 'claude-chat-4', '1', 'Add an error state to Home')]
call log: [('ax_preflight', 'cli', 'claude-chat-4'), ('ax_explore', 'cli', 'claude-chat-4')]
session events: [('ax_explore', 1), ('ax_preflight', 1)]
session: [('claude-chat-4', 'cli', 'claude', 'Add an error state to Home')]
```

The CLI calls join the agent's own chat id and hook turn (`session=claude-chat-4
turn=1` in the verbose log). The stop hook writes the turn memory and the
file changes, as it does next to an MCP server. (`changed Dashboard.tsx` is an edit
from an earlier test turn that was not committed.)

### Tests for this part

- `cargo test -p ax-mcp -p ax-usage -p ax-installer` passes, including
  `policy_session::a_snapshot_restores_what_the_agent_received_and_the_graph_namespace`
  and `cli_only::cli_only_installs_the_same_agent_hooks_as_mcp`. One test fails:
  `ax-mcp --test catalog_payload_size`, where the `tools/list` payload is 24,102 chars
  against a 24,000 ceiling. No tool description changed in this work, so the failure
  came from the base commit.
- `cargo test -p ax-cli -p ax-policy` passes, except the two root-permission tests
  named above.
- `cargo clippy -p ax-usage -p ax-cli -p ax-mcp -p ax-installer --all-targets -- -D warnings` — clean.

## Follow-up: the open points closed

### Hook turns are registered turns

Before this change, a turn opened by the agent hooks (`turn-hook start`, closed by
`stop-hook` / `turn-hook end`) wrote its turn memory but not an `ax_session_turn`
row. That was true next to an MCP server as well as in CLI-only. Now the start hook
registers the agent's chat as a session (source `hook`) with the turn open. The
end hook marks the turn finished with its memory id. Two Claude turns through the
CLI-only hooks:

```text
session: [('claude-chat', 'hook', 'claude', 'Prompt 1: add a state to Home')]
turns: [('1', 1, 'finished', 'hook', 'Prompt 1: add a state to Home', 'turn-9b14544038931334'),
        ('2', 2, 'finished', 'hook', 'Prompt 2: add a state to Home', 'turn-9d88155670b2318c')]
call log: [('ax_preflight', 'cli', 'claude-chat'), ('ax_explore', 'cli', 'claude-chat'),
           ('ax_preflight', 'cli', 'claude-chat'), ('ax_explore', 'cli', 'claude-chat')]
memories: [('filechange-…', 'file_change', '1', 'changed Home.tsx'), ('turn-9b14544038931334', 'turn', '1', …),
           ('filechange-…', 'file_change', '2', 'changed Home.tsx'), ('turn-9d88155670b2318c', 'turn', '2', …)]
```

Test: `turn_hook::tests::a_hook_turn_is_a_registered_turn_of_the_agents_chat`.

### No "database incident" for a sync in progress

A sync clears a changed file's row before indexing it again. It removes file
contents without a file row only at the end. The unattended quick check (run by the
MCP server) sometimes landed in between. It then saw `orphan_file_contents` and
recorded an incident, and that switched the watcher off until `ax db repair`. This is the
"database incident recorded" seen in 2 of 9 parity runs above. The unattended check
now treats that finding as something to check again later, as it already did for
an unflushed WAL. `ax db check` and `ax db repair` still report and remove it.
After the fix: 5 of 5 parity runs without an incident (8/9 replies identical, 38/38 tools).
Test: `integrity::tests::file_contents_left_by_a_running_sync_are_checked_again`.

The one remaining preflight difference also comes from the MCP server's watcher. It
re-indexes the seeded files during the run (67 against 73 edges), which marks the
working notes stale and leaves out the "already answered" list, because the cited
files count as changed.

### `tools/list` under its ceiling again

The `ax_session` description lost two sentences that the rules already carry
("Raw tool results stay in the conversation cache.", "The old session stays
readable and the graph cache is not copied."). The default catalog is 23,987
chars, under the 24,000 ceiling, and `catalog_payload_size` passes.

### Tests

`cargo test --no-fail-fast -p ax-cli -p ax-usage -p ax-mcp -p ax-db`: 1,770+ tests pass. The one
failure is `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory`,
which relies on read-only permissions that root ignores. `cargo clippy -p ax-db
-p ax-cli -p ax-mcp --all-targets -- -D warnings` is clean.
