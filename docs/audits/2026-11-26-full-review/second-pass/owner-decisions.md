# Owner decisions for the review fixes (27 November 2026)

These settle the findings that were marked needs_owner_decision. Implement them in the second pass.

## web-ui-014: GitHub share token (PRs: platform for ax-share, web-server for the API, web-ui for the field)
- Store the token in the OS credential store (macOS Keychain, Windows Credential Manager, Linux secret service) via the `keyring` crate, as ax-admin already does. Key it by project root and share target.
- On first load, a token found in ax.json is moved to the credential store and removed from ax.json (atomic write). If the credential store is unavailable, keep reading it from ax.json, log a warning once, and never write a new plain-text token.
- GET /share/config returns `tokenSet: true|false`, never the token.
- The UI field becomes write-only: shows "Token set" with Replace and Clear.
- Document it on the site page for policy sharing.

## cli-024: replication node identity (PRs: cli for the server and replica, web-server for the pairing flow)
- Enrollment with the bootstrap token returns a per-node credential (use the existing issue_node_credential). The replica stores it in a 0600 file under ~/.ax (or the credential store if available) and sends it on every replication route.
- After enrollment the bootstrap token is accepted ONLY for enrollment. Existing replicas without a per-node credential are refused with a clear message telling the operator to pair the node again (re-pair required, no transition window).
- Revoking a node invalidates its credential.
- Document the re-pair step on the replication docs page.

## usage-006 and usage-015: retention (PR: usage, with cli/web-server only for a setting surface if needed)
- Default: keep everything (no automatic deletion of activity events, durable transcripts or verbose log files).
- Add settings (in ship.toml / the existing settings surface, whichever already holds comparable options) to enable retention per kind: days and/or a byte cap. When set, cleanup runs at the same points where the existing TTL cleanup runs.
- Document the settings.

## mcp-remote-052: index fingerprint (coordinator's technical choice; PRs: index-core first, then mcp-remote)
- ax-db keeps a single `index_generation` counter (in the existing metadata/key-value table if there is one, else a new one-row table via migration) that every write path that changes `files` or their content hashes increments in the same transaction (index, sync, removals).
- ax-mcp reads that counter to decide whether a cached reply can be reused, and loads per-file hashes only for the files a cached reply cites.

## neural-002: model promotion gate (owner, 28 November 2026; PRs: neural, plus cli and mcp-remote for the flags/schema)
- Promotion is allowed only for a model ax can measure itself: the installed ONNX model with a matching checksum, run through the bake-off. Any other registered model is refused with a clear message.
- Remove the caller-supplied beatsBaseline / regressionsClear flags from the dispatch arguments, the ax-cli Promote command and the ax-mcp tool schema.
- Document it on the neural docs page.

## neural-003: lexical challenger admission (owner, 28 November 2026; PR: neural)
- Add a held-out set of paraphrase questions that were not used to write the synonym table.
- A build-time test measures the challenger against the real measured baseline on the held-out set (not a hard-coded number).
- If the challenger does not beat the baseline on held-out questions, it is not admitted in production (search, status, model_list, dispatch fall back to the baseline).

## Second-pass follow-ups found while merging (28 November 2026)
- ax-web skill catalog: well-known install and audit (skill_catalog_api.rs ~397 and ~494) still accept index files from any origin; the CLI now requires the index's own origin. Apply the same rule in ax-web.
- dav_vault suite (crates/ax-web/tests/dav_vault.rs) fails intermittently with "Database unavailable" (b01, b16) on macOS and Windows CI: fix the cause; must pass 20 runs in a row.
- Rare flakes seen while fixing "Database unavailable" (PR 345): ax-memory remember_with_id UPDATE has no retry_locked (code 17 vtable constructor failed: memories_fts); b16_delete_rule 404 from a background index_policy pruning before save_rule writes; FileLock::acquire_wait blocks with std::thread::sleep inside async code (ax-utils file_lock.rs). Afterwards CI's --test-threads=1 workaround can go.
