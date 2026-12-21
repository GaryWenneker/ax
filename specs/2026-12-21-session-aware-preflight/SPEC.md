# A preflight that learns from the session

Status: **APPROVED** by the user on 2026-12-21 ("goedgekeurd. ga bouwen."), as a plan in seven phases. The six open decisions at the end were not answered; each has a default that holds until the owner decides.

Spec approval: obtained (user: "goedgekeurd. ga bouwen.").

Goal: a request is built right the first time, and when the owner corrects a result, that is the last correction on that topic. Today a correction is stored nowhere as a correction, so no later preflight can give it back.

Measure: the share of follow-up prompts that correct the previous result. On 2026-12-21 that was about 129 of 1,174 Dutch follow-up prompts (11%), counted with search patterns over prompts cut at 160 characters. Phase 0 replaces this estimate with a count on the full text.

## Current state

Read on `main` at `a83f060` and, read-only, in the owner's `~/io/ax/.ax` and `~/.ax` on 2026-12-21.

- `.ax/intel/turns.jsonl` held 978 turns of nine days. 624 (64%) were a test question asked five times or more, 129 a background-task notification, 63 a message from another agent thread, 113 (12%) probably the owner's own.
- Readers keyed a turn on its id alone (`merge_digests` in `crates/ax-memory/src/intel.rs`). An IDE hook numbers the turns of each chat from 1, so 967 turns of 626 sessions were read as 129.
- 88% of the kept turns had no files, 91% no commits. No turn had a model summary; `summaries.jsonl` did not exist.
- `ax_session_turn.prompt_summary` is cut at 160 characters (`SUMMARY_MAX_CHARS`).
- The vault held 451,482 memories; 99.3% were `graph_diff` and `file_change` lines, 103 a decision, convention, fix, note or architecture memory.
- 24,309 of 43,152 logged calls of the project had no session id. 15,013 failed `command.mcp` activity rows carried no error text.
- The rule matcher orders by level first (`crates/ax-policy/src/matcher.rs`), the inject drops only non-CRITICAL rules when it is full (`format.rs`), `changed_files` is always empty (`crates/ax-mcp/src/tools.rs`), and `ax_guard` skips every rule that is not CRITICAL (`guard.rs`).
- The directive detector (`crates/ax-policy/src/capture.rs`) reads "moet je" anywhere as a rule: three of the eleven lines in the owner's `conventions.md` were not a convention. A correction such as "it still does not work" is not detected at all.

## Principles

1. The level of a rule decides enforcement, not room in the preflight.
2. The first turn of a session is a guess; from the second turn the session steers.
3. A rule arrives at the moment it applies: an index up front, the rule with the file, the check afterwards.
4. A correction is data: kept with the turn it corrects and given back on later work on that topic.

## Phases

Each phase is its own pull request, so its effect can be measured.

| Phase | Delivers | Depends on |
|---|---|---|
| 0. Measure | A fixed baseline for corrections, on the full prompt text | nothing |
| 1. Clean data | Turns that are the owner's own, told apart per session, with files | nothing |
| 2. Keep a correction | A correction as its own kind of proposal, with the turn it corrects | 1 |
| 3. Session-aware preflight | Selection on what the session touched; relevance before level | 1, 2 |
| 4. Rules with the file | Every rule of a file delivered at the write, not only CRITICAL ones | 3 |
| 5. Check afterwards | A deviation goes back to the agent before the owner sees the result | 2, 4 |
| 6. Clean up | A smaller vault, logs with a reason and a retention, fewer CRITICAL rules | nothing |

### Phase 1, first part (this change)

1. A turn is told apart by its session and its id together, for the list of turns, Earlier work and the model summary.
2. A turn keeps who sent its request when that was not the person (`speaker`): a background task, another agent, a coordinator's own note.
3. A turn with a `speaker` adds no directive to the topic notes.
4. Earlier work leaves out notification turns, and counts a request of 40 characters or more that is asked again word for word once.
5. A request is kept up to 4,000 characters (was 1,200); Earlier work reads the last 1 MB of `turns.jsonl` (was 256 KB).

Still to do in phase 1: files for turns that end through MCP or the CLI, the full prompt in the session registry, a session id on every logged call, and a store of their own for test runs.

## Tests

Every phase is tested by replaying the owner's own sessions against the preflight before and after the change. A case is one correction: the request, the state of the session at that moment, and what the owner corrected. A case passes when the agent gets the rule or the lesson that would have prevented the correction. A second set, turns without a correction, must not get worse. The replay writes to a store of its own.

The replay shows that the right context was delivered, not that the agent then built it right. That shows only in the measure, in the weeks after a phase.

## Open decisions

| Decision | Default until decided |
|---|---|
| The target for the share of corrections | none set; the measure is reported per week |
| May phase 0 read the agents' own transcripts for the full prompts | no; it reads what ax keeps |
| Are corrections accepted one by one, or by ax after a week | one by one, by the owner |
| May the check afterwards block a turn | no; it reports |
| Does the UI check on a screenshot cover the website too | AX Admin only |
| The retention of the daily log files | unchanged (off) until chosen |
