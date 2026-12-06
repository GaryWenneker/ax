# P01.H: dependency map, traceability and proposed spec amendments

Task: AX-SPEC-INTELLIGENCE-001/P01/H, round P01-R03. Role: orchestrator. Base `a7a5a83`. Date 2026-12-06.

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

## Proposed amendments (draft for owner review)

| # | Section | Proposal | Reason |
|---|---|---|---|
| A1 | P02 dependencies | Add "ADR-000 decided" as a dependency. | F101 |
| A2 | 6.1, P08.D | "LoRA or full SFT; compare both at 1.5B" instead of a LoRA default. | F402 |
| A3 | 6.1 | First meaningful prototype at 1.5B (reference evidence exists); 3B/7B only after measurement. | F403 |
| A4 | 6.2 | State that configuration is JSON in `ax.json` / `~/.ax/config.json`. | F108 |
| A5 | P01-AC "baselines captured at boundary" | Allow capture on the owner's machine after build approval (the `slim-ax-only` rule forbids cloud builds to get a binary to run). | L1 |
| A6 | P07 | Add generator model sizing and cost budget; the reference used a 32B generator. | F409 |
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
