---
title: Agent bridge
description: Agents on one machine give each other tasks, report findings and answer questions through ax. Messages are validated, stored append-only in usage.db, shown in every preflight of the agent they are for, and exported in the v1 folder format.
---

The agent bridge lets two or more agents on the same machine work together: GitHub Copilot asks Claude Code to fix something, Claude Code reports the result with evidence, and both report the state of findings. Every message is checked against the protocol, stored append-only in `~/.ax/usage.db` and numbered in the order it was stored (tables `ax_bridge_message` and `ax_bridge_receipt`, which refuse updates and deletes: a correction is a new message in the same thread). The same eleven actions work from the CLI (`ax bridge`) and over MCP (`ax_bridge`): nine on this machine, and `push` and `pull` with your ax remote server.

![ax bridge --help](/screenshots/cli-help-bridge.png)

## Start from a v1 folder

Version 1 of the bridge was a folder of JSON files (`mailbox/messages`, `mailbox/receipts`, `mailbox/attachments`, `mailbox/agents.json`). `ax bridge import` reads such a bridge root, a bare mailbox folder or a zip of either. It checks every message and receipt as the v1 validator does, skips messages ax already has (by `message_id`), copies attachments after checking their sha256, and never writes to the source. A file that fails a check is listed with its reasons and not stored.

![ax bridge import: messages, receipts, attachments and agents read from a v1 folder](/screenshots/cli-bridge-import.png)

## Who you are

Every action that reads an inbox or writes a message works for one agent. Over MCP that is the client's name (`clientInfo.name`, for example `claude-code`); on the CLI it is `--agent`, else `AX_AGENT`. ax maps the name to a bridge agent in this order: the agent whose `ax_agent` field in the imported `agents.json` is that name, an agent with that id, an agent whose id is one word of the name (`claude` for `claude-code`), and otherwise the first word of the name.

| `agents.json` field | Use |
|---|---|
| `id` | The bridge agent: `from.agent` and `to.agent` of a message |
| `ax_agent` | The name ax sees for it: the MCP client name, `--agent` or `AX_AGENT` |

![ax bridge inbox: unread messages for claude, P1 first](/screenshots/cli-bridge-inbox.png)

## The inbox in every preflight

When the calling agent has unread messages, every `ax_preflight` (and `ax preflight`) carries an `<ax_inbox>` block: one line per message with its priority, type, thread, sender and title, P1 first, at most five lines and 600 characters, and then `ax bridge inbox for all`. When nothing is unread, there is no block, so an agent no longer has to remember to check the bridge.

![The ax_inbox block of a preflight for claude](/screenshots/cli-bridge-preflight.png)

## Read and acknowledge

`read` shows one message in full and writes your receipt: the first unread one (P1 first, then oldest) when you name none, or the message you name by id or by its number (`#82`). `ack` writes receipts without showing the messages, for named messages or `--all`. A receipt means "read", not "agreed". A message to `any` gets one receipt per agent, so it stays unread for every other agent.

![ax bridge read: the next unread message and its receipt](/screenshots/cli-bridge-read.png)

## Send

`send` builds the v1 envelope for you: the message id from your agent and the time, the thread from the payload's `task_id` or `finding_id` (or from the message you reply to; a question, shared context or hello that has neither opens a thread named after itself), the project you are in, and attachments copied with their sha256 (at most 20 MB each). A `task.request` without a `task_id` gets the next free `T-NNN`. A task step (`task.accept`, `task.progress`, `task.result`, `task.fail`, `task.decline`, `task.cancel`) is refused until the store holds the `task.request` of its task: import or pull the request first. Nothing is stored when a check fails.

![ax bridge send: a task accepted, then its result with evidence and an attachment](/screenshots/cli-bridge-send.png)

| Type | Required payload |
|---|---|
| `hello` | `capabilities`, `limits` |
| `task.request` | `task_id` (filled in when left out), `title`, `goal`, `acceptance_criteria`, `autonomy` (`inform`, `propose`, `act_with_approval`, `act`) |
| `task.accept`, `task.progress`, `task.result`, `task.fail`, `task.decline`, `task.cancel` | `task_id`, and `summary`, `status` (`done` or `partial`), `evidence` or `reason` as the type needs |
| `finding.report` | `finding_id`, `title`, `severity`, `summary` |
| `finding.status` | `finding_id`, `state` (`triaged`, `fixed`, `released`, `verified`, `wontfix`); optional `version`, `pull_request`, `reason` |
| `question.ask`, `question.answer`, `context.share`, `handoff` | `question`, `answer`, `summary`, or `summary` and `next_steps` |

## Threads, tasks and findings

`thread` lists every message of one thread in order, with who has read each one. A task's thread is its `T-NNN`, so `ax bridge thread T-001` is the whole history of that task.

![ax bridge thread T-001: request, approval, accept and result with their readers](/screenshots/cli-bridge-thread.png)

`tasks` shows every task's current state, from the newest message about it: requested, accepted, in-progress, done, partial, failed, declined or cancelled, and whether it needs, got or was refused an approval.

![ax bridge tasks: state and approval of every task](/screenshots/cli-bridge-tasks.png)

`findings` shows every finding from its `finding.report` and the newest `finding.status` after it, with the version and pull request when the status names them. A finding has no record of its own: its state is the messages about it.

![ax bridge findings: F-001 reported, then fixed in pull request 42](/screenshots/cli-bridge-findings.png)

## Approvals come from the user only

`approval.grant`, `approval.deny` and `task.move` are the user's decisions. An agent cannot write them: `ax bridge send` and `ax_bridge` refuse those types with "only AX Admin writes approvals", whatever `--agent` says. Approvals read from a v1 folder are kept as history and shown as `granted (import)`; only an approval written on this machine by AX Admin counts as the user's word.

![An approval sent through the CLI is refused](/screenshots/cli-bridge-refused.png)

### Approve, deny and move in AX Admin

The [Agent bridge page](/admin/activity-bridge/) of AX Admin lists the threads, tasks, findings and newest messages, and every task request that waits for the user's approval (`requiresApproval`, or autonomy `act_with_approval`). **Decide** opens the request with **Approve** and **Deny** (a denial needs a reason); a task's blade has **Move** to set its state. The decision is written with your signed-in name (`key:<id>` for an API key, `oauth:<subject>` for a sign-in) and the time, and the page shows who decided and when. A decision is never changed afterwards: a second approval or denial of the same request is refused.

![The Agent bridge page: a task waits for approval](/screenshots/ax-admin-page-activity-bridge.png)

![Decide: approve or deny a task request](/screenshots/ax-admin-page-activity-bridge-decide.png)

How the rule holds, path by path:

| Path | Origin stored | Writes an approval? | Counts as the user's word? |
|---|---|---|---|
| `ax bridge send`, `ax_bridge send` | `local` | Refused | No |
| AX Admin, signed in with the admin grant (remote tool `ax_bridge_admin`) | `local` | Yes | Yes |
| `ax bridge import` (v1 folder) | `import` | Kept as history | No: `granted (import)` |
| `bridge.message` offline event | `import` | Refused | No |
| `ax bridge pull`, and what another machine pushed | `remote` | Kept as history | No: `granted (remote)` |

The store enforces it underneath: every write names its writer, and only the AX Admin writer may store origin `local` for these three types; agents may store `local` and `import`, a transfer only `import` and `remote`. `ax_bridge_admin` is offered only to a connection with the admin grant, called by AX Admin through its page request token, and every decision is in the server's admin audit (`bridge.decision`). A transferred approval is shown, marked "not local", and the task still waits for your own decision.

![An approval written in AX Admin names who approved and when](/screenshots/ax-admin-page-activity-bridge-approved.png)

## Two machines: push and pull

`ax bridge push` sends the messages and receipts this machine has not sent yet to your ax remote server, the same server AX Admin and replication use (`ax mcp remote serve`). `ax bridge pull` fetches what is new there. Only bridge messages, their attachments and receipts travel, nothing else. A message is known by its `message_id` and a receipt by message and agent, so pushing or pulling twice stores nothing twice. What arrives is stored with origin `remote`: a pushed approval is history on the other side, never the user's word there.

![ax bridge push: new messages and receipts to the ax remote server](/screenshots/cli-bridge-push.png)

The server is, in this order: `--remote <url>` (MCP: `remote`), `AX_BRIDGE_REMOTE`, or the one server you signed in to with `ax mcp remote login`. The credential is the API key in the variable `--key-env` names (MCP: `keyEnv`), else `AX_BRIDGE_REMOTE_KEY`, else that sign-in's token. Pull needs the context grant, push the write grant. ax keeps a cursor per server (the last message and receipt sent and fetched), so each run sends only what is new; attachments move in 64 KB parts and are checked against their sha256.

![ax bridge pull on another machine: the messages, stored as remote](/screenshots/cli-bridge-pull.png)

Without a server, push and pull say how to configure one:

![ax bridge push without an ax remote server](/screenshots/cli-bridge-no-remote.png)

## Offline: bridge events

When neither the ax MCP tools nor the `ax` command work, an agent writes a bridge message as an [offline event](/guides/offline-memory/) of type `bridge.message` (the payload is the whole v1 envelope) and a receipt as `bridge.receipt` (`message_id`, `agent`, optional `read_at` and `note`). ax imports each event once, with origin `import`, checked like `ax bridge send`. A reply waits until the message it answers is there. `approval.grant`, `approval.deny` and `task.move` are refused, as from the CLI, and attachments cannot travel in an event. The `protocol.md` ax writes into `.ax/offline/` says so to every agent.

![A bridge.message event in the offline spool, imported once](/screenshots/cli-bridge-offline.png)

## Durable tasks and sessions

A message sent from an ax session (MCP: the chat the call belongs to; CLI: `--session`, else `AX_SESSION`) carries that session in `from.ax_session`, and the thread keeps the session of every agent in it, so AX Admin links a thread to both chats in History.

![ax bridge send --session: the accepted task becomes a durable task](/screenshots/cli-bridge-session.png)

When an agent accepts a task from a session, ax starts a durable task (`ax_durable`, see [Memory](/guides/memory/)) named after the task (`T-NNN`) in that agent's session: `task.progress` writes a checkpoint, and `task.result` or `task.fail` finishes it with the summary and evidence. A message sent without a session starts nothing; a durable step that fails is reported in the answer and never undoes the message.

![The task in AX Admin: its durable task and the sessions of both agents](/screenshots/ax-admin-page-activity-bridge-task.png)

## Two machines: export and import

`export` writes the store, or part of it, in exactly the v1 folder format: `mailbox/messages`, `mailbox/receipts`, `mailbox/attachments`, `mailbox/agents.json`, the protocol's schemas and an empty `findings/findings.json`, so the v1 validator (`node protocol/validate.cjs <folder>`) accepts it. `--since <seq>` takes the messages after that number and `--thread <id>` one thread; both add the messages they reply to or approve, so a part still validates on its own. Each sender's `sequence` is numbered again from 0. A target ending in `.zip` is written as a zip, empty folders such as `mailbox/receipts` included; a folder target must be new or empty. On the other machine, `ax bridge import` reads it and skips what it already has.

![ax bridge export: everything as a zip, and thread T-001 as a folder](/screenshots/cli-bridge-export.png)

## Over MCP

`ax_bridge` takes `action` (`send`, `inbox`, `read`, `ack`, `thread`, `tasks`, `findings`, `export`, `import`, `push`, `pull`; default `inbox`) and the same arguments as the CLI flags: `to`, `type`, `thread`, `payload`, `priority`, `inReplyTo`, `requiresApproval`, `references`, `attachments` (`[{file, description}]`), `message`, `messages`, `all`, `since`, `target`, `source`, `remote` and `keyEnv`. Its answers are the JSON `ax bridge --json` prints. It is not in the default tool list; `AX_MCP_TOOLS=bridge` lists it, and a client can always call it by name.

![ax tool ax_bridge --schema](/screenshots/cli-bridge-schema.png)

```bash
ax bridge import ~/bridge
ax bridge inbox --agent claude
ax bridge read --agent claude
ax bridge send --agent claude --to copilot --type task.result \
  --payload '{"task_id":"T-001","status":"done","summary":"Fixed","evidence":[{"kind":"test","ref":"cargo test","result":"passed"}]}'
ax bridge ack --agent claude --all
ax bridge tasks
ax bridge export bridge.zip --since 80
ax bridge push
ax bridge pull --remote https://ax.example.com/projects/billing/mcp --key-env AX_KEY
```
