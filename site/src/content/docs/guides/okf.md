---
title: Open Knowledge Format (OKF)
description: Export a portable Markdown OKF bundle from the ax graph, with optional Azure DevOps Wiki publish.
---

# Open Knowledge Format (OKF)

ax indexes your codebase into `.ax/ax.db` and serves agents over MCP. You can also project that graph into an **Open Knowledge Format (OKF)** bundle: plain Markdown files with YAML frontmatter, one page per concept, cross-linked via relative links — git-diffable and readable on GitHub or Azure DevOps.

![Azure Portal Dark — code graph](/screenshots/cc-graph-dark.png)

SQLite remains the source of truth. The OKF bundle is a portable export for humans, CI artifacts, and wiki publish.

![ax export okf --help](/screenshots/cli-help-export-okf.png)

## Generate an OKF bundle

```bash
ax export okf
ax export okf --out knowledge
ax export concepts   # alias
```

Default output directory: `.ax/knowledge` (or `okf.outDir` in `ax.json`).

![Settings > Knowledge export](/screenshots/ax-admin-page-system-settings-section-knowledge-export.png)

Each concept page includes:

![The Vault with a memory open](/screenshots/ax-admin-page-memory-vault.png)

- YAML frontmatter (`id`, `type`, `title`, `resource`, `generated`, optional `relationships`)
- Signature (when known)
- Calls / Called by Markdown links

Pages live at `<kind>/<qualified name>.md`. When two symbols of one kind would get the same file name (overloads, names that differ only in characters a file name cannot hold, or only in case), the later one gets a short hash of its id appended (and a counter after that when even that name is taken), so every symbol keeps its own page and its links point at the right one. A link to a symbol that is not exported (filtered out by `kinds` or over the limit) is plain text instead of a dead link. Each export removes the pages an earlier export wrote for symbols that no longer exist; Markdown files you put in the folder yourself are left alone.

![ax bridge export: everything as a zip, and thread T-001 as a folder](/screenshots/cli-bridge-export.png)

## Configure (`ax.json`)

```json
{
  "okf": {
    "enabled": true,
    "outDir": "knowledge",
    "autoExportOnSync": false,
    "kinds": [],
    "azdoWiki": {
      "enabled": false,
      "remote": "",
      "local": ".ax/wiki-okf",
      "subdir": "okf",
      "commitMessage": "chore: refresh Open Knowledge Format (OKF) bundle"
    }
  }
}
```

| Field | Meaning |
|---|---|
| `outDir` | **Relative** path from the project root where the OKF bundle is written |
| `kinds` | Optional kind filter (`function`, `method`, …); empty = all code symbols |
| `azdoWiki` | Optional git wiki publish target (Azure DevOps Wiki or any git remote) |
| `azdoWiki.local` | **Relative** path from the project root for the local wiki clone |
| `azdoWiki.subdir` | **Relative** folder inside the wiki clone that publish replaces |

`outDir`, `azdoWiki.local` and `azdoWiki.subdir` must stay inside their folder: an absolute path, a `..` segment, or a link that leads outside is refused with an error before anything is written or deleted. `subdir` must name a real subfolder of the clone, so `.` and `.git` are refused too. An explicit `--out` on the command line is not limited this way.

![Ax Command Center Memory Vault interface](/screenshots/cc-memory-vault-dark.png)

## Validate

```bash
ax export okf --check
ax export okf --check --ci
```

Checks for a root `index.md` and dangling relative Markdown links inside the OKF tree. With `--ci`, validation failures exit non-zero.

![ax export concepts](/screenshots/cli-run-export-concepts.png)

## Publish to Azure DevOps Wiki (optional)

No Azure DevOps API token is stored in ax. Publishing uses **git** against `okf.azdoWiki.remote` (same pattern as `ax docs-catalog` wiki pull).

![ax docs-catalog --help](/screenshots/cli-help-docs-catalog.png)

1. Set `okf.azdoWiki.enabled` to `true` and `remote` to your wiki git URL.
2. Ensure git credentials work for that remote on your machine or CI agent. Git runs with credential prompts off, so a missing login fails instead of waiting for input.
3. Run:

```bash
ax export okf --publish-wiki --dry-run
ax export okf --publish-wiki
ax export okf --publish-wiki --no-push
```

`--dry-run` previews the destination without cloning or pushing. Live publish clones/pulls the wiki, copies the OKF tree into `subdir`, commits, and pushes. A `remote` that starts with `-` is refused, because git would read it as an option.

![ax agent export --help](/screenshots/cli-help-agent-export.png)

To ship OKF via the **code repo** instead of a wiki, point `okf.outDir` at a tracked folder (for example `knowledge/`) and commit/push normally.

![A commit in the Vault](/screenshots/ax-admin-detail-vault-commit.png)

## ax-admin

OKF export, validation and wiki publish run from the CLI, as above. [ax-admin](/guides/remote-admin/) has no page for them. Run `ax export okf` on the machine that holds the project, or in CI.

![ax export concepts --help](/screenshots/cli-help-export-concepts.png)

## Related

- [Configuration](/getting-started/configuration/) — `ax.json` overview
- [CLI reference](/reference/cli/) — `ax export okf`
- [ax-admin](/guides/remote-admin/) — the visual interface for a remote Ax
- [Architecture Insights](/guides/architecture-insights/) — communities and `ax report`
