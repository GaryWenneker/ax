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
