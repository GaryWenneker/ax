# AX Intelligence plans

Current state and the order of what is left: [STATE.md](../STATE.md).

Status: draft, revision 1, 2026-11-29. One plan per phase of the request. A plan starts when every plan it depends on has its acceptance boxes checked.

| Plan | Slice | Depends on | State |
|---|---|---|---|
| [01 Repository and architecture discovery](PLAN-01-discovery.md) | pre | none | audit done; fresh baseline open |
| [02 AX Intelligence core](PLAN-02-core.md) | A | 01 | in-crate done; feature wiring in 22 |
| [03 Universal model gateway](PLAN-03-gateway.md) | A | 02 | done except embeddings call |
| [04 BYOK and credential management](PLAN-04-credentials.md) | A | 02 | done except commands |
| [05 Security, privacy and governance](PLAN-05-policy-privacy.md) | A | 02, 04 | done except E12 |
| [06 Intelligent model router](PLAN-06-router.md) | A | 03, 05 | done except F2 |
| [07 Budget and cost management](PLAN-07-budget.md) | A | 02, 08 | done except catalog prices |
| [08 Intelligence storage and caching](PLAN-08-storage-cache.md) | A | 02 | done except commands and cleanup job |
| [09 Context intelligence](PLAN-09-context.md) | C | 05, 06, 07, 08, 20 | not started |
| [10 Neural intelligence](PLAN-10-neural.md) | C | 09, 20 | not started |
| [11 Memory intelligence](PLAN-11-memory.md) | D | 05, 06, 07, 08, 20 | not started |
| [12 Specification and plan intelligence](PLAN-12-spec-plan.md) | D | 05, 06, 07, 08, 20 | not started |
| [13 Replay intelligence](PLAN-13-replay.md) | D | 05, 06, 07, 08, 20 | not started |
| [14 Agent intelligence (reduced)](PLAN-14-agents.md) | E | 02, 08 | not started |
| [15 Predictive context intelligence](PLAN-15-predictive.md) | E | 09, 17 | not started |
| [16 Code and architecture intelligence](PLAN-16-code.md) | E | 05, 06, 07, 08 | not started |
| [17 Scheduling intelligence](PLAN-17-scheduling.md) | E | 05, 07, 08 | not started |
| [18 Adaptive intelligence and learning](PLAN-18-learning.md) | F | 09, 10, 11, 13, 20 | not started |
| [19 Cross-project intelligence](PLAN-19-cross-project.md) | F | 05, 08 | not started |
| [20 Intelligence evaluation engine](PLAN-20-evaluation.md) | C | 02, 08 | not started |
| [21 AX Admin integration](PLAN-21-admin.md) | B | 22 | not started |
| [22 CLI, MCP and REST integration](PLAN-22-cli-mcp-rest.md) | B | 02, 03, 04, 05, 06, 07, 08 | dispatch layer done; surfaces open |
| [23 Server, replication and distributed intelligence](PLAN-23-distributed.md) | F | 07, 17 | not started |
| [24 Observability, testing and security audit](PLAN-24-observability-audit.md) | G | 09, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 21, 22, 23 | not started |
| [25 Production rollout and documentation](PLAN-25-rollout-docs.md) | G | 24 | not started |

## Order

```text
01 -> 02 -> {03, 04, 08} -> 05 -> 06 -> 07      slice A
22 -> 21                                       slice B
20 -> 09 -> 10                                 slice C
{11, 12, 13}                                   slice D
17 -> {16, 15}, 14                             slice E
{18, 19, 23}                                   slice F
24 -> 25                                       slice G
```
