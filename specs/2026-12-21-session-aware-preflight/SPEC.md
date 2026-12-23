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

### Phase 3, first part: how a new chat starts (approved 2026-12-21, "Ja en bouw")

The owner asked whether preflight or more tools could give a new chat good memory at once, approved the answer and asked for it in one change, with the lessons of the comparison below.

1. Every kept turn names the git branch it worked on.
2. The first preflight of a chat gets `where_you_left_off`, once: the latest sessions of the project with how each ended, the ones on the checked-out branch or on the files changed now first, and the index of the project notes. It does not depend on the prompt.
3. `ax intel resume` and `ax_intel action=resume` give the same at any time, for any branch.
4. A short prompt that fits two or more topics equally gets `which_topic`, which names them.
5. A hedged suggestion ("misschien moet je…") is no directive.

Found already built, so not built again: memory recall in preflight already searches by words and by meaning together (`recall_scoped`), and already leaves the automatic `graph_diff`, `file_change` and turn rows out (`is_injectable`). The turns of Earlier work are still matched on shared words only.

### Phase 3, second part: no noise (asked 2026-12-22, "Ik wil geen ruis en zeker alles beter")

A replay of one real session of the owner's Mac (23 of his own prompts, each against the history from before it) showed that the first parts read more turns but returned more noise, and that the prompt hook, the route Claude Code takes, sent no history at all. This part:

- **Search by rare words.** Earlier work weighs a word by how few kept turns use it; everyday words find nothing on their own, except the newest turns that open with all of them.
- **Test runs never show.** A one-turn chat of a request other chats asked too is left out of Earlier work and of the new-chat block.
- **A notification counts by its answer** and is shown as its result.
- **A reply inherits.** "Ja" is matched to rules on the question the chat's last answer closed with, and gets no search of its own. A prompt whose words say nothing no longer counts as an empty prompt, which sent every rule.
- **A language rule needs its language.** A rule tagged for Java, Go, C and so on is left out unless the prompt names the language or an open file is written in it.
- **The hook sends history.** `ax prompt-hook` adds the new-chat block once per chat and Earlier work for the prompt.
- **Rule.** `measure-on-real-sessions`: such a change is measured on a replay, the hook included, before it is merged.

Not in this part: a correction is still not kept as a correction (phase 2), and a short prompt that is no reply ("Is die ook gereleased?") still finds nothing.

### Phase 3, third part: enough to go on (asked 2026-12-22)

The owner asked on 2026-12-22 to use the session preflight as a memory as far as it goes, so that a new session has enough to go on where an earlier one stopped, with a test on his own sessions and measured figures. No separate plan was put to him first; this part is what the measurement on his turns showed missing (EVIDENCE.md).

1. `where_you_left_off` gives how a session ended whole, on one line (up to 2,000 characters for the first session, 420 for a later one), not the first sentence. A longer outcome keeps its start and its end; the middle is left out. The outcome is read from the turn's memory in the vault where that holds more than the turns file.
2. A request without an outcome is where the session stopped and is named first: the newest kept turn when it has no outcome, or a turn an IDE hook saw start and never saw end (`.ax/turns`).
3. Each session names what the person asked last, the branches it worked on, its newest commits and files.
4. The notes index has room of its own in the section; the section is at most 4,000 characters (was 900).
5. `ax intel resume --session-id <id>` and `ax_intel action=resume sessionId=<id>` give the last turns of one session in full. The section points there instead of to `ax_sessions action=get`.
6. An outcome is kept up to 4,000 characters (was 1,200).
7. A turn that ended in an offline event (an agent without the ax tools, such as a cloud session) is kept with the project's turns, so a new chat gets it too.
8. Room goes by need: a session that needs less than its part leaves the rest to the others; what the person asked keeps its room.
9. A new chat whose first prompt only says to go on gets the turns before the first session's last one too, in at most 2,000 characters more.
10. A turn a hook ended twice keeps the outcome of the first time.
11. A session of two or more turns whose turns kept no outcome is named after the others, one line, with what it was asked last: at most two, in at most 600 characters more.

Not in this part: a summary by the answer model of what is still open, a turn of a session that has no kept turn at all, and the plain-text relays that are still read as the person's words.

### What Claude's own memory does differently

Read on 2026-12-21 in the Help Center (https://support.claude.com/en/articles/11817273) and in how the Claude app works with memory.

| | Claude's memory | ax on 2026-12-21 |
|---|---|---|
| What is kept | What the person said and will still matter in a month; a passing remark is not kept | Every turn, every graph and file change; 103 curated memories among 451,482 |
| When it is decided | After the turn, with the whole exchange in view | At turn end, by a list of phrases ("je moet", "always") |
| Shape | A few small files per subject, each with one line that says what it holds | Rows in the vault, plus topic notes with a one-line index (`MEMORY.md`) |
| What a new chat sees | The index of all files, always; it opens a file when the question is about the person's own world | The prompt's matches only; no index, nothing of the last session |
| A correction | Rewrites the line in place and keeps the old value as history; "forget" removes it | A new line is appended; the old line stays; a correction is not recognised |
| How to behave | A separate list of preferences, applied to every reply | Rules; a correction of behaviour does not reach them |
| When it is used | Only when it changes the answer; never to show that something is remembered | A relevance threshold on words and topics |

Taken from it:

- In this change: the notes index for a new chat (point 2), and no rule from a hedged remark (point 5).
- Phase 2: a correction rewrites the line it corrects and keeps the old value as history, instead of adding a line beside it; what is kept of a turn is decided after the turn from the whole exchange, not from a phrase; a correction of how the agent works becomes a preference that goes with every preflight.
- Phase 6: a kept line must still matter in a month; the change log leaves the vault.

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
