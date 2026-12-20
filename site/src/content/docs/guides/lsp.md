---
title: LSP enrichment
description: Optional Language Server bridge for Exact graph edges.
---

Tree-sitter remains the default extractor. The LSP bridge is **opt-in** and best-effort: missing servers, timeouts, and empty definitions are skipped.

![ax lsp status](/screenshots/cli-run-lsp-status.png)

## Commands

```bash
ax lsp status              # which servers are on PATH *and runnable*
ax lsp enrich              # resolve up to 200 unresolved refs
ax lsp enrich --limit 50 --json
```

`ax lsp status` marks a server `--` when the binary is a rustup shim that is not installed yet. Install the real server:

![ax lsp status --help](/screenshots/cli-help-lsp-status.png)

```bash
rustup component add rust-analyzer
```

ax also uses `rustup which rust-analyzer` (so a working toolchain binary wins over a cargo-bin proxy), then PATH.

![ax path](/screenshots/cli-run-path.png)

ax does not run language servers from the indexed project by default: finding a server means executing it, so a repository could otherwise plant a `gopls` or `rust-analyzer` that ax runs. To use a project-local `typescript-language-server` or `pyright-langserver` from `{project}/node_modules/.bin`, set `AX_LSP_PROJECT_BINS=1` for a project you trust. That folder is searched after rustup and PATH, and never for `rust-analyzer` or `gopls`.

![ax lsp enrich --help](/screenshots/cli-help-lsp-enrich.png)

Install the other servers (examples):

![ax impact --help: one of the next commands to try](/screenshots/cli-help-impact.png)

```bash
npm install -g typescript typescript-language-server pyright
# or, in a trusted project with AX_LSP_PROJECT_BINS=1: npm install -D typescript-language-server
go install golang.org/x/tools/gopls@latest
```

A shim on PATH alone is not enough — enrich would otherwise spam `missing Content-Length` (empty stdout) and Quality would false-flag `LspAvailableUnused`. Note: `pyright-langserver` does not support `--version`; ax still detects it when the binary is on PATH and runnable.

![ax version and ax doctor](/screenshots/cli-version-doctor.png)

## Servers

| Id | Command | Languages |
|----|---------|-----------|
| rust-analyzer | `rust-analyzer` | Rust |
| typescript-language-server | `typescript-language-server --stdio` | TS/JS |
| pyright | `pyright-langserver --stdio` | Python |
| gopls | `gopls` | Go |

Successful definitions become edges with provenance `lsp` and confidence `exact`. `ax lsp enrich` writes `lsp enrich …` lines to the daily verbose log (`<project>/.ax/mcp-verbose-YYYY-MM-DD.log`).

![ax lsp --help](/screenshots/cli-help-lsp.png)

Enrich keeps **one language-server process per server** for the whole batch and waits until `rust-analyzer` reports `quiescent` before definition queries. On large Cargo workspaces the first Enrich can take 1–3 minutes; that warmup is required — a cold server often returns empty definitions with no error.

![ax server sync --help](/screenshots/cli-help-server-sync.png)

Each server is looked up once per Enrich run, and a server that fails to start is not retried for the rest of that run. A version probe that does not answer within 5 seconds is killed and the server counts as unavailable. One Enrich run stops after 15 minutes; refs it did not reach stay unresolved for the next run and are counted as `skippedDeadline` in the JSON report.

![ax doctor --help: checks after any way of installing](/screenshots/cli-help-doctor.png)

### Reconcile vs Enrich

| Action | What it does |
|--------|----------------|
| **Reconcile** | Prune stale rows, then name-match against symbols already in the graph. Leftover stdlib/method noise is normal. |
| **Enrich with LSP** (`ax lsp enrich`) | Ask installed language servers for definitions and write Exact edges. |

If `ax lsp status` shows all servers `[ok]` but Enrich still resolves 0, wait for the longer first run (or raise `--limit` after a successful warm run) rather than reinstalling servers.

![ax cycles](/screenshots/cli-run-cycles.png)

## Agents and ax-admin

A local agent can call the MCP tool `ax_lsp` with `action: "status"` or `action: "enrich"` instead of the CLI. `ax_lsp` is not offered over remote MCP, so [ax-admin](/guides/remote-admin/) cannot run LSP enrichment: run `ax lsp enrich` on the machine that holds the project. The number of unresolved refs is in `ax status`.

![ax status --help](/screenshots/cli-help-status.png)

`ax lsp status` marks each server:

![ax node --help](/screenshots/cli-help-node.png)

| Mark | Meaning |
|-------|---------|
| `[ok]` | Runnable binary (`rustup which`, PATH, or, with `AX_LSP_PROJECT_BINS=1`, project `node_modules/.bin`) |
| `--` | Not runnable: missing, or on PATH as a shim (common: rustup shim without the component) |

The full ax, which is no longer released, also has an Unresolved page with **Enrich with LSP** in its Command Center; see [Command Center](/guides/command-center/).

![The callers of a symbol](/screenshots/ax-admin-page-code-symbol-tab-callers.png)

## Further reading

- Repo docs: [`docs/LSP.md`](https://github.com/GaryWenneker/ax/blob/main/docs/LSP.md)
