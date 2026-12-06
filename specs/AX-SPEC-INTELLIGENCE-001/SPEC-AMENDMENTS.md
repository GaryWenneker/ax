# AX-SPEC-INTELLIGENCE-001 revision 1.1: approved amendments

Approved by the owner on 2026-12-06 (OD-04 in [OWNER-DECISIONS.md](OWNER-DECISIONS.md)). Revision 1.1 = `SPEC.md` (rev 1.0, unchanged) + the amendments below. Where they differ, these amendments win.

## Amendments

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

