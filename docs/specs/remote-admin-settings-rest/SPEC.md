# SPEC: The remaining Command Center settings in the remote admin

Status: **scope approved by the owner on 2026-11-29 ("approved."), with the three limits on passkeys, remote server start and stop, and vault paths.** Scope and decisions only. It lifts the "Out of scope" table of `docs/specs/remote-admin-settings/SPEC.md` (approved). Each slice below gets its own tool contract and failure model, approved before that slice is built, as slice C was.

## Request

The owner asked (2026-11-29) to build every part of the Command Center settings that the remote admin still lacks, and to commit and push the result to `main`.

## What is missing today

The Command Center (`crates/ax-web/web-ui/src/pages/Settings.tsx`) has 15 sections. The remote admin has the project settings, Users & roles, Clients & tokens, Replication, API keys, and read-only status for Embeddings and Remote MCP. Missing:

| # | Command Center section | What it does there | Backed by |
|---|---|---|---|
| 1 | Appearance | Light or dark theme and an accent color, kept in the browser | browser only |
| 2 | Command Center: Show Savings page | Shows or hides a page of the Command Center | browser / project setting |
| 3 | Command Center: Git repositories, Dashboard port | Project settings | settings file |
| 4 | IDEs & agents | Installs the Ax integration into IDEs on that machine | local installer |
| 5 | Remote MCP (management) | Starts, stops and configures the remote server | `/api/remote-mcp` |
| 6 | Plugins | Lists plugins and switches them on or off | `/api/plugins` |
| 7 | Security & passkeys | Passkeys, sessions and recovery codes of the Command Center login | `/api/web-auth` |
| 8 | Policy sync | Synchronizes policy between Ax instances | policy sync settings |
| 9 | Sharing | Starts and stops sharing of the project (a daemon and a tunnel) | `/api/share` |
| 10 | Policy sharing | Organization-wide policy sharing (851 lines of UI) | `/api/policy/share` |
| 11 | Vault connection | Mounts vault folders from the machine's disk | `/api/vault/folders`, a folder picker |
| 12 | Knowledge export (OKF) | Exports knowledge to a folder on the machine | `/api/okf` |
| 13 | Embeddings and neural (actions) | Starts embedding runs, manages models | `/api/memory/embed`, `/api/neural` |
| 14 | Replication: conflict review | Reviews and applies staged changes | Command Center pages |

## Proposal per section

| # | Section | Proposal | Tier | Why |
|---|---|---|---|---|
| 1 | Appearance | **Build.** Light and dark theme under "This browser", next to the accent color | 1 | Browser only; contrast rules apply to both themes |
| 2 | Show Savings page | **Not applicable.** | | The admin has no optional page to hide |
| 3 | Git repositories, Dashboard port | **Build** as two rows in the project settings | 2 | Same settings tool, same validation as `ax web` |
| 4 | IDEs & agents | **Build differently:** a "Connect an IDE" card with the configuration for this remote server, to copy. No installer runs on the server | 1 | Installing into IDEs on the server machine helps nobody who uses the admin |
| 5 | Remote MCP | **Build partly:** public URL, OAuth state and projects as read-only details. No start and stop | 2 | Stopping the server from the admin cuts the admin's own connection, with no way back |
| 6 | Plugins | **Build:** list, switch on and off. No install of new plugins | 3 | Switching on code that runs on the server; installing it remotely is a larger risk |
| 7 | Security & passkeys | **Cannot be built as is.** A passkey is bound to the address of the Command Center; the admin runs on another address and cannot register one for it. Sessions list and sign-out of other sessions can be built | 3 | Technical limit of passkeys, not a choice |
| 8 | Policy sync | **Build:** read and change the sync settings, show the last result | 2 | Settings only |
| 9 | Sharing | **Build:** status, start, stop | 3 | Opens the project to the outside through a tunnel |
| 10 | Policy sharing | **Build**, as its own slice | 3 | The largest section; it changes policy for a whole organization |
| 11 | Vault connection | **Build partly:** list and remove mounted folders, add one by typed path. No folder picker | 3 | A picker opens a dialog on the server's screen; a typed path lets a remote caller name any folder on that machine |
| 12 | Knowledge export | **Build:** run an export to the server's export folder and show the result. No download through the admin | 2 | An export can be large; a download path is a separate design |
| 13 | Embeddings and neural | **Build:** start an embedding run, show progress. Model download stays local | 2 | A model download is hundreds of megabytes onto the server |
| 14 | Conflict review | **Build**, as its own slice | 3 | Applies or discards another node's changes |

## Rules for every slice

1. Authorization as in slices A to C: the project admin grant allows everything; a client token needs the matching admin scope; nobody gets more than they hold. Tier 3 actions need the admin grant.
2. One implementation: logic that lives in `ax-web` moves to a shared crate, and `ax web` keeps its pages, addresses and answers. Its existing tests pass unchanged.
3. Every tool is answered before the project engine when it handles a secret, and every change is written to the audit table with `via: remote-mcp`.
4. Headless servers: a tool is listed only where the server can run it. The headless build gets no new dependency.
5. The admin shows a section only when the server lists its tool.
6. Each slice: RED tests first, then the code, then the gauntlet (unit tests, remote tests per credential kind, the browser story in the sandbox on port 7099, mutation over every guard), then an evidence report.

## Order and size

Each slice is about the size of slice B or C. Proposed order, smallest risk first:

| Slice | Sections |
|---|---|
| D | 1 Appearance, 3 project settings rows, 4 Connect an IDE, 5 Remote MCP details |
| E | 8 Policy sync, 12 Knowledge export, 13 Embeddings |
| F | 6 Plugins |
| G | 9 Sharing |
| H | 11 Vault connection |
| I | 14 Conflict review |
| J | 10 Policy sharing |
| K | 7 Sessions of the Command Center login |

## Delivery

- Work in a worktree, one branch per slice.
- The owner asked for commits pushed to `main`. Each slice is pushed to `main` after its gauntlet passes and a local release build succeeds (rule `local-build-before-commit`). If `main` refuses a direct push, the slice goes up as a pull request and the owner is told.

## Open points for the owner

1. Section 7: passkeys cannot be registered from the admin. Is the sessions list enough, or is this section dropped?
2. Section 5: no start and stop of the remote server from the admin. Agreed?
3. Section 11: a typed path lets an admin name any folder on the server machine. Allowed for the admin grant, or limited to folders under a configured root?
4. Sections 6, 12 and 13: no remote install of plugins, no download of exports, no model download. Agreed for now?
