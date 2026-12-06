# P03-R05 independent audit (integration, specification, security)

Auditor: general-purpose subagent, separate context, same model (L5, OD-03). Read-only, no build. Scope `ac22f2de..a70db0e4`. The auditor did not read round records or plans first.

**Verdict: FAIL at the boundary.** Blocked by F01, F02, F03, F04 and F06. No P0, and no invented invocation.

## Verified sound

- **Invocations.** Checked against the source: `ax tool` flags and prefixing, exit codes 0/1/2, the `AX_MCP_TOOLS` grammar, `ax mcp remote` flags, install locations, remote routes and the intelligence status table. All 24 native subcommands exist in clap.
- **Secrets.** No secrets in the generated text.
- **Legacy fingerprints.** Recomputed for every tag.
- **`managed::refresh` for MCP-mode blocks.** Bytes outside the block are kept, CRLF and BOM are handled, and a missing end marker appends instead of truncating.
- **Crate move.** Paths and lockfile are consistent, there is no cycle, and slim is unaffected.
- **Audience gate.** It fails closed.

## Findings

| ID | Path | Finding | Class | Blocking |
|---|---|---|---|---|
| P03-R05-F01 | ax-installer/src/cli_only.rs:185-190,266-270,308-325 | CLI-only install overwrites `.github/copilot-instructions.md` and `.clinerules` as whole files (P01-F302 open) | P1 (pre-existing) | yes |
| F02 | cli_only.rs:338-370; managed.rs:52 | CLI-only blocks are unstamped; in-block edits are replaced without force; `AX_CLI_MARKERS` is unused | P2 | yes |
| F03 | reference/mod.rs:55; bootstrap.rs | The reference and bootstrap are never delivered to agents | P2 | yes |
| F04 | ide_seed.rs:142-170; templates/ide/*; CLI-only templates; ax-mcp tools.rs:5418-5450; rest.rs:46-59 | Hand-written tool lists remain; `INTELLIGENCE_STATUS` is not linked to `status_of` by a test | P2 | yes |
| F05 | rest.rs:239 vs remote/server.rs | MCP-route statuses omit 503 (`Retry-After`), 500 and the running-504 body | P2 | no |
| F06 | seeding.rs:197-205,1542-1566,263 | The 7 internal rules already installed at customers are orphaned: still active, hidden from status, and cannot be disabled | P2 | yes |
| F07 | sections.rs:21-27,127-131; mcp.rs:171; cli.rs:156 | The refusal rule is keyed on taxonomy codes that are not emitted; today's real denial shapes are not listed | P3 | no |
| F08 | workflow.rs offline text vs sections.rs | The offline condition says "neither MCP nor CLI" and omits REST | P3 | no |
| F09 | init.rs:304-312 → policy.rs:548 → seed.rs:1006-1009 | The suggested `ax policy sync --fix --force` also overwrites customized `.agents` templates | P3 | no |
| F10 | ide_seed.rs:274-285; cli_only.rs:351,359 | Non-atomic writes of shared user files (pre-existing) | P2 | no |
| F11 | managed.rs:258-261; ide_seed.rs:777-783 | The stamp proves ownership, not integrity; a forged `v=999` keeps a block forever (T13) | P3 | no |
| F12 | upgrade.rs:47; ide_seed.rs:1079-1081 | Kept blocks are reported only by `ax init` | P4 | no |
| F13 | sections.rs:141; repo root | The ax repo does not opt in to internal governance | P3 | no |
| F14 | ide_seed.rs:282-286; managed.rs:146-156 | Append trims trailing whitespace; fenced example markers are treated as the block; with duplicate blocks only the first is refreshed | P4 | no |
| F15 | seeding.rs:2058-2066 | `desired_from_export` is customer-only, so an opted-in import drops internal ids | P4 | no |
| F16 | reference/* | Generated text is validated against the registry only, not against clap or the router | P3 | no |

## Acceptance criteria

| Criterion | Verdict |
|---|---|
| Enabled operations accurately documented | FAIL (F05) |
| Instructions generated from shared definitions | FAIL (F04) |
| MCP/CLI/REST alternatives discoverable | FAIL (F03) |
| Exceptions explicit | PASS in the text; not delivered (F03) |
| No invented invocations or secrets | PASS (static) |
| Existing user instructions preserved | MCP-mode PASS; CLI-only FAIL (F01, F02) |
