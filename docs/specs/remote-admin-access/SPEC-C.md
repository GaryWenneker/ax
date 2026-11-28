# SPEC: Local replication setup in the remote admin (slice C)

Status: **approved by the owner ("Approve, limit it"), revision 3 of slice C.** It replaces the section "Slice C" of `SPEC.md` (revision 2, approved). Everything else in `SPEC.md` stays as approved: decision 3 ("include local setup"), the authorization rule and the scope table. Tier 3: it starts and stops a network service, hands out the credential that lets another machine copy this project's knowledge, and can replace local knowledge with a Primary's.

Why a new revision: revision 2 left one point open ("who owns the child process") and said the service is "managed by the process that started it". Reading the code showed that this is not how the existing service works. The owner chose option A ("shared control") and asked for this revision.

## What exists today

`crates/ax-web/src/replication_setup.rs` (1083 lines) with `server_config.rs`, `server_discovery.rs` and `server_network.rs`:

- **The service belongs to no process.** `ax web` starts it as a separate `ax server run --managed` process in its own process group. It keeps running when the Command Center, the IDE or the terminal closes.
- **Any Ax process of that user finds it** through a local control address (`/managed/status`, `/managed/stop` on 127.0.0.1) and a control credential.
- **Where things are kept**, per project:
  - settings in `.ax/command-center-node.json` (role, cluster, project id, Primary URL, port, advertised address; never a credential);
  - the replication credential and the control credential in the OS credential store (`replication_credentials` in `ax-mcp`), or in two environment variables when those are set;
  - one change at a time through the file lock `.ax/command-center-node.lock`.
- **Restart:** `ax web` and the local `ax serve` call `auto_start` when they start. It reuses a running service or starts the saved one. `ax mcp remote serve` does not.
- **Who may use it:** only the owner at the machine. All seven handlers refuse a client token, also with `admin:nodes`.
- **Where it runs:** the `ax server` commands are part of the full build only. The headless build has none of this.

## Decisions in this revision

| # | Point | Decision |
|---|---|---|
| C1 | Ownership | **Shared control.** The service stays independent. The remote server, the Command Center and the CLI are equal controllers through the saved settings, the credential store and the lock. No second lifecycle is added |
| C2 | Headless servers | **Not available there.** A server that cannot run the service does not list the tool, and the admin does not show the section |
| C3 | After a restart | `ax mcp remote serve` calls `auto_start` for each of its projects when it starts, as `ax web` does |

## The tool: `ax_replication`

It acts on **the project of the connection**. A call cannot name another project path.

| Action | Arguments | Result |
|---|---|---|
| `status` (default) | | Saved settings (no credential), whether the service runs, counts of memories, rules and skills, last sync state, and `available` |
| `interfaces` | | The private network interfaces of the machine that a Primary may be advertised on |
| `discover` | `cluster_id` (optional) | Primaries found on the local network. Finding one grants no trust |
| `start` | `role` (`primary` or `replica`), `port`, `advertise`, `cluster_id`, `project_id`; for a replica also `primary_url` and `token` | Saves the settings and starts the service. A new Primary returns its generated credential **once** |
| `stop` | | Stops the service. Settings and credential are kept |
| `credential` | | The replication credential of this node |
| `remove` | | Stops the service, removes the settings and the stored credential |

### Rules

1. **Authorization.** The project admin grant allows every action. A client token whose role and scopes allow `admin:nodes`, without the admin grant, gets `status`, `interfaces`, `discover`, `stop`, `remove` and `start` as a Primary. **`credential` and `start` as a replica need the admin grant** (owner's decision "limit it"); a new Primary's generated credential is likewise returned only to a caller with the admin grant, and a caller without it is told to read it with an admin credential. Without either grant the tool is not listed and answers `Tool is unavailable remotely`. The owner-at-the-machine rule stays for the `ax web` handlers.
2. **Same behavior as the original.** Every check of the original applies unchanged: port 1024 or higher, an advertised address must be a private interface of this machine with the service port, a Primary URL passes the existing trusted-origin policy, a replica enrolls at the Primary before anything is saved, a running service must be stopped before its role or Primary changes, an occupied port is never taken over and an unrelated service is never stopped.
3. **One implementation.** The logic moves to a crate that both `ax-web` and `ax-mcp` use. `ax web` keeps its pages, addresses and answers.
4. **Shared control (C1).** A service started through the tool shows as running in the Command Center and can be stopped there, and the other way round. Both go through the same lock; a second change at the same moment is refused with "another change is in progress", not queued.
5. **A change finishes or leaves nothing.** `start`, `stop` and `remove` run to their end on the server also when the request times out or the caller disconnects. A `start` that fails after the service was spawned stops that service again and restores the previous credential, as the original does. There is never a running service without saved settings.
6. **Secrets.**
   - `credential`, and `start` for a new Primary, return the credential in that one answer. The text part of the answer never holds it.
   - `start` as a replica takes the Primary's credential as input and never returns it.
   - The control credential is never returned by any action.
   - The tool is answered before the project engine, so no credential reaches a trace, the call log or a log line. No answer of this tool enters the admin's answer cache.
7. **Audit.** `start`, `stop`, `remove`, `credential` and every refusal for a missing grant are written to the audit table with who did it and `via: remote-mcp`; never a credential.
8. **Availability (C2).** The tool is listed only when the server process can run the service: a full build of `ax`, started from the `ax` executable. Otherwise it is not listed and not callable. When the OS credential store cannot be used and the environment variables are not set, `status` says so in plain words and `start` is refused before anything changes.
9. **Restart (C3).** At start, `ax mcp remote serve` runs `auto_start` for each project in its configuration. A failure is logged as a warning and does not stop the server. A project without saved settings is skipped.

### What a remote caller can now do that nobody could before

Stated plainly, because decision 3 lifts a protection:

- start a network service on a private interface of the server machine (never a public one: rule 2);
- read the credential with which another machine can copy this project's memories, rules and skills;
- connect the project as a replica, after which the Primary's knowledge is applied to it automatically.

A caller with the admin grant can already read and change that knowledge through other tools. A client token with `admin:nodes` but without the admin grant cannot, so the last two are limited to the admin grant (rule 1).

## Admin UI

In Settings under Access, the **Replication** section gets a card **This node** above the list of trusted nodes. It appears only when the server lists `ax_replication`.

- **Not set up:** two choices, "Make this a Primary" and "Connect as a Replica".
  - Primary: interface (from `interfaces`, default this computer only), port, and under Advanced the cluster and project id.
  - Replica: **Find on this network** (`discover`) or a Primary URL, and the Primary's credential. The credential field is a password field and is cleared after the call.
- **Set up:** role, cluster, address, running or stopped, last sync, and the buttons Start, Stop, Show credential, Remove.
- `start` as a replica, `stop` and `remove` ask first and name the environment and the project. The replica question says that the Primary's knowledge will be applied to this project.
- A credential (new Primary, or Show credential) is shown once in the same dialog as a new token, with Copy.
- A note says the change applies to this project on that machine, and that the Command Center there shows the same service.
- While `start` runs (a first replica sync can take minutes) the card shows progress and the other buttons are off.

## Failure model

| What can go wrong | Guard | Check |
|---|---|---|
| A weaker credential sees or calls the tool | Rule 1 | Remote test per credential kind |
| A token with only `admin:nodes` reads the credential or connects a replica | Rule 1 | Unit test per action and caller; remote test with a real client token |
| A caller binds the service to a public interface | Rule 2, the original's checks unchanged | The original's tests move with the code; remote test with a public address |
| A credential leaks | Rule 6 | Scan of later answers, the text part, audit rows, the call log, both process logs, page content and browser storage |
| A service runs with no saved settings, or settings point at a dead service | Rule 5 | Test that cancels the request during `start`; test that fails the save after the spawn |
| The remote server and the Command Center change it at once | Rule 4, the file lock | Test with two concurrent `start` calls; test with the lock held |
| A service started here cannot be stopped from the other side | Rule 4 | Test: start through the tool, find and stop it through the `ax web` handler, and the reverse |
| An unrelated service on the port is stopped | Rule 2 | The original's test moves with the code |
| The service is gone after a server restart | Rule 9 | Test: saved settings, start the remote server, the service runs; a failing `auto_start` does not stop the server |
| The tool is offered where it cannot work | Rule 8 | Test with the capability off: not listed, not callable |
| `ax web` behaves differently after the move | Rule 3 | The existing `ax-web` tests pass unchanged; its handlers keep the owner-at-the-machine test |
| A long replica sync outlives the request | Rule 5 | Test with a short admin timeout: the answer says the run continues, the end state is consistent |

## Must not change

- The addresses, answers and the owner-at-the-machine rule of the `ax web` replication handlers.
- The format and place of `.ax/command-center-node.json`, the credential store entries and the lock file: a service set up by an older `ax web` is found and controlled by the new code.
- What existing credentials can do with existing tools.
- The headless build: no new dependency, no replication code.
- No new external dependency.

## Not in this slice

| Item | Why |
|---|---|
| Replication in the headless build | A separate decision; it would add the `ax server` commands and a credential store question to that build |
| Conflict review and applying staged changes by hand | The Command Center has pages for it; the admin gets status only |
| Changing a running node's role without stopping it | The original refuses it too |

## Setup plan

- Branch `feat/remote-admin-replication` in the worktree `/Users/gary/io/ax-wt/admin-settings`, on top of `feat/remote-admin-api-keys`.
- New crate `crates/ax-replication-setup`: the moved `server_config`, `server_discovery`, `server_network`, the credential store module (today in `ax-mcp`) and the setup logic without its HTTP layer. `ax-web` and `ax-mcp` re-export what their callers use, so no caller changes.
- `crates/ax-web/src/replication_setup.rs` becomes the HTTP layer over that crate.
- `crates/ax-mcp`: the tool, the gate in `remote/server.rs`, a capability the CLI switches on for a full build, `auto_start` at server start.
- `crates/ax-cli`: switches the capability on; nothing else.
- UI: a model with tests, the **This node** card, styles, the browser story against a real Primary and a real Replica in the sandbox.
- Docs: MCP reference, remote admin guide, the replication guide.
- Order: move the code first and show that `ax web` is unchanged (existing tests, no new behavior), then the tool, then the UI.
- Gauntlet: the layers of slices A and B, plus the cross-control tests of rule 4 and the leak scans of rule 6. Mutation over every guard in the failure model.

## Open points for the owner

1. Settled: `credential` and `start` as a replica are limited to the admin grant.
2. The OS credential store on macOS: the remote server reads what `ax web` saved. It is the same binary, so no prompt is expected. This is checked in the first step and reported before the tool is built.
