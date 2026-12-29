---
title: Agent hooks
description: Which hooks ax installs in Claude Code, GitHub Copilot, Cursor and Codex, what each one does, what it costs per turn, how to check it and how to switch it off.
---

An agent hook is a command the agent runs by itself at a fixed moment: when you send a prompt, before a tool call, when the answer is done. `ax install` and `ax init` add a few of these to each agent you use. They call the `ax` program you installed, read the JSON the agent pipes on stdin, and work on the project's local databases. They are how ax knows a turn started and ended without the agent having to ask.

![ax init --help](/screenshots/cli-help-init.png)

Every ax hook is fail-open: when something goes wrong it prints nothing, exits 0, and the agent carries on. Only two hooks can change what the agent does: the read guard, which turns down the first whole-file read of an indexed file, and the Claude Code stop hook, which can send the agent back once when a changed file breaks a critical rule.

![ax turn status: the turn the hooks opened](/screenshots/cli-run-turn-status.png)

![ax turn checkpoint --help](/screenshots/cli-help-turn-checkpoint.png)

## One turn, start to end

![One agent turn: the prompt hook opens the turn, the agent calls ax, the pre-tool hook guards reads, the stop hook closes the turn, the status line records plan limits](/diagrams/agent-hooks-turn.svg)

Solid arrows are calls, dashed arrows are what comes back. Steps 4 and 12 exist only in Claude Code (and Copilot in VS Code, which runs the same hooks); step 13 is Claude Code's status line. Cursor adds `turn-hook response` after step 9, and Codex has only steps 7 and 8.

![The trend with a dashed bridge, calls per day and the note](/screenshots/ax-admin-detail-preflight-trend.png)

## At a glance

| | Claude Code | GitHub Copilot (VS Code) | GitHub Copilot CLI | Cursor | Codex |
|---|---|---|---|---|---|
| Config file | `~/.claude/settings.json` | `~/.claude/settings.json` | `~/.copilot/hooks/ax.json` | `~/.cursor/hooks.json` | `~/.codex/hooks.json` |
| Prompt submit | `prompt-hook`, `turn-hook start` | same as Claude Code | `turn-hook start` | `turn-hook start`, `./hooks/ax-session-model.sh` | – |
| Before a tool | `read-guard --ide claude` | same as Claude Code | `read-guard --ide copilot-cli` | `read-guard --ide cursor` | `read-guard --ide codex` |
| Answer written | – | – | – | `turn-hook response` | – |
| Stop | `stop-hook` (also `SubagentStop`) | same as Claude Code | `turn-hook end` | `turn-hook end` | – |
| Session start, compaction | `context-hook` | same as Claude Code | `context-hook preCompact` (compaction) | `context-hook` (compaction), `./hooks/ax-session-model.sh` (session start) | – |
| Status line | `ax statusline` | – | – | – | – |

The hook subcommands are hidden: `ax --help` does not list them, because only an agent runs them. Codex has no turn hooks; it records its turns through `ax turn begin` / `ax turn finish` or `ax preflight` (see [CLI-only mode](/guides/cli-only/)).

![ax turn begin --help](/screenshots/cli-help-turn-begin.png)

## What each hook does

**`ax prompt-hook`** (Claude Code `UserPromptSubmit`). Reads your prompt and matches it against the project's rules and skills, the same way [`ax_preflight`](/guides/policy-engine/) does. The matched bodies, a `<ax_capture_hint>` when the prompt states a durable rule, and, when the prompt names code (the name of a C# or C++ namespace alone does not count), a short graph answer (at most 3,000 bytes) go back to Claude Code, which puts them in the context before the model sees your prompt. A prompt that is only harness text (a background-task notice) gets nothing.

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

**`ax turn-hook start`** (Claude Code, Copilot, Cursor). Opens a turn: the chat becomes a registered session with source `hook`, the prompt is added to the conversation, and ax notes which files were dirty, so the end of the turn knows what this turn changed. A CLI `ax preflight` in the same folder joins this turn instead of opening another one.

![ax preflight --help](/screenshots/cli-help-preflight.png)

**`ax turn-hook response`** (Cursor `afterAgentResponse`). Keeps the answer text, which becomes the outcome of the turn.

![A turn recorded by the agent hooks](/screenshots/cli-chat-turn.png)

**`ax turn-hook end`** (Copilot CLI `agentStop`, Cursor `stop`) and **`ax stop-hook`** (Claude Code `Stop`, `SubagentStop`). Closes the turn. When the turn changed files or made a commit, ax writes one `turn` memory with the request, the outcome and the files. The turn is kept for [project intelligence](/guides/project-intelligence/) (`.ax/intel/turns.jsonl`), and a rule you stated in the prompt is added to the topic notes with its source. In a project whose setting `history.actions` is `commands` or `edits` (off by default), the Claude Code stop hook also reads the end of the transcript the hook names and keeps what the turn did: its build, test and version-control commands with their exit status, and with `edits` the text each edit replaced. In Claude Code the stop hook then does two more things:

![Everything stays in .ax/ in the project](/screenshots/cli-init-files.png)

- it reads the last 200 lines of the chat's transcript and stores tool results above the context-cache threshold, so a later `ax_expand` finds them ([Token Savings](/guides/token-savings/));
- it checks up to 40 files changed since the last commit (each up to 2 MB) against the project's critical rules. A violation blocks the stop once with the rule id and the reason, so the agent fixes it before it finishes. Claude Code marks the second stop with `stop_hook_active`, and ax never blocks twice.

**`ax context-hook`** (Claude Code `PreCompact`, `SessionStart`; Cursor and Copilot CLI `preCompact`). After a compaction, `/clear` or a resume the model no longer holds the rule bodies preflight sent earlier. The hook notes the time in `.ax/ctx-resets.json`, and the next preflight sends the bodies again instead of references to them. A compaction also takes the task out of the chat, so for that event the hook notes the chat, its branch, the commit `HEAD` names and the turn it was in (`.ax/ctx-captures.json`). The chat then gets one `<ax_recovery>` block. In Claude Code the hook prints it on the `SessionStart` that follows the compaction, so the agent has it before its next step, also when it was compacted in the middle of a turn; elsewhere the chat's next prompt hook or preflight returns it. The block holds the request the chat was on and whether it got an outcome, the open questions and decisions of its `ax_session` notes, the standing instructions you gave in it, and its last turns. The block is sent once per compaction and holds at most 4,000 characters. It says whether `HEAD` moved since the compaction, and each outcome in it is marked as what the assistant reported, not verified. A cleared or resumed chat gets no block. Codex has no hook that ties a compaction to a chat, so it gets none either.

![A chat picked up again from its project](/screenshots/cli-session-resume.png)

**`ax read-guard`** (before Read, Grep and Shell). The first whole-file read of an indexed source file, or the first search for a symbol the graph knows, is denied with the `ax_node` / `ax_callers` call that answers it. The same call a second time is allowed, so the agent is never locked out of a file. See [Policy Engine](/guides/policy-engine/).

![A call scored from the agent's transcript, with the files it read and the items it used](/screenshots/ax-admin-detail-preflight-scored.png)

**`./hooks/ax-session-model.sh`** (Cursor `sessionStart`, `beforeSubmitPrompt`, added by `ax init` through `ax savings hook install`). Runs `ax session-hook`, which records the Composer model and the chat id in `~/.ax/usage.db`. Cursor's transcripts do not name the model; this is how [Token Savings](/guides/token-savings/) and the Usage page can.

![ax savings hook --help](/screenshots/cli-help-savings-hook.png)

**`ax statusline`** (Claude Code `statusLine`). Not an event hook, but it runs after every response the same way. Claude Code pipes the plan's rate limits (`rate_limits.seven_day`, and `five_hour` when it sends it). ax keeps a snapshot in `~/.ax/usage.db` when a value changes, at least hourly, and prints one line:

![ax statusline --help](/screenshots/cli-help-statusline.png)

```text
Opus 4.7 · ctx 20% · week 78% (resets Thu 14:00)
```

A status line you had before keeps running first with the same input (it gets 3 seconds), and its output stays on the line. The history is in `ax costs limits --range 30d`, `ax_cost` with `action=limits`, and in AX Admin under **Usage → Plan limits**.

![ax costs --help](/screenshots/cli-help-costs.png)

## Claude Code

`ax install --target claude` (or any install that picks Claude Code) writes the hooks into your user settings, next to whatever hooks you already have. The path follows `CLAUDE_CONFIG_DIR` when it is set.

![ax install --help](/screenshots/cli-help-install.png)

```json title="~/.claude/settings.json (the ax part)"
{
  "hooks": {
    "UserPromptSubmit": [
      { "hooks": [{ "type": "command", "command": "/Users/you/.local/bin/ax prompt-hook" }] },
      { "hooks": [{ "type": "command", "command": "/Users/you/.local/bin/ax turn-hook start" }] }
    ],
    "PreToolUse": [
      { "matcher": "Read|Grep|Bash",
        "hooks": [{ "type": "command", "command": "/Users/you/.local/bin/ax read-guard --ide claude", "timeout": 5 }] }
    ],
    "Stop": [{ "hooks": [{ "type": "command", "command": "/Users/you/.local/bin/ax stop-hook" }] }],
    "SubagentStop": [{ "hooks": [{ "type": "command", "command": "/Users/you/.local/bin/ax stop-hook" }] }],
    "PreCompact": [{ "hooks": [{ "type": "command", "command": "/Users/you/.local/bin/ax context-hook" }] }],
    "SessionStart": [{ "hooks": [{ "type": "command", "command": "/Users/you/.local/bin/ax context-hook" }] }]
  },
  "statusLine": { "type": "command", "command": "/Users/you/.local/bin/ax statusline", "padding": 0 }
}
```

A second install changes nothing. An ax entry that points at an older `ax` path is replaced in place; entries of your own are never touched, even when their text mentions an ax subcommand. A settings file that is not valid JSON is left as it is, with a note in the install report. The file is replaced in one step, so a second `ax init` that runs at the same moment reads the old text or the new, never an empty file. `ax upgrade` writes the hooks again for the new binary, but only when they were there before.

![ax upgrade --help](/screenshots/cli-help-upgrade.png)

## GitHub Copilot

**Copilot in VS Code** reads agent hooks from Claude Code's user settings, in the same format. `ax install --target vscode` therefore writes the same `~/.claude/settings.json` entries as above, plus the MCP server in VS Code's `mcp.json`. Set Copilot Chat to Agent mode.

![ax.json as ax init writes it: no settings needed](/screenshots/cli-init-axjson.png)

**The Copilot CLI** reads its own hook folder. ax writes one file of its own, `~/.copilot/hooks/ax.json` (`$COPILOT_HOME/hooks/ax.json` when that is set):

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

```json title="~/.copilot/hooks/ax.json"
{
  "version": 1,
  "hooks": {
    "preToolUse": [
      { "type": "command", "bash": "/Users/you/.local/bin/ax read-guard --ide copilot-cli",
        "powershell": "& 'C:\\Users\\you\\.local\\bin\\ax.exe' read-guard --ide copilot-cli", "timeoutSec": 10 }
    ],
    "userPromptSubmitted": [
      { "type": "command", "bash": "/Users/you/.local/bin/ax turn-hook start",
        "powershell": "& 'C:\\Users\\you\\.local\\bin\\ax.exe' turn-hook start", "timeoutSec": 30 }
    ],
    "agentStop": [
      { "type": "command", "bash": "/Users/you/.local/bin/ax turn-hook end",
        "powershell": "& 'C:\\Users\\you\\.local\\bin\\ax.exe' turn-hook end", "timeoutSec": 30 }
    ],
    "preCompact": [
      { "type": "command", "bash": "/Users/you/.local/bin/ax context-hook preCompact",
        "powershell": "& 'C:\\Users\\you\\.local\\bin\\ax.exe' context-hook preCompact", "timeoutSec": 10 }
    ]
  }
}
```

The file is written only when its content differs. When another file in that folder already runs ax turns (a hand-written `ax turn begin` script, for example), ax does not add its own turn hooks or the compaction hook that builds on them, so no turn is recorded twice; the read guard is added either way. The Copilot CLI's `preCompact` payload names no event, so the command names it. The Copilot CLI sends `toolName` and `toolArgs` (a JSON text) to `preToolUse` and reads a flat `permissionDecision` back, its own dialect, so the guard runs with `--ide copilot-cli`.

![ax turn --help](/screenshots/cli-help-turn.png)

The same install adds the `ax` server to `~/.copilot/mcp-config.json`, so a Copilot CLI chat without a VS Code workspace has the ax tools. Other servers in the file are kept, and a file ax changes is first copied to `mcp-config.json.ax-backup-<seconds>`:

![ax mcp remote init --help: the configuration and the first API key](/screenshots/cli-help-mcp-remote-init.png)

```json title="~/.copilot/mcp-config.json"
{
  "mcpServers": {
    "ax": { "type": "local", "command": "/Users/you/.local/bin/ax", "args": ["serve", "--mcp"], "tools": ["*"] }
  }
}
``` The Copilot CLI payload names no event and uses `sessionId`; ax reads both shapes.

### The rest of the Copilot setup

`ax install --target vscode` (and `ax install` when VS Code is detected) sets up the whole Copilot host, so no hand-made workaround is needed:

![ax install --target cursor](/screenshots/cli-install-target.png)

| What | Where | Notes |
|---|---|---|
| MCP server for a workspace | the workspace's `.vscode/mcp.json` | with `${workspaceFolder}` as its path |
| MCP server for the Copilot CLI and the Agents window | `~/.copilot/mcp-config.json` | see above |
| Hooks | `~/.claude/settings.json` (VS Code), `~/.copilot/hooks/ax.json` (CLI) | see above |
| Instructions | `~/.copilot/instructions/ax.instructions.md` | start with `ax_preflight`; make rules, skills and agents in ax; keep memories in ax. A file without ax's marker line is yours and stays |
| Skills location | `~/.agents/skills/<name>/`, `.github/skills/<name>/` | written by ax from the ax copy for skills with `exportTo: [copilot]`; see [Policy lives in ax](/guides/policy-engine/#policy-lives-in-ax) |
| Machine rules | `~/.ax/global_policy/rules/` | `policy-lives-in-ax`, and `ax-only-memory` when Copilot is used here, after `ax init --with policy` (no rule otherwise) |
| MCP server for chats without a workspace (opt-in) | the VS Code user `mcp.json` | `ax install --target vscode-user`; such a chat gets the [projectless preflight](/reference/cli/#ax-preflight) |

```bash
ax install --target vscode
ax install --target vscode-user
ax doctor
```

`ax doctor` checks each of these when Copilot is used on the computer (`copilot_mcp`, `copilot_hooks`, `copilot_instructions`, `ax_only_memory`, `vscode_memory`) and names the command that repairs one.

![ax doctor --help: checks after any way of installing](/screenshots/cli-help-doctor.png)

### Copilot's own memory

Copilot in VS Code has a memory tool of its own (`store_memory`, `/memories`), kept in VS Code's storage where ax cannot see it. The machine rule `ax-only-memory` tells agents to use `ax_remember` and `ax_recall` instead. Memories that are already there come into ax as proposals:

![A folder that was never initialized: Not initialized, with Initialize instead of Start](/screenshots/ax-admin-init-not-initialized.png)

```bash
ax intel import-host --from vscode-copilot --dry-run
ax intel import-host --from vscode-copilot
ax intel proposals
```

Each memory file becomes one pending proposal; accept or dismiss it like any other (see [Project intelligence](/guides/project-intelligence/)). The VS Code files are only read, never changed or removed, and a file imported before is not proposed again.

![A proposed rule](/screenshots/ax-admin-page-shared-capture-proposal.png)

## Cursor

Cursor's user hooks live in `~/.cursor/hooks.json`. `ax install --target cursor` adds the read guard, the three turn hooks and `ax context-hook` on `preCompact`; `ax init` adds the session-model script for Token Savings.

![Extras ticked: rules and skills open their profiles](/screenshots/ax-admin-init-extras.png)

```json title="~/.cursor/hooks.json (the ax part)"
{
  "version": 1,
  "hooks": {
    "sessionStart": [{ "command": "./hooks/ax-session-model.sh" }],
    "beforeSubmitPrompt": [
      { "command": "./hooks/ax-session-model.sh" },
      { "command": "/Users/you/.local/bin/ax turn-hook start", "timeout": 10 }
    ],
    "preToolUse": [
      { "command": "/Users/you/.local/bin/ax read-guard --ide cursor", "matcher": "Read|Grep|Shell", "timeout": 5 }
    ],
    "afterAgentResponse": [{ "command": "/Users/you/.local/bin/ax turn-hook response", "timeout": 10 }],
    "stop": [{ "command": "/Users/you/.local/bin/ax turn-hook end", "timeout": 10 }],
    "preCompact": [{ "command": "/Users/you/.local/bin/ax context-hook", "timeout": 10 }]
  }
}
```

The script `~/.cursor/hooks/ax-session-model.sh` (`.ps1` on Windows) pipes its input to `ax session-hook` and always exits 0. A symlinked `hooks.json` (a dotfiles setup) is written through to its target. A file with comments or a trailing comma is not rewritten; add the entries by hand. Restart Cursor after the install.

![The PowerShell installer](/screenshots/install-slim-ps1-rollback.png)

## Codex

Codex gets the MCP server in `~/.codex/config.toml` and one hook, the read guard on its shell tool:

![Initialize a project: MCP or CLI, no extras ticked](/screenshots/ax-admin-init-blade.png)

```json title="~/.codex/hooks.json"
{
  "hooks": {
    "PreToolUse": [
      { "matcher": "^Bash$",
        "hooks": [{ "type": "command", "command": "/Users/you/.local/bin/ax read-guard --ide codex", "timeout": 5 }] }
    ]
  }
}
```

In `config.toml` ax writes only its own `[mcp_servers.ax]` section; the rest of the file is yours and stays as it is. A `config.toml` that cannot be read, for example one that is not UTF-8, is left as it is and reported.

![ax install --target codex: a config.toml that is not UTF-8 is reported and left as it is](/screenshots/cli-install-codex-unreadable.png)

Codex skips a new hook until you trust it: run `/hooks` once in Codex and approve the ax read guard. Codex has no prompt or stop hook for ax, so its turns come from the agent itself: `ax preflight` at the start of each turn closes the previous turn and opens a new one, and `ax turn finish --outcome-stdin` adds the outcome.

![ax turn finish --help](/screenshots/cli-help-turn-finish.png)

## What it costs per turn

Measured on an Apple M4 Pro with a release build of headless ax 2026.11.0 from the work branch, in a scratch project with its own HOME (median of 20 runs, the hook started as a new process each time, as the agent does):

![Preflight quality: the trend per agent and every preflight call of the period](/screenshots/ax-admin-preflight-quality.png)

| Hook | Runs on | Median |
|---|---|---|
| `prompt-hook` | Claude Code, Copilot (VS Code): prompt submit | 36 ms |
| `turn-hook start` | Claude Code, Copilot: prompt submit | 74 ms |
| `stop-hook` | Claude Code, Copilot (VS Code): stop | 122 ms |
| `turn-hook start` | Cursor: `beforeSubmitPrompt` | 83 ms |
| `turn-hook response` | Cursor: `afterAgentResponse` | 29 ms |
| `turn-hook end` | Cursor: `stop`, Copilot CLI: `agentStop` | 82 ms |
| `read-guard` | every agent: before a guarded tool call | 30 ms |
| `context-hook` | Claude Code: session start, compaction; Cursor, Copilot CLI: compaction | 30 ms |
| `statusline` | Claude Code: after each response | 28 ms |

For one Claude Code turn that is about 230 ms over the whole turn (prompt hook, turn start, stop hook), plus 28 ms for the status line, and 30 ms for each guarded Read, Grep or Bash call. A Cursor turn costs about 190 ms (start, response, end). On a copy of a real project's history (a 2.3 GB graph database and a 461 MB usage store; headless ax built on 2026-12-24, median of 6 runs) the prompt hook takes 20 ms for a later prompt, about 100 ms for a prompt that names a subject with earlier work, and 62 ms for the first prompt of a chat, which also gets where work was left. That first prompt waits up to 0.5 s longer while chats of other agents are still to be read in; `AX_CHAT_IMPORT_ON_PREFLIGHT=0` turns that read off.

![ax turn status --help](/screenshots/cli-help-turn-status.png)

The stop hook is the largest: it closes the turn, reads the transcript tail and checks the changed files. The prompt hook matches the policy and, for a prompt that names code, explores the graph; that is time the agent would otherwise spend on its first `ax_preflight`. Turn start and end stay well below a second even with promotion of the topic notes; `tools/topic-notes-e2e.sh` prints the turn end with promotion (167 ms in this run, 9 of 9 checks passing). The agent waits for a hook up to its timeout (5 s for the read guard, 10 s for the Cursor turn hooks, 30 s for the Copilot CLI); a hook that is slower than that is stopped by the agent and the turn goes on.

![ax policy guard](/screenshots/cli-run-policy-guard.png)

## Where you see it in AX Admin

The hooks themselves write no rows in the call log. What they do is tie everything the agent calls during a turn to one session and one turn, so the pages below line up per chat.

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

**Sessions.** Every chat the turn hooks opened is a session with its turns. The source is `hook`; the request is the prompt you typed.

![AX Admin Sessions: a chat opened by the turn hook, with its turns](/screenshots/ax-admin-hooks-sessions.png)

**Call log.** The `ax_preflight`, `ax_explore` and other calls the agent made in that turn, with the same session id. Secrets are masked.

![AX Admin Call log: the calls of one hooked turn](/screenshots/ax-admin-hooks-call-log.png)

**Preflight quality.** For each preflight in a hooked turn: how much of what it sent the agent used later in the same turn, the noise, and what it had to look up itself. In this scratch run the agent explored code the preflight had not sent, so every call shows 100% missing; that is the signal this page is for.

![AX Admin Preflight quality for hooked turns](/screenshots/ax-admin-hooks-preflight-quality.png)

**Usage → Plan limits.** The readings the status line stored (three in this scratch run), with the reset time Claude Code reported.

![AX Admin Usage: plan limits recorded by ax statusline](/screenshots/ax-admin-hooks-plan-limits.png)

## Check it

`ax doctor` reports two checks for hooks: `turn_hooks` (are hooks installed, and when was the last turn recorded) and `statusline`. When hooks are installed but no turn arrived for three days, the check turns `degraded` and names the project's `.ax/hook-errors.log`, where a hook writes one line for each turn it could not record.

![The Call log](/screenshots/ax-admin-page-activity-logs.png)

```text title="ax doctor (a project with Claude Code hooks, after one turn)"
ax doctor ("cli")
overall: operational
- [operational] cli_version: ax 2026.11.0
- [operational] project_init: .ax present at ~/billing/.ax
- [operational] database: ax.db open
- [operational] index: nodes=25 files=6
- [operational] policy_engine: rules=32 skills=20 mode=files
- [operational] database_integrity: quick check passed
- [operational] mcp_builds: no older MCP build is registered
- [operational] turn_hooks: last turn recorded 0 h ago
- [operational] statusline: ax (~/.local/bin/ax statusline)
- [operational] usage_db: usage.db readable
- [operational] activity: activity write ok
- [operational] incomplete_turns: 0 open turn(s)
...
```

```text title="ax statusline status"
ax (~/.local/bin/ax statusline)
```

```bash
ax doctor                 # all checks, including turn_hooks and statusline
ax doctor --json          # the same as JSON
ax doctor --fix           # writes the agent hooks again for this binary
ax statusline status      # one line: whose status line Claude Code runs
```

`ax doctor --fix` also removes the sessions that hook tests leave behind (ids with `hooktest`).

![The Sessions page](/screenshots/ax-admin-page-memory-sessions.png)

## Switch it off

| What | How |
|---|---|
| All ax hooks of every agent (and the MCP entries) | `ax uninstall` |
| Hooks in a CLI-only install | `AX_CLI_ONLY_NO_HOOKS=1 ax install --mode cli-only` |
| The prompt hook only | `AX_NO_PROMPT_HOOK=1` (or `AX_PROMPT_HOOK=0`) in the agent's environment |
| Policy in the prompt hook | `AX_NO_POLICY=1`; capture hints: `AX_NO_POLICY_CAPTURE=1` |
| Turn recording and the stop hook | `AX_NO_STOP_HOOK=1` |
| Per-turn memories in one project | `"memory": { "perTurn": false }` in `ax.json` |
| The read guard | `AX_READ_GUARD=off` |
| The Cursor session-model hook | `AX_NO_SESSION_HOOK=1`, or remove the two `./hooks/ax-session-model.sh` entries; `ax uninstall` leaves them |
| The status line | `ax statusline uninstall` (your own status line comes back), `--no-statusline` on `ax install` / `ax init`, or `AX_NO_STATUSLINE=1` |

`ax statusline uninstall` and `--no-statusline` record an opt-out in `~/.ax/statusline.json`, so a later install or upgrade leaves the setting alone; `ax statusline install` turns it on again. `ax uninstall` removes the hooks and the MCP entries but not the status line.

![ax uninstall --help](/screenshots/cli-help-uninstall.png)

`ax init --no-hooks` is about something else: it leaves out the **git** hooks that run `ax sync` after a commit, merge or checkout. Agent hooks are not affected; keep the index fresh with `ax sync --watch` instead.

![ax sync --help](/screenshots/cli-help-sync.png)

## What a hook never does

- **No network.** The hook commands read stdin, the work tree, `git` and the local databases (`.ax/ax.db`, `.ax/history.db`, `~/.ax/usage.db`). They open no sockets, not even to a local ax server. Hook commands have no telemetry name, so they send no telemetry and skip the update check; the status line skips logging and the update check too. On turn end ax may start `ax intel summarize` as a separate background process; it does nothing unless you turned on an [answer model](/guides/project-intelligence/), and the hook does not wait for it.
- **No secrets.** No hook needs or reads an API key, token or password, and none is written to a hook file. The hook files hold only the path of the `ax` program and a subcommand. The prompt and the answer stay in the project's local databases; AX Admin masks secrets in what it shows.
- **No blocking by accident.** Every error path exits 0 without output. The read guard allows the second identical call; the stop hook blocks at most once per turn.
- **No changes to your own hooks.** ax recognises its entries by the ax subcommand in `command` and touches only those, on install, upgrade and uninstall.

## Related

- [Policy Engine](/guides/policy-engine/) — what the prompt hook injects, the read guard, `ax context-hook`.
- [CLI-only mode](/guides/cli-only/) — agents without MCP, and turns through `ax preflight`.
- [Project intelligence](/guides/project-intelligence/) — what a finished turn adds.
- [Token Savings](/guides/token-savings/) — the transcript cache, the Cursor session-model hook.
- [ax-admin](/guides/remote-admin/) — the Call log, Sessions, Usage and Preflight quality pages.
