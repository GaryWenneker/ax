# SPEC: Settings in the remote admin

Status: **draft, not approved**. Tier 2 (new admin tool that writes project configuration; remote write path is guarded by the existing admin grant).

## Request

The Command Center (`ax web`) has a Settings page. The remote admin (`ax-admin`) only has a dialog for the experience mode. The owner wants the Command Center settings available in the remote admin, backed by the MCP server, with a first-class settings interface.

## What exists today

- `ax web` Settings has 15 sections in four groups (`crates/ax-web/web-ui/src/lib/settingsNavigation.ts`). They talk to `ax web`'s own HTTP API (`/api/ship/config`, `/api/context-budget`, `/api/access/*`, `/api/web-auth/*`, `/api/remote-mcp`, ...).
- `ax-admin` has no project API of its own. Every page calls MCP tools through `POST /api/remote/tools/{name}` (`crates/ax-admin/src/server.rs::call_tool`). A page is shown only when the connected server lists one of its tools (`crates/ax-admin/web-ui/src/pages.ts`).
- The remote MCP server exposes management tools only with the `ax:admin` scope and an admin grant (`ADMIN_TOOLS`, `ADMIN_MUTATING_TOOLS` in `crates/ax-mcp/src/remote/server.rs`). `ax_budget` already follows this pattern with `check` / `set`.
- Project settings live in the ship config (`crates/ax-remote/src/ship_config.rs`).

So "support in the MCP server" means one new MCP tool; the admin page is a client of that tool.

## Scope

### In scope (phase 1)

Settings that describe the **project on the server** and are safe to change from another machine:

| Group | Setting | Source in `ax web` |
|---|---|---|
| Agent output | MCP output (verbose on/off) | Command Center |
| Agent output | Context budget (tokens, or no limit) | Command Center |
| Agent output | Timezone for log timestamps | Command Center |
| Reviews | Review comment language | Command Center |
| Ship | Target branch | Command Center |
| Ship | Test runner command | Command Center |
| Ship | Index scope (incremental / full) | Command Center |
| Ship | PR provider and its Azure DevOps fields (organization, project, repository id, token **env var name**) | Command Center |
| Read-only status | Embeddings status, Remote MCP status | Embeddings, Remote MCP |
| This browser | Experience mode (the current dialog, moved into the page) | ax-admin |

### Out of scope (stay in `ax web` on the machine itself)

| Section | Why |
|---|---|
| Appearance / themes | Command Center theme; ax-admin has its own design system |
| IDEs & agents, Plugins, Vault connection, Knowledge export | Install or mount things on the local machine |
| Security & passkeys | Protects the `ax web` login, not the remote server |
| Users & roles, Clients & tokens, Replication | Issuing credentials remotely is a Tier 3 change and needs its own spec |
| Sharing, Policy sharing, Policy sync | Start and stop local daemons and tunnels |
| Show Savings page, Dashboard port, Git repositories | Only meaningful to the local Command Center process |

## Behaviors

### MCP tool `ax_settings`

1. `ax_settings {}` or `{action:"get"}` returns `structuredContent` with `settings` (every in-scope key, current value), `schema` (per key: type, allowed values, default, group, label, description) and `status` (embeddings, remote MCP; read-only).
2. `ax_settings {action:"set", values:{"ui.verbose_mcp":false}}` writes only the named keys, leaves every other key in the config file byte-for-value unchanged, and returns the same shape as `get` plus `changed: ["ui.verbose_mcp"]`.
3. `set` with an unknown key fails with `unknown setting "x"` and writes nothing.
4. `set` with a wrong type or a value outside the allowed set (`index_mode:"sometimes"`, `reviews.commentLanguage:"xx"`, `context_budget:-1`, an invalid IANA timezone) fails naming the key and writes nothing. A multi-key `set` is all-or-nothing.
5. `set` with empty `values` fails with `no settings given`.
6. An unknown `action` fails with `unknown action "x": use get or set`.
7. The token env var setting stores and returns the variable **name** only. No secret value is read, returned or logged by this tool.
8. Review language written through `ax_settings` is the value preflight reports as `PR review comments: <language>`.

### Remote server

9. `ax_settings` is in `ADMIN_TOOLS`: it is not listed and not callable without `ax:admin` and an admin grant.
10. `ax_settings` is in `ADMIN_MUTATING_TOOLS` when `action` is `set`; `get` is annotated read-only. (Same split `ax_budget` uses for `check`.)
11. A client principal without admin gets the existing `Insufficient client scope` answer for both actions.

### Admin UI

12. A `Settings` page appears in the System group when the server lists `ax_settings`; otherwise it is absent (older server, weaker credential), and the gear icon keeps opening the experience-mode dialog as today.
13. The page has a left section list (Agent output, Reviews, Ship, Status, This browser) with a filter box, and one panel per section. Lists scroll inside their own panel; the selected row has highlight and border (`outline-badges`).
14. Each row shows label, one-line description, the control, and a "default" marker when the value equals the default. Changed rows are marked; a sticky bar shows `N unsaved changes` with `Save` and `Discard`.
15. `Save` sends one `set` with only the changed keys. On success the page shows the server's returned values. On failure the message names the key, the row is marked, and no row loses its edit.
16. Leaving the page with unsaved changes asks for confirmation.
17. Status rows are read-only and use square outline badges with a codicon.
18. Text contrast meets `wcag-contrast`; all controls are keyboard reachable with visible focus; layout works at 375px width.
19. All UI strings are English.

## Must not change

- Existing tools, their schemas and their scopes. Existing `ax web` Settings behavior and its API.
- The config file format: a config written by `ax_settings` loads in `ax web` and the CLI, and the reverse.
- No new dependency in any crate or in `web-ui/package.json`.
- The experience mode stays a browser-local choice; nothing about it is sent to the server.

## Setup plan

- Isolation: branch `feat/remote-admin-settings` in a git worktree, cut from the current branch tip. Reason: the working tree has 167 uncommitted paths and another agent session is writing `crates/ax-admin/web-ui/` and `crates/ax-mcp/src/` right now. **Open point: see "Blocking" below.**
- Files added: `crates/ax-mcp/src/settings_tool.rs` (+ tests), `crates/ax-admin/web-ui/src/settingsModel.ts`, `settingsModel.test.ts`, `pages/settings.tsx`, `styles/pages/settings.css`.
- Files edited: `crates/ax-mcp/src/tools.rs` (dispatch + definition), `crates/ax-mcp/src/remote/server.rs` (tool lists), `crates/ax-mcp/tests/remote_admin.rs`, `crates/ax-admin/web-ui/src/pages.ts`, `pages.test.ts`, `pages/index.tsx`, `Shell.tsx`, `e2e/admin.spec.ts`.
- Docs in the same change (`docs-with-features`): `site/src/content/docs/reference/mcp-server.md`, the remote admin guide, `README.md` tool table.
- New dependencies: none.
- Commits: spec at approval, then one per green behavior group, on the feature branch only.

## Gauntlet

| Layer | Command |
|---|---|
| Rust tests | `cargo test -p ax-mcp -p ax-admin -p ax-remote` |
| Lint | `cargo clippy -p ax-mcp -p ax-admin -- -D warnings`, `cargo fmt --check` |
| UI unit tests + types | `npm test` and `npm run build` in `crates/ax-admin/web-ui` |
| Browser story | `tools/ax-admin-e2e.sh` (sandbox on port 7099) |
| Mutation | manual: 5 mutants in `settings_tool.rs` validation and the remote scope lists |
| Real execution | owner's ax-admin on port 58784, restarted with the owner's OK, against a local remote MCP server |

## Blocking before any code

1. Approval of this spec, including the scope table.
2. The other agent session that is editing the same files: wait for it, or work in a worktree from the last commit and merge later.
