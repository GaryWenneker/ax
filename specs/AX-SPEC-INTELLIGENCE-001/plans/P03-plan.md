# P03 plan: universal agent seeding foundation

Spec: rev 1.1, P03.A–H. ADRs:
- 001: the registry
- 002: error taxonomy
- 003: REST surface; REST is `unavailable` without a configured host
- 010: `audience: internal | customer`, managed blocks with version and hash

Inputs:
- the P01-D seeding audit (F301–F314)
- the P02 registry (`ax_capability`)
- the P02-C01 decisions (F06: generate instructions from the registry)

Date 2026-12-06. Status: implementation plan under the approved spec.

## Facts this plan rests on (P01-D, rechecked 2026-12-06)

- Instructions are hand-written in three places (F305):
  - the MCP-mode IDE blocks in `crates/ax-policy/src/ide_seed.rs`, with shared macros `memory_procedure!` and `offline_procedure!`;
  - the CLI-only templates in `crates/ax-installer/src/templates/`;
  - `server_instructions` in `crates/ax-mcp/src/tools.rs`, which still teaches the old memory procedure (F306).
- There are no REST instructions.
- The tool list in the AGENTS block is static.
- AGENTS names the server `user-ax`, which is Cursor's naming (F311).
- Nothing separates AX-repo governance from customer seeds (F308, ADR-010).

## P03-R00 (orchestrator, preparation)

The registry moves from `ax-remote-client` into a new pure-data crate `ax-capability` (dependency: `serde_json` only). `ax-remote-client` re-exports it as `capability`, so every `ax_remote_client::capability` path still resolves.

Reason: `ax-policy` generates instructions and must read the registry. Without the move it would have to link `ax-remote-client`, which carries axum, oauth2, keyring and reqwest.

ADR-001 keeps its meaning, because the registry is still reachable at its ADR-001 path. A draft note for ADR-001 is recorded for owner review.

`Cargo.lock` was updated with `cargo update -w --offline`, which resolves the lockfile and compiles nothing. `tools/gauntlet-ax-admin.sh` now also tests and lints `ax-capability`.

Finding P02-I-F012 now has a remedy: the ax-web build script honours `AX_SKIP_WEB_BUILD=1`. Boundary default-feature checks set it.

## Rounds

| Round | Steps | Owner files | Content |
|---|---|---|---|
| P03-R01 | A, B (+ fixes for F306, F311) | `crates/ax-policy/src/instructions/{mod,workflow}.rs`; migration in `ide_seed.rs`, `crates/ax-installer/src/{cli_only.rs,templates/}`, `crates/ax-mcp/src/tools.rs` `server_instructions` | Transport-independent workflows as data (see below). Each step names an operation by capability id plus a neutral intent. A `Transport { Mcp, Cli, Rest }` render entry point resolves invocations through the reference module (R02). The three hand-written surfaces take their procedures from these fragments. Sentences that existing tests assert stay byte-identical unless the test is updated in the same round with a reason. |
| P03-R02 | C, D, E | `crates/ax-policy/src/instructions/reference/{mod,mcp,cli,rest}.rs`; `ax-policy` depends on `ax-capability` | Reference renderers generated from `ax_capability::CAPABILITIES` and `ErrorCode` (see below). |
| P03-R03 | F, G | `instructions/`, `ide_seed.rs`, `ax-policy` frontmatter parsing | Fallback order and continuity; `audience` (G); compact bootstrap; version-aware refresh (see below). |
| P03-R04 | H | tests in `ax-policy`, `ax-cli`, `ax-mcp` | Validation tests (see below). |
| P03-R05 | audit | — | Integration, specification and security audit (L5 under OD-03). |
| boundary | — | — | fmt; clippy with and without intelligence; ax-capability, ax-policy, ax-installer, ax-mcp and ax-cli tests; slim checks; default-feature check with `AX_SKIP_WEB_BUILD=1`. Needs the owner's yes. |

### R01 workflows

Turn start (preflight), structural exploration, guard before write, memory (remember with a trigger, recall by cue, archive depth, confirm), directive capture, session/turn continuity, offline fallback, evidence.

### R02 reference renderers

- **MCP (C):** discovery via `tools/list` and the core/policy-referenced/gated tiers with `AX_MCP_TOOLS`, invocation, and errors as `isError` plus taxonomy codes.
- **CLI (D):** discovery of the executable, including outside PATH (`ax-installer/src/ax_command.rs`), `ax tool <name>` with JSON arguments, the native subcommand where the registry maps one, JSON output, and the exit-code table from `ErrorCode::cli_exit_code` (0/1/2 unchanged).
- **REST (E):** per ADR-003. Base URL discovery for a configured remote host, bearer auth and scopes, only the routes that exist (`/projects/{project}/mcp` and the `/v1/projects/{project}/intelligence/{action}` routes from the registry's `rest` mappings plus their OpenAPI), status codes as they are served today (see P02-C01 F05), retry only for `timeout_uncertain` / `unavailable` on idempotent operations, and pagination stated as "none" where none exists.

Every operation without a mapping on a transport is listed as an explicit exception. No invented invocation.

### R03 fallback, continuity, audience and refresh

- **Fallback and continuity (F):** the order MCP → CLI → REST → offline spool. Keep the agent/session/turn ids across transports. Evidence: cite source records.
- **`audience` (G):** an `audience: internal | customer` frontmatter key (ADR-010). AX-repo governance (phase rules, rebase checkpoint, Pink Gate paused) is `internal` and rendered only when the project opts in. The ax repository opts in; customers do not.
- **Compact bootstrap:** a block of about 15 lines or fewer that points to capability discovery instead of listing every tool.
- **Version-aware refresh:** managed blocks carry `instructions-version` and a content hash. A refresh rewrites a block only when the version changed and the block is unmodified. A modified block is kept and reported, and user content outside blocks is never touched. Full conflict handling stays in P05.F.

### R04 validation tests

- Every capability id named in any generated text exists in the registry and is enabled for that transport.
- Every native CLI command named exists in the clap tree (`ax-cli` test with `CommandFactory`).
- Every REST path named is served (ax-mcp router or OpenAPI).
- No secret-like strings.
- Golden output per transport.
- User text outside managed blocks is preserved byte for byte.
- Internal governance never appears for the customer audience.

R01 and R02 run in parallel worktrees: R02 owns only `instructions/reference/`, and R01 declares `pub mod reference;`. R03 follows R01 and R02, and R04 follows R03.

## Acceptance mapping

| P03 AC | Evidence |
|---|---|
| Enabled operations accurately documented | R04 registry and transport checks |
| Instructions generated from shared definitions | R01/R02 (no hand-written tool lists left in the three surfaces) |
| MCP/CLI/REST alternatives discoverable | R02 renderers, R04 golden tests |
| Exceptions explicit | R02 exception lists |
| No invented invocations or embedded secrets | R04 |
| Existing user instructions preserved | R03 refresh rules, R04 preservation test |
