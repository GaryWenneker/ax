# P05 boundary (OD-19)

The build ran at `66a32e0e` (code identical to `1bedbc4e`; the later commit only adds the OD-19 record). It used an isolated HOME and `AX_SKIP_WEB_BUILD=1`, and skipped the three root-only tests. All build output is deleted.

| Step | Result |
|---|---|
| fmt | exit 1. The same 8 files differ as at the P04 baseline (pre-existing drift); P05 adds none. |
| clippy plain / intelligence | exit 101: 3 lints in ax-policy (`ide_seed.rs:1434` explicit_auto_deref; `vendors.rs:98` and `:353` manual contains). The crates that depend on ax-policy were not linted, so more lints may be hidden. |
| tests | 3,120 passed, 5 failed |
| check slim+intelligence, slim, default | pass |

The 5 failing tests:
- `ide_seed::tests::cline_rules_recorded_through_antigravity_are_kept_and_noticed_once` (EEXIST creating `.ax`)
- `ide_seed::tests::an_ax_folder_linked_outside_is_reported_and_not_written` (EEXIST on the `.ax` symlink)
- `offline_local_revocation::a_local_sync_checks_the_uploader_of_a_remote_event` (NotFound on `.ax/offline`)
- `policy_cli::policy_test_passes_on_a_clean_project` and `policy_cli::policy_test_passes_on_a_fresh_project_without_ides` (`bootstrap_cursor` has `ok: false` while its detail says "OK")

The new P05 scenario suites pass: `p05_selective_seeding` (21), `seeding_cli` (14) and `doctor_ide_bootstrap`.
