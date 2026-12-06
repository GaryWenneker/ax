# P01.H: dependency map, traceability and proposed spec amendments

Task: AX-SPEC-INTELLIGENCE-001/P01/H, round P01-R03. Role: orchestrator. Base `a7a5a83`. Completed in corrective round P01-C01-R01 after audit P01-R04 (P01-F804). Date 2026-12-06.

This document proposes changes as a **draft**. `SPEC.md` is not edited; amendments wait for the owner.

## Dependency map (verified against repository findings)

```text
P00 ─► P01 ─► [ADR-000 owner decision: feat/ax-intelligence]
                 │
                 ▼
               P02 (registry ADR-001, errors ADR-002, provider ADR-004, identity ADR-008)
                 ├─► P03 ─► P04 ─► P05            (seeding/parity track: independent of MeMo)
                 │           └──────► P12 core parity ─► P13 seeding admin
                 └─► P06 (ADR-005) ─► P07 ─► P08 ─► feasibility gate
                                                   ├─ pass ─► P09 (ADR-006) ─► P10 ─► P11 ─► P12 learned ops ─► P13 LM admin
                                                   └─ fail ─► defer P09–P11 learned scope
                 P04 + P12 ─► P14 (P09 for model parts) ─► P15 ─► P16
```

Critical path for value that does not depend on MeMo: P02 → P03 → P04 → P05 → P12 (core) → P14 (transport/replication) → P15 → P16.

## Requirement → step → evidence

| Requirement (spec) | Steps | P01 evidence | Gaps / findings |
|---|---|---|---|
| 0.1 no duplicate subsystems | all | P01-A-B, ADR-000, ADR-006 | F101, F102 |
| 0.1 slim stays light | P02.C, P08.A, P16.C | P01-A-B feature matrix | F110, F111 |
| 0.1 learned memory advisory | P02.C, P10 | ADR-004, ADR-005 | F103 |
| 0.1 isolation | P06.F, P14.A | threat T1 | F105, F106 |
| 3 single capability definition | P02.A/B, P03.A | P01-C | F201, F208, F212 |
| 3 MCP/CLI/REST parity | P03, P04, P12 | P01-C parity matrix | F202, F205, F210 |
| 3 error states distinct | P02.B | ADR-002 | F203 |
| 3 idempotent writes | P04.E | P01-C offline | F206 |
| 3 preference order configurable | P04.B | P01-C | F207 |
| 3 selective seeding | P05 | P01-D | F301, F302, F309, F312 |
| 3 generated instructions | P03 | P01-D | F305, F306, F209 |
| 3 internal governance not imposed on customers | P03.F | ADR-010 | F308 |
| 5.3 lifecycle and registry | P09 | ADR-006 | F102, F107 |
| 6.1 runtime/hardware | P08 | P01-E, ADR-009 | F402–F404, F406, F409 |
| 6.2 config | P02.G | ADR-007 | F108 |
| 7 baselines | P01.F, P15 | P01-F protocol | F501–F503 |
| 1.7 persistent evidence | P00.F | EVIDENCE.md | P00-R02 audit |
| 0.1 opt-in; no silent transfer; external training/inference off | P02.G, P06.F, P08.F, P14.B | threat T2, ADR-009 | F407 |
| 0.1 forbidden interfaces never tried; no circumvention | P04.A/C | P01-C (`transport.rs:569` `Permissions` skip; refusal stops the chain) | F207 |
| 0.1 preserve agent/session/turn IDs across transports and offline | P04.D, P12.F, P14.F | P01-C offline section | F205, F206 |
| 0.1 release channels, GitHub-hosted CI, no SignPath/self-hosted | P16.D | P00 workflow inventory | — |
| 0.1 agent instructions versioned, with mappings | P03, P05.F | P01-D | F303, F304, F313 |
| 3 admin permission-controlled on every transport | P02.B, P12.D, P14.A | threat T8, T15 | F204, F212 |
| 3 essential bootstrap (CLI discovery outside PATH, REST base URL/auth) | P03.D/E, P03.G | P01-C (`ax-installer/src/ax_command.rs`) | F202, F806 |
| 3 protect the offline queue; current policy at sync | P04.F/G, P14.F | threat T12 | F314, F801 |
| 3 sync original identities/timestamps; reconcile duplicates | P04.G | P01-C (dedupe by event id) | F206 |
| 3 Learned Memory instructions only when enabled/permitted | P05.D | P01-D | F307, F211 |
| 3 safe removal of AX-managed artifacts only | P05.F/G, P16.F | P01-D | F303 |
| 3 verify actual vendor instruction locations | P05.E/H | P01-D vendor matrix | F310, F311 |
| 3 CI release invariant (definition, mappings, instructions, tests) | P15.G | ADR-001 | F201, F210 |
| 3 instruction channel integrity | P03, P05.F, P14.A | threat T13 | F802 |
| 0.1 build/test only at phase boundaries; rebase every round; Pink Gate paused | all phases | `.agents/rules/development-orchestration.mdc`, `state.json` | — |
| 0.1 backward compatibility; disabled feature unchanged | P02.H, P10, P12, P15.E | ADR-004, ADR-005 (existing behaviour unchanged) | F103 |
| 3 offline storage only under policy; never claim unproven persistence | P04.F/G | P01-C offline section; ax `AX: UNPERSISTED` convention | F801 |
| 3 document integrations needing manual bootstrap | P05.G | P01-D vendor matrix | F310 |
| 2 MeMo-inspired, not MeMo claims | P08 | P01-E, ADR-009 | F405, F410 |

## Commit and test links

At P01 no production code changed (`git diff a7a5a83..HEAD -- crates` is empty, audit P01-R04), so no requirement has a test yet. Evidence commits: `fc79d37` (P00), `91b51f1`/`cd8cd7a` (P01.A–E), `b3ae91d` (P01.F), `04c5e15` (P01.G/H). From P02 on, every row gains the implementing commit and the test name in the phase ledger.

## Proposed amendments (draft for owner review)

| # | Section | Proposal | Reason |
|---|---|---|---|
| A1 | P02 dependencies | Add "ADR-000 decided" as a dependency. | F101 |
| A2 | 6.1, P08.D | "LoRA or full SFT; compare both at 1.5B" instead of a LoRA default. | F402 |
| A3 | 6.1 | First meaningful prototype at 1.5B (reference evidence exists); 3B/7B only after measurement. | F403 |
| A4 | 6.2 | State that configuration is JSON in `ax.json` / `~/.ax/config.json`. | F108 |
| A5 | P01-AC "baselines captured at boundary" | Allow capture on the owner's machine after build approval (the `slim-ax-only` rule forbids cloud builds to get a binary to run). | L1 |
| A6 | P07 | Add generator model sizing and cost budget; the reference used a 32B generator. | F409 |
| A8 | P02.C | "Introduce a memory provider abstraction" instead of "extend existing": none exists (P01-R04). | ADR-004 |
| A7 | P10 | Name the AX router, not the executive agent, as the runner of the multi-turn memory protocol. | F408 |

## Phase acceptance criteria IDs (P01)

| ID | Criterion |
|---|---|
| P01-AC01 | Actual architecture and reusable components documented |
| P01-AC02 | Parity and seeding gaps known |
| P01-AC03 | Reference and licences verified or marked unresolved |
| P01-AC04 | Reproducible baselines captured at the boundary |
| P01-AC05 | Security design and interface ownership clear |
| P01-AC06 | No unnecessary production changes |
