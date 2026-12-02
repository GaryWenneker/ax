# SPEC: Slice L, four limits lifted

Status: **approved by the owner on 2026-11-29** ("admin must be able to do anything", then "Yes, lift them" to the four limits named below). Tier 3: every part lets a remote credential do something on the server machine that it could not do before.

It changes earlier slices of this folder: plugins were read-only (`SPEC-F.md`), publishing to a wiki and renaming the rules folder were left out (`SPEC-E.md`), and the server was not stopped from the admin (`SPEC.md`).

## Who

Every action below needs the **project admin grant**. A client token never holds it. Each action, and each call refused for a missing grant, is written to the audit table with who asked and `via: remote-mcp`.

## L1. Trust a plugin

`ax_plugins` gets two actions. `list` stays the default.

| Action | Arguments | Result |
|---|---|---|
| `trust` | `name` | The plugin may run from now on. Trust is bound to its files: a later change of any file ends it, as with the CLI |
| `untrust` | `name` | The plugin may not run |

- The list now shows what each plugin runs (`runs`: the command with its arguments, or the module file) so that an admin knows what is trusted. Slice F hid this; a credential that may trust code must be able to see it.
- What it means: a trusted process plugin is a program the server starts, with the rights of the server process, for every matching file at the next index run.
- The trust store is the machine's own (`~/.ax/plugin-trust.json`), the one `ax plugins trust` writes.
- Audit: `plugin.trusted` and `plugin.untrusted` with the plugin's name and what it runs.

## L2. Rename the rules folder

`policy.agentsDir` in `ax_settings` becomes writable.

- The name is checked by the policy engine's own rule (one folder name, no path, not `.ax` or `.git`), then the folder is moved and the name saved, by the same function the Command Center uses.
- A name that already exists as another folder is refused and nothing moves.
- In one `set` with other values: every value is checked first; the folder is moved first; then the other values are saved. When the move fails, nothing is saved.
- The `.ax` folder itself is never moved or renamed.

## L3. Publish the knowledge to the wiki

`ax_knowledge_export` gets the action `publish`, with optional `dry_run` and `no_push`, as in the Command Center.

- It uses the wiki remote, clone folder and sub-folder from the project's `ax.json` (`okf.azdoWiki`); a call cannot name a remote or a folder.
- It runs `git` on the server with the credentials of the server process. It is refused when publishing is switched off or no remote is set, as today.
- `dry_run` says what would be copied and changes nothing. `no_push` commits in the server's clone and does not push.
- One export or publish at a time per project. It runs to its end when the request is cancelled.
- Audit: `knowledge.published` with the counts and whether it was pushed; never the remote's address, which may hold a credential.
- No answer holds an absolute path or the remote's address.

## L4. Stop the server

A tool `ax_server` with the action `stop`.

- It needs `confirm: true`; without it the call explains what will happen and stops nothing.
- The server answers first, then shuts down as it does on SIGTERM: running index operations finish, the publication lease is released.
- **It cannot be started again from the admin.** Somebody at the machine, or its service manager, starts it. The admin says so before it asks.
- It stops the whole server process: every project it serves, for every connected client.
- Audit: `server.stopped`, written before the shutdown begins.

## Admin UI

- Plugins: what each plugin runs, and **Trust** / **Stop trusting** per row. Trust asks first and shows what will run.
- Policy: the rules folder row becomes a text field. Saving asks first and says the folder is moved.
- Knowledge export: **Publish to wiki**, shown when publishing is switched on in the project. It asks first and says it pushes with the server's credentials. A **Preview** button runs the dry run.
- Status: **Stop this server**. It asks first, names the environment, and says the admin loses the connection and cannot start it again.

## Failure model

| What can go wrong | Guard | Check |
|---|---|---|
| A weaker credential trusts code, publishes, renames or stops | Admin grant | Remote test per action and credential kind |
| A plugin is trusted without the admin seeing what runs | `runs` in the list, shown in the question | Remote test; browser story |
| Trust survives a change of the plugin | Bound to the files | Test: trust, change a file, it is untrusted |
| Tests write to this computer's trust store | The store is a setting of the server state in tests | Tests use a temporary store; the real file's content is compared before and after |
| The rename moves `.ax` or leaves a half move | The policy engine's validation; move before save | Unit tests: `.ax`, `.git`, a path, an existing folder; the folder and `ax.json` after a refused rename |
| Publish pushes somewhere a caller chose | No argument names a remote | Test: such an argument is refused |
| A credential in the remote's address leaks | Never in an answer or audit row | Test with a remote address that holds a made-up password |
| The server stops by accident | `confirm: true` | Test without it: explanation, still running |
| The stop is not recorded | Audit before shutdown | Remote test |
| An index run is cut off by the stop | The existing graceful shutdown | Read, not tested |

## Must not change

- What a credential without the admin grant can do.
- The Command Center's pages and answers.
- `list` of `ax_plugins` and the other actions of `ax_knowledge_export` and `ax_settings`, apart from the added `runs`.
