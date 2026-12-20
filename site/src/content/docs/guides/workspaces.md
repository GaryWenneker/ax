---
title: Workspaces (monorepo)
description: Discover and sync multiple ax projects from one root with ax.json members.
---

# Workspaces (monorepo)

ax supports **workspace federation**: one root `ax.json` lists member projects, each with its own `.ax/` index.

![A project ax.json with its own settings](/screenshots/cli-config-project.png)

## Discover members

```bash
ax init --workspace
```

This scans for:

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

- Cargo workspace members (`Cargo.toml` `[workspace].members`)
- Nested directories that already contain `.ax/`

It writes a `members` array into root `ax.json`. A folder that has `.ax.json` and no `ax.json` uses `.ax.json` instead, for every setting ax reads or writes there (members, `policySync`, the `policy` section). When both files exist, `ax.json` wins:

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

```json
{
  "members": [
    { "path": "services/api", "name": "api" },
    { "path": "services/billing", "name": "billing" }
  ]
}
```

Then initializes each member.

![ax mcp remote init --help: the configuration and the first API key](/screenshots/cli-help-mcp-remote-init.png)

## Sync / index all members

```bash
ax sync --all
ax index --all
```

Each member keeps an independent SQLite graph under `<member>/.ax/ax.db`.

![~/.ax/config.json with defaults for every project](/screenshots/cli-config-global.png)

## Shared policy registries

```bash
ax policy pull https://github.com/acme/ax-org-policy.git
```

Clones into `.ax/policy/vendored/<name>/`, merges rules and skills into the project's agents folder, and re-indexes. Local rules and skills that differ from the remote copy are kept unless you pass `--force`; symlinks in the remote repository are never followed. See [`ax policy pull`](/reference/cli/#ax-policy-pull-git-url-path).

![ax policy pull --help](/screenshots/cli-help-policy-pull.png)

## External / sibling-repo policy roots

When several git repos share rules outside any one IDE folder, mount them from the workspace (or member) `ax.json`:

![A folder that was never initialized: Not initialized, with Initialize instead of Start](/screenshots/ax-admin-init-not-initialized.png)

```json
{
  "members": [
    { "path": "services/api", "name": "api" },
    { "path": "services/web", "name": "web" }
  ],
  "policy": {
    "storage": "files",
    "roots": [
      { "id": "team-shared", "path": "D:/ax-policy-shared", "scope": "workspace" },
      { "id": "api-only", "path": "../legacy-policy", "scope": "project", "member": "api" }
    ]
  }
}
```

Each existing root is merged as an extra policy layer after the matching built-in scope directory. Per-item stubs with `source: "root:team-shared/rules/….mdc"` keep a pointer in each member’s tree while the body lives on the shared mount. See [Policy Engine — storage](/guides/policy-engine/#policy-storage).

![Global rules and skills](/screenshots/ax-admin-detail-global-policy.png)

## Per-project policy pack sync

For **bidirectional** team sync inside a project repo (each workspace member keeps its own pack):

![Project browser — browse your disk for indexed ax projects, filter, initialize, and switch workspace](/screenshots/cc-project-browser-dark.png)

```bash
# Exports enabled project/workspace items (opt out with tags local / noshare):
ax policy pack export
# commit .ax/policy/shared/
ax policy pack import
```

Set `"policySync": true` in that project's `ax.json` for post-commit export / post-merge import hooks. Optional `"policy": { "requireReview": true }` stages imports under `.ax/policy/pending/` until `ax policy review approve`. See [Policy Engine](/guides/policy-engine/#per-project-pack-sync).

![ax policy review --help](/screenshots/cli-help-policy-review.png)

Optional built-in packs (e.g. Azure DevOps): `ax policy pack install azdo-fullstack` — writes project policy and imports into `ax.db` when storage mode is database.

![ax policy pack --help](/screenshots/cli-help-policy-pack.png)

### Hierarchical policy merge

On every policy import/index, ax merges layers (later wins on the same rule/skill id). Each item is stamped with a **scope** (`company`, `workspace`, `project`, `private_user`, `private_project`) in both files and database storage modes:

![Everything stays in .ax/ in the project](/screenshots/cli-init-files.png)

1. `~/.ax/global_policy/` — **company** (UI label; path kept for compatibility)
2. Workspace root `.ax/policy/` — **workspace** (when root `ax.json` has `members`)
3. Member / project `.ax/policy/` — **project**
4. `~/.ax/private_policy/` — **private_user** (never packed / never git-synced)
5. `<project>/.ax/policy-private/` — **private_project** (gitignored via `.ax/.gitignore`)

Company and private scopes are never exported by `ax policy pack export`.

![ax policy index --help](/screenshots/cli-help-policy-index.png)

### API contract federation

During `ax sync` / `ax index`, OpenAPI (YAML/JSON), `.proto`, and `.graphql` / `.gql` files become `Doc` + `Route` nodes. Each operation gets one node per file, with an id such as `contract:openapi:openapi.yaml:GET:/users`; its signature holds the shared key `contract:openapi:GET:/users`. Operations with the same key in different files are linked with inferred `References` edges. A YAML or JSON file counts as OpenAPI when its name says so (`openapi`, `swagger`, `api.yaml`) or its first 400 bytes contain an `openapi` or `swagger` key. The `exclude` patterns in `ax.json` apply with the same gitignore rules as the code scan.

![ax index --help](/screenshots/cli-help-index.png)

## Shared memory sync

Tag memories with `shared`, then:

![ax savings tag-session --help](/screenshots/cli-help-savings-tag-session.png)

```bash
ax remember "Team decision…" --tag shared
ax memory export
# commit .ax/memory/shared.jsonl
ax memory import   # on other machines / after git pull
```

The export holds every enabled memory tagged `shared` (not `local`, `noshare`, or `private`), ordered by id, and replaces the file in one step. Import adds new ids. It updates an existing memory only when the shared copy is newer than the local one, and keeps the shared copy's timestamp; a newer local edit is never overwritten. A file with a malformed line is rejected before anything is written.

![An existing project: refused until Re-run on an existing project is ticked](/screenshots/ax-admin-init-rerun.png)

Set `"memorySync": true` in root `ax.json` to install post-commit export and post-merge import hook lines.

![ax.json as ax init writes it: no settings needed](/screenshots/cli-init-axjson.png)

## Export graphs

```bash
ax export graph --format graphml --out graph.graphml
ax export graph --format cypher --out import.cypher
```

See the [CLI reference](/reference/cli/) for all formats.

![.ax/ship.toml as ax init seeds it](/screenshots/cli-config-ship.png)

## Further reading

Monorepo federation, `ship --ci`, plugins, and LSP enrich are all available. Memory embeddings are the local hash model `hash-v1`. See [`docs/ROADMAP.md`](https://github.com/GaryWenneker/ax/blob/main/docs/ROADMAP.md).

![A question to the notes](/screenshots/ax-admin-detail-project-memory-ask.png)
