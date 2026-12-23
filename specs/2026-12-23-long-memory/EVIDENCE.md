# Evidence: what a new chat gets from the whole history (2026-12-23)

The figures are counts. What the owner's sessions say is not in this file: the period questions below are test questions written for this, and the subjects are counted, not named.

## How it was measured

In a cloud sandbox (linux-x64), on a copy of the owner's project, his vault and the session registry of the project, taken on 2026-12-22 17:14 UTC ("the recall lab"): 2,204 memories, 1,301 of them enabled turn memories (2026-09-24 to 2026-12-22), and of the registry 808 sessions, 2,786 requests and 8,598 chat entries. Nothing was written to his folders for it. Every prompt starts from the same state of the stores, and what a measure is counted against is read from the stores, never from a run.

Three builds:

- **2026.13.14**: the released linux-x64 binary.
- **before**: the branch as it was before this work (`33c453a16`, the handoff per feature).
- **after**: this change, built as it ships (`cargo build --locked -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication orchestration admin semantic answer" --profile release-slim`), 72,022,424 bytes, sha256 `8e93e1873292309de62d18e970f3686d33ba29a42c99e732089708f1a2f67cff`. Every figure in the column "after" is of this binary, and the sources it was built from are the sources of the commit.

The lab's binaries run in UTC, as its counts of days are in UTC. The shell they first ran in had the owner's zone (Europe/Amsterdam), which put a set clock an hour off; all three builds were measured again in UTC and those are the figures here.

Sets. A set that was looked at while building says less than one that was not, so each is marked:

- period questions: A (looked at), B (considered while the reader was designed), C (written before the reader was built), D (written after the third build, before any run);
- subjects: 12 and 12, chosen by rule from the kept turns: a word one older session used five times or more and the last two weeks at most once. A was looked at; B was held out for the kept turns and read for the recorded chats;
- four prompts in one chat: four subjects of each set;
- the owner's real prompts: 134 requests of 38 sessions, and 13 that hold a time word.

## 1. A question about a period

Set A (6 questions, looked at while building), a new chat through `ax_preflight`:

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| Questions whose period ax read | 3 of 6 (50%) | 3 of 6 (50%) | 6 of 6 (100%) |
| Days with work that the preflight names | 9 of 45 (20%) | 10 of 45 (22%) | 45 of 45 (100%) |
| Requests whose chat the preflight names | 322 of 2539 (13%) | 320 of 2539 (13%) | 1620 of 2539 (64%) |
| `ax_history` with the question: period read | 3 of 6 (50%) | 3 of 6 (50%) | 6 of 6 (100%) |
| Characters of the period block, largest | 4053 | 4053 | 4513 |
| Characters of the whole preflight, median | 6010 | 10033 | 12163 |

| Question (days with work, requests) | 2026.13.14: read, days, requests | before: read, days, requests | after: read, days, requests |
|---|---|---|---|
| wat heb ik een maand geleden gedaan? (12, 831) | no, 0, 0 | no, 0, 0 | yes, 12, 455 |
| wat heb ik vorige week gedaan? (6, 309) | yes, 4, 242 | yes, 5, 240 | yes, 6, 288 |
| waar was ik in oktober mee bezig? (13, 453) | no, 0, 0 | no, 0, 0 | yes, 13, 307 |
| wat heb ik gisteren gedaan? (1, 9) | yes, 1, 9 | yes, 1, 9 | yes, 1, 9 |
| what did I work on last month? (12, 831) | yes, 4, 71 | yes, 4, 71 | yes, 12, 455 |
| wat deed ik op 27 november? (1, 106) | no, 0, 0 | no, 0, 0 | yes, 1, 106 |

Through the prompt hook: before read 3 of 6 (50%), days named 10 of 45 (22%); after read 6 of 6 (100%), days named 45 of 45 (100%).

Set B (7 questions, considered while the reader was designed), a new chat through `ax_preflight`:

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| Questions whose period ax read | 0 of 7 (0%) | 0 of 7 (0%) | 7 of 7 (100%) |
| Days with work that the preflight names | 0 of 41 (0%) | 0 of 41 (0%) | 41 of 41 (100%) |
| Requests whose chat the preflight names | 0 of 2100 (0%) | 17 of 2100 (1%) | 1493 of 2100 (71%) |
| `ax_history` with the question: period read | 1 of 7 (14%) | 1 of 7 (14%) | 7 of 7 (100%) |
| Characters of the period block, largest | 0 | 0 | 4513 |
| Characters of the whole preflight, median | 3677 | 7096 | 10308 |

| Question (days with work, requests) | 2026.13.14: read, days, requests | before: read, days, requests | after: read, days, requests |
|---|---|---|---|
| wat hebben we twee weken geleden gebouwd? (6, 472) | no, 0, 0 | no, 0, 17 | yes, 6, 457 |
| what was I working on three weeks ago? (6, 202) | no, 0, 0 | no, 0, 0 | yes, 6, 166 |
| waar werkte ik aan in september? (16, 509) | no, 0, 0 | no, 0, 0 | yes, 16, 329 |
| wat is er op 3 december gebeurd? (1, 86) | no, 0, 0 | no, 0, 0 | yes, 1, 86 |
| geef een overzicht van wat ik eergisteren heb gedaan (0, 0) | no, 0, 0 | no, 0, 0 | yes, 0, 0 |
| what did we do in November? (12, 831) | no, 0, 0 | no, 0, 0 | yes, 12, 455 |
| wat heb ik afgelopen maandag gedaan? (0, 0) | no, 0, 0 | no, 0, 0 | yes, 0, 0 |

Through the prompt hook: before read 0 of 7 (0%), days named 0 of 41 (0%); after read 7 of 7 (100%), days named 41 of 41 (100%).

Set C (11 questions, written before the reader was built), a new chat through `ax_preflight`:

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| Questions whose period ax read | 0 of 11 (0%) | 0 of 11 (0%) | 11 of 11 (100%) |
| Days with work that the preflight names | 8 of 126 (6%) | 8 of 126 (6%) | 67 of 126 (53%) |
| Requests whose chat the preflight names | 733 of 6271 (12%) | 817 of 6271 (13%) | 3820 of 6271 (61%) |
| `ax_history` with the question: period read | 1 of 11 (9%) | 1 of 11 (9%) | 11 of 11 (100%) |
| Characters of the period block, largest | 0 | 0 | 4763 |
| Characters of the whole preflight, median | 3985 | 7441 | 10453 |

| Question (days with work, requests) | 2026.13.14: read, days, requests | before: read, days, requests | after: read, days, requests |
|---|---|---|---|
| wat heb ik eind november gedaan? (7, 476) | no, 0, 0 | no, 0, 0 | yes, 7, 307 |
| what did I do the week before last? (6, 472) | no, 0, 0 | no, 0, 17 | yes, 6, 457 |
| wat hebben we in week 49 gedaan? (6, 202) | no, 0, 0 | no, 0, 0 | yes, 6, 166 |
| waar was ik afgelopen vrijdag mee bezig? (1, 95) | no, 0, 71 | no, 0, 71 | yes, 1, 95 |
| what happened on December 10th? (1, 6) | no, 0, 0 | no, 0, 0 | yes, 1, 6 |
| wat deed ik drie dagen geleden? (1, 62) | no, 1, 44 | no, 1, 48 | yes, 1, 62 |
| laat zien wat ik de afgelopen twee weken heb gedaan (11, 781) | no, 2, 203 | no, 2, 224 | yes, 11, 637 |
| wat heb ik sinds maandag gedaan? (1, 9) | no, 1, 9 | no, 1, 9 | yes, 1, 9 |
| what did we ship earlier this month? (18, 929) | no, 2, 203 | no, 2, 224 | yes, 18, 715 |
| wat is er dit jaar gebeurd? (61, 2786) | no, 2, 203 | no, 2, 224 | yes, 2, 1059 |
| wat deed ik 2 maanden geleden? (13, 453) | no, 0, 0 | no, 0, 0 | yes, 13, 307 |

Set D (16 questions, written after the third build, before any run), a new chat through `ax_preflight`:

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| Questions whose period ax read | 4 of 16 (25%) | 4 of 16 (25%) | 16 of 16 (100%) |
| Days with work that the preflight names | 5 of 70 (7%) | 4 of 70 (6%) | 55 of 70 (79%) |
| Requests whose chat the preflight names | 141 of 3448 (4%) | 173 of 3448 (5%) | 2343 of 3448 (68%) |
| `ax_history` with the question: period read | 6 of 16 (38%) | 6 of 16 (38%) | 16 of 16 (100%) |
| Characters of the period block, largest | 4053 | 4053 | 4513 |
| Characters of the whole preflight, median | 4646 | 8138 | 9875 |

| Question (days with work, requests) | 2026.13.14: read, days, requests | before: read, days, requests | after: read, days, requests |
|---|---|---|---|
| wat deed ik vorige maand? (12, 831) | no, 0, 0 | no, 0, 0 | yes, 12, 455 |
| what did I do yesterday? (1, 9) | yes, 1, 9 | yes, 1, 9 | yes, 1, 9 |
| waar heb ik vier dagen geleden aan gewerkt? (1, 53) | no, 0, 29 | no, 0, 29 | yes, 1, 53 |
| what did we build in October? (13, 453) | no, 0, 0 | no, 0, 0 | yes, 13, 307 |
| wat heb ik deze week gedaan? (1, 9) | yes, 1, 9 | yes, 1, 9 | yes, 1, 9 |
| wat is er op 15 december gedaan? (0, 0) | no, 0, 0 | no, 0, 0 | yes, 0, 0 |
| show me what I worked on last Thursday (1, 9) | no, 0, 9 | no, 0, 9 | yes, 1, 9 |
| wat heb ik begin december gedaan? (8, 154) | no, 0, 0 | no, 0, 0 | yes, 8, 110 |
| what did I do 5 weeks ago? (2, 151) | no, 0, 0 | no, 0, 0 | yes, 2, 150 |
| wat hebben we de afgelopen 3 dagen gedaan? (1, 9) | yes, 1, 9 | yes, 1, 9 | yes, 1, 9 |
| what happened in week 50? (6, 472) | no, 0, 0 | no, 0, 17 | yes, 6, 457 |
| waar was ik mid november mee bezig? (3, 322) | no, 0, 0 | no, 0, 0 | yes, 3, 199 |
| what did I do the day before yesterday? (0, 0) | yes, 0, 0 | yes, 0, 0 | yes, 0, 0 |
| wat heb ik vorig weekend gedaan? (2, 115) | no, 2, 76 | no, 1, 77 | yes, 2, 115 |
| wat heb ik in het afgelopen kwartaal gedaan? (18, 573) | no, 0, 0 | no, 0, 0 | yes, 3, 173 |
| what did I do on the 12th? (1, 288) | no, 0, 0 | no, 0, 14 | yes, 1, 288 |

The owner's real prompts that hold a time word, set A (5): a period block came for 2026.13.14 0; before 0; after 1.

The owner's real prompts that hold a time word, set B (8): a period block came for 2026.13.14 0; before 0; after 1.

## 2. A task on a subject older sessions worked on

Set A (12 prompts, looked at while building):

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| Prompts that got any earlier work on the subject | 0 of 12 (0%) | 0 of 12 (0%) | 12 of 12 (100%) |
| … the session that worked on it most | 0 of 12 (0%) | 0 of 12 (0%) | 12 of 12 (100%) |
| … the session it was last worked on in | 0 of 12 (0%) | 0 of 12 (0%) | 12 of 12 (100%) |
| Kept sessions with three turns or more on it that are given | 0 of 23 (0%) | 0 of 23 (0%) | 20 of 23 (87%) |
| Old kept turns on it that are given | 0 of 221 (0%) | 0 of 221 (0%) | 29 of 221 (13%) |
| Recorded chats that worked on it and that no kept turn is of: given | 0 of 13 (0%) | 0 of 13 (0%) | 5 of 13 (38%) |
| … of those, chats where the person asked for it | 0 of 6 (0%) | 0 of 6 (0%) | 3 of 6 (50%) |
| Old turns given that do not hold the subject | 0 | 0 | 1 |
| Characters of the preflight, median / largest | 3974 / 7424 | 7738 / 9292 | 9423 / 10903 |

Through the prompt hook: before any 0 of 12 (0%), most 0 of 12 (0%), last 0 of 12 (0%), chats 0 of 13 (0%); after any 12 of 12 (100%), most 12 of 12 (100%), last 12 of 12 (100%), chats 5 of 13 (38%).

What the tools answer when the agent asks with the subject alone:

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| `ax_history`: any earlier work on it | 12 of 12 (100%) | 12 of 12 (100%) | 12 of 12 (100%) |
| `ax_history`: the session that worked on it most | 11 of 12 (92%) | 11 of 12 (92%) | 11 of 12 (92%) |
| `ax_recall`: any earlier work on it | 12 of 12 (100%) | 12 of 12 (100%) | 12 of 12 (100%) |
| `ax_recall`: the session that worked on it most | 10 of 12 (83%) | 10 of 12 (83%) | 10 of 12 (83%) |
| `ax_history`: recorded chats that worked on it and that no kept turn is of | 6 of 13 (46%) | 6 of 13 (46%) | 6 of 13 (46%) |
| `ax_recall`: recorded chats that worked on it and that no kept turn is of | 1 of 13 (8%) | 1 of 13 (8%) | 1 of 13 (8%) |

Set B (12 prompts, held out for the kept turns: no output of it was read before the second build; read for the recorded chats):

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| Prompts that got any earlier work on the subject | 1 of 12 (8%) | 1 of 12 (8%) | 11 of 12 (92%) |
| … the session that worked on it most | 0 of 12 (0%) | 0 of 12 (0%) | 11 of 12 (92%) |
| … the session it was last worked on in | 0 of 12 (0%) | 0 of 12 (0%) | 11 of 12 (92%) |
| Kept sessions with three turns or more on it that are given | 0 of 25 (0%) | 0 of 25 (0%) | 17 of 25 (68%) |
| Old kept turns on it that are given | 1 of 272 (0%) | 1 of 272 (0%) | 26 of 272 (10%) |
| Recorded chats that worked on it and that no kept turn is of: given | 0 of 13 (0%) | 0 of 13 (0%) | 4 of 13 (31%) |
| … of those, chats where the person asked for it | 0 of 5 (0%) | 0 of 5 (0%) | 0 of 5 (0%) |
| Old turns given that do not hold the subject | 0 | 0 | 1 |
| Characters of the preflight, median / largest | 4064 / 18911 | 7746 / 20391 | 9079 / 21853 |

Through the prompt hook: before any 0 of 12 (0%), most 0 of 12 (0%), last 0 of 12 (0%), chats 0 of 13 (0%); after any 11 of 12 (92%), most 11 of 12 (92%), last 11 of 12 (92%), chats 4 of 13 (31%).

What the tools answer when the agent asks with the subject alone:

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| `ax_history`: any earlier work on it | 12 of 12 (100%) | 12 of 12 (100%) | 12 of 12 (100%) |
| `ax_history`: the session that worked on it most | 10 of 12 (83%) | 10 of 12 (83%) | 10 of 12 (83%) |
| `ax_recall`: any earlier work on it | 12 of 12 (100%) | 12 of 12 (100%) | 12 of 12 (100%) |
| `ax_recall`: the session that worked on it most | 6 of 12 (50%) | 6 of 12 (50%) | 6 of 12 (50%) |
| `ax_history`: recorded chats that worked on it and that no kept turn is of | 5 of 13 (38%) | 5 of 13 (38%) | 5 of 13 (38%) |
| `ax_recall`: recorded chats that worked on it and that no kept turn is of | 0 of 13 (0%) | 0 of 13 (0%) | 0 of 13 (0%) |

## 3. Four prompts in one new chat

Set A (4 chats, looked at while building). Prompt 1 and 4 name the subject, 2 and 3 do not:

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| Prompt 1: old kept turns on the subject given so far | 0 of 120 (0%) | 0 of 120 (0%) | 11 of 120 (9%) |
| Prompt 2: old kept turns on the subject given so far | 0 of 120 (0%) | 0 of 120 (0%) | 23 of 120 (19%) |
| Prompt 3: old kept turns on the subject given so far | 0 of 120 (0%) | 0 of 120 (0%) | 40 of 120 (33%) |
| Prompt 4: old kept turns on the subject given so far | 0 of 120 (0%) | 0 of 120 (0%) | 53 of 120 (44%) |
| Prompt 1: kept sessions with three turns or more given so far | 0 of 11 (0%) | 0 of 11 (0%) | 8 of 11 (73%) |
| Prompt 1: recorded chats that worked on it given so far | 0 of 8 (0%) | 0 of 8 (0%) | 2 of 8 (25%) |
| Prompt 4: kept sessions with three turns or more given so far | 0 of 11 (0%) | 0 of 11 (0%) | 11 of 11 (100%) |
| Prompt 4: recorded chats that worked on it given so far | 0 of 8 (0%) | 0 of 8 (0%) | 7 of 8 (88%) |
| Prompts 2 to 4 that added an old turn or a chat not given before | 0 of 12 (0%) | 0 of 12 (0%) | 12 of 12 (100%) |
| Prompts 2 and 3 (no subject named) that got earlier work on it | 0 of 8 (0%) | 0 of 8 (0%) | 8 of 8 (100%) |
| Chats that had the session that worked on it most by prompt 4 | 0 of 4 (0%) | 0 of 4 (0%) | 4 of 4 (100%) |
| Characters of a preflight, median | 2985 | 3462 | 5101 |

Set B (4 chats, held out for the kept turns). Prompt 1 and 4 name the subject, 2 and 3 do not:

| Measure | 2026.13.14 | before | after |
|---|---|---|---|
| Prompt 1: old kept turns on the subject given so far | 1 of 103 (1%) | 1 of 103 (1%) | 12 of 103 (12%) |
| Prompt 2: old kept turns on the subject given so far | 1 of 103 (1%) | 1 of 103 (1%) | 25 of 103 (24%) |
| Prompt 3: old kept turns on the subject given so far | 1 of 103 (1%) | 1 of 103 (1%) | 40 of 103 (39%) |
| Prompt 4: old kept turns on the subject given so far | 1 of 103 (1%) | 1 of 103 (1%) | 54 of 103 (52%) |
| Prompt 1: kept sessions with three turns or more given so far | 1 of 9 (11%) | 1 of 9 (11%) | 7 of 9 (78%) |
| Prompt 1: recorded chats that worked on it given so far | 0 of 2 (0%) | 0 of 2 (0%) | 2 of 2 (100%) |
| Prompt 4: kept sessions with three turns or more given so far | 1 of 9 (11%) | 1 of 9 (11%) | 9 of 9 (100%) |
| Prompt 4: recorded chats that worked on it given so far | 0 of 2 (0%) | 0 of 2 (0%) | 2 of 2 (100%) |
| Prompts 2 to 4 that added an old turn or a chat not given before | 0 of 12 (0%) | 0 of 12 (0%) | 12 of 12 (100%) |
| Prompts 2 and 3 (no subject named) that got earlier work on it | 0 of 8 (0%) | 0 of 8 (0%) | 8 of 8 (100%) |
| Chats that had the session that worked on it most by prompt 4 | 1 of 4 (25%) | 1 of 4 (25%) | 4 of 4 (100%) |
| Characters of a preflight, median | 2981 | 3462 | 5120 |

## 4. Real prompts, each asked by a new chat at its own moment

The request of every kept turn of 38 sessions, asked by a new chat. The stores are cut at the moment and the clock is set there. The moment is two seconds after the registry's own record of the prompt where it has one (63 of the 134), as an agent's preflight follows the host's hook, and otherwise the end of the turn before. The released 2026.13.14 cannot be run with a set clock, so it has no column.

"Changed a file the session went on to change" is a loose measure of whether a named session has to do with the prompt: a shared file is not shared work.

| Measure | before | after |
|---|---|---|
| Real prompts replayed (sessions) | 134 (38) | 134 (38) |
| Prompts that got a session of before the moment | 55 of 134 (41%) | 58 of 134 (43%) |
| … one that changed a file the session went on to change | 38 of 134 (28%) | 40 of 134 (30%) |
| Prompts that got a session of 14 days or more before | 6 of 134 (4%) | 11 of 134 (8%) |
| … one that changed a file the session went on to change | 4 of 134 (3%) | 6 of 134 (4%) |
| Prompts with the section `subject_history` | 0 of 134 (0%) | 11 of 134 (8%) |
| … that names a recorded chat no kept turn is of | 0 of 134 (0%) | 3 of 134 (2%) |
| Prompts that got a kept session or a recorded chat of 14 days or more before | 6 of 134 (4%) | 11 of 134 (8%) |
| Prompts whose moment is the registry's own record of the prompt | 63 of 134 (47%) | 63 of 134 (47%) |
| Characters of the preflight, median | 5072 | 5240 |

Of the 11 sections: 6 name only earlier turns of the replayed session itself; of the other 5, 4 name a session that changed a file the session went on to change. For those 6 the registry holds no record of the prompt at its moment, so nothing told ax that the new chat is that session. A section is 1586 characters at the median, 1792 at most. No prompt got fewer sessions of before the moment than on the build before: 0 did.

How much there was to name, by the same loose measure (an earlier session that changed a file the session went on to change):

| Measure | before | after |
|---|---|---|
| Prompts for which such a session exists (132): one is named | 38 of 132 (29%) | 40 of 132 (30%) |
| Prompts for which such a session of 14 days or more before exists (116): one is named | 4 of 116 (3%) | 6 of 116 (5%) |

## 5. What it costs

| Whole process, median | before | after |
|---|---|---|
| a prompt that names a subject, mcp | 961 ms (24 calls) | 992 ms (24 calls) |
| a prompt that names a subject, hook | 354 ms (24 calls) | 381 ms (24 calls) |
| a question about a period, mcp | 986 ms (18 calls) | 1125 ms (18 calls) |
| a question about a period, hook | 479 ms (18 calls) | 671 ms (18 calls) |
| a prompt that names neither, mcp | 955 ms (24 calls) | 953 ms (24 calls) |
| a prompt that names neither, hook | 334 ms (24 calls) | 342 ms (24 calls) |

| Period question, median ms (mcp / hook) | before | after |
|---|---|---|
| wat heb ik een maand geleden gedaan? | 983 / 443 | 1624 / 1077 |
| wat heb ik vorige week gedaan? | 1105 / 570 | 1117 / 589 |
| waar was ik in oktober mee bezig? | 978 / 440 | 1178 / 701 |
| wat heb ik gisteren gedaan? | 957 / 506 | 1028 / 540 |
| what did I work on last month? | 1115 / 570 | 1546 / 1033 |
| wat deed ik op 27 november? | 906 / 419 | 1074 / 605 |

## 6. No regression of the session replays

The replays of `specs/2026-12-22-feature-handoff`, on the build before and on this build:

| Replay | Result |
|---|---|
| Twelve sessions, a new chat before each of the person's prompts: 173 moments through MCP and through the hook | Equal on every measured field at 346 of 346 calls |
| Eight moments of five features | Equal on every field but the time, 16 of 16 |

## 7. The first run of each set that was not looked at

| Set | Build | First run | What it missed, and what was done |
|---|---|---|---|
| Period questions B | second | 7 of 7 read | Nothing |
| Subjects B | second | 11 of 12 got the session that worked on it most | A plain word that 6 in 100 kept turns hold is no subject. Left so |
| Four prompts B | second | 12 of 12 later prompts added an old turn | Nothing |
| Period questions C | second | 8 of 11 read | "the week before last", "week 49", "earlier this month": added |
| The real prompts with a time word, B | second | 1 of 8 got a block it should not, 1 question was not read | A day still to come was read as a period ("... on 24 december"): no period in a sentence now. A part of yesterday ("gisterenavond"): added |
| Period questions D | third | 14 of 16 read | A quarter and a day of the month said alone ("on the 12th"): added |

So the 40 of 40 of the last build is on questions the reader has by now been fitted to, for the 5 it missed at first. No set is left that the last reader has not seen.

## 8. What the measuring found on the way

- **A question about a month took 14 seconds** in the third build (27 seconds for a year). The digest asked git once per merge what it brought in, and November has 231 merges. It is one `git log` now, counted in memory; the merged branches come out in the same order. The cost that is left is in section 5.
- **The kept turns are half of a month ago.** Kept turns against requests in the registry: August 0 and 64, September 97 and 509, October 160 and 453, November 419 and 831, December 625 and 929. The subject's history read the kept turns alone, and so did the measure. The registry's chats were added to both.
- **The replay of the real prompts on the build with the chats** showed four faults, all fixed before the last build:
  - a hyphenated status word that is a folder too became a subject through the chats;
  - a name the kept turns hold in most turns, and so did not take, became a subject because few chat entries hold it;
  - for a word many chats use, the chats took every line of the first page and the kept sessions were on none. On the replay as it then was, 11 prompts named a kept session of 14 days or more before without the chats and 8 with them; on the replay of section 4 the last build names one for 11;
  - the chat that asks was given as its own earlier work. A host's hook records a prompt under the host's id, the agent asks ax under ax's id: the registry then holds this very prompt under another id.
- **The lab's set clock was an hour off** (see "How it was measured").
- **The release build needs 5.8 GB at its last step**, the memory limit of the sandbox's shell. One build was killed there and was built again; nothing was measured on a killed build.

## 9. Tests on the tree of the last build

| | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `ax-memory` lib, `history`, `subject`, `offline_import`, `resume_whole_outcome` | 154, 29, 8, 15 and 1 pass |
| `ax-offline` lib | 74 pass |
| `ax-usage` lib | 880 pass, 3 ignored |
| `ax-mcp` lib, `long_memory_preflight`, `features_intel`, `resume_preflight`, `earlier_work_preflight` | 605 pass (1 ignored), 4, 2, 1 and 1 pass |
| `ax-cli` with the headless features: `prompt_hook_history`, `cli_parity_turn` | 1 and 1 pass |
| `cargo clippy -D warnings` on `ax-memory`, `ax-usage`, `ax-mcp`, `ax-offline` (all targets) and on `ax-cli` | clean |
| Tool catalogue check | 3 pass |
| Site tests | 163 pass, 0 fail, 2 skipped |

The sources of the crates and of the site's pages are those of the last build: their hash was taken when the build ended and again before the commit, and is the same.

## 10. Looked at and not built

- **Earlier sessions by the files a chat has changed.** For 132 of the 134 replayed prompts an earlier session exists that changed a file the session went on to change, so the signal is nearly always there. A rule that names the sessions sharing the most rarely changed files would name one for 100 of them. In the 12 cases read, the session it named was often a broad one or a whole day of turns without a chat id, with little to do with the prompt. That reading is a judgement, not a count. Agents pass `files` to the preflight in 6 of the 599 recorded calls whose arguments are kept, so the files would have to come from the chat's own earlier turns.

## What is not solved

- **The owner's real prompts.** A session of 14 days or more before is named for 11 of 134 (8%), from 6 (4%). The subject is found only where the prompt holds a name: 11 of 134. By the loose measure above there was an old session to name for 116.
- **A plain word as a subject.** 1 of the 24 test subjects is an everyday word in this project and is not taken; 9 of the 13 recorded chats of set B are on it.
- **The sections on recent work** (`where_you_left_off`, `earlier_work`) still read the kept turns alone.
- **A year or a quarter** is given by month or by week: its days are not named (2 of 61 and 3 of 18 above).
- **A question with a word the reader does not know as a frame word** is read as a period with a topic, and gets what `ax_history` finds on that topic.

## Not checked

- macOS and Windows: no build, nothing installed on the owner's Mac. The figures are of a linux-x64 build.
- The owner's real database of 2.3 GB and his real registry. The lab holds the vault's memories without the graph changes, file changes, git and episode kinds, and the registry of this one project. On the real registry (12,008 entries) one lookup in the chats' index took 4 to 20 ms, measured by hand in SQLite, not through ax.
- Whether an agent works better with any of this. No agent was run.
- The other test suites of `ax-mcp`, `ax-cli` and `ax-usage`.
- The released 2026.13.14 on the real prompts: it cannot be run with a set clock.
