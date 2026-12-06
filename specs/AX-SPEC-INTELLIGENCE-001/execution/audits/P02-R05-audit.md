# P02-R05 independent audit (architecture, security, integration)

Auditor: general-purpose subagent, separate context, same model (L5, accepted under OD-03). Read-only, no build. Audited commit `f3f09368`, scope `43614f06..f3f09368 -- crates scripts`. The auditor did not read round records, plan or evidence before concluding.

## Findings

| ID | Path (f3f09368) | Finding | Class | Blocking | Orchestrator disposition |
|---|---|---|---|---|---|
| P02-R05-F01 | provider/executor.rs:315,323–390; breaker.rs:126–139 | Half-open probe leaks when the `execute()` future is dropped mid-call; breaker stays open | P2 | before wiring | Fix in P02-C01 (RAII probe guard) |
| P02-R05-F02 | provider/config.rs:38–43,452–490 | `permit()` trusts the caller-supplied ProjectRef; omitting `id` falls back to the alias; trims key but not scope entries; ADR-008 verified mapping missing | P2 | blocks "project scope enforced" | Fix in P02-C01 (server-resolved project handle) |
| P02-R05-F03 | breaker.rs:142–160 | In-flight results after opening extend the cool-down repeatedly or close an open breaker without a probe | P3 | no | Fix in P02-C01 (generation counter) |
| P02-R05-F04 | executor.rs ~165 | `cancelled` code outside ADR-002 | P3 | no | Fixed by R04 (P02-F001); recheck at boundary |
| P02-R05-F05 | capability.rs:750–812 vs intelligence_rest.rs `status_of` | Taxonomy HTTP mapping differs from live REST (disabled 503 vs 422; budget 403 vs 409) | P3 | no | Decision recorded: reconcile when wiring (P12); live REST unchanged now |
| P02-R05-F06 | capability.rs:132–155 | Registry lacks schema ref and per-operation errors; tools/list not generated from it | P3 | no | Deviation recorded; schema generation scheduled for P12 |
| P02-R05-F07 | provider/breaker.rs | Second breaker beside ax_intelligence HealthBook | P3 | no | Decision recorded (slim build without intelligence); draft ADR-004 note for owner |
| P02-R05-F08 | capability.rs:34 | Doc says Admin never mutates; wrong for ax_offline | P4 | no | Fix in P02-C01 |
| P02-R05-F09 | executor.rs:258,331 | Instant overflow / Semaphore::new panic for in-code configs | P4 | no | Fix in P02-C01 |
| P02-R05-F10 | capability.rs ChatState | T15 review decision not recorded | P4 | no | Decision recorded in P02-C01 |
| P02-R05-F11 | site/src/content/docs/reference/mcp-server.md:76 | Names removed `GATED_BY_DESIGN` | P5 | no | Fix in P02-C01 |
| P02-R05-F12 | provider/hybrid.rs | limit 0 not clamped like `search` | P5 | no | Fix in P02-C01 |

## Checks without findings (auditor)

- Behaviour preservation: all seven derived tiers equal the removed literal lists (core 39, gated 6, policy-referenced 26, context 28, write 1, admin-mutating 8, admin 17 with the same order). Gate functions and refusal texts unchanged.
- Security: no escalation. Client tokens never get `ax:admin`. Config is restrict-only per key and fails closed on malformed input.
- Registry: 95 unique ids; schema, dispatch and remote names all registered; exit codes don't collide.
- Provider layer: additive, no new tables, `anchor_pagerank` verbatim, hybrid equals `recall_scoped`, learned never authoritative, permits released on every path.
- Compile risk: low. Runtime fragility: text-parsing coherence test thresholds, timing-based executor tests.

## Acceptance criteria (static)

| Criterion | Verdict |
|---|---|
| Independent provider activation | NOT YET VERIFIABLE (logic correct) |
| No duplicate stores | PASS (static) |
| Discovery matches implementation | PASS (static) |
| Unavailable provider does not break retrieval | PASS (static) |
| Project scope enforced | PARTIAL (F02) |
| Disabled feature unchanged | PASS (static) |

Overall: acceptable at code-review level. Not VERIFIED until the boundary build passes and F02 is fixed.
