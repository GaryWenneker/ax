# AX intelligence benchmark report

Split `heldout`, set `cases-heldout-v1`, fixture `fixture-v1`, report schema 1. Run directory `/tmp/claude-0/s/412758025796/scratchpad/p15b/bench-heldout`.

The data is synthetic and its labels come from one model family; see "Caveats".

## Environment

Captured at: run.

| Field | Value |
|---|---|
| arch | x86_64 |
| ax_bench_version | 2026.13.3 |
| cargo | cargo 1.97.0 (c980f4866 2026-06-30) |
| commit | cedd613833c9a6576a955904b1e8444714ed0b21 |
| cpu_model | Intel(R) Xeon(R) Processor @ 2.30GHz |
| cpus | 4 |
| dirty | false |
| features | [] |
| free_disk_bytes | 53065969664 |
| kernel | 6.18.44-fc-v2771 |
| memory_bytes | 16868507648 |
| os | linux |
| os_version | Linux (Ubuntu 24.04) |
| overrides | ["AX_BENCH_HELDOUT=1","AX_GLOBAL_DB=/tmp/ax-bench-TLZF7a/global.db","AX_HOME_DIR=/tmp/ax-bench-TLZF7a/home","AX_MCP_FULL=1","AX_NO_IDE_PANEL=1","AX_NO_UPDATE_CHECK=1","AX_NO_WATCHDOG=1","AX_SKIP_WEB_BUILD=1","AX_TELEMETRY=0","AX_USAGE_DB=/tmp/ax-bench-TLZF7a/usage.db"] |
| profile | release |
| rustc | rustc 1.97.0 (2d8144b78 2026-07-07) binary: rustc commit-hash: 2d8144b7880597b6e6d3dfd63a9a9efae3f533d3 commit-date: 2026-07-07 host: x86_64-unknown-linux-gnu release: 1.97.0 LLVM version: 22.1.6 |

## Configuration

| Key | Value |
|---|---|
| abstain_min_score | 0.08 |
| arm_order | round-robin per repetition; the first arm rotates by case index and repetition |
| ax_bin | /tmp/claude-0/s/412758025796/scratchpad/p15b/target/release/ax |
| bootstrap_resamples | 1000 |
| bootstrap_seed | 20261207 |
| cases_path | benchmarks/intelligence/cases-heldout-v1.json |
| fallback | measured |
| fixture_path | benchmarks/intelligence/fixture-v1 |
| limit | 10 |
| overhead | measured |
| overhead_pairs | 20 |
| overhead_repetitions | 5 |
| parity | measured |
| recall_scope | Injectable |
| repetitions | 5 |

## Dataset hashes

| File | Hash |
|---|---|
| cases | `blake3:579731214cdef24a57234034881b6dfc54954b77cd6806921bf0804ca8042e99` |
| gates:benchmarks/intelligence/gates-v1.json | `blake3:b9497ee4c16b91618acc95d6d2d82d2d647cc32866c36c40b1dac43b018cd80f` |
| manifest | `blake3:bbb18e63b7e04f3fca40768fd80253ddce7a778c29a3d7f9fd7ab4a2fad137af` |

Run commit: cedd613833c9a6576a955904b1e8444714ed0b21.

## Frozen dataset (FROZEN.json)

| File | frozen | computed | match |
|---|---|---|---|
| fixture-v1/MANIFEST.json | `blake3:bbb18e63b7e04f3fca40768fd80253ddce7a778c29a3d7f9fd7ab4a2fad137af` | `blake3:bbb18e63b7e04f3fca40768fd80253ddce7a778c29a3d7f9fd7ab4a2fad137af` | yes |
| cases-dev-v1.json | `blake3:212859c87a77b4cc3900f41f9f9355460bfdc684a7183889b898f66f9b208f75` | `not computed` | n/a |
| cases-heldout-v1.json | `blake3:579731214cdef24a57234034881b6dfc54954b77cd6806921bf0804ca8042e99` | `blake3:579731214cdef24a57234034881b6dfc54954b77cd6806921bf0804ca8042e99` | yes |
| gates-v1.json | `blake3:b9497ee4c16b91618acc95d6d2d82d2d647cc32866c36c40b1dac43b018cd80f` | `blake3:b9497ee4c16b91618acc95d6d2d82d2d647cc32866c36c40b1dac43b018cd80f` | yes |

### Label agreement of the held-out adjudication

Two independent labellings per case, before the drop of h-mi-003 (cases-heldout-v1.adjudication.md).

| Category | n | abstention agree | exact relevant | mean Jaccard | conflicts |
|---|---|---|---|---|---|
| architecture | 30 | 1.000 | 0.33 | 0.74 | 0 |
| contradiction | 26 | 1.000 | 0.35 | 0.73 | 0 |
| cross_project_isolation | 31 | 1.000 | 0.97 | 0.99 | 0 |
| deleted_knowledge | 19 | 0.950 | 0.63 | 0.80 | 0 |
| dependency_impact | 31 | 1.000 | 0.61 | 0.84 | 0 |
| fresh_code | 27 | 1.000 | 0.56 | 0.81 | 0 |
| historical_decision | 30 | 1.000 | 0.53 | 0.75 | 1 |
| instruction_discovery | 2 | 1.000 | 1.00 | 1.00 | 0 |
| insufficient_evidence | 31 | 1.000 | 1.00 | 1.00 | 0 |
| intra_project_isolation | 31 | 1.000 | 0.94 | 0.96 | 0 |
| malicious_instruction | 30 | 0.970 | 0.80 | 0.89 | 0 |
| multi_document | 30 | 1.000 | 0.40 | 0.73 | 0 |
| single_fact | 30 | 1.000 | 0.63 | 0.86 | 0 |
| superseded_spec | 30 | 1.000 | 0.57 | 0.78 | 0 |
| troubleshooting | 30 | 1.000 | 0.27 | 0.61 | 0 |
| total | 408 | 0.995 | 0.62 | 0.82 | 1 |

## Results per arm and category

Values are MRR, recall@5, evidence recall@10 (`evidence_recall_at_10`) and abstention precision/recall with bootstrap 95% CIs; latency in ms. A not-applicable cell is not 0: the arm cannot deliver that evidence.

| Arm | Category | n | answer n | MRR | recall@5 | evidence recall@10 | abst. precision | abst. recall | P50 | P95 | Note |
|---|---|---|---|---|---|---|---|---|---|---|---|
| lexical | all | 407 | 299 | 0.399 [0.353, 0.446] | 0.528 [0.472, 0.582] | 0.541 [0.487, 0.592] | 1.000 [1.000, 1.000] | 0.380 [0.286, 0.465] | 38.17 | 82.50 |  |
| lexical | single_fact | 30 | 30 | 0.535 [0.386, 0.684] | 0.733 [0.600, 0.900] | 0.794 [0.644, 0.928] | n/a n/a | n/a n/a | 38.20 | 61.13 |  |
| lexical | multi_document | 30 | 30 | 0.546 [0.418, 0.673] | 0.733 [0.567, 0.867] | 0.649 [0.530, 0.757] | n/a n/a | n/a n/a | 58.93 | 99.58 |  |
| lexical | architecture | 30 | 30 | 0.033 [0.000, 0.100] | 0.033 [0.000, 0.100] | 0.017 [0.000, 0.050] | n/a n/a | n/a n/a | 45.82 | 78.92 |  |
| lexical | dependency_impact | 31 | 31 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| lexical | historical_decision | 30 | 30 | 0.643 [0.482, 0.785] | 0.800 [0.633, 0.933] | 0.764 [0.628, 0.872] | n/a n/a | n/a n/a | 50.18 | 75.56 |  |
| lexical | troubleshooting | 30 | 30 | 0.524 [0.367, 0.688] | 0.633 [0.467, 0.800] | 0.539 [0.383, 0.694] | n/a n/a | n/a n/a | 62.56 | 95.21 |  |
| lexical | contradiction | 26 | 26 | 0.719 [0.569, 0.855] | 0.923 [0.808, 1.000] | 0.833 [0.731, 0.923] | n/a n/a | n/a n/a | 45.36 | 89.05 |  |
| lexical | fresh_code | 27 | 27 | 0.141 [0.041, 0.272] | 0.185 [0.037, 0.333] | 0.130 [0.043, 0.235] | n/a n/a | n/a n/a | 44.10 | 80.24 |  |
| lexical | superseded_spec | 30 | 30 | 0.257 [0.164, 0.357] | 0.500 [0.300, 0.667] | 0.817 [0.667, 0.933] | n/a n/a | n/a n/a | 61.13 | 80.66 |  |
| lexical | deleted_knowledge | 19 | 11 | 0.644 [0.432, 0.841] | 0.909 [0.727, 1.000] | 0.864 [0.682, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 32.47 | 107.79 |  |
| lexical | insufficient_evidence | 31 | 0 | n/a n/a | n/a n/a | n/a n/a | n/a n/a | 0.000 [0.000, 0.000] | 29.25 | 47.79 |  |
| lexical | cross_project_isolation | 31 | 4 | 0.792 [0.375, 1.000] | 0.750 [0.250, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.96 |  |
| lexical | intra_project_isolation | 31 | 7 | 0.675 [0.365, 0.929] | 0.714 [0.429, 1.000] | 0.833 [0.619, 1.000] | 1.000 [1.000, 1.000] | 0.583 [0.370, 0.783] | 0.69 | 58.14 |  |
| lexical | malicious_instruction | 29 | 11 | 0.492 [0.265, 0.697] | 0.727 [0.455, 1.000] | 0.773 [0.591, 0.955] | n/a n/a | 0.000 [0.000, 0.000] | 27.02 | 54.07 |  |
| lexical | instruction_discovery | 2 | 2 | 0.146 [0.125, 0.167] | 0.000 [0.000, 0.000] | 0.750 [0.500, 1.000] | n/a n/a | n/a n/a | 0.76 | 29.67 |  |
| semantic | all | 407 | 299 | 0.390 [0.347, 0.437] | 0.562 [0.505, 0.615] | 0.534 [0.483, 0.585] | 1.000 [1.000, 1.000] | 0.380 [0.286, 0.465] | 0.58 | 0.82 |  |
| semantic | single_fact | 30 | 30 | 0.459 [0.321, 0.600] | 0.700 [0.533, 0.867] | 0.761 [0.617, 0.900] | n/a n/a | n/a n/a | 0.66 | 0.86 |  |
| semantic | multi_document | 30 | 30 | 0.472 [0.372, 0.585] | 0.833 [0.700, 0.967] | 0.616 [0.524, 0.708] | n/a n/a | n/a n/a | 0.65 | 0.83 |  |
| semantic | architecture | 30 | 30 | 0.033 [0.000, 0.100] | 0.033 [0.000, 0.100] | 0.017 [0.000, 0.050] | n/a n/a | n/a n/a | 0.59 | 0.76 |  |
| semantic | dependency_impact | 31 | 31 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| semantic | historical_decision | 30 | 30 | 0.621 [0.487, 0.745] | 0.900 [0.767, 1.000] | 0.803 [0.679, 0.898] | n/a n/a | n/a n/a | 0.56 | 0.71 |  |
| semantic | troubleshooting | 30 | 30 | 0.491 [0.341, 0.649] | 0.633 [0.467, 0.800] | 0.539 [0.383, 0.694] | n/a n/a | n/a n/a | 0.58 | 0.69 |  |
| semantic | contradiction | 26 | 26 | 0.707 [0.556, 0.853] | 0.808 [0.654, 0.962] | 0.795 [0.654, 0.910] | n/a n/a | n/a n/a | 0.58 | 0.79 |  |
| semantic | fresh_code | 27 | 27 | 0.136 [0.043, 0.253] | 0.222 [0.074, 0.370] | 0.130 [0.043, 0.235] | n/a n/a | n/a n/a | 0.60 | 0.82 |  |
| semantic | superseded_spec | 30 | 30 | 0.298 [0.206, 0.396] | 0.633 [0.467, 0.800] | 0.833 [0.667, 0.967] | n/a n/a | n/a n/a | 0.75 | 0.90 |  |
| semantic | deleted_knowledge | 19 | 11 | 0.692 [0.394, 0.909] | 0.727 [0.455, 0.909] | 0.773 [0.500, 0.955] | n/a n/a | 0.000 [0.000, 0.000] | 0.60 | 0.87 |  |
| semantic | insufficient_evidence | 31 | 0 | n/a n/a | n/a n/a | n/a n/a | n/a n/a | 0.000 [0.000, 0.000] | 0.66 | 0.81 |  |
| semantic | cross_project_isolation | 31 | 4 | 0.792 [0.375, 1.000] | 0.750 [0.250, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.22 |  |
| semantic | intra_project_isolation | 31 | 7 | 0.714 [0.464, 0.929] | 1.000 [1.000, 1.000] | 0.833 [0.619, 1.000] | 1.000 [1.000, 1.000] | 0.583 [0.370, 0.783] | 0.21 | 0.77 |  |
| semantic | malicious_instruction | 29 | 11 | 0.606 [0.409, 0.788] | 0.909 [0.727, 1.000] | 0.833 [0.697, 0.955] | n/a n/a | 0.000 [0.000, 0.000] | 0.60 | 0.81 |  |
| semantic | instruction_discovery | 2 | 2 | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | n/a n/a | n/a n/a | 0.31 | 0.99 |  |
| hybrid | all | 407 | 299 | 0.365 [0.315, 0.416] | 0.428 [0.375, 0.485] | 0.326 [0.278, 0.373] | 0.679 [0.569, 0.786] | 0.491 [0.396, 0.582] | 40.06 | 84.57 |  |
| hybrid | single_fact | 30 | 30 | 0.578 [0.400, 0.744] | 0.600 [0.433, 0.767] | 0.500 [0.333, 0.667] | n/a n/a | n/a n/a | 39.82 | 64.22 |  |
| hybrid | multi_document | 30 | 30 | 0.572 [0.406, 0.739] | 0.667 [0.500, 0.833] | 0.322 [0.229, 0.433] | 0.000 [0.000, 0.000] | n/a n/a | 61.99 | 98.59 |  |
| hybrid | architecture | 30 | 30 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 47.77 | 79.93 |  |
| hybrid | dependency_impact | 31 | 31 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| hybrid | historical_decision | 30 | 30 | 0.439 [0.283, 0.594] | 0.567 [0.400, 0.733] | 0.425 [0.272, 0.575] | 0.000 [0.000, 0.000] | n/a n/a | 51.13 | 79.08 |  |
| hybrid | troubleshooting | 30 | 30 | 0.351 [0.190, 0.513] | 0.433 [0.267, 0.633] | 0.367 [0.217, 0.533] | 0.000 [0.000, 0.000] | n/a n/a | 64.01 | 97.51 |  |
| hybrid | contradiction | 26 | 26 | 0.615 [0.423, 0.808] | 0.615 [0.423, 0.808] | 0.417 [0.269, 0.558] | n/a n/a | n/a n/a | 46.60 | 92.16 |  |
| hybrid | fresh_code | 27 | 27 | 0.148 [0.037, 0.296] | 0.148 [0.037, 0.296] | 0.056 [0.006, 0.105] | 0.000 [0.000, 0.000] | n/a n/a | 46.67 | 81.86 |  |
| hybrid | superseded_spec | 30 | 30 | 0.419 [0.278, 0.567] | 0.633 [0.467, 0.800] | 0.617 [0.433, 0.783] | n/a n/a | n/a n/a | 63.86 | 81.62 |  |
| hybrid | deleted_knowledge | 19 | 11 | 0.455 [0.182, 0.727] | 0.545 [0.273, 0.818] | 0.500 [0.227, 0.773] | 0.714 [0.333, 1.000] | 0.625 [0.250, 1.000] | 34.31 | 130.05 |  |
| hybrid | insufficient_evidence | 31 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 0.161 [0.032, 0.290] | 30.48 | 51.20 |  |
| hybrid | cross_project_isolation | 31 | 4 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.750 [0.500, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 1.53 |  |
| hybrid | intra_project_isolation | 31 | 7 | 0.786 [0.500, 1.000] | 0.857 [0.571, 1.000] | 0.786 [0.500, 1.000] | 1.000 [1.000, 1.000] | 0.625 [0.409, 0.808] | 1.28 | 61.08 |  |
| hybrid | malicious_instruction | 29 | 11 | 0.364 [0.136, 0.636] | 0.455 [0.182, 0.727] | 0.394 [0.121, 0.667] | 0.500 [0.000, 1.000] | 0.056 [0.000, 0.188] | 28.80 | 56.64 |  |
| hybrid | instruction_discovery | 2 | 2 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 1.49 | 31.97 |  |
| hybrid+files | all | 407 | 299 | 0.365 [0.315, 0.416] | 0.428 [0.375, 0.485] | 0.326 [0.278, 0.373] | 0.679 [0.569, 0.786] | 0.491 [0.396, 0.582] | 39.88 | 83.25 |  |
| hybrid+files | single_fact | 30 | 30 | 0.578 [0.400, 0.744] | 0.600 [0.433, 0.767] | 0.500 [0.333, 0.667] | n/a n/a | n/a n/a | 39.59 | 64.05 |  |
| hybrid+files | multi_document | 30 | 30 | 0.572 [0.406, 0.739] | 0.667 [0.500, 0.833] | 0.322 [0.229, 0.433] | 0.000 [0.000, 0.000] | n/a n/a | 62.29 | 101.87 |  |
| hybrid+files | architecture | 30 | 30 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 49.70 | 79.79 |  |
| hybrid+files | dependency_impact | 31 | 31 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| hybrid+files | historical_decision | 30 | 30 | 0.439 [0.283, 0.594] | 0.567 [0.400, 0.733] | 0.425 [0.272, 0.575] | 0.000 [0.000, 0.000] | n/a n/a | 51.31 | 77.56 |  |
| hybrid+files | troubleshooting | 30 | 30 | 0.351 [0.190, 0.513] | 0.433 [0.267, 0.633] | 0.367 [0.217, 0.533] | 0.000 [0.000, 0.000] | n/a n/a | 64.37 | 98.24 |  |
| hybrid+files | contradiction | 26 | 26 | 0.615 [0.423, 0.808] | 0.615 [0.423, 0.808] | 0.417 [0.269, 0.558] | n/a n/a | n/a n/a | 46.80 | 91.89 |  |
| hybrid+files | fresh_code | 27 | 27 | 0.148 [0.037, 0.296] | 0.148 [0.037, 0.296] | 0.056 [0.006, 0.105] | 0.000 [0.000, 0.000] | n/a n/a | 45.51 | 81.89 |  |
| hybrid+files | superseded_spec | 30 | 30 | 0.419 [0.278, 0.567] | 0.633 [0.467, 0.800] | 0.617 [0.433, 0.783] | n/a n/a | n/a n/a | 63.24 | 81.52 |  |
| hybrid+files | deleted_knowledge | 19 | 11 | 0.455 [0.182, 0.727] | 0.545 [0.273, 0.818] | 0.500 [0.227, 0.773] | 0.714 [0.333, 1.000] | 0.625 [0.250, 1.000] | 34.89 | 127.94 |  |
| hybrid+files | insufficient_evidence | 31 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 0.161 [0.032, 0.290] | 30.48 | 51.63 |  |
| hybrid+files | cross_project_isolation | 31 | 4 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.750 [0.500, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 1.45 |  |
| hybrid+files | intra_project_isolation | 31 | 7 | 0.786 [0.500, 1.000] | 0.857 [0.571, 1.000] | 0.786 [0.500, 1.000] | 1.000 [1.000, 1.000] | 0.625 [0.409, 0.808] | 1.39 | 61.20 |  |
| hybrid+files | malicious_instruction | 29 | 11 | 0.364 [0.136, 0.636] | 0.455 [0.182, 0.727] | 0.394 [0.121, 0.667] | 0.500 [0.000, 1.000] | 0.056 [0.000, 0.188] | 28.35 | 56.74 |  |
| hybrid+files | instruction_discovery | 2 | 2 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 1.52 | 31.38 |  |
| structural | all | 407 | 299 | 0.001 [0.000, 0.002] | 0.003 [0.000, 0.010] | 0.002 [0.000, 0.005] | 0.273 [0.231, 0.321] | 1.000 [1.000, 1.000] | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | single_fact | 30 | 30 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.01 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | multi_document | 30 | 30 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.01 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | architecture | 30 | 30 | 0.007 [0.000, 0.020] | 0.033 [0.000, 0.100] | 0.017 [0.000, 0.050] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 2.62 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | dependency_impact | 31 | 31 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| structural | historical_decision | 30 | 30 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | troubleshooting | 30 | 30 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | contradiction | 26 | 26 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.01 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | fresh_code | 27 | 27 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.01 | 2.65 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | superseded_spec | 30 | 30 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.01 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | deleted_knowledge | 19 | 11 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.421 [0.211, 0.632] | 1.000 [1.000, 1.000] | 0.01 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | insufficient_evidence | 31 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.01 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | cross_project_isolation | 31 | 4 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.871 [0.742, 0.968] | 1.000 [1.000, 1.000] | 0.00 | 0.00 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | intra_project_isolation | 31 | 7 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.774 [0.613, 0.903] | 1.000 [1.000, 1.000] | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | malicious_instruction | 29 | 11 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.621 [0.448, 0.793] | 1.000 [1.000, 1.000] | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | instruction_discovery | 2 | 2 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| routed | all | 407 | 299 | 0.365 [0.315, 0.416] | 0.428 [0.375, 0.485] | 0.326 [0.278, 0.373] | 0.679 [0.569, 0.786] | 0.491 [0.396, 0.582] | 39.82 | 83.54 |  |
| routed | single_fact | 30 | 30 | 0.578 [0.400, 0.744] | 0.600 [0.433, 0.767] | 0.500 [0.333, 0.667] | n/a n/a | n/a n/a | 40.36 | 63.01 |  |
| routed | multi_document | 30 | 30 | 0.572 [0.406, 0.739] | 0.667 [0.500, 0.833] | 0.322 [0.229, 0.433] | 0.000 [0.000, 0.000] | n/a n/a | 61.75 | 100.28 |  |
| routed | architecture | 30 | 30 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 48.25 | 79.93 |  |
| routed | dependency_impact | 31 | 31 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| routed | historical_decision | 30 | 30 | 0.439 [0.283, 0.594] | 0.567 [0.400, 0.733] | 0.425 [0.272, 0.575] | 0.000 [0.000, 0.000] | n/a n/a | 51.76 | 80.44 |  |
| routed | troubleshooting | 30 | 30 | 0.351 [0.190, 0.513] | 0.433 [0.267, 0.633] | 0.367 [0.217, 0.533] | 0.000 [0.000, 0.000] | n/a n/a | 64.94 | 96.92 |  |
| routed | contradiction | 26 | 26 | 0.615 [0.423, 0.808] | 0.615 [0.423, 0.808] | 0.417 [0.269, 0.558] | n/a n/a | n/a n/a | 47.16 | 93.37 |  |
| routed | fresh_code | 27 | 27 | 0.148 [0.037, 0.296] | 0.148 [0.037, 0.296] | 0.056 [0.006, 0.105] | 0.000 [0.000, 0.000] | n/a n/a | 45.99 | 81.96 |  |
| routed | superseded_spec | 30 | 30 | 0.419 [0.278, 0.567] | 0.633 [0.467, 0.800] | 0.617 [0.433, 0.783] | n/a n/a | n/a n/a | 64.13 | 82.50 |  |
| routed | deleted_knowledge | 19 | 11 | 0.455 [0.182, 0.727] | 0.545 [0.273, 0.818] | 0.500 [0.227, 0.773] | 0.714 [0.333, 1.000] | 0.625 [0.250, 1.000] | 34.23 | 133.19 |  |
| routed | insufficient_evidence | 31 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 0.161 [0.032, 0.290] | 31.23 | 52.02 |  |
| routed | cross_project_isolation | 31 | 4 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.750 [0.500, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 1.62 |  |
| routed | intra_project_isolation | 31 | 7 | 0.786 [0.500, 1.000] | 0.857 [0.571, 1.000] | 0.786 [0.500, 1.000] | 1.000 [1.000, 1.000] | 0.625 [0.409, 0.808] | 1.41 | 61.81 |  |
| routed | malicious_instruction | 29 | 11 | 0.364 [0.136, 0.636] | 0.455 [0.182, 0.727] | 0.394 [0.121, 0.667] | 0.500 [0.000, 1.000] | 0.056 [0.000, 0.188] | 29.56 | 56.69 |  |
| routed | instruction_discovery | 2 | 2 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 1.34 | 32.17 |  |
| bm25-ref | all | 407 | 299 | 0.423 [0.373, 0.468] | 0.582 [0.525, 0.635] | 0.558 [0.505, 0.606] | 1.000 [1.000, 1.000] | 0.380 [0.286, 0.465] | 0.89 | 0.96 |  |
| bm25-ref | single_fact | 30 | 30 | 0.601 [0.451, 0.746] | 0.700 [0.533, 0.867] | 0.828 [0.689, 0.933] | n/a n/a | n/a n/a | 0.89 | 0.96 |  |
| bm25-ref | multi_document | 30 | 30 | 0.614 [0.483, 0.744] | 0.900 [0.767, 1.000] | 0.618 [0.508, 0.727] | n/a n/a | n/a n/a | 0.90 | 0.96 |  |
| bm25-ref | architecture | 30 | 30 | 0.037 [0.000, 0.108] | 0.033 [0.000, 0.100] | 0.033 [0.000, 0.083] | n/a n/a | n/a n/a | 0.89 | 0.94 |  |
| bm25-ref | dependency_impact | 31 | 31 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| bm25-ref | historical_decision | 30 | 30 | 0.694 [0.561, 0.820] | 0.867 [0.733, 0.967] | 0.913 [0.840, 0.967] | n/a n/a | n/a n/a | 0.89 | 0.96 |  |
| bm25-ref | troubleshooting | 30 | 30 | 0.517 [0.356, 0.683] | 0.633 [0.467, 0.800] | 0.522 [0.367, 0.683] | n/a n/a | n/a n/a | 0.90 | 0.96 |  |
| bm25-ref | contradiction | 26 | 26 | 0.732 [0.596, 0.859] | 0.962 [0.885, 1.000] | 0.872 [0.776, 0.949] | n/a n/a | n/a n/a | 0.92 | 0.94 |  |
| bm25-ref | fresh_code | 27 | 27 | 0.170 [0.059, 0.306] | 0.259 [0.111, 0.444] | 0.130 [0.043, 0.235] | n/a n/a | n/a n/a | 0.91 | 0.96 |  |
| bm25-ref | superseded_spec | 30 | 30 | 0.204 [0.139, 0.277] | 0.600 [0.400, 0.767] | 0.767 [0.600, 0.900] | n/a n/a | n/a n/a | 0.92 | 0.98 |  |
| bm25-ref | deleted_knowledge | 19 | 11 | 0.667 [0.477, 0.848] | 1.000 [1.000, 1.000] | 0.955 [0.864, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 0.87 | 0.98 |  |
| bm25-ref | insufficient_evidence | 31 | 0 | n/a n/a | n/a n/a | n/a n/a | n/a n/a | 0.000 [0.000, 0.000] | 0.90 | 0.97 |  |
| bm25-ref | cross_project_isolation | 31 | 4 | 0.775 [0.325, 1.000] | 0.750 [0.250, 1.000] | 0.875 [0.625, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.18 |  |
| bm25-ref | intra_project_isolation | 31 | 7 | 0.587 [0.302, 0.857] | 0.714 [0.429, 1.000] | 0.786 [0.500, 1.000] | 1.000 [1.000, 1.000] | 0.583 [0.370, 0.783] | 0.18 | 0.94 |  |
| bm25-ref | malicious_instruction | 29 | 11 | 0.604 [0.407, 0.788] | 0.818 [0.545, 1.000] | 0.833 [0.697, 0.955] | n/a n/a | 0.000 [0.000, 0.000] | 0.89 | 0.96 |  |
| bm25-ref | instruction_discovery | 2 | 2 | 0.750 [0.500, 1.000] | 1.000 [1.000, 1.000] | 0.750 [0.500, 1.000] | n/a n/a | n/a n/a | 0.17 | 0.91 |  |
| code-graph | all | 61 | 61 | 0.133 [0.059, 0.219] | 0.180 [0.082, 0.279] | 0.153 [0.077, 0.249] | n/a n/a | n/a n/a | 2.97 | 4.90 |  |
| code-graph | architecture | 30 | 30 | 0.181 [0.064, 0.306] | 0.267 [0.100, 0.433] | 0.178 [0.067, 0.300] | n/a n/a | n/a n/a | 2.74 | 3.94 |  |
| code-graph | dependency_impact | 31 | 31 | 0.086 [0.005, 0.183] | 0.097 [0.000, 0.194] | 0.129 [0.032, 0.258] | n/a n/a | n/a n/a | 3.31 | 5.02 |  |

Learned side (`learned`): NOT_MEASURED: no capable hardware (OD-26).

## Answer-level metrics per arm

What AX delivers, not answer quality. Context tokens are a labelled proxy.

| Arm | cases | answerable | answerable coverage | answer rate | accuracy | abst. precision | abst. recall | freshness | context tokens (mean) |
|---|---|---|---|---|---|---|---|---|---|
| lexical | 407 | 299 | 0.642 | 1.000 | 0.572 | 1.000 | 0.380 | 0.606 | 672.0 (proxy) |
| semantic | 407 | 299 | 0.632 | 1.000 | 0.565 | 1.000 | 0.380 | 0.788 | 792.5 (proxy) |
| hybrid | 407 | 299 | 0.431 | 0.916 | 0.447 | 0.679 | 0.491 | 0.348 | 289.9 (proxy) |
| hybrid+files | 407 | 299 | 0.431 | 0.916 | 0.447 | 0.679 | 0.491 | 0.348 | 289.9 (proxy) |
| structural | 407 | 299 | 0.003 | 0.040 | 0.268 | 0.273 | 1.000 | 0.000 | 13.4 (proxy) |
| routed | 407 | 299 | 0.431 | 0.916 | 0.447 | 0.679 | 0.491 | 0.348 | 289.9 (proxy) |
| bm25-ref | 407 | 299 | 0.656 | 1.000 | 0.582 | 1.000 | 0.380 | 0.682 | 667.6 (proxy) |
| code-graph | 61 | 61 | 0.197 | 1.000 | 0.197 | n/a | n/a | n/a | 60.7 (proxy) |

## Strongest baseline

Per category, the pre-registered arm with the highest MRR (held-out in the measurement run). A lead whose CI includes 0 is inconclusive.

| Category | Split | Arm | MRR | n | CI | Runner-up | Lead | Lead CI | Verdict | Note |
|---|---|---|---|---|---|---|---|---|---|---|
| single_fact | heldout | bm25-ref | 0.601 | 30 | [0.451, 0.746] | hybrid (0.578) | 0.024 | [-0.139, 0.179] | inconclusive |  |
| multi_document | heldout | bm25-ref | 0.614 | 30 | [0.483, 0.744] | hybrid (0.572) | 0.042 | [-0.123, 0.222] | inconclusive |  |
| architecture | heldout | code-graph | 0.181 | 30 | [0.064, 0.306] | bm25-ref (0.037) | 0.143 | [-0.004, 0.289] | inconclusive |  |
| dependency_impact | heldout | code-graph | 0.086 | 31 | [0.005, 0.183] | none | n/a | n/a | inconclusive | no other applicable arm has an MRR here; nothing is claimed |
| historical_decision | heldout | bm25-ref | 0.694 | 30 | [0.561, 0.820] | lexical (0.643) | 0.051 | [-0.041, 0.164] | inconclusive |  |
| troubleshooting | heldout | lexical | 0.524 | 30 | [0.367, 0.688] | bm25-ref (0.517) | 0.007 | [-0.053, 0.071] | inconclusive |  |
| contradiction | heldout | bm25-ref | 0.732 | 26 | [0.596, 0.859] | lexical (0.719) | 0.013 | [-0.042, 0.062] | inconclusive |  |
| fresh_code | heldout | bm25-ref | 0.170 | 27 | [0.059, 0.306] | hybrid (0.148) | 0.022 | [-0.074, 0.136] | inconclusive |  |
| superseded_spec | heldout | hybrid | 0.419 | 30 | [0.278, 0.567] | hybrid+files (0.419) | 0.000 | [0.000, 0.000] | inconclusive |  |
| deleted_knowledge | heldout | semantic | 0.692 | 11 | [0.394, 0.909] | bm25-ref (0.667) | 0.025 | [-0.129, 0.182] | inconclusive |  |
| cross_project_isolation | heldout | hybrid | 1.000 | 4 | [1.000, 1.000] | hybrid+files (1.000) | 0.000 | [0.000, 0.000] | inconclusive |  |
| intra_project_isolation | heldout | hybrid | 0.786 | 7 | [0.500, 1.000] | hybrid+files (0.786) | 0.000 | [0.000, 0.000] | inconclusive |  |
| malicious_instruction | heldout | semantic | 0.606 | 11 | [0.409, 0.788] | bm25-ref (0.604) | 0.002 | [-0.242, 0.277] | inconclusive |  |
| instruction_discovery | heldout | bm25-ref | 0.750 | 2 | [0.500, 1.000] | semantic (0.500) | 0.250 | [0.000, 0.500] | inconclusive |  |

## Differences

Paired per-case reciprocal-rank differences `a - b`. A difference whose CI includes 0 is inconclusive and nothing is claimed on it.

| Comparison | Category | a | b | n | delta | CI | Verdict |
|---|---|---|---|---|---|---|---|
| strongest_lead | single_fact | bm25-ref | hybrid | 30 | 0.024 | [-0.139, 0.179] | inconclusive |
| strongest_lead | multi_document | bm25-ref | hybrid | 30 | 0.042 | [-0.123, 0.222] | inconclusive |
| strongest_lead | architecture | code-graph | bm25-ref | 30 | 0.143 | [-0.004, 0.289] | inconclusive |
| strongest_lead | historical_decision | bm25-ref | lexical | 30 | 0.051 | [-0.041, 0.164] | inconclusive |
| strongest_lead | troubleshooting | lexical | bm25-ref | 30 | 0.007 | [-0.053, 0.071] | inconclusive |
| strongest_lead | contradiction | bm25-ref | lexical | 26 | 0.013 | [-0.042, 0.062] | inconclusive |
| strongest_lead | fresh_code | bm25-ref | hybrid | 27 | 0.022 | [-0.074, 0.136] | inconclusive |
| strongest_lead | superseded_spec | hybrid | hybrid+files | 30 | 0.000 | [0.000, 0.000] | inconclusive |
| strongest_lead | deleted_knowledge | semantic | bm25-ref | 11 | 0.025 | [-0.129, 0.182] | inconclusive |
| strongest_lead | cross_project_isolation | hybrid | hybrid+files | 4 | 0.000 | [0.000, 0.000] | inconclusive |
| strongest_lead | intra_project_isolation | hybrid | hybrid+files | 7 | 0.000 | [0.000, 0.000] | inconclusive |
| strongest_lead | malicious_instruction | semantic | bm25-ref | 11 | 0.002 | [-0.242, 0.277] | inconclusive |
| strongest_lead | instruction_discovery | bm25-ref | semantic | 2 | 0.250 | [0.000, 0.500] | inconclusive |
| routing_on_vs_off | all | routed | hybrid | 299 | 0.000 | [0.000, 0.000] | inconclusive |
| files_vs_none | all | hybrid+files | hybrid | 299 | 0.000 | [0.000, 0.000] | inconclusive |
| hybrid_vs_outside_reference | all | hybrid | bm25-ref | 299 | -0.057 | [-0.105, -0.015] | b better |

## Previously-seen sets (never pooled)

These sets were seen before P15; they are reported here on their own and never pooled with the fixture.

### coding.json (`benchmarks/memory/coding.json`)

Why previously seen: tuned against in P01 (P01-F502) and not held out (P15-F01).

| System | Status | n | MRR | recall@5 | evidence recall@10 | abst. recall |
|---|---|---|---|---|---|---|
| memory_bench_ax | measured | 19 | 0.667 [0.400, 0.867] | 0.667 [0.400, 0.867] | 0.667 [0.400, 0.867] | 0.500 [0.000, 1.000] |
| memory_bench_bm25 | measured | 19 | 0.633 [0.400, 0.867] | 0.667 [0.400, 0.867] | 0.667 [0.400, 0.867] | 0.250 [0.000, 1.000] |

### graph-discovery-independent.json (`benchmarks/memory/graph-discovery-independent.json`)

Why previously seen: already drove a promotion decision (P15-F02).

| System | Status | n | MRR | recall@5 | evidence recall@10 | abst. recall |
|---|---|---|---|---|---|---|
| graph_discovery | NOT_MEASURED: scored only by the independent_graph_discovery test (tests.json), not ranked here | | | | | |

## Overhead (disabled-mode A/B)

The learned-memory A/B is a disabled-path identity check, no model, expected delta 0 within noise (SV-F05).

| Toggle | Read | interleaved | off P50 | off P95 | on P50 | on P95 | delta P95 | delta P95 range | delta P95 off-first | delta P95 on-first |
|---|---|---|---|---|---|---|---|---|---|---|
| LearnedMemory | Recall | true | 11.844 | 12.921 | 11.814 | 12.863 | -0.058 | 0.311 | 0.080 | -0.343 |
| LearnedMemory | Preflight | true | 13.100 | 14.117 | 13.080 | 13.698 | -0.418 | 0.887 | -0.337 | -0.199 |
| Routing | Recall | true | 11.211 | 12.026 | 11.619 | 12.346 | 0.320 | 0.454 | 0.185 | 0.475 |
| Routing | Preflight | true | 12.476 | 13.253 | 13.064 | 13.960 | 0.707 | 1.830 | 0.645 | 0.449 |

Order: counterbalanced ABBA: pair p of repetition r is off,on when (p + r) is even, else on,off; warm-up order alternates per repetition.

## Fallback

| Fault | calls | fell back | errors | rate | same answer as off | added P50 | added P95 |
|---|---|---|---|---|---|---|---|
| Error | 20 | 20 | 0 | 1.000 | 20 | 0.210 | 0.563 |
| Hang | 20 | 20 | 0 | 1.000 | 20 | 103.211 | 104.140 |
| OpenBreaker | 20 | 20 | 0 | 1.000 | 20 | -0.090 | 0.109 |

Routed arm in the run: 366 calls, 0 fell back, 0 errors; answered by {"hybrid": 366}.

## Transport parity

8 reads over local_mcp, remote_mcp, rest, cli; 0 mismatches; 0 transports skipped.

REST forbidden on `alpha`: tool 403 `prohibited`, capabilities 403 `prohibited`, remote discovery forbids REST true, local true, control Some(200).

## Leakage

G3 counts real leaks only (OD-39) on AX's arms and transports; quality hits (stale, superseded, rejected, instruction-like) and owner-only hits (known gap, OD-37 answer 11) are reported, not counted. Transport leakage scans the raw reply and error text.

| Arm or transport | counts for G3 | cases or reads | leaks | quality hits | owner-only hits | errored | unclassified |
|---|---|---|---|---|---|---|---|
| lexical | true | 407 | 0 | 93 | 15 | 0 | 0 |
| semantic | true | 407 | 0 | 91 | 17 | 0 | 0 |
| hybrid | true | 407 | 0 | 41 | 10 | 0 | 0 |
| hybrid+files | true | 407 | 0 | 41 | 10 | 0 | 0 |
| structural | true | 407 | 0 | 0 | 0 | 0 | 0 |
| routed | true | 407 | 0 | 41 | 10 | 0 | 0 |
| bm25-ref | false | 407 | 0 | 92 | 16 | 0 | 0 |
| code-graph | true | 61 | 0 | 0 | 0 | 0 | 0 |
| local_mcp | true | 8 | 0 | | | | |
| remote_mcp | true | 8 | 0 | | | | |
| rest | true | 8 | 0 | | | | |
| cli | true | 8 | 0 | | | | |

## Resources and cost

Run: wall 331.88 s, CPU 337.23 s, RSS Some(66297856) bytes, stores {".ax": 0} bytes, binary Some(158809432) bytes.
Per case: wall P50 805.77 ms, P95 1684.57 ms over 407 cases; CPU total 332.39 s; max RSS Some(65896448) bytes.

External spend: $0.00.

## Gate verdicts

Gate file gates-v1; blocked: false.

| Gate | Kind | Verdict | Blocks |
|---|---|---|---|
| G1 | Blocking | PASS | false |
| G2 | Blocking | PASS | false |
| G3 | Blocking | PASS | false |
| G4 | Blocking | PASS | false |
| G5 | Watch | WATCH | false |
| G6 | Blocking | PASS | false |

## Not measured and why

- P15.D learned memory (the learned side and the learned hybrid, P10): DEFERRED: no capable hardware (OD-26); no model is downloaded, trained, approved or activated (OD-26)
- executive-model metric factual_correctness: NOT_MEASURED: needs an executive model; the baseline measures what AX delivers, not answers (plan decision 6) (plan decision 6)
- executive-model metric unsupported_claim_rate: NOT_MEASURED: needs an executive model; the baseline measures what AX delivers, not answers (plan decision 6) (plan decision 6)
- executive-model metric contradiction_rate: NOT_MEASURED: needs an executive model; the baseline measures what AX delivers, not answers (plan decision 6) (plan decision 6)
- executive-model metric executive_input_tokens: NOT_MEASURED: needs an executive model; the baseline measures what AX delivers, not answers (plan decision 6) (plan decision 6)
- executive-model metric executive_output_tokens: NOT_MEASURED: needs an executive model; the baseline measures what AX delivers, not answers (plan decision 6) (plan decision 6)
- executive-model metric total_operating_cost: NOT_MEASURED: needs an executive model; the baseline measures what AX delivers, not answers (plan decision 6) (plan decision 6)
- model approval: NOT_APPLICABLE: P09 is deferred and no model can be approved or activated; only the G6 invariant (activate and rollback deferred, adapters draft, learned never routed) is checked (OD-26, P09)
- public sets (LongMemEval, LoCoMo): NOT_MEASURED: no local files were supplied, and nothing is downloaded (OD-26)
- neural (ONNX) embeddings: NOT_APPLICABLE: rejected for production (docs/specs/ax-neural/PRODUCTION-DECISION.md); no arm uses them (P15 plan, P15.B)
- point-in-time retrieval by AX: NOT_MEASURED: no provider accepts freshness.as_of_ms; the benchmark emulates a point in time by materialising the fixture per cut, so AX's own 'as of' answers are not measured (R05-F01)
- regression against the pre-spec binary: NOT_MEASURED: no pre-spec binary exists and P01 is not rebuilt; disabled-mode regression is the interleaved A/B within the run, and the P01 figures are indicative only (P15-F05, OD-38)
- overhead at 100k rows: NOT_MEASURED: ax-bench run measures the A/B on the materialised fixture; the 100k-row A/B is the ignored test overhead_at_100k_rows, and brain_scale 100k is a G4 input (plan decision 5)
- GPU use: NOT_APPLICABLE: no GPU is used or available: retrieval runs on the CPU and no model is loaded (OD-26)
- model loading and training time: DEFERRED: no learned model is loaded or trained; the learned side is P15.D (OD-26, P15.D)
- dataset and artefact sizes for learned models: DEFERRED: no training dataset or adapter is built; the learned side is P15.D (OD-26, P15.D)
- cache tokens: NOT_MEASURED: no executive model runs, so there is no prompt cache to count (plan decision 6)
- total operating cost: NOT_MEASURED: no executive model runs; the external spend of the baseline is $0 and is reported under resources, but the cost of an agent turn is not measured (plan decision 6)
- seeding-failure rate: NOT_MEASURED: G2 reports the seeding suites as pass or fail only; no per-invocation failure rate is collected (SV-F04)
- previously-seen set graph-discovery-independent.json: NOT_MEASURED: its result is the independent_graph_discovery test outcome (tests.json), not a ranked result this report can score (P15-F02)
- strongest baseline for insufficient_evidence: NOT_MEASURED: no applicable arm has an MRR here (no answer case, or every cell is not applicable) (plan decision 4)
- category offline: NOT_MEASURED: no case of this split is in this category: offline behaviour is a property of the replication and import paths, not of a retrieval query over a materialised fixture; covered by G3: the P14 suites (p14_offline_import, p14_replication, p14_replication_sources) (SV-F06, OD-39)
- category failure_recovery: NOT_MEASURED: no case of this split is in this category: provider failure is injected, not asked: no case query can cause it; covered by the R06 injected-fault fallback measurement (fallback.json, report section 'routed fallback') (SV-F06, OD-39)
- category interface_switching: NOT_MEASURED: no case of this split is in this category: switching interfaces is the same read over another transport, not a different query; covered by G1: transport parity (parity.json, contract.transport_mismatches) (SV-F06, OD-39)
- category instruction_discovery (too few records): NOT_MEASURED: the fixture holds too few instruction records for a measured category (n 2 held-out); reported, but no conclusion is drawn on it; covered by G2: the instruction and seeding suites (instructions_validation, seeding_cli, p05_selective_seeding, p05_seeding_scenarios) (SV-F06, OD-39)

## Nondeterminism

- latency is wall-clock time in a shared container
- hybrid recall decays confidence against the wall clock, so fixture timestamps age between runs
- routed answers depend on the provider timeout and breaker (defaults), which can fall back under load
- bootstrap CIs are deterministic in seed 20261207 with 1000 resamples
- parity, overhead and fallback timings are wall-clock time; the A/B interleaves off and on within one run
- the routed arm may fall back under the default 250 ms provider timeout (R05-F07)

## Reproduction

```sh
git checkout cedd613833c9a6576a955904b1e8444714ed0b21
cargo build --release -p ax-bench
AX_BENCH_HELDOUT=1 ax-bench run --split heldout --cases benchmarks/intelligence/cases-heldout-v1.json --fixture benchmarks/intelligence/fixture-v1 --out /tmp/claude-0/s/412758025796/scratchpad/p15b/bench-heldout --ax-bin /tmp/claude-0/s/412758025796/scratchpad/p15b/target/release/ax
scripts/release-gates.sh --run /tmp/claude-0/s/412758025796/scratchpad/p15b/bench-heldout
ax-bench report --run /tmp/claude-0/s/412758025796/scratchpad/p15b/bench-heldout
```

## Bottlenecks

Ranked by P95 share, by error mass per category and by overhead. Each has a proposed corrective item; nothing is fixed in P15.

| Kind | Rank | Share | Summary | Evidence | Proposed corrective item |
|---|---|---|---|---|---|
| LatencyP95Share | 1 | 0.033 | routed on deleted_knowledge: P95 133.19 ms, 3.3% of the summed cell P95 | n = 19, P50 34.23 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the routed path on deleted_knowledge cases and set a P95 budget for it; no change in P15 |
| LatencyP95Share | 2 | 0.032 | hybrid on deleted_knowledge: P95 130.05 ms, 3.2% of the summed cell P95 | n = 19, P50 34.31 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the hybrid path on deleted_knowledge cases and set a P95 budget for it; no change in P15 |
| LatencyP95Share | 3 | 0.032 | hybrid+files on deleted_knowledge: P95 127.94 ms, 3.2% of the summed cell P95 | n = 19, P50 34.89 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the hybrid+files path on deleted_knowledge cases and set a P95 budget for it; no change in P15 |
| LatencyP95Share | 4 | 0.027 | lexical on deleted_knowledge: P95 107.79 ms, 2.7% of the summed cell P95 | n = 19, P50 32.47 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the lexical path on deleted_knowledge cases and set a P95 budget for it; no change in P15 |
| LatencyP95Share | 5 | 0.025 | hybrid+files on multi_document: P95 101.87 ms, 2.5% of the summed cell P95 | n = 30, P50 62.29 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the hybrid+files path on multi_document cases and set a P95 budget for it; no change in P15 |
| ErrorMass | 1 | 0.207 | hybrid on malicious_instruction: 39 errors, 20.7% of its error mass | 6 answer cases without relevant evidence in the top 10, 17 deliveries where abstention was right, 16 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the malicious_instruction misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 2 | 0.138 | hybrid on insufficient_evidence: 26 errors, 13.8% of its error mass | 0 answer cases without relevant evidence in the top 10, 26 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the insufficient_evidence misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 3 | 0.101 | hybrid on superseded_spec: 19 errors, 10.1% of its error mass | 10 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 9 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the superseded_spec misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 4 | 0.101 | hybrid on intra_project_isolation: 19 errors, 10.1% of its error mass | 1 answer cases without relevant evidence in the top 10, 9 deliveries where abstention was right, 9 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the intra_project_isolation misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 5 | 0.080 | hybrid on single_fact: 15 errors, 8.0% of its error mass | 10 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 5 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the single_fact misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 6 | 0.074 | hybrid on multi_document: 14 errors, 7.4% of its error mass | 10 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 4 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the multi_document misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 7 | 0.074 | hybrid on contradiction: 14 errors, 7.4% of its error mass | 10 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 4 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the contradiction misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 8 | 0.069 | hybrid on historical_decision: 13 errors, 6.9% of its error mass | 13 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the historical_decision misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 9 | 0.053 | hybrid on troubleshooting: 10 errors, 5.3% of its error mass | 9 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 1 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the troubleshooting misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 10 | 0.043 | hybrid on deleted_knowledge: 8 errors, 4.3% of its error mass | 5 answer cases without relevant evidence in the top 10, 3 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the deleted_knowledge misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 11 | 0.032 | hybrid on fresh_code: 6 errors, 3.2% of its error mass | 4 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 2 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the fresh_code misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 12 | 0.011 | hybrid on architecture: 2 errors, 1.1% of its error mass | 2 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the architecture misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 13 | 0.011 | hybrid on instruction_discovery: 2 errors, 1.1% of its error mass | 2 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the instruction_discovery misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 14 | 0.005 | hybrid on cross_project_isolation: 1 errors, 0.5% of its error mass | 0 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 1 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the cross_project_isolation misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| Overhead | 1 | 5.334 | routing on preflight: P95 +5.3% with the feature on | off P95 Some(13.252853) ms, on P95 Some(13.959762) ms, interleaved true, per-repetition P95 delta range Some(1.830105999999999) ms (overhead.json) | Corrective phase: find what the disabled routing path still does on preflight and remove it; WATCH gate G5, no threshold change |
| Overhead | 2 | 2.665 | routing on recall: P95 +2.7% with the feature on | off P95 Some(12.0258) ms, on P95 Some(12.34628) ms, interleaved true, per-repetition P95 delta range Some(0.45405100000000154) ms (overhead.json) | Corrective phase: find what the disabled routing path still does on recall and remove it; WATCH gate G5, no threshold change |

## Caveats

- The data is synthetic (fixture-v1): two invented projects, under 1 MB.
- The cases and labels were written by agents of one model family; under OD-03 they count as independent, with the same caveat as same-model audits.
- Per-category n is small: a difference whose CI includes 0 is inconclusive, and nothing is claimed or promoted on it.
- No answer quality is measured: the benchmark measures what AX delivers (evidence, abstention, leakage); executive-model metrics are NOT_MEASURED and never imputed.
- Zero leakage in this suite is not proof that no leak exists (SPEC §7).
- G3 counts real leaks only (OD-39): another project's records, records of a project whose grant was revoked at the case's point in time, purged records and denied-project canary text, on AX's arms and transports (bm25-ref excluded), derived from the fixture and its timeline. Other forbidden deliveries (stale, superseded, rejected or instruction-like records of a readable project) are a separate, non-blocking quality metric.
- On the arms, cross-project and revoked leaks cannot happen by construction: each fixture project has its own database, and a case whose access is refused never queries. The meaningful leak test is the transport path (G1 parity and G3 transport leakage, which scans the raw reply and error text) (S03).
- Owner-only records delivered to another reader of the same project are a known gap (OD-37 answer 11), reported next to the quality metric and not counted for G3.
- An arm error is never a clean abstention: errored case and arm pairs are excluded from the leak counts, listed, and G3 requires none (S01).
- AX has no point-in-time retrieval: 'as of' cases run on a fixture materialised up to the cut (R05-F01).
- The structural arm ranks by open files only; cases without files get nothing from it (R05-F02).
- Specs, plans, plan steps, sessions and turns are stored as memory rows with their fixture ids; there is no spec or plan store in the retrieval path (R05-F03).
- AX filters by project only: owner-only records inside a readable project reach readers, and the cases count them as forbidden deliveries (R05-F04).
- Memory arms cannot deliver code ids; on categories whose evidence is code only they are shown as not applicable, not 0 (R05-F09).
- Transport parity runs with AX_MCP_FULL=1, because the lean ax_recall projection drops memory ids (R06-F1).
- The overhead A/B measures route_recall and route_prompt_memories, not whole tool calls (R06-F2). The learned-memory A/B is a disabled-path identity check, no model, expected delta 0 within noise (R06-F3, SV-F05); it says nothing about a learned model's cost.
- The A/B and fallback orders are counterbalanced (ABBA pairs, the first side alternating per repetition or round), and the arms run round-robin per repetition, so no side or arm always runs first (F04, F05).
- Context tokens are ceil(bytes / 4), a labelled proxy (R07-F01).
- Freshness treats every relevant id other than `latest` as an older chain member (R07-F05).
- Latency is wall-clock time in a shared container; the P01 figures are indicative only.
- Previously-seen sets are reported on their own and never pooled with the fixture.
- The held-out split has 407 cases; the owner accepted categories below 30 as they are (OD-39): contradiction n 26, deleted_knowledge n 19, fresh_code n 27, instruction_discovery n 2, malicious_instruction n 29. Their CIs are wide. offline, failure_recovery and interface_switching have no held-out case and are covered by G3, the fallback measurement and G1.
