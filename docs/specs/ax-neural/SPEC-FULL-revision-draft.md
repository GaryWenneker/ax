# Ax Neural SPEC-FULL: proposed revision of F1 and F8

Status: draft, revision 1, waiting for owner approval. It does not change the approved `SPEC-FULL.md` until it is approved.

Source: owner decisions neural-002 and neural-003 (28 November 2026, `owner-decisions.md` of the full-review-fixes second pass), implemented on branch `fix/review2b-neural`. The approved F1 and F8 rows below no longer describe the code. This draft lists what would replace them.

## F1: promote measures the installed model itself

Approved text: promote re-runs the bake-off and ignores the caller booleans; it succeeds when the bake-off locked families pass with hash-v1 as winner; the embedding challenger cannot promote while `challenger_admitted()` is false.

Proposed text:

| Scenario | Test |
|---|---|
| Promote without `explicit` fails | `learning::tests::only_an_explicit_command_for_the_installed_onnx_model_is_promotable` |
| Any model id other than `onnx-minilm-l6-v2` is refused before anything is measured; registered metrics are never read as evidence | `store::tests::a_model_ax_cannot_measure_is_never_promoted`, `store::tests::nothing_is_measured_before_the_model_the_flag_and_the_registration_pass` |
| A caller `beatsBaseline` or `regressionsClear` key is refused when present at all | `dispatch::tests::promote_refuses_a_model_ax_cannot_measure_and_the_removed_claims` |
| ax runs the installed ONNX file through the embed bake-off; its checksum must equal the registered checksum | `store::tests::the_installed_model_is_promoted_only_as_the_registered_file_the_bakeoff_admits` |
| The bake-off must admit the model: paraphrase recall@3 above hash-v1 and held-out recall@3 no lower than hash-v1 | `learning::tests::promotion_needs_the_registered_file_and_a_bakeoff_admission` |
| Promote with `explicit` but a locked family failing fails: in `named_trigger`, `abstention` and `delivery_budget` the model must hit at least as many questions as hash-v1 in the same report; missing per-family evidence is a refusal | `learning::tests::an_admitted_model_that_regresses_a_locked_family_is_not_promoted`, `embed_bakeoff::tests::measured_candidates_report_hits_per_locked_family` |
| The measurement does not hold an async runtime thread | `learning::tests::the_measurement_runs_off_the_runtime_thread`, `dispatch::tests::promote_measures_the_installed_model_off_the_runtime_thread` (`neural-ort`) |
| A build without `neural-ort` refuses every promote | `learning::tests::a_build_without_the_onnx_runtime_cannot_measure_a_model` |

Why "no worse than hash-v1" and not "every question hit": an embedding ranker returns every document, so neither hash-v1 nor the ONNX model can ever abstain. "Every question hit" would refuse every model; "no worse than hash-v1" refuses a regression.

## F8: the lexical challenger is admitted on held-out questions only

Approved text: with `neural-runtime`, the challenger's paraphrase hits exceed hash-v1's, `challengerAdmitted` is true and the winner is the lexical id (`lexical_challenger_admits_on_coding_fixture`).

Proposed text:

| Scenario | Test |
|---|---|
| Admission is measured on the coding fixture with its paraphrase question replaced by `benchmarks/memory/paraphrase-held-out.json`, which uses no word of the synonym table | `bakeoff::tests::held_out_questions_use_no_word_of_the_synonym_table`, `bakeoff::tests::admission_fixture_swaps_only_the_paraphrase_questions` |
| Admission follows that measurement, in every build | `bakeoff::tests::admission_follows_the_measurement_on_held_out_paraphrase_questions` |
| Measured today: hash-v1 hits 4 of 7 held-out questions, the challenger 3 of 7, so it is not admitted; `challengerAdmitted` is false and the winner is `hash-v1` in every build | `bakeoff::tests::the_tuned_challenger_does_not_beat_hash_v1_on_held_out_questions`, `dispatch::tests::benchmark_runs_the_coding_fixture_on_a_temporary_database` |
| Search, status, models and dispatch stay on hash-v1 while the challenger is not admitted | `store::tests::search_stays_on_hash_v1_while_the_challenger_is_not_admitted` |

## Evidence

`docs/specs/full-review-fixes/evidence/pass2-neural.md`.
