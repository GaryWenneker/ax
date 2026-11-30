# SPEC: Slice J, the policy pack and zip packages

Status: **built on the owner's word of 2026-11-29** to work the remaining slices out in full ("werk alle codewijzigingen uit, ik test later zelf wel"), under the rule "admin must be able to do anything". No separate approval of this text was asked.

## What exists today

On the Command Center's **Policy sync** page, next to the three switches that slice E ported:

| Part | What it does | Code |
|---|---|---|
| Pack status | Compares the pack folder (`.ax/shared` in the project) with the shared rules and skills of the project | `ax_policy::pack_status` |
| Export | Writes the shared rules and skills to the pack folder | `ax_policy::export_pack` |
| Import | Reads the pack folder into the project. Items that differ wait for review, or are overwritten with "force" | `ax_policy::import_pack` |
| Zip package | Create a zip of chosen rules and skills (a download); upload one to preview, compare per item, and restore with a decision per item | `build_policy_zip`, `preview_policy_zip`, `diff_policy_zip_item`, `restore_policy_zip` |

All of it already lives in `ax-policy`; nothing moves.

## J1. The tool `ax_policy_pack`

Remote MCP, project admin grant. Actions: `status` (default), `export`, `import` (optional `force`), `package_create` (`name`, `description`, `rule_ids`, `skill_names`), `package_preview` (`zip_base64`), `package_diff` (`zip_base64`, `kind`, `id`), `package_restore` (`zip_base64`, `decisions`).

- A package travels inside the call as base64. The package limit of 8 MB still applies, but the request limit of the server (128 KiB) is reached first: about 88 kB of zip can be uploaded. A created package comes back in the answer, where the limit is 8 MB.
- `decisions` maps an item (`rule:<id>`, `skill:<name>`) to `overwrite` or `skip`. The Command Center also offers a merge per changed block; that is not offered here.
- After a restore the policy is indexed and the revision history is written, as the Command Center does.
- No answer and no audit row holds an absolute path or the text of a rule or skill.
- Audit: `policy_pack.exported`, `policy_pack.imported` (with `force`), `policy_package.created`, `policy_package.restored`, and `policy_pack.denied` for a call without the grant.

## J2. Admin UI

A section **Policy pack**: the status; **Export to the pack**; **Import from the pack** with a checkbox to overwrite without review, which asks first; a form to create a package (name, description, rules and skills one per line, a button that fills in all of them) that downloads the zip; and a file chooser to restore a package, which shows the preview with a choice per item (new items are added by default, everything else is left as it is) and asks before writing.

## Not in this slice

| Item | Why |
|---|---|
| Merging a changed item block by block | The preview and the two choices cover the common case; the merge editor is a page of its own in the Command Center |
| Packages above about 88 kB | The request limit of the server protects it before a credential is checked; raising it for every caller was not done |
