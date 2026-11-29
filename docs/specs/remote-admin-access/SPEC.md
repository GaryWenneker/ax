# SPEC: Access management in the remote admin (phase 2)

Status: **draft, revision 2, not approved**. Revision 2 folds in the owner's three decisions (see "Decisions taken"). Tier 3: it issues and revokes credentials, changes roles, rewrites the server's own access configuration, starts network services, and can lock people out.

Follows `docs/specs/remote-admin-settings/SPEC.md` (phase 1: project settings). The owner reported that the remote admin still misses roles, tokens, API keys, replication "and all those things". This spec starts from a second, complete read of the Command Center (`ax web`) Settings.

## What the Command Center has

Fifteen sections in four groups (`crates/ax-web/web-ui/src/lib/settingsNavigation.ts`).

| Group | Section | What it does | In the remote admin today |
|---|---|---|---|
| General | Appearance | Command Center themes | No (own design system) |
| General | Command Center | MCP output, context budget, timezone, review language, ship settings, PR provider; also Show Savings page, dashboard port, git repositories | Yes, except the last three (local to the Command Center process) |
| Connections | IDEs & agents | Detect IDEs, write their Ax configuration | No |
| Connections | Remote MCP | Connect **this** Ax to another Ax: paste connection details, browser sign-in, disconnect | The admin has its own Connections panel |
| Connections | Plugins | List of extractor plugins (read-only) | No |
| Access | Security & passkeys | Web login on/off, initial owner password, passkeys, recovery codes, active web sessions | No |
| Access | **Users & roles** | Members with roles, add, change roles, disable, remove, set password | **No** |
| Access | **Clients & tokens** | Applications per member, scopes, issue / rotate / revoke tokens, revoke client | **No** |
| Access | **Replication** | Trusted nodes: block, allow re-enrollment, remove. Local node: set up Primary or Replica, credential, start, stop, remove | **No** |
| Data | Policy sync | Rules and skills folder, require review, pack actions, hooks | No |
| Data | Sharing | Temporary LAN share session, install as app | No |
| Data | Policy sharing | Remote policy source (git, OneDrive), branch, token, auto-sync, sync now | No |
| Data | Vault connection | Mount the vault as a drive, folders | No |
| Data | Knowledge export | Build and publish the OKF bundle to a wiki | No |
| Data | Embeddings, Neural | Status (read-only) | Embeddings only |

### How access works in the original

- **Model** (`crates/ax-global-db/src/access.rs`, design in `docs/specs/team-client-access-management.md`):
  - Member: one or more roles out of `owner`, `approver`, `admin`, `member`, `readonly`; active or disabled.
  - Client: an application of one member (`chatgpt`, `cursor`, `cline`, `cli`, `custom`) with scopes. Scopes can only narrow what the member's role allows.
  - Credential: a token `axc_…` of a client. Shown once when issued; afterwards only its prefix. Rotate replaces all tokens of a client.
  - Node: a replication peer with a trust state (`trusted`, `revoked`), last seen and last sync.
- **Scopes**: `memory:read`, `memory:write`, `preflight:read`, `context:read`, `share:read`, `share:write`, `admin:clients`, `admin:team`, `admin:nodes`.
- **Storage**: `~/.ax/global.db`. It is **one database for the whole machine**, not per project.
- **Who may manage** (`crates/ax-web/src/access_api.rs`): the local owner in the browser on that machine, a signed-in web member whose role permits the scope, or a **client token that carries `admin:team`, `admin:clients` or `admin:nodes`**. Every change and every denial is written to an audit table.
- **Guards**: the last active owner cannot be disabled or removed. A member password needs 12 characters.

### Five facts that shape the design

1. **The remote MCP server ignores the `admin:*` scopes today.** A client token (`axc_…`) is accepted there, but only as context, plus write when it has `memory:write` or `share:write` (`crates/ax-mcp/src/remote/server.rs`, around line 308). No client token can reach an admin tool.
2. **API keys have no interface anywhere.** They exist only as SHA-256 hashes typed by hand into `remote-mcp.json` (`api_keys`, with `projects`, `write`, `admin`). The running server reads that file at start.
3. **The admin grant is per project; the access database is per machine.** If the existing project admin grant could manage members, an admin of one project could change access to every project on that host.

4. **Local replication setup is owner-at-the-machine only, on purpose.** All seven handlers in `crates/ax-web/src/replication_setup.rs` (status, interfaces, discover, start, stop, credential, remove) refuse any caller that is not the owner without a client credential (`local_owner`). A client token is refused even with `admin:nodes`.
5. **That replication code lives in `ax-web`**, which depends on `ax-mcp`. The MCP server cannot call it where it is.

## Decisions taken

| # | Question | Owner's choice | What it means |
|---|---|---|---|
| 1 | Who may manage people | **The project admin grant too** | An API key with `"admin": true`, or an admin subject, of **one** project can change members, clients and tokens of the **whole machine**. This was the option flagged as the weaker one; it is the owner's call and is built as chosen |
| 2 | API keys | **Full management now** | The server must change its own access configuration while it runs |
| 3 | Replication | **Include local setup** | The owner-at-the-machine rule (fact 4) is lifted for callers with the admin grant |

## Proposal

Three slices, each shippable and verifiable on its own, in this order.

### Authorization, all slices

An action is allowed when the caller has **either**:

- the project admin grant of the connection (API key with `"admin": true`, or an admin subject with `ax:admin`), **or**
- a client token whose member role and scopes allow it: `admin:team` (members), `admin:clients` (clients, tokens, API keys), `admin:nodes` (nodes, replication).

A client token with such a scope gets these tools only; it gains no index or settings tool. Without either, the tools are not listed and answer `Tool is unavailable remotely`.

### Slice A: `ax_access` (people, clients, tokens, nodes)

| Area | Actions |
|---|---|
| Members | `members.list`, `members.add`, `members.set_roles`, `members.set_status` (active / disabled), `members.remove` |
| Clients | `clients.list` (token prefixes, never tokens), `clients.add`, `clients.set_scopes`, `clients.revoke` |
| Tokens | `tokens.issue`, `tokens.rotate`, `tokens.revoke` |
| Nodes | `nodes.list`, `nodes.block`, `nodes.allow_reenrollment`, `nodes.remove` |

Rules enforced on the server:

1. The last active owner cannot be disabled, removed or stripped of the owner role.
2. Client scopes outside the member's role are refused (`validate_client_scopes`).
3. An issued token is returned once, in that one answer. No later call returns it.
4. Every mutation and every denial is audited. A client token is audited as its member and client; an API key or OAuth subject is audited under its key id or subject, since it is no member.
5. A client-token caller cannot remove or disable its own member, nor revoke the client or token it is calling with.
6. A token value never appears in a log line, the MCP call log, or an error message.

### Slice B: `ax_api_keys` (the keys in `remote-mcp.json`)

| Action | Behavior |
|---|---|
| `list` | id, projects, write, admin. Never the hash |
| `create` | The server generates the key (256 random bits), stores only its SHA-256, returns the key **once** |
| `set_grants` | Change `write` and `admin` of a key |
| `remove` | Delete a key |

Rules:

1. **A key can only be created, changed or removed for the project of the connection.** A key that also covers other projects is listed but cannot be changed from here. (This keeps slice B from being a second way to reach every project; say so if it should be wider.)
2. `admin` requires `write`, as the configuration already demands.
3. The caller cannot remove, or take the admin grant from, the key it is calling with.
4. The change is written to the configuration file first (temporary file, then rename), then applied to the running server. If writing fails, nothing changes in memory.
5. The server applies the change **without restarting**: sessions stay open, a removed key is refused on its next request.
6. Only available when the server was started from a configuration file (`serve --config`); otherwise the tool says the configuration cannot be saved.
7. Unknown fields in the file are an error today (`deny_unknown_fields`); the rewrite keeps every existing field and value.

Technical consequence: the configuration is an immutable `Arc<RemoteConfig>` shared by the server state and the token verifier. It becomes a handle that can be swapped, which touches `remote/server.rs`, `remote/auth.rs` and `remote/oauth.rs`.

### Slice C: `ax_replication` (this Ax as Primary or Replica)

Actions, one per handler of the original: `status`, `interfaces`, `discover`, `start` (configure and start as Primary, or connect as Replica), `stop`, `credential` (reveal the replication credential), `remove`.

1. The logic moves out of `ax-web` into a crate both `ax-web` and `ax-mcp` can use. `ax web` keeps its pages and its behavior; its own handlers keep the owner-at-the-machine rule.
2. Through the remote tool the rule is the authorization above. **This lifts an existing protection**: today no token can start a replication service or read its credential.
3. `credential` returns the secret once per call and is never cached or logged; `start` as Replica takes the Primary's credential as input and never echoes it.
4. `start`, `stop` and `remove` ask first in the UI and name the environment.
5. The service is managed by the process that started it. A service started from the remote server is stopped by `stop` on that server; the Command Center on that machine shows it as running but did not start it. The spec for this slice must settle who owns the child process before code is written.

### Admin UI

A group **Access** in Settings, each section shown only when the server lists its tool:

- **Users & roles**, **Clients & tokens**, **Replication** (nodes, and in slice C the local node), **API keys**.
- These actions apply at once, as in the original; there is no save bar. Each destructive action asks first and names the environment and the subject.
- A new token, API key or replication credential is shown once in a dialog with Copy, and the dialog says it will not be shown again.
- Calls that return a secret go straight to the server and are **never** put in the admin's answer cache (the cache is written to browser storage).
- A banner on these sections says the change applies to the whole machine, not only to this project.

### Still not in scope, with the reason

| Item | Why |
|---|---|
| Member passwords, passkeys, recovery codes, web sessions | They protect the `ax web` login. Passkeys are bound to that site's address |
| IDEs & agents, vault drive and folders, install as app | Act on the machine itself |
| Sharing session, policy sharing (OneDrive / git sign-in), OKF publish | Start services or interactive sign-ins on that machine |
| Policy sync settings, plugins, neural | Candidates for a later read-only "Status" extension; no credentials involved |

## Failure model

| What can go wrong | Guard | Check |
|---|---|---|
| An admin of one project changes people on the whole host | **Accepted by decision 1.** Visible in the UI banner and in the audit | Audit test: every change by an API key is recorded with the key id |
| An API key for project A creates access to project B | Slice B rule 1 | Remote test with two projects |
| A token, key or credential leaks | Returned once; not cached, not logged | Tests scan later answers, the call log and the server log for the value; a UI test checks browser storage |
| Lockout | Last-owner rule; no self-removal; a caller cannot remove its own key or token | Unit test per rule |
| Scope escalation through a client | Server validates scopes against the role on every change | Table test over roles and scopes |
| A weaker credential sees or calls the tools | Listing and calling depend on the grant or scopes | Remote test per credential kind |
| The configuration file is left half-written | Temporary file and rename; memory changes only after the file | Test that kills the write between the two steps |
| A removed key keeps working | Applied to the running server | Remote test: the next request with that key gets 401 |
| A reload drops open sessions | Sessions are kept across the swap | Remote test with an open session before and after |
| Two admins change the same thing | One transaction or one lock per action; the answer returns the new state | Concurrency tests |
| A remote caller starts a service bound to a public interface | The bind address rules of the original are kept unchanged | Tests carried over from `replication_setup.rs` |
| A replication service is left running with no owner | Slice C rule 5 settled before code | Start / stop / restart-the-server test |

## Must not change

- `ax web` access pages, `/api/access/*` and its owner-at-the-machine rule for local replication.
- What existing credentials can do with existing tools.
- A configuration file written by slice B loads in the current server and CLI.
- No new external dependency.

## Setup plan

- Isolation: one branch per slice in the worktree `/Users/gary/io/ax-wt/admin-settings`, on top of the settings work: `feat/remote-admin-access`, `feat/remote-admin-api-keys`, `feat/remote-admin-replication`.
- Slice A adds `crates/ax-mcp/src/access_tool.rs`; edits `tools.rs`, `remote/server.rs`, `tests/remote_admin.rs`.
- Slice B adds `crates/ax-mcp/src/remote/api_keys.rs`; edits `remote/server.rs`, `remote/auth.rs`, `remote/oauth.rs`, `remote/config.rs`.
- Slice C adds a crate `crates/ax-replication-setup` (moved code), a thin tool in `ax-mcp`; edits `crates/ax-web/src/replication_setup.rs` to call it.
- UI: `accessModel.ts` (+ tests), Settings sections, styles, the browser story.
- Docs: `site/` MCP reference, remote admin guide, remote MCP guide (API keys).
- Gauntlet per slice: phase 1's layers, an adversarial pass with hostile inputs, mutation over every guard in the failure model, and the leak scans.
- Each slice ends with its own evidence report and is shown before the next one starts.
