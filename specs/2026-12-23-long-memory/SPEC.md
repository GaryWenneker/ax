# A new chat knows what was done a month ago

Status: **DRAFT**. Written and built on 2026-12-23 on the owner's request of that day; it records what was built. It is not approved: capture is not approval.

The request (owner, 2026-12-23): when he asks another assistant what he did a month ago, it still knows; a new, clean chat with ax should know too. A task he gives an agent should come with what is known about its subject, and where the first preflight gives too little, the information should come up during the turns that follow. He asked to check and test this, and to see what more can be done. His standing instruction of the same day holds: go on adjusting, test everything locally, merge nothing into `main`.

This spec follows `specs/2026-12-21-session-aware-preflight` and `specs/2026-12-22-feature-handoff`. Those give a new chat where work was left in the last two weeks. This one is about everything before that.

## Current state

Measured on 2026-12-23 with released ax 2026.13.14 on a copy of the owner's project (see EVIDENCE.md for the figures).

- The history is there: the vault keeps 1,301 enabled turn memories since 2026-09-24, the session registry 2,786 requests of the project since August.
- The two stores are not the same history. The kept turns are what ax's own hooks recorded; the registry also holds the chats of every other agent and the ones ax imported. Per month, kept turns against registry requests: August 0 and 64, September 97 and 509, October 160 and 453, November 419 and 831, December 625 and 929. Of the 166 registry sessions of November, 134 have no kept turn.
- A question about a period is answered when the period is one of the phrases the reader knows: today, yesterday, this or last week or month, "last N days", "N days ago", a date as `YYYY-MM-DD`. "Een maand geleden", "in oktober" and "op 27 november" are not read: preflight gives nothing, and `ax_history` searches for the words "maand geleden".
- A period that is read gets its first 4,000 characters of a list of every request. For "last month" that was 4 of the 12 days with work.
- A task on a subject older sessions worked on gets nothing in preflight: 0 of 12 prompts in the first test set, 1 of 12 in the second. The recent-work sections read the last 1 MB of `turns.jsonl` (the file held ten days of work in 1.4 MB) and turn memories of the last 14 days.
- The tools do find it when the agent asks: `ax_history query=<subject>` names earlier work on the subject for 24 of 24 subjects.
- Later prompts of the same chat get nothing more: 0 of 24 follow-up turns added an old turn.

## What is built

### 1. More ways to name a period

`ax_memory::named_period` and `period_in_question` (`crates/ax-memory/src/history.rs`) read, in English and Dutch:

- a count back: "3 days ago" is that day, "two weeks ago" that calendar week, "een maand geleden" that calendar month, "a year ago" that year. One of each is yesterday, last week, last month and last year, as "1 dag geleden" already was yesterday. A count is a number or a word up to twelve;
- a month ("in oktober", "October 2025", "begin november", "eind november"), a date in words ("27 november", "November 27th", "3 december 2025"), a year ("in 2025", "dit jaar", "vorig jaar");
- a weekday ("last Monday", "afgelopen maandag"), "last weekend";
- a stretch until now ("afgelopen twee weken", "the last 2 months", "since Monday", "sinds 1 december");
- a week by its number or place ("week 49", "week 2 2025", "the week before last"), and more parts of a day ("gisterenavond", "last night");
- a quarter ("last quarter", "vorig kwartaal", "this quarter", "Q3", "Q3 2025", "derde kwartaal");
- a day of the month said alone ("on the 12th", "op de 3e"): that day of this month, or of last month when it is still to come. In a question it is read only when the question asks about nothing else, because "the 3rd" in a task is as often a line or a step.

Inside a sentence a bare month, year or weekday is no period ("you may run the tests", "maandag ga ik verder"): it needs "in", "last", a day number or a year next to it. A month, a week, a quarter or a date that names no year is read there only when it lies in the last half year, and a day still to come is no period: "merge het op 24 december" is a plan, and "in januari" said in December is as likely next month. As a value for `--since` it is the newest one. A question is found by the first run of up to five words that names a period, longest first. More words frame a question about a period ("bezig", "deed", "werkte", "gebouwd", "geef", "working", "built").

A question about a period in words that are no such frame words is one too (`is_open_period_question`): "wat heb ik vorige week uitgespookt?", "welke dingen heb ik in november opgepakt?". It opens with what, which or where ("wat", "welke", "waar", "what", "which", "where") and says at most two more words that say something. The list of frame words cannot hold every verb a person uses for work, and such a question got no answer. A task that names a period ("fix de bug van vorige week") and a question that asks why, when or how are none.

The same reader serves `ax history`, `ax_history`, `ax recall --since` and the preflight, so all of them read the new forms.

### 2. The whole of a long period

`ax_usage::work_overview::overview_within` gives the work of a period within a budget: the list of every request when that fits, otherwise a digest (`format_digest`): every day with work, its counts, and the chats that asked most with their ids and what they were called; what does not fit on a day is counted. The branches merged in the period come first, the one that brought in the most commits first. A period with more days than fit is grouped by week, a longer one by month. The preflight's `<ax_period_history>` block uses it (4,000 characters, as before).

What each merge brought in is counted from one `git log` of the period (`merged_in_period`), in memory. The first build asked git per merge: a question about November, with 231 merges, took 14 seconds.

A week or a month of the digest names its days with work in one line (`Days with work: 1–3, 5, 8, 9, 27`), so a quarter or a year still says on which days there was work. A period whose list of requests cannot fit the budget (twelve characters a request and thirty a chat at the least) is read from the requests alone: the answers of its chats are not read, except for a chat whose request line is an envelope or a resumed summary. The commits of each folder and the merges are read from git side by side.

The chat that asks is left out of its period (`overview_within(…, own)`): its own question was listed as a request of today. It is left out under each id it has: the one it gave, and the sessions that recorded this very prompt a moment ago (the host's hook, an importer).

### 3. The subject a prompt names

New module `crates/ax-memory/src/subject.rs`. A subject is a name, not an everyday word: a word or a run of words of the prompt that

- few kept turns hold: at most 3 in 100 (at least two, at most twelve in a short history),
- the history writes as a folder of a path, a file name or an identifier, and
- one session worked on in three turns or more.

Word counts alone do not tell a name from a verb in this history: Dutch requests and English answers make "sneller" as rare as a feature's name. Candidates are names written as one (`spec_hierarchy`, `headless-replication`), runs of two or three plain words that the history writes as one name, and single words. The rarest are the subject, at most three.

A prompt that is a document names no subject: a pasted plan, a handoff or a log (more than 120 words that say something, fenced blocks and web addresses not counted) holds names by the dozen and is about none of them. The path of a web address names none either.

Its history is every enabled turn memory that holds it, by chat. A session worked on it when two turns or more hold it or the person asked for it; a single turn that only lists one of its files is counted and not given. A person asks for a subject where a request of theirs names it in its first sixty words (`asks_for`), the part of a prompt that is read for a subject too: the rest of a pasted plan, a notice of the host and another agent's message ask for nothing. The order: the session it was last worked on in (one that asked for it or spent three turns on it), the one that worked on it most, the others by how much. A session that asked something like the prompt comes before all of them (section 5).

### 4. The chats the registry recorded

New module `crates/ax-usage/src/subject_chats.rs`. The kept turns are half of a month ago and little of what is older, so the subject's history also reads the chats of the session registry (`ax_durable_entry`, the transcript of every agent's chat, also the imported ones):

- a chat's turn on the subject is a request that holds it, or the request before an answer that holds it, with the end of the last answer before the next request;
- a long message is one request. The importer stores a message of more than 8,000 bytes as entries one after the other; each was read as a request of its own, so the end of a pasted plan was what the person "asked". An entry that follows a full entry of the same kind is the rest of that message;
- the fixed opening a host gives a finished background task ("Briefly inform the user about the task result…") is a notice, not a request;
- a chat the kept turns have too is given once, from the kept turns: by its id (the registry writes an imported chat as `cur_<id>`, `vsc_<id>`), and turn by turn by the request both hold. A chat two importers read (`cur_<id>` and `curide_<id>`) is one chat;
- up to twelve chats are read for a subject, the ones with the most on it;
- the chat that asks is left out under every id it has. A host's hook records a prompt under the host's id before the agent asks ax about it under ax's own, and an importer files the chat under a third (`cur_<id>`): the session that recorded this very prompt in the last half hour is the chat that asks (a prompt too short to tell apart: the same words in the last three minutes), and the chat's state keeps that id for its later prompts. The kept turns of that id are left out too;
- when the kept turns know no name of the prompt, a name written as one (`label_printer`, `stock-sync`) that fewer than two kept turns hold is looked up in the chats by the same rule: few entries hold it (at most 3 in 100), one chat has three or more of them, a person asked about it, and one joined by `-` or `.` is written there as a folder or a file name and has no part of one or two letters. A name the kept turns hold and did not take is none in the chats either. Plain words are judged by the kept turns alone: every prompt has many, and a lookup per word would be paid by every prompt;
- among the first three sessions of the list one is a chat while kept sessions can fill the rest: a kept session says what was changed and how its turn ended, a chat what was said.

The registry's index is a trigram one. A name of two or three words is searched as it is written with a space, `-`, `_` or `.` between them, so a short word of it ("qa" in `qa_board`) still narrows the search; the entries found are then read for the words next to each other.

### 5. The section `subject_history`

`ax_preflight` and the prompt hook add it for the person's own prompt (not for a host's notification or another agent's message), in at most 1,800 characters:

- a head with the counts and the days;
- three sessions on the first page. In full, with what was asked and how it ended: the sessions that asked something like the prompt (`rank_alike`: a request of the session that the finder of section 6 weighs at 0.25 or more), the most alike first, each with that request and the end of that turn's outcome (`Asked there, like this prompt: …`). When none did, the one session the subject was last worked on, with the first request that names the subject (or, when none of its requests names it, the first request the session kept) and the end of its last outcome. The other sessions of the three in one line each: their days, their id, how many of their turns are on the subject and what they asked. A recorded chat is a line `chat <id>`. Only what a person wrote is shown as asked: a turn a notice started says `(no request of the person)`, and a session with nothing asked and no outcome kept names the files of its last turn;
- one request is one thing asked: the kept turn of a request and the recorded chat that holds the same request give it to one session, the kept one;
- up to three decisions, fixes or notes the Vault keeps on it;
- on the next page the turns of the sessions the chat has, newest first, five on a page: what was asked, how it ended, its files. Then up to six more sessions in shorter lines, then their turns, and so on: a subject many sessions worked on would otherwise spend every page on naming them.

A chat gets every session and turn once (`.ax/intel/subject-shown.json`, per chat, kept seven days), at most four pages of one subject by itself, then one line that says where the rest is. The turns of the chat that asks are left out. A follow-up that names no subject is about the subject the chat named before, for three prompts and two hours; a prompt of thirty words or more stands on its own. The same prompt twice within two minutes gets the same page, and under another chat id (the hook, then the agent's own preflight) nothing; that preflight's `asked_before` does not give a session of the hook's page again either (`given_page`). A session another section of the same preflight names is left out.

`ax intel subject "<prompt>"` and `ax_intel action=subject` give the first page for a prompt and say so when it names no subject.

### 6. The section `asked_before`

New module `crates/ax-memory/src/asked.rs`. Most tasks name what they are about in everyday words, not by a name, and then it is the words together that tell what the task is about. `ax_preflight` and the prompt hook add the requests the person wrote before in other chats that read like the prompt, each with how its turn ended, in at most 1,500 characters:

- a request is like the prompt when the two share two words or more (endings off, function words, web addresses and pasted blocks left out) and those words are enough of both: of the prompt, each word by how rare it is in the request lines of the kept turns, and of the request itself, by count. The measure is the geometric mean of the two shares;
- from 0.5 on a request is given with how its turn ended. Words tell little below it: on the first prompts of real chats a third of the requests found at 0.32 were about the same thing, half at 0.4 and nine in ten at 0.5 (see the evidence). From 0.4 to 0.5 a request is named under `Possibly alike too`, with the request only and up to three of them: the agent that reads the line can tell whether it fits and read the turn. From 0.25 on a request counts for a session that also worked on the subject the prompt names (section 5);
- a sentence of five words or more that three chats hold word for word is a fixed text (`without_fixed_sentences`): what a host puts around a plan it hands over, a standing instruction. The prompt is weighed without it, and so is each request that holds the same sentence;
- the kept turns and the registry's chats are read (`ChatSubjects::requests_with`, `answer_to`), up to three requests are given in full and up to three named, one per chat, the most alike first. The requests are looked up once for a prompt and shared with the subject section (`AlikeRequests`);
- a chat gets a request once (`.ax/intel/asked-shown.json`, per chat, kept seven days), the turns of the chat that asks are left out under every id it has, and a session or a turn another section of the same preflight names is not given again;
- only for the person's own prompt, and only from what a person wrote: a notice, another agent's message and the rest of a long message are no requests, and neither is what ax itself writes for a turn it got no prompt of (`Agent turn changed 2 file(s)`).

`ax intel asked "<prompt>"` and `ax_intel action=asked` give the same for a prompt.

## Measured by

By the rule `measure-on-real-sessions`, on a copy of the owner's stores (the recall lab), every prompt from the same state:

- period questions: is the period read, which share of the days with work and of the requests' chats the preflight names;
- a task on a subject old sessions worked on and the last two weeks did not: does the new chat get any earlier work on it, the session that worked on it most, the session it was last worked on in;
- four prompts in one new chat: does each later prompt add something not given before;
- real prompts of real sessions, each asked by a new chat at its own moment with the stores cut and the clock set there: how often an old session is named, and whether it changed a file the real session went on to change;
- the first prompt of every recorded chat since 2026-10-15 (99), asked the same way: every line the topical sections give is judged by reading, related to what the prompt asks or not;
- the first prompt of every recorded chat before 2026-10-15 (49), which no rule was built or tuned on: judged the same way, once, on the last build;
- no regression of the session replays T3 and T4 of the feature-handoff spec, and the time a preflight takes.

Two sets each: one looked at while building, one held out.

## Not in this spec

- A subject that is no name ("maak de sidebar smaller") is no subject: an everyday word finds too much that is unrelated. Such a task gets the section `asked_before` when another chat asked something that reads like it. A rule that takes a plain word as a subject (rare, asked for twice, a session of three turns) was tried on 32 first prompts: it took a word of 12 of them, and about 2 of those were what the prompt was about. Not built.
- The sections `where_you_left_off` and `earlier_work` read the turns file, which starts on 2026-12-12. The preflight's block `<ax_recent_work>` already gives the latest requests of the project's other chats from the registry, for the last two days. Of the 789 requests of the last 14 days of the copy, 31 (4%) are in the registry alone, all from 10 to 14 December. Nothing was built for it.
- A stricter rule for which sessions are on a subject (only the ones in which the person asked for it, or that changed files of that name). It halved the unrelated lines and lost a related line for 5 of 16 first prompts. Not built (see the evidence).
- One session on the first page of a subject and no other, or four more in one line each. The first named too little (fewer old sessions and fewer of the sessions that changed the files the work went on to change), the second named mostly unrelated ones. Not built (section 20 of the evidence).
- Likeness by meaning. For the lines of a subject it tells more than words do (8 of the 12 lines closest to the prompt were related), and it needs the model that search by meaning loads: about 0.8 s in a new process, which the prompt hook is for every prompt. A server that stays up could use it. Not built.
- Other ways to weigh the words of a request: a shared term of two words, how rare a word is in every text or in whole requests instead of their first line. None told related requests from unrelated ones better (section 27 of the evidence).
- A plain word that only the recorded chats know as a name.
- A chat's files. The registry keeps what was said, not what was changed.
- A digest for `ax_history` itself: the tool still lists every request, a page at a time.
- A summary by a model. The section is what was recorded, shortened by rule.

## Decisions for the owner

1. **The reading of "a month ago".** Built: the calendar month before this one, so it is the same as "last month" and holds the same day a month back. The other reading is the days around that day.
2. **How long a chat keeps its subject.** Built: three later prompts within two hours.
3. **Room.** Built: 1,800 characters a page on top of the other sections.
4. **Chats of other agents in the section.** Built: every recorded chat of the project counts, whichever agent it was (Cursor, Copilot, Claude). They are named by the id the registry gives them.
5. **The bars of `asked_before`.** Built: from 0.5 a request is given with how it ended (7 of the 9 given on the first prompts were related), from 0.4 it is named with the request only (6 of 25). Without the second bar five first prompts fewer get something related, and eight fewer get a section with only unrelated lines.
6. **The size of the default tool catalogue.** The texts this work added to `ax_preflight`, `ax_session` and `ax_history` put it over its ceiling of 24,500 characters. They were cut to 454 characters over what main has, and the ceiling in `catalog_payload_size.rs` was raised to 24,950. The other way is to cut 454 characters elsewhere.
7. **The first page of a subject.** Built: three sessions as before, in full only the ones that asked something like the prompt or else the one it was last worked on, the others in one line each. Of the lines in full 13 of 25 are then related on the first prompts (16 of 66 before), and of the sessions in one line 5 of 41. Naming no other session gives the least unrelated text and names fewer of the sessions that matter by the counts that need no judging.
8. **A question that asks how a period went** ("hoe ging het vorige week?"). Built: it gets no period block, as a question that opens with how, why or when usually asks for something else than what was done.
