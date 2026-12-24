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

# Second round (2026-12-24): what the first round left open

The owner's request after the first round: solve what was listed as not solved, not checked or still possible. Each item was measured first. What was built is below with its figures; what was measured and not built is in "Tried and not built".

The figures of this part are of one binary, built as it ships from the tree of this commit: 72,147,288 bytes, sha256 `3c0443d8aa32a6634ca176e9e02a0e3f73171fe1bc3cf59f4ef276d3e856a223` ("now"). Two lines of a comment were reworded after the measured build; the tree was built again and gives the same file, byte for byte. "Round one" is the binary of the first part (`8e93e187…`), "before" the branch before this spec.

## 11. The days of a quarter or a year

A week or a month of the digest now names its days with work in one line. The 40 period questions, each on the day it was written for (2026-12-23; see section 16):

| Set | Period read | Days with work named, round one | now |
|---|---|---|---|
| A (looked at) | 6 of 6 | 45 of 45 | 45 of 45 |
| B (considered) | 7 of 7 | 41 of 41 | 41 of 41 |
| C (written before the reader) | 11 of 11 | 67 of 126 (53%) | 126 of 126 (100%) |
| D (written after the third build) | 16 of 16 | 55 of 70 (79%) | 70 of 70 (100%) |
| All | 40 of 40 | 208 of 282 (74%) | 282 of 282 (100%) |

A day counts as named when it is written in full or stands in the day list of its week or month. The requests whose chat is named are the same in A, B and D (1,620 of 2,539, 1,493 of 2,100 and 2,343 of 3,448) and 3,816 of 6,271 in C, from 3,820: in the year's digest the day lines take the room of two chat lines. The blocks of the two binaries were compared line by line on all 40 questions. The lines that differ are the day lists, those two chat lines with the count after them, and the test's own question under the id of its run.

## 12. A question about a month, faster

A period whose list cannot fit is read from the requests alone, and git is read side by side. Whole process, median of three rounds, round one and a build with only this change taking turns on one copy:

| Question | MCP, round one | with the change | Hook, round one | with the change |
|---|---|---|---|---|
| "wat heb ik een maand geleden gedaan?" | 1,560 ms | 1,095 ms (-30%) | 1,050 ms | 551 ms (-48%) |
| "what did I work on last month?" | 1,768 ms | 1,249 ms (-29%) | 1,213 ms | 698 ms (-42%) |
| "waar was ik in oktober mee bezig?" | 1,468 ms | 1,262 ms (-14%) | 828 ms | 647 ms (-22%) |
| All six questions of set A | 1,270 ms | 1,122 ms | 726 ms | 584 ms |

On the copy of the owner's real registry (by hand in SQLite, not through ax): the requests of November are 831 rows of 166 chats and are read in 1.3 ms; the entries of those chats, 3.4 million characters, in 2.1 ms. No request of November lacks a line in the registry.

## 13. The first prompt of every chat

A new evaluation: the first request a person wrote in each of the 99 recorded chats since 2026-10-15, asked by a new chat at its own moment with the stores cut and the clock set there. 32 were looked at while building ("dev"), 67 were held out. Every line a topical section gives (`subject_history`, `earlier_work`, `asked_before`: a session, a chat or a turn with what was asked and how it ended) was judged by reading: related when it shows work on what the prompt asks, unrelated otherwise. The judging is one reader's, the agent that built this. The prompts and the lines are the owner's and are not in this file.

| Measure, 99 first prompts | before | round one | now |
|---|---|---|---|
| Prompts with a topical section | 1 | 28 | 31 |
| Prompts that got a line related to what they ask | 1 (1%) | 16 (16%) | 20 (20%) |
| Prompts that got only unrelated lines | 0 | 12 | 11 |
| Lines given | 1 | 81 | 85 |
| Lines that are related | 1 | 20 (25%) | 27 (32%) |
| … of `subject_history` | - | 19 of 80 (24%) | 18 of 74 (24%) |
| … of `asked_before` | - | - | 8 of 10 (80%) |
| Held-out prompts (67) that got a related line | 1 | 12 (18%) | 16 (24%) |
| Dev prompts (32) that got a related line | 0 | 4 (12%) | 4 (12%) |

The prompt hook gives the same as the preflight on all 99. By the same judging, related earlier work exists for 42 of the 99 (a related request among the candidates read, or a related line of any build); a related line is now given for 20 of those 42 (48%), from 16 (38%). For the other 57 none was found among the candidates read, which is not proof that none exists.

What the first round's "8%" on real prompts measured was something else: sessions of 14 days or more before, by shared files (section 4). On that replay the figures now are:

| Measure, 134 real prompts of 38 sessions | before | round one | now |
|---|---|---|---|
| Prompts that got a session of before the moment | 55 (41%) | 58 (43%) | 62 (46%) |
| … one that changed a file the session went on to change | 38 (28%) | 40 (30%) | 43 (32%) |
| Prompts that got a session of 14 days or more before | 6 (4%) | 11 (8%) | 13 (10%) |
| … one that changed a file the session went on to change | 4 (3%) | 6 (4%) | 7 (5%) |
| Prompts with the section `subject_history` | 0 | 11 (8%) | 11 (8%) |
| Characters of the preflight, median | 5,072 | 5,239 | 5,620 |

The turns file starts on 2026-12-12, and at the moments of 132 of the 134 prompts it was still empty, so the sections on recent work had nothing to read there. That part of the low figure is the replay's, not the product's.

## 14. The section `asked_before`

The word measure was first built with a bar of 0.32 and judged on the held-out prompts before any build ran on them: a third of what it gave was related. It was taken out, and put back with the bar the judging supports:

| Bar | Held out (67): lines given | related | prompts with a related line | Dev (32): lines given | related | not judged |
|---|---|---|---|---|---|---|
| 0.32 | 53 | 19 (36%) | 15 | 23 | 4 | 12 |
| 0.40 | 26 | 14 (54%) | 11 | 10 | 4 | 3 |
| 0.45 | 14 | 11 (79%) | 9 | 6 | 2 | 3 |
| 0.50 (built) | 10 | 9 (90%) | 7 | 3 | 2 | 0 |
| 0.55 | 5 | 5 | 5 | 2 | 2 | 0 |

The bar was chosen after the held-out judging, so the 90% is not a prediction. The shipped binary gives the section for 8 of the 99 first prompts, 10 lines, 8 related; of the two unrelated ones, one shares a sentence of instructions with the prompt and the other a few common words. A section is 737 characters at the median, 981 at most.

On the 134 real prompts, which are mostly later prompts of a session, 26 got the section. In 14 of those every line is the replayed session itself: the registry dates an imported chat's entries at the chat's start, so the replay cannot cut them, and in real use that chat is the one that asks and is left out by its id. Of the other 22 lines 8 are related (36%); 3 of the 22 answer a prompt that is a host's text, not a person's. The unrelated ones are requests that share the fixed sentences an IDE puts around a plan ("Implement the plan as specified…", 4), plain commands that say the same and are about other work ("commit", "commit and push", 4) and others. So the section is worth most on the first prompt of a chat.

What it costs, whole process, median of six rounds on eight prompts that name nothing, a build without the section and this one taking turns:

| | without | now |
|---|---|---|
| Prompt hook | 339 ms | 365 ms (+26) |
| `ax_preflight` over MCP | 936 ms | 975 ms (+39) |

The first build of it cost 115 ms on the hook (385 to 500). The query for the chats' requests took about 180 ms: with a bound `LIMIT` SQLite 3.46 started from the project's chats and sorted. `CROSS JOIN` keeps the entries the outer loop: about 25 ms. The subject's query had the same shape and has the same fix. The chat's other ids are now looked up only when a request is alike.

All of it against the build before this spec, median of three rounds:

| Group | MCP before | now | Hook before | now |
|---|---|---|---|---|
| A task on a subject (8) | 911 ms | 938 ms | 334 ms | 383 ms |
| A period question (6) | 947 ms | 1,015 ms | 442 ms | 550 ms |
| Neither (8) | 944 ms | 961 ms | 336 ms | 371 ms |

## 15. The subject section on real first prompts

Reading the 64 lines the first round's section gave for the held-out prompts showed that 15 were related (23%). What was changed for it, each with what it removed there:

- **A prompt that is a document names no subject** (more than 120 words that say something). Three held-out prompts were a pasted plan or a handoff cut at 4,000 characters; their 9 lines were all unrelated. Among the held-out prompts that named a subject, the longest that was a request said 55 such words and the shortest document 327.
- **The path of a web address names no subject.** Two prompts took a name from a link.
- **A long message is one request.** The importer stores a message of more than 8,000 bytes as entries one after the other (175 of the copy's 2,933 user entries are 7,000 characters or longer). Each was a request of its own, so a chat that got one pasted plan counted as many turns on every name in it, and the short last part was shown as what the person asked.
- **A host's notice is no request**: "Briefly inform the user about the task result…" was the request of 15 to 22 "turns" of three chats.
- **Only what a person wrote is shown as asked.**
- **A request asks for a name at its start**, the first sixty words, as a prompt is read.

The subject section's lines: 19 related of 80 before these, 18 of 74 after. The share is the same (24%): most of its unrelated lines come from a name that is an everyday word in the prompt and a file name in the history, and these changes do not touch that.

The sets of the first round are unchanged: a task on an old subject gets the session that worked on it most for 12 of 12 (A) and 11 of 12 (B), over MCP and through the hook; four prompts in one chat reach the main session in 4 of 4 and 4 of 4; of the owner's prompts with a time word 1 of 5 and 1 of 8 get a period block.

## 16. No regression, and what the measuring found

- **Session replays.** T3: 346 of 346 calls give what round one gave on every measure (round one against the first build of this round, and that build against this one, where the sizes are equal too). T4: 16 of 16.
- **A period question is read from today.** The 40 questions were written for 2026-12-23. Run a day later, "three days ago" is another day and the expected days no longer fit: 12 of the 40 questions were then counted as not read. The lab now runs them on the day they were written for.
- **The default tool catalogue** went over its ceiling of 24,500 characters with the texts the first round added (25,785). They were cut to 24,937, 454 over main, and the ceiling was set to 24,950. That is a decision for the owner (see the spec).
- **One line of the lighter digest was wrong** in a build of this round: a chat whose request line is an envelope or a resumed summary was named by that line. Such a chat is now read in full, and the blocks are equal to the first round's but for the day lists.

## 17. Tried and not built

Each on the same 99 first prompts and judgments unless it says otherwise.

- **Only the sessions in which the person asked for the subject, or that changed files of that name.** On a test build: 47 lines instead of 81 and still 20 related ones (43%), but a related line for 11 prompts instead of 16. On the dev prompts alone the share of related lines went from 29% to 25%. It trades the thing the owner asked for (a new chat that has what there is) for fewer lines.
- **A second word of the prompt in the session's turns**, to tell a related session from one that names the subject in passing. Of the judged held-out lines, 5 of 13 related sessions hold two or more of the prompt's other words, and 25 of 45 unrelated ones. It does not tell them apart.
- **Likeness by meaning** instead of by words, with the embedding model ax ships (multilingual-e5-small), on the 245 judged pairs of a prompt and an earlier request. Related pairs have a cosine of 0.888 at the median, unrelated ones 0.873 (dev: 0.868). At its best bar (0.90) 43% of what it would give on the held-out prompts is related (10 of 23) and 62% on dev (10 of 16); the word measure at 0.5 gives 90% and 67%. The pairs were found by words first, so this says nothing on pairs that are alike in meaning and share no word.
- **A plain word as a subject** (rare, asked for twice, a session of three turns, written after an article). It took a word of 12 of the 32 dev prompts; by reading, about 2 of those were what the prompt was about.
- **The registry for the sections on recent work.** Of the 789 requests of the last 14 days of the copy, 31 (4%) are in the registry alone, all of 10 to 14 December, and the block `<ax_recent_work>` already reads the registry for the last two days.
- **Sessions by shared files**: section 10.

## 18. Tests on the tree of this build

Every test binary of the crates this work touches was run to its end (`--no-fail-fast`), on the tree the binary was built from:

| | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `ax-memory`, all targets | 401 pass, 1 fails, 4 ignored |
| `ax-offline`, all targets | 92 pass, 1 fails |
| `ax-usage`, all targets | 924 pass, 5 ignored |
| `ax-mcp`, all targets | 873 pass, 1 fails in this run, 3 ignored |
| `ax-cli` with the headless features, all targets | 500 pass, 1 fails |
| `cargo clippy -D warnings`, the four libraries and `ax-cli`, all targets | clean |
| Site tests | 163 pass, 0 fail, 2 skipped |

The four failures:

- `folder_sync::s7_unreadable_files_and_folders_keep_their_memories` (`ax-memory`), `spool::a_read_only_spool_reports_an_error` (`ax-offline`) and `uninit_confirm::a_hook_that_cannot_be_cleaned_keeps_the_ax_directory` (`ax-cli`) make a file unreadable or read-only and expect an error. The sandbox runs as root, which may read and write them. Run as a user without root rights, the three test binaries pass: 10, 19 and 3 tests.
- `test_env::tests::tests_never_see_the_real_home_or_usage_database` (`ax-mcp`) failed in 2 of 4 runs of the whole unit suite and passes alone (3 of 3). It finds another test's home folder in the environment. The test and the guards it relies on are not changed by this work.

# Third round (2026-12-24): what the second round left open

The owner's request after the second round: what was listed as not solved must be solved after all. Each of the six items was measured first, on the judged first prompts, before anything was built. Four are solved by a rule; where a rule was found on prompts that had been looked at, it was then run on questions or prompts no rule was built on. For the two largest items the figures moved and part of the gap is still there: they are listed again at the end, with what was tried against them.

The figures of this part are of one binary, built as it ships from the tree of this commit: 72,211,800 bytes, sha256 `024abc7357cadb12f208a89051279f923a7481c3f9a51dd8f70b7c05bbacd9ab` ("now"). "Before" is the binary of the second round (`3c0443d8…`), "main" the branch before this spec. Every prompt was asked on the copy of the owner's stores, at its own moment, by a new chat. Related or unrelated is judged by reading, by the agent that built this, with the rule of section 13: a line is related when the session, chat or turn it shows worked on what the prompt asks.

## 19. A question about a period, in any words

A question about a period was known by its words for work ("gedaan", "worked on", "bezig"). In other words it got nothing, or what `ax_history` found on its verb. Now a question that opens with what, which or where and says at most two more words of its own is one too (`is_open_period_question`). Seven such questions and three tasks were tried while building; eight questions and four tasks or other questions were written down before the rule was built and asked once on the last build, on the day they were written for.

| | Before | Now |
|---|---|---|
| Questions in other words, tried while building: get the period's work | 1 of 7 | 6 of 7 |
| Tasks that name a period, tried while building: get a period block | 0 of 3 | 0 of 3 |
| Questions in other words, written down beforehand | 2 of 8 | 8 of 8 |
| Tasks and other questions that name a period, written down beforehand | 0 of 4 | 0 of 4 |
| The owner's real prompts that hold a time word: get a period block | 2 of 13 | 2 of 13 |
| The 40 period questions of sections 1 and 11: period read | 40 of 40 | 40 of 40 |
| The same: days with work that are named | 282 of 282 | 282 of 282 |

The prompt hook gives the same for all 22. The one question that still gets nothing asks how ("hoe ging het vorige week?"): the rule leaves out how, why and when, as "hoe werkt de export van vorige week?" asks for something else.

The chat that asks is left out of its own period, under each id it has. The test asks about today from a chat whose question a host's hook recorded a moment before under another id, beside two other chats: the block counts two requests in two chats and holds neither the question nor that id.

## 20. The subject section: the session that asked something like the prompt

Measured first, on the 24 first prompts of set FP that name a subject. The requests of other chats that the finder of section 14 weighs at 0.25 or more and that sit in a session that worked on the subject: 15, of which 12 are about what the prompt asks. Where that request is itself a turn that names the subject: 9 of 10. Where it is another request of such a session: 3 of 5. A request that alike in any session, of the 80 judged on the held-out prompts: 15. So the two together say what neither says alone, and half the bar is enough.

`rank_alike` puts those sessions first, with the request that reads like the prompt and how its turn ended. The first page as it was tried, each on the 99 first prompts of set FP with every line judged:

| First page of a subject | Before: three sessions in full | Tried: one in full, four more in one line | Tried: one session and no other | Now: three sessions, the others in one line |
|---|---|---|---|---|
| First prompts with a related line, any section | 20 | 27 | 23 | 27 |
| Lines of the section given in full: related | 16 of 66 | 13 of 25 | 13 of 25 | 13 of 25 |
| … of a session that asked something alike | – | 7 of 9 | 7 of 9 | 7 of 9 |
| … of the session it was last worked on | – | 6 of 16 | 6 of 16 | 6 of 16 |
| Sessions named in one line: related | – | 9 of 73 | – | 5 of 41 |
| Characters of the topical sections in unrelated lines | 22,019 | 21,836 | 11,442 | 17,587 |
| Real prompts (section 4): got a session of 14 days or more before | 13 of 134 | not measured | 9 of 134 | 12 of 134 |
| … one that changed a file the session went on to change | 7 | not measured | 6 | 9 |
| Task on an old topic, set A: got the session that worked on it most | 12 of 12 | not measured | 9 of 12 | 12 of 12 |
| … sessions with three turns or more on the topic that are given | 20 of 23 | not measured | 12 of 23 | 20 of 23 |

One session and no other gave the least unrelated text and named too little: the sets of sections 2 and 4, which count sessions and files and need no judging, went down. Four more sessions in one line each named mostly unrelated ones. Three sessions as before, the others in one line, keeps what those sets count.

The subject section alone, on the 24 prompts that have it:

| | Before | Now |
|---|---|---|
| Lines given in full that are related | 16 of 66 (24%) | 13 of 25 (52%) |
| Every line of the section that is related | 18 of 74 (24%) | 21 of 77 (27%) |
| Characters of the section | 37,755 | 33,062 |
| … in related lines | 7,548 | 9,582 |
| … in unrelated lines | 20,953 | 13,750 |

A session with nothing a person asked and no outcome kept said its id and no more. It now names the files of its last turn that changed any.

## 21. A set no rule was built on

The first prompts of set FP were all read while the rules of this round were found. The first prompts of the owner's chats before 2026-10-15 were not: 49, of which 32 have thirty kept turns or more before them. They were asked the same way on the binary of the second round and on the last one, and every line of both was judged once, after the last build.

| Set FO: 49 older first prompts | Before | Now |
|---|---|---|
| Prompts with a topical section | 10 | 12 |
| Prompts with a related line | 3 | 3 |
| Prompts with only unrelated lines | 7 | 9 |
| Lines, related | 9 of 29 | 7 of 29 |
| Subject lines in full, related | 5 of 23 | 5 of 13 |
| … of a session that asked something alike | – | 4 of 10 |
| Sessions named in one line, related | – | 1 of 10 |
| `asked_before` in full, related | 4 of 6 | 1 of 3 |
| `asked_before` named, related | – | 0 of 2 |
| Characters in related lines | 3,952 | 2,906 |
| Characters in unrelated lines | 8,315 | 6,956 |

On this set nothing more is related than before; there is less unrelated text. A session that asked something alike was about the prompt in 4 of 10 lines, against 7 of 9 on the set the rule was found on: the rule is right less often than set FP says. Three of the related requests `asked_before` gave before are now lines of the subject section.

## 22. `asked_before`: a second bar, fixed sentences, ax's own notice

- **Named, not given.** A request between 0.4 and 0.5 is named with the request only (`Possibly alike too`), up to three beside the three given in full.
- **A fixed sentence is not weighed.** A sentence of five words or more that three chats hold word for word. Of the sentences of the 99 first prompts, 213 are held by no earlier chat, 8 by one and 1 by 32 (a path): none by two to nine, so a task a person asks again is not taken for one. The sentences a host puts around a plan are held by seven or eight earlier chats at the moments of the real prompts that hold them.
- **"Agent turn changed N file(s)"** is what ax writes as the request of a turn it got no prompt of. It was read as a person's request.

| | Before | Now |
|---|---|---|
| First prompts (99): requests given in full, related | 8 of 10 | 7 of 9 |
| First prompts: requests named, related | – | 6 of 25 |
| First prompts whose only related line is a named request | – | 5 |
| Real prompts (134): prompts with the section | 26 | 34 |
| … that name only the replayed session itself (see section 14) | 14 | 11 |
| Real prompts: requests of other chats given in full, related | 8 of 22 | 8 of 15 |
| Real prompts: requests named, related | – | 15 of 31 |
| Real prompts with a related request of another chat | 4 | 12 |

The seven unrelated full lines that are gone on the real prompts: four shared only a host's sentences around a plan, three answered a prompt that was ax's own notice. One of the eight related requests of the first prompts is now a line of the subject section, as its session worked on the subject.

## 23. What a new chat gets on its first prompt

| The 99 first prompts of set FP | Before | Now |
|---|---|---|
| With a topical section | 31 | 44 |
| With a related line | 20 (20%) | 27 (27%) |
| … of the 42 for which related earlier work exists by the judging | 48% | 64% |
| … on the held-out part (67) | 16 | 21 |
| … on the part looked at while the second round was built (32) | 4 | 6 |
| With a related line that is given in full | 20 | 18 |
| With only unrelated lines | 11 | 17 |
| Lines, related | 27 of 85 | 35 of 112 |
| Characters of the topical sections | 44,942 | 47,418 |
| … in related lines | 11,079 | 13,696 |
| … in unrelated lines | 22,019 | 17,587 |

Seven prompts gained a related line and none lost one: one through the session that asked something alike, five through a named request, one through a turn of a session. The prompt hook gives the same topical sections as `ax_preflight` on all 99. Eight prompts that had no topical section now get one with only unrelated lines, one or two named requests each; two that had only unrelated lines now have a related one.

Of the 42 prompts with related earlier work, 15 still get none of it. For 10 the best related request reads too little like the prompt (0.21 to 0.36, where one request in five is related). For 4 the finder has nothing to weigh: the prompt holds fewer than three words that the first line of an earlier request holds, or the related request shares fewer than two with it. For 1 the related session worked on the subject and is not among the three the page names.

## 24. The later prompts of real sessions

The 134 real prompts of section 4, each asked by a new chat at its own moment:

| | Before | Now |
|---|---|---|
| Got a session of before the moment | 62 (46%) | 66 (49%) |
| … one that changed a file the session went on to change | 43 | 46 |
| Got a session of 14 days or more before | 13 (10%) | 12 (9%) |
| … one that changed a file the session went on to change | 7 | 9 |
| Subject sections that name a session that changed such a file | 4 of 11 | 4 of 11 |
| Preflight characters, median | 5,620 | 5,684 |

A task on an old topic (section 2), sets A and B: the session that worked on it most 12 of 12 and 11 of 12, before and now; sessions with three turns or more on the topic that are given 20 of 23 and 18 of 25, before and now. Old turns on the topic that are given went from 29 to 25 of 221 and from 29 to 22 of 272: a session named in one line does not show how its turn ended. Four prompts in one new chat (section 3): every later prompt still adds an old turn (12 of 12 in both sets), and by the fourth prompt 49 of 120 and 53 of 103 old turns are given, against 53 and 55.

## 25. What it costs

Median of the whole process, the two binaries taking turns on the same state, four rounds:

| | Before → now, `ax_preflight` | Before → now, prompt hook | Main → now, `ax_preflight` | Main → now, prompt hook |
|---|---|---|---|---|
| A prompt that names a subject | 876 → 884 ms | 343 → 358 ms | 834 → 864 ms | 304 → 351 ms |
| A question about a period | 956 → 964 ms | 505 → 504 ms | 855 → 931 ms | 412 → 505 ms |
| A prompt that names neither | 877 → 884 ms | 341 → 349 ms | 858 → 871 ms | 305 → 348 ms |

The requests that read like a prompt are looked up once for a prompt and shared by the subject section and `asked_before`.

## 26. No regression

- The session replays of the feature-handoff spec: T3 equal on every measure at 346 of 346 calls, also in size; T4 16 of 16.
- The 40 period questions: equal on every measure (table of section 19); requests whose chat is named 9,272 of 14,358, before and now.
- The sets of sections 2 and 3: see section 24.

## 27. Tried and not built

- **One session on the first page of a subject, and four more in one line each.** See the table of section 20.
- **A line only for sessions that asked for the subject by name.** With four sessions named in one line each, 4 of the 19 that asked for it were related and 5 of the 56 that did not: both too few to tell them apart.
- **Words and meaning together.** Of the requests between 0.4 and 0.5 on the held-out prompts, those whose text is also close by meaning (cosine 0.88 or more, the model ax ships for search by meaning): 2 related of 6.
- **Meaning for the lines of a subject.** Between the prompt and the request a line shows: 8 related of the 12 lines at 0.88 or more (related median 0.878, unrelated 0.835). It needs the model, which takes about 0.8 s to load in a new process (`ax recall` 1,044 ms with it, 225 ms without): the prompt hook is a new process for every prompt, so only a server that stays up could use it. Not built.
- **A shared term of two words**, two words that stand next to each other in both. Between 0.25 and 0.4: 10 related of 30 requests with one, 18 of 74 without. Product names are shared terms too.
- **Other weights.** How rare a word is read from every text instead of from requests, and the share of a request by weight instead of by count: the ordering of the 206 judged pairs is as good (area under the curve 0.70 to 0.72, against 0.68 as built), with no more related requests at the top.
- **How rare a word is, read from whole requests.** It is read from the first line ax keeps of a request, eighty characters. Read from whole requests, 916 of the 1,405 words of the first prompts are weighed instead of 654. Of the judged requests at 0.4 or more, 19 are then related and 11 not, against 18 and 16; at 0.5 or more 11 and 6, against 11 and 2. It needs every request read for each prompt or a count kept beside them. Not built.

## 28. Tests on the tree of this build

Every test binary of the crates this work touches was run to its end (`--no-fail-fast`), on the tree the binary was built from:

| | Result |
|---|---|
| `cargo fmt --all --check` | clean |
| `ax-memory`, all targets | 408 pass, 1 fails, 4 ignored |
| `ax-offline`, all targets | 92 pass, 1 fails |
| `ax-usage`, all targets | 925 pass, 5 ignored |
| `ax-mcp`, all targets | 877 pass, 3 ignored |
| `ax-cli` with the headless features, all targets | 500 pass, 1 fails |
| `cargo clippy -D warnings`, the four libraries and `ax-cli`, all targets | clean |
| Site tests | 163 pass, 0 fail, 2 skipped |

The three failures are the three of section 18 that make a file unreadable or read-only and expect an error, in a sandbox that runs as root. Run as a user without root rights, the three test binaries pass: 10, 19 and 3 tests. The `ax-mcp` test that failed in some runs of the second round passed in this one.

New in this round: `an_open_question_about_a_period_asks_for_all_of_it_in_any_words`, `a_request_less_alike_is_named_with_its_request_only`, `the_less_alike_are_named_beside_the_most_alike_and_the_least_are_not`, `a_request_is_weighed_without_the_fixed_sentences_of_the_prompt` and `a_chat_is_the_same_chat_behind_an_importers_prefix` (unit tests); `a_sentence_three_chats_hold_word_for_word_is_not_weighed` (`crates/ax-memory/tests/asked.rs`; run once with the rule switched off, it fails); `the_sessions_that_asked_something_like_the_prompt_come_first` and `a_session_with_nothing_asked_names_the_files_of_its_last_turn` (`crates/ax-memory/tests/subject.rs`); `a_session_that_asked_something_like_the_task_comes_first`, `the_hook_gives_the_alike_session_and_the_preflight_does_not_repeat_it` and `an_open_question_about_a_period_gets_it_without_the_chat_that_asks` (`crates/ax-mcp/tests/long_memory_preflight.rs`). The tests of the first page of a subject follow the page as it is now.

Four comments were set to the last figures after the measured build and that test run, each in the number of lines it had. The tree was built again and gives the same file, byte for byte, and the tests of `ax-memory` and clippy were run again on it: 408 pass, the same one fails, clean. An earlier wording of those comments, a line longer or shorter, gave a file of the same size with another hash: the line numbers a build carries had moved.

## What is not solved

- **Most first prompts still get nothing related.** 27 of 99 do (20 before), and on the older prompts no rule was built on 3 of 49, before and now. By the judging, related earlier work exists for 42 of the 99; 15 of those get none (section 23). Words, names, shared terms, other weights and meaning were tried against it (section 27); none tells a related request from an unrelated one where they read this little alike.
- **Most lines of the subject section are still unrelated**: 21 of 77 are related (18 of 74 before). What changed is which lines are long: of the lines given in full 13 of 25 are related (16 of 66 before), and the unrelated text of the section is a third less. A name that is an everyday word in the prompt and a file name in the history is still taken as a subject.
- **The rule for a session that asked something alike is right less often than the set it was found on says**: 4 of 10 lines on the older prompts, 7 of 9 on set FP.
- **A request named with `Possibly alike too` is about the same thing in one case of four on a first prompt** (6 of 25), and six more first prompts get a section with only such unrelated lines.
- **A plain command** ("commit and push") still reads like the same command in another chat: three of the seven unrelated requests still given in full for the real prompts.
- **A question that asks how a period went** gets no period block.

## Not checked

- macOS and Windows: no build, nothing installed on the owner's Mac, so his rule to validate every change there (call log, sessions, vault, tokens against the database) was not carried out. The sandbox has no macOS and cannot fetch the Rust parts for another target (`static.rust-lang.org` is blocked by its network settings). The figures are of a linux-x64 build.
- The owner's real database of 2.3 GB and his real registry, through ax. The lab holds the vault's memories without the graph changes, file changes, git and episode kinds, and the registry of this one project. By hand in SQLite on the copies of the real ones: the count of kept turns takes 0.9 ms, a subject's count 0.01 to 0.05 ms, reading its turns 0.05 to 0.34 ms, the requests of a month 1.3 ms.
- Whether an agent works better with any of this. No agent was run.
- The released 2026.13.14 on the real prompts and the first prompts: it cannot be run with a set clock.
- The judging of related and unrelated by a second reader. The lines of the last build were judged by the agent that built it, and the rules of this round were found on prompts whose judging it knew.
- The prompt hook on the older first prompts of section 21: they were asked through `ax_preflight` only.
- A server that stays up (the MCP server of an IDE): every figure is of a new process per prompt, as the prompt hook and `ax tool` are.
