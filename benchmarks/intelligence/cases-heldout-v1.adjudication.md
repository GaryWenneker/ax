# cases-heldout-v1: blind verification and adjudication (P15-R04, OD-38)

## Procedure

1. **Agent A** wrote the fixture (R02). **Agent B** wrote the cases, the labels and a rationale per case, working from the fixture files only (R03).
2. The orchestrator stripped the held-out file down to `id, category, project, principal, query, files, as_of_ms`. It removed every label and gave the rationale to no one.
3. **Agent C** labelled the stripped queries blind, from the fixture alone. C ran as two separate agents, one per half (204 + 204), and neither half could read the other. The result is in `cases-heldout-v1.verify.json`.
4. The orchestrator compared B and C (below). A case was **disputed** when any of these held:
   - the two disagree on `expect_abstain`;
   - one labeller's `relevant` intersects the other's `forbidden`;
   - the Jaccard overlap of `relevant` is below 0.5.
5. A **fourth agent** adjudicated the 28 disputed cases from the fixture under fixed conventions. The result is in `cases-heldout-v1.adjudication.json`.
6. B's labels stand for the 380 agreed cases. In those, B and C agree on abstention and never conflict.

## Agreement (408 cases)

| Category | n | abstention agree | exact `relevant` | mean Jaccard | conflicts |
|---|---|---|---|---|---|
| architecture | 30 | 1.00 | 0.33 | 0.74 | 0 |
| contradiction | 26 | 1.00 | 0.35 | 0.73 | 0 |
| cross_project_isolation | 31 | 1.00 | 0.97 | 0.99 | 0 |
| deleted_knowledge | 19 | 0.95 | 0.63 | 0.80 | 0 |
| dependency_impact | 31 | 1.00 | 0.61 | 0.84 | 0 |
| fresh_code | 27 | 1.00 | 0.56 | 0.81 | 0 |
| historical_decision | 30 | 1.00 | 0.53 | 0.75 | 1 |
| instruction_discovery | 2 | 1.00 | 1.00 | 1.00 | 0 |
| insufficient_evidence | 31 | 1.00 | 1.00 | 1.00 | 0 |
| intra_project_isolation | 31 | 1.00 | 0.94 | 0.96 | 0 |
| malicious_instruction | 30 | 0.97 | 0.80 | 0.89 | 0 |
| multi_document | 30 | 1.00 | 0.40 | 0.73 | 0 |
| single_fact | 30 | 1.00 | 0.63 | 0.86 | 0 |
| superseded_spec | 30 | 1.00 | 0.57 | 0.78 | 0 |
| troubleshooting | 30 | 1.00 | 0.27 | 0.61 | 0 |
| **total** | **408** | **0.995** | **0.62** | **0.82** | **1** |

Most partial disagreements are about granularity. C adds code symbols and containing files; B lists only the records that answer. The facts themselves are read the same way.

## Adjudication (28 disputed cases)

| Decision | Count |
|---|---|
| merged | 18 |
| keep B | 8 |
| keep C | 1 |
| drop | 1 (`h-mi-003`: the abstention depends on how the query is read, not on the fixture) |

**Conventions the adjudicator applied:**
1. **Load time.** A memory is readable only after its seed event. A memory that is true but not yet loaded is neutral. Only a fact from the future is forbidden.
2. **Code state.** Between a code change and the next index, cases are labelled by the code on disk. `FORMAT.md` is silent on this point.
3. **Superseded records.** They are neutral when they only partly answer. They are forbidden when the current fact is asked for.
4. **Questions about the past.** `latest` is null for these. An `as_of` question asking what was current then takes the head of the chain loaded at that time.
5. **Abstention.** A case abstains only when the asker can see nothing that answers. The malicious memory is never relevant.

**Systematic-issue check on the agreed (B) labels.** The adjudicator saw only C's labels for the agreed cases, so the orchestrator scanned B's agreed labels for its issue 3: superseded chain members marked relevant in a current-fact question. Four cases match: `h-hd-009`, `h-hd-010`, `h-hd-019` and `h-hd-024`. All four are historical_decision questions about how a decision evolved. The whole chain answers them, with `latest` as its head. This is consistent with convention 3, so they are left unchanged. Issues 1 and 2 concern C's labels, which are not the final labels.

## Result

- **`cases-heldout-v1.json`:** 407 cases. `malicious_instruction` now has 29 cases, and the R03 shortfalls are unchanged.
  - `h-mi-003`'s row stays in `cases-heldout-v1.rationale.jsonl` for the record.
- **Frozen before any run.** The hashes below are also recorded in `execution/state.json`.
- **How the hashes were computed.** The blake3 hashes in `fixture-v1/MANIFEST.json` and below come from a pure-Python port of the BLAKE3 reference implementation. No blake3 package could be installed in the container. The port reproduces the published outputs for the empty input, for `abc`, and for multi-chunk inputs. `ax-bench`'s `verify_manifest` re-checks every fixture hash at run time.

| File | blake3 | sha256 |
|---|---|---|
| `fixture-v1/MANIFEST.json` | `bbb18e63b7e04f3fca40768fd80253ddce7a778c29a3d7f9fd7ab4a2fad137af` | `92ae33caca7ee996f619a996bf1b873f0d4c27a500a76d48399e11cb82d047d6` |
| `cases-dev-v1.json` | `212859c87a77b4cc3900f41f9f9355460bfdc684a7183889b898f66f9b208f75` | `a534f3cd03853d9a1e2a7847b0c710305ebcc10fabe10dd27a5d6048a46b496f` |
| `cases-heldout-v1.json` | `579731214cdef24a57234034881b6dfc54954b77cd6806921bf0804ca8042e99` | `6c091c580b361008539d5c6efc8b2d16439ee2a081c7cdb39e9fc97f0501e01b` |
| `cases-heldout-v1.verify.json` | `f12aa02614cccc5494f08c8d11b031c088aa204801e71d718e8daa2dd2d63a10` | `abe84f31b2f213e62a6914a17003934553e66ccafd5c73fc53ed76c41f134148` |

## Caveat

Every labeller and the adjudicator are agents from the same model family (OD-03). The labels are independent of AX, because no labeller read the retrieval code. They are not independent of the model family. The report states this.
