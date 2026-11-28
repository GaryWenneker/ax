# Evidence: second pass, neural (fix/review2b-neural)

Base: `origin/main` at `dc3183c8`. Fix commit: `bbccdcd9`. Owner decisions: sections neural-002 and neural-003 of `owner-decisions.md` (28 November 2026).

## Findings

| Id | State | RED seen | Tests |
|---|---|---|---|
| neural-002 | fixed | yes | `store::tests::a_model_ax_cannot_measure_is_never_promoted` (RED: register `x` with claimed bake-off metrics, then promote with explicit, returned `Ok(())`), `store::tests::the_installed_model_is_promoted_only_as_the_registered_file_the_bakeoff_admits`, `store::tests::nothing_is_measured_before_the_model_the_flag_and_the_registration_pass`, `store::tests::a_registration_changed_during_the_measurement_is_not_promoted`, `store::tests::the_real_installed_model_is_measured_and_must_match_its_registration` (`neural-ort`; skips without `~/.ax/models`), `learning::tests::only_an_explicit_command_for_the_installed_onnx_model_is_promotable`, `learning::tests::promotion_needs_the_registered_file_and_a_bakeoff_admission`, `learning::tests::the_onnx_candidate_is_read_from_the_bakeoff_report`, `learning::tests::a_build_without_the_onnx_runtime_cannot_measure_a_model`, `dispatch::tests::promote_refuses_a_model_ax_cannot_measure_and_the_removed_claims`, `dispatch::tests::promote_and_rollback_move_the_promoted_checksum`, ax-cli `model_commands_built_by_the_cli_work_through_the_shared_dispatcher` |
| neural-003 | fixed | yes | `bakeoff::tests::admission_follows_the_measurement_on_held_out_paraphrase_questions` (RED with `--features neural-runtime`: admission was `true`, the held-out measurement says `false`), `bakeoff::tests::the_tuned_challenger_does_not_beat_hash_v1_on_held_out_questions`, `bakeoff::tests::held_out_questions_use_no_word_of_the_synonym_table`, `bakeoff::tests::admission_fixture_swaps_only_the_paraphrase_questions`, `bakeoff::tests::coding_fixture_keeps_hash_v1_and_admits_nobody`, `store::tests::search_stays_on_hash_v1_while_the_challenger_is_not_admitted`, `dispatch::tests::benchmark_runs_the_coding_fixture_on_a_temporary_database` |

## neural-002: what changed

- `store::promote` checks, in this order: not hash-v1; `explicit`; the model id is `onnx-minilm-l6-v2` (`learning::MEASURABLE_MODEL_ID`); the version is registered. Only then does it measure: `learning::measure_installed_model` runs `embed_bakeoff::run_embed_bakeoff` on the blocking pool and reads the ONNX candidate (checksum of the loaded file, admitted or not). The file's checksum must equal the registered checksum and the bake-off must admit it. The activation re-reads the registered checksum inside the `BEGIN IMMEDIATE` transaction.
- Registered `metrics` are stored but never read as evidence. The caller-attested gate from pass 1 (`metrics.bakeoff.families`), `PASSING_EVIDENCE`, `locked_families_clear` and `baseline_report_off_runtime` are gone.
- A build without `neural-ort` (the standard ax-cli and ax-mcp binaries) refuses every promote with "this ax build has no ONNX runtime".
- `beatsBaseline` / `regressionsClear`: the ax-cli flags and ax-mcp schema properties were already gone on main. Dispatch now refuses either key when it is present at all (before: only when `true`). The CLI doc comment and MCP tool description describe the new gate.
- Docs: `site/src/content/docs/reference/cli.md` (`ax neural` section), `reference/mcp-server.md`, `docs/specs/ax-neural/SECURITY.md`.
- Activation and rollback tests now promote through `store::promote_admitted` (test only), which runs the real `promote_checked` path with a measurement that matches the registered checksum.
- End to end on this machine (`~/.ax/models` holds the MiniLM model): the real model measured `blake3:5cc64684…`, the bake-off admitted it, the promote succeeded; a version registered with another checksum was refused.

## neural-003: what changed

- `benchmarks/memory/paraphrase-held-out.json`: 7 paraphrase questions over the `coding.json` memories, written before measuring and without any word of the synonym table (checked by a test). The synonym table was not changed; it is now a `SYNONYMS` constant so the test can read it.
- `bakeoff::challenger_admitted` measures on `admission_fixture(coding.json, held-out)`: the coding fixture with its paraphrase question replaced by the held-out set. hash-v1 is scored through the memory bench in a temporary database and the challenger in memory, in the same computation. No stored number.
- Measured result: hash-v1 hits 4 of 7 held-out paraphrase questions, the challenger 3 of 7. The challenger is not admitted, so search, status, model_list, benchmark-abc, agent eval and dispatch stay on hash-v1 (all read `challenger_admitted`).
- `ax neural benchmark` reports the held-out measurement under `heldOut`; `challengerAdmitted` and `winner` come from it. `challengerFamilies` still shows the scores on the tuned coding question.
- Docs: `reference/cli.md` (`ax neural` section) and `benchmarks/memory/README.md`.

## Tests run

- `cargo test -p ax-neural` (default features): 237 passed, 4 ignored.
- `cargo test -p ax-neural --features neural-runtime`: 238 passed, 4 ignored.
- `cargo test -p ax-neural --features neural-ort`: 246 passed, 4 ignored (includes the real-model test).
- `cargo test -p ax-mcp`: all suites passed (lib 274).
- `cargo test -p ax-cli`: all suites passed (bin 263).
- `cargo clippy -p ax-neural -p ax-cli -p ax-mcp --all-targets -- -D warnings`: clean. Also `-p ax-neural` with `neural-runtime` and with `neural-ort`: clean.
- `cargo fmt --all --check`: clean.

## Review rounds

| Round | Finding | State | RED seen | Tests |
|---|---|---|---|---|
| 1 | learning.rs:497 (important): the promotion gate relied only on the bake-off `admitted` flag, which never checks named_trigger, abstention or delivery_budget | fixed | yes (`installed_from_report` kept `admitted: true` for a model that missed the named-trigger question hash-v1 hits; the bake-off reported no per-family hits) | `learning::tests::an_admitted_model_that_regresses_a_locked_family_is_not_promoted`, `embed_bakeoff::tests::measured_candidates_report_hits_per_locked_family`, `embed_bakeoff::tests::a_family_hit_follows_the_bakeoff_rules`, `learning::tests::the_onnx_candidate_is_read_from_the_bakeoff_report` (updated with families) |
| 1 | dispatch.rs:864 (nit): no test guarded that promote keeps the runtime thread free | fixed | yes (`measure_off_runtime` first ran the measurement inline: it ran on the runtime thread) | `learning::tests::the_measurement_runs_off_the_runtime_thread` (every build), `dispatch::tests::promote_measures_the_installed_model_off_the_runtime_thread` (`neural-ort`; uses the test-only `embed_bakeoff::RAN_ON_THIS_THREAD` counter) |
| 1 | SPEC-FULL.md:81 (nit): the approved F1/F8 text contradicts the code | draft recorded | n/a | `docs/specs/ax-neural/SPEC-FULL-revision-draft.md` (status draft, waiting for owner approval); the stale `EVIDENCE.md` limit line now points to it. The approved spec was not rewritten. |
| 2 | learning.rs:224 (low): promote measured the model cached at first load, so a model file replaced in a running server was refused with the old checksum | fixed | yes (`reload_when_changed`, first written to keep the cached value as `load_cached` does, returned `blake3:old` after the file changed to `blake3:new`) | `onnx_embed::tests::a_model_replaced_on_disk_is_reloaded_before_it_is_used` (`neural-ort`); `store::tests::the_real_installed_model_is_measured_and_must_match_its_registration` (`neural-ort`, real model) still passes through the new reload |
| 2 | store.rs:593 (low): promotions made under the old caller-attested gate stayed listed and rollback could reactivate them | fixed | yes (rollback returned `"1"` for an unmeasured version and `"2"` instead of skipping it; `promotedModels` had no `measured` field) | `store::tests::rollback_never_reactivates_a_promotion_ax_did_not_measure`, `store::tests::rollback_skips_an_unmeasured_promotion_to_the_measured_one_before_it`, `store::tests::rollback_skips_a_version_registered_again_after_it_was_measured`, `store::tests::promoted_models_marks_a_promotion_ax_did_not_measure`; updated `dispatch::tests::status_reports_measured_metrics`, `store::tests::the_installed_model_is_promoted_only_as_the_registered_file_the_bakeoff_admits`, `store::tests::a_failed_promote_leaves_the_previous_version_active` (a promote now writes two audit rows) |
| 3 | cli.md:1370 (nit): the docs said a legacy promotion stays listed until a measured version is promoted, but only `onnx-minilm-l6-v2` can be promoted | fixed (docs) | n/a | `reference/cli.md` now says a legacy promotion of any other model id stays promoted for good, that no command clears it, and that it has no runtime effect (search stays on hash-v1; `promotedModels` and `model_status` only report it) |
| 3 | dispatch.rs:871 (nit): the ort promote test passed without a model because the reload failed before the bake-off | fixed (test) | n/a (test-quality) | `dispatch::tests::promote_measures_the_installed_model_off_the_runtime_thread` now skips without `~/.ax/models`, as the store real-model test does, and asserts the post-measurement refusal (`registered with blake3:not-the-installed-file`), which only a completed measurement produces; ran against the real model |
| 3 | onnx_embed.rs:153 (nit): the model was hashed and then read again by ORT, so a file replaced in between could be measured under another file's checksum; `tokenizer.json` changes were not detected | fixed | yes (`a_replaced_tokenizer_changes_the_fingerprint_but_not_the_model_checksum` failed against the model-only fingerprint: both fingerprints were the same `blake3:5c03...`) | `onnx_embed::tests::a_replaced_tokenizer_changes_the_fingerprint_but_not_the_model_checksum`, `onnx_embed::tests::the_loaded_bytes_are_the_bytes_that_are_hashed` (`neural-ort`); `store::tests::the_real_installed_model_is_measured_and_must_match_its_registration` still passes |
| 3 | store.rs:612 (nit): `was_measured` matched the joined `model@version#checksum` string, so lookalike versions could share a record | fixed | yes (rollback returned `"1#x"`, an unmeasured version, instead of `"1"`) | `store::tests::a_measurement_of_one_version_never_counts_for_a_lookalike_version` (also covers `promoted_models` reporting `measured: false` for the lookalike) |
| 4 | learning.rs:232 (low): two promotes at once could measure two model files and record one checksum: the second promote's reload swapped the cached backend in the middle of the first one's bake-off, which read the checksum only at the end | fixed | yes (`a_measurement_whose_model_changed_during_the_bakeoff_is_refused` returned `Ok` with `blake3:bb` after loading `blake3:aa`; `two_measurements_never_reload_the_model_during_each_others_bakeoff` saw the second reload run during the first bake-off) | `learning::tests::a_measurement_whose_model_changed_during_the_bakeoff_is_refused`, `learning::tests::two_measurements_never_reload_the_model_during_each_others_bakeoff`. `measure_with_one_model` holds a process-wide `MEASURE_LOCK` across reload and bake-off (only a promote measurement reloads the backend) and refuses when the bake-off checksum differs from the reload's. Docs: `reference/cli.md` promote paragraph, `docs/specs/ax-neural/SECURITY.md`. Ran `cargo test -p ax-neural` (default) and `cargo test -p ax-neural --features neural-ort --lib`; clippy `--all-targets -D warnings` with and without `neural-ort`; fmt clean |

Round 1 changes:

- `embed_bakeoff`: every measured candidate (hash-v1, lexical, cpu-blake3, ONNX) reports `families: {family: {scored, hits}}` for the locked families. Hit rules follow `bakeoff::FAMILIES`: the named memory first for `named_trigger`, nothing returned for `abstention`, a relevant memory in the top 3 otherwise (an embedding ranker returns every document, so "anywhere in the list" would always hit).
- `learning::installed_from_report`: an admitted ONNX candidate is refused when, in `named_trigger`, `abstention` or `delivery_budget`, it scores a different number of questions than hash-v1, hits fewer than hash-v1, or either side has no per-family evidence. "Every question hit" is not the rule, because neither embedding ranker can abstain and it would refuse every model.
- `learning::measure_off_runtime` holds the `spawn_blocking` call so it is testable in every build.
- Docs: `site/src/content/docs/reference/cli.md` (`ax neural` promote), `docs/specs/ax-neural/SECURITY.md`.

Round 1 tests run:

- `cargo test -p ax-neural` (default features): lib 241 passed, 4 ignored; other suites passed.
- `cargo test -p ax-neural --features neural-ort --lib`: 251 passed, 4 ignored (includes the real-model test and the ort-gated promote runtime test).
- `cargo clippy -p ax-neural --all-targets -- -D warnings`: clean (default features). `cargo fmt -p ax-neural --check`: clean.
- Not run this round, because free disk stayed near the 15 GB guard: ax-cli and ax-mcp suites, clippy with `neural-ort` / `neural-runtime`. ax-cli and ax-mcp call no changed signature; the embed bake-off report only gains a `families` field.

Round 2 changes:

- `onnx_embed::reload_if_model_changed` hashes `~/.ax/models/all-MiniLM-L6-v2.onnx` and drops and reloads the cached backend when its checksum differs; `learning::measure_installed_model` calls it before the bake-off. A failed reload leaves no stale model cached and refuses the promote.
- `store`: a measured promote writes a `measured` audit row (`model@version#checksum`) in the same transaction. `rollback` walks back through the activation stack and selects only a version with such a row for its current registered checksum, never the current version; otherwise it refuses with "no previous measured version to select". `promoted_models` (and so `status.promotedModels`) reports `measured`. Older promotions are not demoted by a migration; they stay listed with `measured: false` until a measured version is promoted. This keeps the schema unchanged (no ax-db migration).
- Docs: `site/src/content/docs/reference/cli.md` (promote reload, new `rollback` entry), `docs/specs/ax-neural/SECURITY.md`.

Round 2 tests run:

- `cargo test -p ax-neural --features neural-ort --lib`: 256 passed, 4 ignored (includes the real-model test).
- `cargo test -p ax-neural` (default features): lib 245 passed, 4 ignored; other suites passed.
- `cargo clippy -p ax-neural --features neural-ort --all-targets -- -D warnings` and `cargo clippy -p ax-neural --all-targets -- -D warnings`: clean. `cargo fmt -p ax-neural --check`: clean.
- Not run this round, because free disk stayed near the 15 GB guard (the target dir was removed before each build): ax-cli and ax-mcp suites. They call no changed signature; `promotedModels` only gains a `measured` field, which the web UI ignores.

Round 3 changes:

- `onnx_embed`: `OnnxMiniLm::load` reads the model and tokenizer once (`read_model_files`), hashes those bytes, and builds the session with `commit_from_memory` and the tokenizer with `Tokenizer::from_bytes`, so the recorded checksum is always the loaded model's. The cached backend keeps a fingerprint of model checksum plus tokenizer hash; `reload_if_model_changed` compares that, so replacing `tokenizer.json` also reloads. The registered checksum stays the model file's `blake3:<hex>` (no format change for users).
- `store`: the `measured` audit row is a JSON object (`modelId`, `version`, `checksum`); `was_measured` and `promoted_models` compare the three fields one by one. The branch is not released, so no older `model@version#checksum` rows exist outside this branch. No project filter was added: the promoted flag belongs to the model, so a version measured by another project stays selectable, as before. `activation_stack` still matches `model@` prefixes; a lookalike there can only reorder candidates, because each candidate must still pass the field-by-field `was_measured` check.
- Docs: `site/src/content/docs/reference/cli.md` (legacy promotions, single read, tokenizer reload), `docs/specs/ax-neural/SECURITY.md` (measured record format).

Round 3 tests run:

- `cargo test -p ax-neural --features neural-ort --lib`: 259 passed, 4 ignored (includes the real-model store test and the promote runtime test, which ran against the installed model).
- `cargo test -p ax-neural` (default features): lib 246 passed, 4 ignored; other suites passed.
- `cargo clippy -p ax-neural --features neural-ort --all-targets -- -D warnings` and `cargo clippy -p ax-neural --all-targets -- -D warnings`: clean. `cargo fmt -p ax-neural --check`: clean.
- Not run this round, because free disk stayed near the 15 GB guard (the target dir was removed before each build): ax-cli and ax-mcp suites. No public signature changed; `OnnxMiniLm` only gains a private field.
