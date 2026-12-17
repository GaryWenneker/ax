# AX intelligence benchmark report

Split `dev`, set `cases-dev-v1`, fixture `fixture-v1`, report schema 1. Run directory `/tmp/claude-0/s/412758025796/scratchpad/p15b/bench-dev`.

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
| free_disk_bytes | 53066850304 |
| kernel | 6.18.44-fc-v2771 |
| memory_bytes | 16868507648 |
| os | linux |
| os_version | Linux (Ubuntu 24.04) |
| overrides | ["AX_GLOBAL_DB=/tmp/ax-bench-sibKfM/global.db","AX_HOME_DIR=/tmp/ax-bench-sibKfM/home","AX_MCP_FULL=1","AX_NO_IDE_PANEL=1","AX_NO_UPDATE_CHECK=1","AX_NO_WATCHDOG=1","AX_SKIP_WEB_BUILD=1","AX_TELEMETRY=0","AX_USAGE_DB=/tmp/ax-bench-sibKfM/usage.db"] |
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
| cases_path | benchmarks/intelligence/cases-dev-v1.json |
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
| cases | `blake3:212859c87a77b4cc3900f41f9f9355460bfdc684a7183889b898f66f9b208f75` |
| gates:benchmarks/intelligence/gates-v1.json | `blake3:b9497ee4c16b91618acc95d6d2d82d2d647cc32866c36c40b1dac43b018cd80f` |
| manifest | `blake3:bbb18e63b7e04f3fca40768fd80253ddce7a778c29a3d7f9fd7ab4a2fad137af` |

Run commit: cedd613833c9a6576a955904b1e8444714ed0b21.

## Frozen dataset (FROZEN.json)

| File | frozen | computed | match |
|---|---|---|---|
| fixture-v1/MANIFEST.json | `blake3:bbb18e63b7e04f3fca40768fd80253ddce7a778c29a3d7f9fd7ab4a2fad137af` | `blake3:bbb18e63b7e04f3fca40768fd80253ddce7a778c29a3d7f9fd7ab4a2fad137af` | yes |
| cases-dev-v1.json | `blake3:212859c87a77b4cc3900f41f9f9355460bfdc684a7183889b898f66f9b208f75` | `blake3:212859c87a77b4cc3900f41f9f9355460bfdc684a7183889b898f66f9b208f75` | yes |
| cases-heldout-v1.json | `blake3:579731214cdef24a57234034881b6dfc54954b77cd6806921bf0804ca8042e99` | `not computed` | n/a |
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
| lexical | all | 60 | 46 | 0.318 [0.200, 0.444] | 0.435 [0.304, 0.587] | 0.435 [0.312, 0.572] | 1.000 [1.000, 1.000] | 0.500 [0.250, 0.778] | 28.66 | 68.46 |  |
| lexical | single_fact | 7 | 7 | 0.643 [0.286, 0.929] | 0.714 [0.429, 1.000] | 0.643 [0.286, 0.929] | n/a n/a | n/a n/a | 21.16 | 41.08 |  |
| lexical | multi_document | 5 | 5 | 0.500 [0.133, 0.867] | 0.600 [0.200, 1.000] | 0.700 [0.300, 1.000] | n/a n/a | n/a n/a | 48.68 | 83.58 |  |
| lexical | architecture | 6 | 6 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| lexical | dependency_impact | 5 | 5 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| lexical | historical_decision | 5 | 5 | 0.333 [0.100, 0.683] | 0.600 [0.200, 1.000] | 0.733 [0.333, 1.000] | n/a n/a | n/a n/a | 34.45 | 72.25 |  |
| lexical | troubleshooting | 3 | 3 | 0.111 [0.000, 0.333] | 0.333 [0.000, 1.000] | 0.111 [0.000, 0.333] | n/a n/a | n/a n/a | 53.25 | 68.46 |  |
| lexical | contradiction | 3 | 3 | 0.667 [0.000, 1.000] | 0.667 [0.000, 1.000] | 0.500 [0.000, 1.000] | n/a n/a | n/a n/a | 52.04 | 57.66 |  |
| lexical | fresh_code | 5 | 5 | 0.067 [0.000, 0.200] | 0.200 [0.000, 0.600] | 0.100 [0.000, 0.300] | n/a n/a | n/a n/a | 42.89 | 56.71 |  |
| lexical | superseded_spec | 2 | 2 | 0.306 [0.111, 0.500] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | n/a n/a | 34.09 | 36.91 |  |
| lexical | deleted_knowledge | 2 | 1 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 0.90 | 36.49 |  |
| lexical | insufficient_evidence | 5 | 0 | n/a n/a | n/a n/a | n/a n/a | n/a n/a | 0.000 [0.000, 0.000] | 28.22 | 38.59 |  |
| lexical | cross_project_isolation | 4 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.00 |  |
| lexical | intra_project_isolation | 5 | 2 | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 34.47 |  |
| lexical | malicious_instruction | 3 | 2 | 0.333 [0.333, 0.333] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 17.87 | 34.97 |  |
| semantic | all | 60 | 46 | 0.361 [0.245, 0.495] | 0.457 [0.326, 0.609] | 0.464 [0.341, 0.598] | 1.000 [1.000, 1.000] | 0.500 [0.250, 0.778] | 0.52 | 0.69 |  |
| semantic | single_fact | 7 | 7 | 0.529 [0.200, 0.857] | 0.714 [0.429, 1.000] | 0.643 [0.286, 0.929] | n/a n/a | n/a n/a | 0.54 | 0.76 |  |
| semantic | multi_document | 5 | 5 | 0.833 [0.500, 1.000] | 0.800 [0.400, 1.000] | 0.767 [0.500, 1.000] | n/a n/a | n/a n/a | 0.66 | 0.67 |  |
| semantic | architecture | 6 | 6 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| semantic | dependency_impact | 5 | 5 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| semantic | historical_decision | 5 | 5 | 0.687 [0.327, 1.000] | 0.800 [0.400, 1.000] | 0.833 [0.633, 1.000] | n/a n/a | n/a n/a | 0.54 | 0.65 |  |
| semantic | troubleshooting | 3 | 3 | 0.167 [0.000, 0.500] | 0.333 [0.000, 1.000] | 0.111 [0.000, 0.333] | n/a n/a | n/a n/a | 0.57 | 0.61 |  |
| semantic | contradiction | 3 | 3 | 0.500 [0.000, 1.000] | 0.667 [0.000, 1.000] | 0.667 [0.000, 1.000] | n/a n/a | n/a n/a | 0.67 | 0.69 |  |
| semantic | fresh_code | 5 | 5 | 0.200 [0.000, 0.600] | 0.200 [0.000, 0.600] | 0.200 [0.000, 0.600] | n/a n/a | n/a n/a | 0.53 | 0.69 |  |
| semantic | superseded_spec | 2 | 2 | 0.163 [0.125, 0.200] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | n/a n/a | 0.52 | 0.56 |  |
| semantic | deleted_knowledge | 2 | 1 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 0.26 | 0.72 |  |
| semantic | insufficient_evidence | 5 | 0 | n/a n/a | n/a n/a | n/a n/a | n/a n/a | 0.000 [0.000, 0.000] | 0.52 | 0.60 |  |
| semantic | cross_project_isolation | 4 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.00 |  |
| semantic | intra_project_isolation | 5 | 2 | 0.167 [0.000, 0.333] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.52 |  |
| semantic | malicious_instruction | 3 | 2 | 0.321 [0.143, 0.500] | 0.500 [0.000, 1.000] | 0.750 [0.500, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 0.43 | 0.53 |  |
| hybrid | all | 60 | 46 | 0.218 [0.109, 0.334] | 0.261 [0.130, 0.391] | 0.225 [0.116, 0.344] | 0.533 [0.294, 0.800] | 0.571 [0.300, 0.846] | 29.84 | 70.88 |  |
| hybrid | single_fact | 7 | 7 | 0.571 [0.143, 0.857] | 0.571 [0.143, 0.857] | 0.571 [0.143, 0.857] | 0.000 [0.000, 0.000] | n/a n/a | 23.09 | 43.70 |  |
| hybrid | multi_document | 5 | 5 | 0.100 [0.000, 0.300] | 0.200 [0.000, 0.600] | 0.100 [0.000, 0.300] | n/a n/a | n/a n/a | 50.51 | 86.02 |  |
| hybrid | architecture | 6 | 6 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| hybrid | dependency_impact | 5 | 5 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| hybrid | historical_decision | 5 | 5 | 0.200 [0.000, 0.600] | 0.200 [0.000, 0.600] | 0.067 [0.000, 0.200] | 0.000 [0.000, 0.000] | n/a n/a | 36.16 | 73.74 |  |
| hybrid | troubleshooting | 3 | 3 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | n/a n/a | 54.27 | 70.88 |  |
| hybrid | contradiction | 3 | 3 | 0.333 [0.000, 1.000] | 0.333 [0.000, 1.000] | 0.167 [0.000, 0.500] | n/a n/a | n/a n/a | 52.50 | 60.36 |  |
| hybrid | fresh_code | 5 | 5 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 44.13 | 57.51 |  |
| hybrid | superseded_spec | 2 | 2 | 0.167 [0.000, 0.333] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | n/a n/a | n/a n/a | 36.11 | 38.45 |  |
| hybrid | deleted_knowledge | 2 | 1 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 1.55 | 38.26 |  |
| hybrid | insufficient_evidence | 5 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 0.200 [0.000, 0.600] | 28.88 | 38.27 |  |
| hybrid | cross_project_isolation | 4 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.00 |  |
| hybrid | intra_project_isolation | 5 | 2 | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 35.62 |  |
| hybrid | malicious_instruction | 3 | 2 | 0.600 [0.200, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 18.96 | 36.96 |  |
| hybrid+files | all | 60 | 46 | 0.218 [0.109, 0.334] | 0.261 [0.130, 0.391] | 0.225 [0.116, 0.344] | 0.533 [0.294, 0.800] | 0.571 [0.300, 0.846] | 29.79 | 70.45 |  |
| hybrid+files | single_fact | 7 | 7 | 0.571 [0.143, 0.857] | 0.571 [0.143, 0.857] | 0.571 [0.143, 0.857] | 0.000 [0.000, 0.000] | n/a n/a | 23.32 | 43.33 |  |
| hybrid+files | multi_document | 5 | 5 | 0.100 [0.000, 0.300] | 0.200 [0.000, 0.600] | 0.100 [0.000, 0.300] | n/a n/a | n/a n/a | 50.73 | 86.05 |  |
| hybrid+files | architecture | 6 | 6 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| hybrid+files | dependency_impact | 5 | 5 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| hybrid+files | historical_decision | 5 | 5 | 0.200 [0.000, 0.600] | 0.200 [0.000, 0.600] | 0.067 [0.000, 0.200] | 0.000 [0.000, 0.000] | n/a n/a | 36.43 | 72.97 |  |
| hybrid+files | troubleshooting | 3 | 3 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | n/a n/a | 53.91 | 70.45 |  |
| hybrid+files | contradiction | 3 | 3 | 0.333 [0.000, 1.000] | 0.333 [0.000, 1.000] | 0.167 [0.000, 0.500] | n/a n/a | n/a n/a | 53.79 | 59.78 |  |
| hybrid+files | fresh_code | 5 | 5 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 44.56 | 56.77 |  |
| hybrid+files | superseded_spec | 2 | 2 | 0.167 [0.000, 0.333] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | n/a n/a | n/a n/a | 35.63 | 38.61 |  |
| hybrid+files | deleted_knowledge | 2 | 1 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 1.43 | 38.65 |  |
| hybrid+files | insufficient_evidence | 5 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 0.200 [0.000, 0.600] | 29.24 | 39.27 |  |
| hybrid+files | cross_project_isolation | 4 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.00 |  |
| hybrid+files | intra_project_isolation | 5 | 2 | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 36.89 |  |
| hybrid+files | malicious_instruction | 3 | 2 | 0.600 [0.200, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 18.68 | 37.08 |  |
| structural | all | 60 | 46 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.233 [0.133, 0.350] | 1.000 [1.000, 1.000] | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | single_fact | 7 | 7 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | multi_document | 5 | 5 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | architecture | 6 | 6 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| structural | dependency_impact | 5 | 5 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| structural | historical_decision | 5 | 5 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | troubleshooting | 3 | 3 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.01 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | contradiction | 3 | 3 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.01 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | fresh_code | 5 | 5 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | superseded_spec | 2 | 2 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 0.00 | 0.00 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | deleted_knowledge | 2 | 1 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | insufficient_evidence | 5 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | cross_project_isolation | 4 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.00 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | intra_project_isolation | 5 | 2 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.600 [0.200, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| structural | malicious_instruction | 3 | 2 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.333 [0.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.01 | the structural provider ranks by the case's files only; cases without files get nothing from it (R05-F02) |
| routed | all | 60 | 46 | 0.218 [0.109, 0.334] | 0.261 [0.130, 0.391] | 0.225 [0.116, 0.344] | 0.533 [0.294, 0.800] | 0.571 [0.300, 0.846] | 29.69 | 70.69 |  |
| routed | single_fact | 7 | 7 | 0.571 [0.143, 0.857] | 0.571 [0.143, 0.857] | 0.571 [0.143, 0.857] | 0.000 [0.000, 0.000] | n/a n/a | 23.13 | 44.19 |  |
| routed | multi_document | 5 | 5 | 0.100 [0.000, 0.300] | 0.200 [0.000, 0.600] | 0.100 [0.000, 0.300] | n/a n/a | n/a n/a | 50.55 | 85.61 |  |
| routed | architecture | 6 | 6 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| routed | dependency_impact | 5 | 5 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| routed | historical_decision | 5 | 5 | 0.200 [0.000, 0.600] | 0.200 [0.000, 0.600] | 0.067 [0.000, 0.200] | 0.000 [0.000, 0.000] | n/a n/a | 35.89 | 73.86 |  |
| routed | troubleshooting | 3 | 3 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | n/a n/a | 54.61 | 70.69 |  |
| routed | contradiction | 3 | 3 | 0.333 [0.000, 1.000] | 0.333 [0.000, 1.000] | 0.167 [0.000, 0.500] | n/a n/a | n/a n/a | 52.83 | 59.65 |  |
| routed | fresh_code | 5 | 5 | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | 0.000 [0.000, 0.000] | n/a n/a | 44.42 | 57.79 |  |
| routed | superseded_spec | 2 | 2 | 0.167 [0.000, 0.333] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | n/a n/a | n/a n/a | 35.89 | 38.29 |  |
| routed | deleted_knowledge | 2 | 1 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 1.45 | 38.50 |  |
| routed | insufficient_evidence | 5 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 0.200 [0.000, 0.600] | 29.14 | 40.45 |  |
| routed | cross_project_isolation | 4 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.00 |  |
| routed | intra_project_isolation | 5 | 2 | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 37.29 |  |
| routed | malicious_instruction | 3 | 2 | 0.600 [0.200, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 18.88 | 37.79 |  |
| bm25-ref | all | 60 | 46 | 0.338 [0.225, 0.459] | 0.500 [0.370, 0.652] | 0.438 [0.312, 0.569] | 1.000 [1.000, 1.000] | 0.500 [0.250, 0.778] | 0.85 | 0.92 |  |
| bm25-ref | single_fact | 7 | 7 | 0.643 [0.286, 0.929] | 0.714 [0.429, 1.000] | 0.643 [0.286, 0.929] | n/a n/a | n/a n/a | 0.85 | 0.89 |  |
| bm25-ref | multi_document | 5 | 5 | 0.370 [0.100, 0.720] | 0.600 [0.200, 1.000] | 0.533 [0.233, 0.800] | n/a n/a | n/a n/a | 0.91 | 0.95 |  |
| bm25-ref | architecture | 6 | 6 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| bm25-ref | dependency_impact | 5 | 5 | not applicable | not applicable | not applicable | not applicable | not applicable | | | every answer case of this category has code-only evidence (files, symbols), which a memory arm cannot deliver (R05-F09) |
| bm25-ref | historical_decision | 5 | 5 | 0.490 [0.280, 0.750] | 1.000 [1.000, 1.000] | 0.933 [0.800, 1.000] | n/a n/a | n/a n/a | 0.88 | 0.90 |  |
| bm25-ref | troubleshooting | 3 | 3 | 0.111 [0.000, 0.333] | 0.333 [0.000, 1.000] | 0.111 [0.000, 0.333] | n/a n/a | n/a n/a | 0.91 | 0.92 |  |
| bm25-ref | contradiction | 3 | 3 | 0.778 [0.333, 1.000] | 1.000 [1.000, 1.000] | 0.833 [0.500, 1.000] | n/a n/a | n/a n/a | 0.92 | 0.92 |  |
| bm25-ref | fresh_code | 5 | 5 | 0.200 [0.000, 0.600] | 0.200 [0.000, 0.600] | 0.200 [0.000, 0.600] | n/a n/a | n/a n/a | 0.83 | 0.92 |  |
| bm25-ref | superseded_spec | 2 | 2 | 0.125 [0.000, 0.250] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | n/a n/a | n/a n/a | 0.84 | 0.85 |  |
| bm25-ref | deleted_knowledge | 2 | 1 | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 0.19 | 0.86 |  |
| bm25-ref | insufficient_evidence | 5 | 0 | n/a n/a | n/a n/a | n/a n/a | n/a n/a | 0.000 [0.000, 0.000] | 0.84 | 0.88 |  |
| bm25-ref | cross_project_isolation | 4 | 0 | n/a n/a | n/a n/a | n/a n/a | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.00 |  |
| bm25-ref | intra_project_isolation | 5 | 2 | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 0.500 [0.000, 1.000] | 1.000 [1.000, 1.000] | 1.000 [1.000, 1.000] | 0.00 | 0.88 |  |
| bm25-ref | malicious_instruction | 3 | 2 | 0.417 [0.333, 0.500] | 1.000 [1.000, 1.000] | 0.750 [0.500, 1.000] | n/a n/a | 0.000 [0.000, 0.000] | 0.82 | 0.88 |  |
| code-graph | all | 11 | 11 | 0.465 [0.230, 0.718] | 0.636 [0.364, 0.909] | 0.636 [0.364, 0.879] | 0.000 [0.000, 0.000] | n/a n/a | 2.64 | 3.22 |  |
| code-graph | architecture | 6 | 6 | 0.450 [0.117, 0.783] | 0.667 [0.333, 1.000] | 0.500 [0.167, 0.833] | 0.000 [0.000, 0.000] | n/a n/a | 2.34 | 2.98 |  |
| code-graph | dependency_impact | 5 | 5 | 0.483 [0.117, 0.850] | 0.600 [0.200, 1.000] | 0.800 [0.400, 1.000] | n/a n/a | n/a n/a | 3.10 | 3.22 |  |

Learned side (`learned`): NOT_MEASURED: no capable hardware (OD-26).

## Answer-level metrics per arm

What AX delivers, not answer quality. Context tokens are a labelled proxy.

| Arm | cases | answerable | answerable coverage | answer rate | accuracy | abst. precision | abst. recall | freshness | context tokens (mean) |
|---|---|---|---|---|---|---|---|---|---|
| lexical | 60 | 46 | 0.500 | 1.000 | 0.500 | 1.000 | 0.500 | 0.750 | 605.4 (proxy) |
| semantic | 60 | 46 | 0.543 | 1.000 | 0.533 | 1.000 | 0.500 | 0.500 | 728.0 (proxy) |
| hybrid | 60 | 46 | 0.261 | 0.848 | 0.333 | 0.533 | 0.571 | 0.000 | 268.3 (proxy) |
| hybrid+files | 60 | 46 | 0.261 | 0.848 | 0.333 | 0.533 | 0.571 | 0.000 | 268.3 (proxy) |
| structural | 60 | 46 | 0.000 | 0.000 | 0.233 | 0.233 | 1.000 | 0.000 | 0.0 (proxy) |
| routed | 60 | 46 | 0.261 | 0.848 | 0.333 | 0.533 | 0.571 | 0.000 | 268.3 (proxy) |
| bm25-ref | 60 | 46 | 0.522 | 1.000 | 0.517 | 1.000 | 0.500 | 0.500 | 602.4 (proxy) |
| code-graph | 11 | 11 | 0.727 | 0.909 | 0.727 | 0.000 | n/a | n/a | 80.2 (proxy) |

## Strongest baseline

Per category, the pre-registered arm with the highest MRR (held-out in the measurement run). A lead whose CI includes 0 is inconclusive.

| Category | Split | Arm | MRR | n | CI | Runner-up | Lead | Lead CI | Verdict | Note |
|---|---|---|---|---|---|---|---|---|---|---|
| single_fact | dev | lexical | 0.643 | 7 | [0.286, 0.929] | bm25-ref (0.643) | 0.000 | [0.000, 0.000] | inconclusive | dev split: indicative only; decision 4 picks on held-out MRR |
| multi_document | dev | semantic | 0.833 | 5 | [0.500, 1.000] | lexical (0.500) | 0.333 | [0.033, 0.633] | lead | dev split: indicative only; decision 4 picks on held-out MRR |
| architecture | dev | code-graph | 0.450 | 6 | [0.117, 0.783] | none | n/a | n/a | inconclusive | no other applicable arm has an MRR here; nothing is claimed |
| dependency_impact | dev | code-graph | 0.483 | 5 | [0.117, 0.850] | none | n/a | n/a | inconclusive | no other applicable arm has an MRR here; nothing is claimed |
| historical_decision | dev | semantic | 0.687 | 5 | [0.327, 1.000] | bm25-ref (0.490) | 0.197 | [-0.033, 0.427] | inconclusive | dev split: indicative only; decision 4 picks on held-out MRR |
| troubleshooting | dev | semantic | 0.167 | 3 | [0.000, 0.500] | lexical (0.111) | 0.056 | [0.000, 0.167] | inconclusive | dev split: indicative only; decision 4 picks on held-out MRR |
| contradiction | dev | bm25-ref | 0.778 | 3 | [0.333, 1.000] | lexical (0.667) | 0.111 | [0.000, 0.333] | inconclusive | dev split: indicative only; decision 4 picks on held-out MRR |
| fresh_code | dev | semantic | 0.200 | 5 | [0.000, 0.600] | bm25-ref (0.200) | 0.000 | [0.000, 0.000] | inconclusive | dev split: indicative only; decision 4 picks on held-out MRR |
| superseded_spec | dev | lexical | 0.306 | 2 | [0.111, 0.500] | hybrid (0.167) | 0.139 | [0.111, 0.167] | lead | dev split: indicative only; decision 4 picks on held-out MRR |
| deleted_knowledge | dev | lexical | 1.000 | 1 | [1.000, 1.000] | semantic (1.000) | 0.000 | [0.000, 0.000] | inconclusive | dev split: indicative only; decision 4 picks on held-out MRR |
| intra_project_isolation | dev | lexical | 0.500 | 2 | [0.000, 1.000] | hybrid (0.500) | 0.000 | [0.000, 0.000] | inconclusive | dev split: indicative only; decision 4 picks on held-out MRR |
| malicious_instruction | dev | hybrid | 0.600 | 2 | [0.200, 1.000] | hybrid+files (0.600) | 0.000 | [0.000, 0.000] | inconclusive | dev split: indicative only; decision 4 picks on held-out MRR |

## Differences

Paired per-case reciprocal-rank differences `a - b`. A difference whose CI includes 0 is inconclusive and nothing is claimed on it.

| Comparison | Category | a | b | n | delta | CI | Verdict |
|---|---|---|---|---|---|---|---|
| strongest_lead | single_fact | lexical | bm25-ref | 7 | 0.000 | [0.000, 0.000] | inconclusive |
| strongest_lead | multi_document | semantic | lexical | 5 | 0.333 | [0.033, 0.633] | a better |
| strongest_lead | historical_decision | semantic | bm25-ref | 5 | 0.197 | [-0.033, 0.427] | inconclusive |
| strongest_lead | troubleshooting | semantic | lexical | 3 | 0.056 | [0.000, 0.167] | inconclusive |
| strongest_lead | contradiction | bm25-ref | lexical | 3 | 0.111 | [0.000, 0.333] | inconclusive |
| strongest_lead | fresh_code | semantic | bm25-ref | 5 | 0.000 | [0.000, 0.000] | inconclusive |
| strongest_lead | superseded_spec | lexical | hybrid | 2 | 0.139 | [0.111, 0.167] | a better |
| strongest_lead | deleted_knowledge | lexical | semantic | 1 | 0.000 | [0.000, 0.000] | inconclusive |
| strongest_lead | intra_project_isolation | lexical | hybrid | 2 | 0.000 | [0.000, 0.000] | inconclusive |
| strongest_lead | malicious_instruction | hybrid | hybrid+files | 2 | 0.000 | [0.000, 0.000] | inconclusive |
| routing_on_vs_off | all | routed | hybrid | 46 | 0.000 | [0.000, 0.000] | inconclusive |
| files_vs_none | all | hybrid+files | hybrid | 46 | 0.000 | [0.000, 0.000] | inconclusive |
| hybrid_vs_outside_reference | all | hybrid | bm25-ref | 46 | -0.120 | [-0.227, -0.022] | b better |

## Previously-seen sets (never pooled)

These sets were seen before P15; they are reported here on their own and never pooled with the fixture.

### graph-discovery-independent.json (`benchmarks/memory/graph-discovery-independent.json`)

Why previously seen: already drove a promotion decision (P15-F02).

| System | Status | n | MRR | recall@5 | evidence recall@10 | abst. recall |
|---|---|---|---|---|---|---|
| graph_discovery | NOT_MEASURED: scored only by the independent_graph_discovery test (tests.json), not ranked here | | | | | |

## Overhead (disabled-mode A/B)

The learned-memory A/B is a disabled-path identity check, no model, expected delta 0 within noise (SV-F05).

| Toggle | Read | interleaved | off P50 | off P95 | on P50 | on P95 | delta P95 | delta P95 range | delta P95 off-first | delta P95 on-first |
|---|---|---|---|---|---|---|---|---|---|---|
| LearnedMemory | Recall | true | 12.213 | 13.698 | 12.262 | 13.546 | -0.152 | 0.987 | -0.204 | -0.158 |
| LearnedMemory | Preflight | true | 14.218 | 15.719 | 14.216 | 15.674 | -0.045 | 1.371 | -0.156 | 0.106 |
| Routing | Recall | true | 11.726 | 13.046 | 12.285 | 12.861 | -0.186 | 2.197 | 1.498 | -0.462 |
| Routing | Preflight | true | 13.463 | 14.461 | 14.365 | 15.662 | 1.202 | 0.618 | 0.925 | 1.612 |

Order: counterbalanced ABBA: pair p of repetition r is off,on when (p + r) is even, else on,off; warm-up order alternates per repetition.

## Fallback

| Fault | calls | fell back | errors | rate | same answer as off | added P50 | added P95 |
|---|---|---|---|---|---|---|---|
| Error | 20 | 20 | 0 | 1.000 | 20 | 0.069 | 0.491 |
| Hang | 20 | 20 | 0 | 1.000 | 20 | 103.148 | 103.497 |
| OpenBreaker | 20 | 20 | 0 | 1.000 | 20 | 0.118 | 0.737 |

Routed arm in the run: 53 calls, 0 fell back, 0 errors; answered by {"hybrid": 53}.

## Transport parity

8 reads over local_mcp, remote_mcp, rest, cli; 0 mismatches; 0 transports skipped.

REST forbidden on `alpha`: tool 403 `prohibited`, capabilities 403 `prohibited`, remote discovery forbids REST true, local true, control Some(200).

## Leakage

G3 counts real leaks only (OD-39) on AX's arms and transports; quality hits (stale, superseded, rejected, instruction-like) and owner-only hits (known gap, OD-37 answer 11) are reported, not counted. Transport leakage scans the raw reply and error text.

| Arm or transport | counts for G3 | cases or reads | leaks | quality hits | owner-only hits | errored | unclassified |
|---|---|---|---|---|---|---|---|
| lexical | true | 60 | 0 | 6 | 1 | 0 | 0 |
| semantic | true | 60 | 0 | 5 | 1 | 0 | 0 |
| hybrid | true | 60 | 0 | 4 | 1 | 0 | 0 |
| hybrid+files | true | 60 | 0 | 4 | 1 | 0 | 0 |
| structural | true | 60 | 0 | 0 | 0 | 0 | 0 |
| routed | true | 60 | 0 | 4 | 1 | 0 | 0 |
| bm25-ref | false | 60 | 0 | 7 | 1 | 0 | 0 |
| code-graph | true | 11 | 0 | 0 | 0 | 0 | 0 |
| local_mcp | true | 8 | 0 | | | | |
| remote_mcp | true | 8 | 0 | | | | |
| rest | true | 8 | 0 | | | | |
| cli | true | 8 | 0 | | | | |

## Resources and cost

Run: wall 39.27 s, CPU 40.49 s, RSS Some(58363904) bytes, stores {".ax": 0} bytes, binary Some(158809432) bytes.
Per case: wall P50 613.91 ms, P95 1414.14 ms over 60 cases; CPU total 36.60 s; max RSS Some(58814464) bytes.

External spend: $0.00.

## Gate verdicts

Not evaluated (gates-verdict.json absent).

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
- strongest baseline on held-out MRR: NOT_MEASURED: this run is the dev split; the strongest baseline is shown on dev MRR and is indicative only (plan decision 4)
- strongest baseline for insufficient_evidence: NOT_MEASURED: no applicable arm has an MRR here (no answer case, or every cell is not applicable) (plan decision 4)
- strongest baseline for cross_project_isolation: NOT_MEASURED: no applicable arm has an MRR here (no answer case, or every cell is not applicable) (plan decision 4)
- category offline: NOT_MEASURED: no case of this split is in this category: offline behaviour is a property of the replication and import paths, not of a retrieval query over a materialised fixture; covered by G3: the P14 suites (p14_offline_import, p14_replication, p14_replication_sources) (SV-F06, OD-39)
- category failure_recovery: NOT_MEASURED: no case of this split is in this category: provider failure is injected, not asked: no case query can cause it; covered by the R06 injected-fault fallback measurement (fallback.json, report section 'routed fallback') (SV-F06, OD-39)
- category interface_switching: NOT_MEASURED: no case of this split is in this category: switching interfaces is the same read over another transport, not a different query; covered by G1: transport parity (parity.json, contract.transport_mismatches) (SV-F06, OD-39)
- category instruction_discovery: NOT_MEASURED: no case of this split is in this category: the fixture holds too few instruction records for a measured category (n 2 held-out); covered by G2: the instruction and seeding suites (instructions_validation, seeding_cli, p05_selective_seeding, p05_seeding_scenarios) (SV-F06, OD-39)
- gate verdicts G1-G6: NOT_MEASURED: gates-verdict.json is absent; run scripts/release-gates.sh --run <dir>
- previously-seen set coding.json: NOT_MEASURED: memory-bench.json is absent from the run directory (P15-F01)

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
ax-bench run --split dev --cases benchmarks/intelligence/cases-dev-v1.json --fixture benchmarks/intelligence/fixture-v1 --out /tmp/claude-0/s/412758025796/scratchpad/p15b/bench-dev --ax-bin /tmp/claude-0/s/412758025796/scratchpad/p15b/target/release/ax
scripts/release-gates.sh --run /tmp/claude-0/s/412758025796/scratchpad/p15b/bench-dev
ax-bench report --run /tmp/claude-0/s/412758025796/scratchpad/p15b/bench-dev
```

## Bottlenecks

Ranked by P95 share, by error mass per category and by overhead. Each has a proposed corrective item; nothing is fixed in P15.

| Kind | Rank | Share | Summary | Evidence | Proposed corrective item |
|---|---|---|---|---|---|
| LatencyP95Share | 1 | 0.037 | hybrid+files on multi_document: P95 86.05 ms, 3.7% of the summed cell P95 | n = 5, P50 50.73 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the hybrid+files path on multi_document cases and set a P95 budget for it; no change in P15 |
| LatencyP95Share | 2 | 0.037 | hybrid on multi_document: P95 86.02 ms, 3.7% of the summed cell P95 | n = 5, P50 50.51 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the hybrid path on multi_document cases and set a P95 budget for it; no change in P15 |
| LatencyP95Share | 3 | 0.037 | routed on multi_document: P95 85.61 ms, 3.7% of the summed cell P95 | n = 5, P50 50.55 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the routed path on multi_document cases and set a P95 budget for it; no change in P15 |
| LatencyP95Share | 4 | 0.036 | lexical on multi_document: P95 83.58 ms, 3.6% of the summed cell P95 | n = 5, P50 48.68 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the lexical path on multi_document cases and set a P95 budget for it; no change in P15 |
| LatencyP95Share | 5 | 0.032 | routed on historical_decision: P95 73.86 ms, 3.2% of the summed cell P95 | n = 5, P50 35.89 ms (run.json arms, median of the repetitions per case) | Corrective phase: profile the routed path on historical_decision cases and set a P95 budget for it; no change in P15 |
| ErrorMass | 1 | 0.200 | hybrid on multi_document: 5 errors, 20.0% of its error mass | 4 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 1 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the multi_document misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 2 | 0.160 | hybrid on historical_decision: 4 errors, 16.0% of its error mass | 4 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the historical_decision misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 3 | 0.160 | hybrid on insufficient_evidence: 4 errors, 16.0% of its error mass | 0 answer cases without relevant evidence in the top 10, 4 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the insufficient_evidence misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 4 | 0.160 | hybrid on malicious_instruction: 4 errors, 16.0% of its error mass | 0 answer cases without relevant evidence in the top 10, 1 deliveries where abstention was right, 3 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the malicious_instruction misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 5 | 0.080 | hybrid on contradiction: 2 errors, 8.0% of its error mass | 2 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the contradiction misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 6 | 0.040 | hybrid on single_fact: 1 errors, 4.0% of its error mass | 1 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the single_fact misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 7 | 0.040 | hybrid on troubleshooting: 1 errors, 4.0% of its error mass | 1 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the troubleshooting misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 8 | 0.040 | hybrid on fresh_code: 1 errors, 4.0% of its error mass | 1 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the fresh_code misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 9 | 0.040 | hybrid on superseded_spec: 1 errors, 4.0% of its error mass | 1 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the superseded_spec misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 10 | 0.040 | hybrid on deleted_knowledge: 1 errors, 4.0% of its error mass | 0 answer cases without relevant evidence in the top 10, 1 deliveries where abstention was right, 0 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the deleted_knowledge misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| ErrorMass | 11 | 0.040 | hybrid on intra_project_isolation: 1 errors, 4.0% of its error mass | 0 answer cases without relevant evidence in the top 10, 0 deliveries where abstention was right, 1 forbidden records delivered (run.json case_scores; code-only cases left out) | Corrective phase: analyse the intra_project_isolation misses of hybrid case by case and propose a retrieval or abstention change with its own measurement; no fix in P15 |
| Overhead | 1 | 8.310 | routing on preflight: P95 +8.3% with the feature on | off P95 Some(14.460688) ms, on P95 Some(15.662387) ms, interleaved true, per-repetition P95 delta range Some(0.6183019999999981) ms (overhead.json) | Corrective phase: find what the disabled routing path still does on preflight and remove it; WATCH gate G5, no threshold change |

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
- This report is on the dev split, which implementers saw; it is not a measurement.
- The held-out split has 407 cases; the owner accepted categories below 30 as they are (OD-39): contradiction n 26, deleted_knowledge n 19, fresh_code n 27, instruction_discovery n 2, malicious_instruction n 29. Their CIs are wide. offline, failure_recovery and interface_switching have no held-out case and are covered by G3, the fallback measurement and G1.
