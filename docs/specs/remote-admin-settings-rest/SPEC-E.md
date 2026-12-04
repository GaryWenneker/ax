# SPEC: Slice E of the remaining settings (policy settings, knowledge export, neural status)

Status: **approved by the owner on 2026-11-29 ("Yes"), with the three open points as proposed:** embeddings is status only, publish stays out, the rules folder name is read-only. Detail of slice E of `SPEC.md` in this folder.

## What exists today

| Command Center section | What it really does | Code |
|---|---|---|
| Policy sync | Four project settings: policy sync on or off, review required on or off, default storage (`files` or `database`), and the name of the folder with rules and skills (default `.agents`). Changing the name **moves that folder** on disk | `put_policy_settings` in `crates/ax-web/src/policy.rs`, functions in `ax_policy` |
| Knowledge export (OKF) | Shows the export folder; **Export** writes the bundle there; **Validate** checks it; **Publish** pushes it to the Azure DevOps wiki | `crates/ax-web/src/okf_api.rs` |
| Embeddings | Read-only: the embeddings model, and the status of Neural Intelligence. There is no action to start a run | `EmbedSettingsSection.tsx`, `NeuralSettingsSection.tsx`, `/api/neural/status` |

## Changes to the approved scope

1. **Embeddings.** The scope said "start an embedding run, show progress". The Command Center has no such action; its section is status only. Proposal: add the neural status to the admin's Status section, read-only, from the existing `ax_neural_status` tool. Nothing to start.
2. **Knowledge export.** The scope did not mention **Publish**. It sends the project's knowledge to an Azure DevOps wiki with the server's token: an outward action. Proposal: export and validate in this slice; publish is not built until the owner asks for it.

## E1. Policy settings

Three rows in the project settings (`ax_settings`), in a new group **Policy**:

| Key | Type | Behavior |
|---|---|---|
| `policy.sync` | boolean | As the Command Center: written with `ax_policy::write_project_policy_sync`. Hooks pick it up at the next sync |
| `policy.requireReview` | boolean | `write_project_require_review` |
| `policy.storage` | `files` or `database` | The default for new items; existing items are not moved |
| `policy.agentsDir` | read-only text | The folder name is shown. **It is not changed from the admin**: a change moves a folder on the server machine |

- Every value is checked before any is written, as today.
- A failed write of one policy value after another was written is reported with what was and was not saved (the Command Center has the same gap; it is not widened).

## E2. Knowledge export

A tool `ax_knowledge_export`, admin grant only, for the project of the connection:

| Action | Result |
|---|---|
| `status` (default) | The export folder as configured (relative), whether it is usable, whether a bundle is there, when it was written |
| `export` | Writes the bundle to the configured folder and returns counts. Runs to its end on the server, also when the request times out |
| `validate` | Checks the bundle and returns the findings |

- The folder comes from the project's configuration only. A call cannot name a folder.
- No answer holds an absolute path of the server machine.
- One export at a time per project; a second is refused, not queued.
- `export` and every refusal are written to the audit table with `via: remote-mcp`.
- The admin gets a section **Knowledge export** with the status, the two buttons (each asks first and names the environment), and the result. No download.

## E3. Neural status

The Status section shows, read-only, what `ax_neural_status` reports: whether Neural Intelligence is active, the model, and its last measurement. Shown only when the server offers that tool to the credential.

## Failure model

| What can go wrong | Guard | Check |
|---|---|---|
| A weaker credential changes policy settings or exports | Admin grant | Remote test per credential kind |
| The rules folder is moved from outside | `policy.agentsDir` is read-only | Unit test: `set` refuses it, nothing moves |
| A bad storage value is half saved | Check before write | Unit test: nothing written |
| An export is written outside the project | Folder from configuration, checked by the existing `out_dir_checked` | The original's tests move with the code; unit test with `..` |
| A server path leaks | Relative paths only | Remote test scans every answer for the project root |
| Two exports run at once | One per project | Test with two concurrent calls |
| An export is cut off with its request | Detached run | Test with a short timeout |
| `ax web` behaves differently | Shared code, pages unchanged | The existing `ax-web` tests pass unchanged |

## Must not change

- The Command Center pages, addresses and answers for policy settings and OKF.
- The fourteen existing settings.
- The headless build gets `ax_knowledge_export` only if the export code builds there without a new dependency; otherwise the tool is not listed there.

## Open points for the owner

1. Embeddings is status only (change 1). Agreed?
2. Publish to the Azure DevOps wiki stays out (change 2). Agreed?
3. The rules folder name is read-only in the admin. Agreed, or should an admin be able to move the folder?
