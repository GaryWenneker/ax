---
title: Project intelligence
description: What ax keeps about your work on a project, per person in .ax/ - turn summaries, topic notes, versioned artifacts and proposed memories - and how agents read and write it.
---

Project intelligence is what ax knows about the work done on a project: what was asked, what came out, which documents were written, and what is worth remembering. A new agent turn about a topic starts with that context, so the agent does not re-derive what an earlier turn already found.

![Earlier work for a prompt](/screenshots/ax-admin-detail-intel-earlier-work.png)

Everything lives in the project's `.ax/` folder. It is per person and never goes into git: `.ax/.gitignore` keeps it out, and each folder ax writes adds its own `.gitignore` as well.

![AX Admin: Project intelligence with topics, proposed memories and kept turns](/screenshots/ax-admin-page-memory-intel.png)

## Where it is stored

| Folder | What it holds | Written by |
|---|---|---|
| `.ax/memory/` | [Project memory](/guides/project-memory/): `MEMORY.md` (the index) and one Markdown note per topic | the agent (`ax_project_memory`), you (`ax notes`, AX Admin) |
| `.ax/artifacts/<slug>/` | One versioned document: `v1.md`, `v2.md`, ... and `meta.json` (title, kind, topic, session, created, updated, versions with their note) | the agent (`ax_artifact`), you (`ax artifact`, AX Admin) |
| `.ax/intel/turns.jsonl` | One line per finished turn: request, outcome, changed files, commits, session, branch, the spec and step it is bound to, a summary, and who sent the request when it was not you | ax itself, when a turn finishes |
| `.ax/intel/features/` | One record per feature (a branch other than the default one): where it stands and what it took | ax itself, when a turn is kept |
| `.ax/intel/summaries.jsonl` | The local answer model's 1-3 sentence summary of a turn | ax, in the background |
| `.ax/intel/promoted.jsonl` | What ax added to the topic notes by itself, one line per source, so it is added once | ax itself, when a turn finishes |
| `.ax/intel/proposals.jsonl` | Memories proposed after a turn, with their status (pending, accepted, merged, dismissed) | the answer model or the agent (`ax_intel action=propose`) |
| the memory vault (`.ax/ax.db`) | Decisions, fixes, lessons and conventions with a trigger name | the agent (`ax_remember`), or accepting a proposal |

All files are append-only JSON lines or plain Markdown. A newer line for the same id replaces the older one. Text that looks like a credential is stored as `[redacted]`.

![ax history today --all lists per day the chats of every folder with their requests and answers, and the commits](/screenshots/cli-history-period.png)

## How ax writes it

**Every finished turn.** When a turn finishes (an [IDE hook](/guides/agent-hooks/), `ax turn finish`, or the next preflight closing it), ax writes a line to `.ax/intel/turns.jsonl` with a summary it builds without a model:

![ax turn finish --help](/screenshots/cli-help-turn-finish.png)

```text
Asked: Fix the ledger total that was off by one cent. Result: The ledger total is right again: rounding happens once, in Money::from_cents. Changed 2 file(s): src/money.rs, src/ledger.rs. Commits: 3f2a9c1e Round money once, at the edge.
```

- **A turn is one turn of one chat.** An IDE hook numbers the turns of each chat from 1, so ax tells a turn apart by its session and its id together. The first turn of every chat is its own turn, in the list of turns, in Earlier work and for the answer model's summary.
- **How much is kept.** A request up to 4000 characters, an outcome up to 1200.
- **Who asked.** When the request did not come from you, the line says who sent it in `speaker` (the table below). A turn with a `speaker` never adds a directive to the topic notes: "from now on…" in a message another agent sent is that agent's plan, not your convention.

| `speaker` | The request was |
|---|---|
| (absent) | your own words, also when a coordinator relayed them |
| `Task update` | a background task reporting that it finished |
| `Agent report` | another agent's message |
| `Coordinator` | a coordinator session's own note, with no words of yours in it |
| `Wake` | a wake message with no human message in it |

**With the local answer model.** When an [answer model](/guides/semantic-search/) is active, ax starts `ax intel summarize` in the background after the turn. It never makes the turn wait. The model writes a better 1-3 sentence summary and proposes at most two memories. Set `AX_INTEL_MODEL_SUMMARY=0` to switch this off.

![ax intel summarize --help](/screenshots/cli-help-intel-summarize.png)

**Duplicates are merged.** A proposal that repeats a pending one (same trigger, same title, or text that is at least 80% the same) is not added again. Accepting a proposal that repeats a vault memory merges it: the existing memory gets the new trigger name and the proposal is marked `merged`. `ax intel dedupe` lists duplicate vault memories; `--apply` keeps the newest of each group, switches the others off and links them to it (`supersedes`).

![ax intel --help](/screenshots/cli-help-intel.png)

**Topic notes, filled by ax.** After every turn, for every agent (Claude Code, GitHub Copilot, Cursor, Codex, the local model and the CLI all end a turn through ax), ax adds the durable lines of that turn to the topic notes in `.ax/memory/`. Nobody has to ask for it:

![ax notes lists the project memory notes and previews the preflight block for a prompt](/screenshots/cli-notes.png)

| Source | Example line | Source tag |
|---|---|---|
| A directive the user stated ("from now on…", "you must…", "voortaan…", `@rule`) | `From now on always store money as integer cents.` | `session <id> turn <id>` |
| An approved spec | `Approved spec: Billing in integer cents.` | `spec <id> r<revision>` |
| An approved rule captured from a directive | `Never commit generated protobuf files to git.` | `rule <id>` |
| A vault decision or convention with a trigger name | `Deploys run only from the main branch.` | `memory <id> trigger <name>` |

Each line goes to the note whose topic or description fits it best, else to `conventions`, `specs` or `decisions`, and ends with its source:

![ax history today --limit 1 shows one request and the line with the cursor of the earlier page](/screenshots/cli-history-pages.png)

```text
- 2026-12-12: From now on always store money as integer cents. (source: session 3f1c… turn trn_e74d8cf9)
```

ax never invents a line. A line without a source is refused, and so is a line from a draft (a spec revision or rule that is not approved), a line that looks like it holds a secret, and a line that repeats one already in the note (from any agent). Chit-chat states no directive and adds nothing. A note ax fills is capped at 8,000 characters: the oldest lines ax wrote go first, lines you wrote stay. `MEMORY.md` is rewritten with every change. A line you delete does not come back: `.ax/intel/promoted.jsonl` remembers what was added. `AX_INTEL_PROMOTE=0` switches it off; `ax intel promote` runs the same step by hand.

![ax intel scan-sessions --help](/screenshots/cli-help-intel-scan-sessions.png)

## How the agent writes it: the capture skill

ax seeds a `capture` skill into every project and IDE (and the startup skill and IDE rules point to it). At the end of a turn it tells the agent to store what matters, in the right place:

![A turn recorded by the agent hooks](/screenshots/cli-chat-turn.png)

| What came out of the turn | Where it goes |
|---|---|
| A decision, a tricky fix, a lesson or a convention | `ax_remember` with a trigger name |
| Lasting knowledge about a topic, or a preference of the user | the topic's project note: `ax_project_memory action=set` |
| A phase result: did X, result Y, next Z | one dated line: `ax_project_memory action=append` |
| A plan, report or overview someone will read again | `ax_artifact action=create`, later `update` for a new version |

It also says what not to store: trivia, anything already in the code or git history, and never a secret, key or password.

![Code in a chat](/screenshots/ax-admin-detail-history-chat-code.png)

## How the agent reads it: Earlier work

Every `ax_preflight` and every prompt hook looks for earlier work on the prompt: the kept turns that are about it, and the project note or artifact topic it names. When it finds some, it adds a section within a budget of 2400 characters:

![A note open](/screenshots/ax-admin-detail-project-memory-note.png)

```text
<ax_section name="earlier_work">
Earlier work on ledger:
Turns (newest first):
- 2026-12-12 session "Fix the ledger total" (axs_6f0569a1): Asked: Fix the ledger total that was off by one cent. Result: The ledger total is right again: rounding happens once, in Money::from_cents.
Decisions:
- decision Round money once, at the edge (e9cd7025-...)
Note: ledger (ax_project_memory action=get topic=ledger); latest: - 2026-12-11: search orders by amount, then date
Artifacts:
- plan "Ledger rounding plan" v2 (ledger-rounding-plan, updated 2026-12-12): ax_artifact action=get slug=ledger-rounding-plan
</ax_section>
```

- **Rare words count.** A word weighs by how few kept turns use it. One rare word ("bridge") finds its turns; everyday words ("release", "merge", "klaar") find nothing on their own, however many of them match.
- **Everyday words, recent work.** A prompt of everyday words only gets at most two turns of the last three days that have all of them in what was asked or in how the answer opens.
- **Left out: test runs.** A one-turn chat whose request other chats asked too, and that changed and committed nothing, repeats a question to measure the answer. Its turn is never shown.
- **Left out: what the chat still has.** The three newest turns of the chat that asks are in its context already.
- **A notification is shown by what it found.** A turn whose request only reports that something finished (`Task update`, `Agent report`) is found by its answer and shown as `Result: …`.
- **A reply names nothing.** "Ja", "ga door" or "yes, build it" has no words of its own, so no earlier work is searched for it. Rules and skills are matched on the question the chat's last answer closed with; a long answer is kept with its start and its end for that.
- **The same request sent again** by two sessions counts once: its best turn.

Each turn names its session by name and id, so the agent (or you in AX Admin) can open that chat. Later turns of the same session do not get the block again while it is unchanged: they get one line saying it is already in the context. A changed block (a new turn, artifact or decision) is shown in full again.

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

Cost: reading the topic, the turns and the artifacts takes about 0.5 ms on a small project. ax reads only the last 1 MB of `turns.jsonl`. With 5000 kept turns of 1.1 KB each, that was the newest 949 turns, and the section took 6-8 ms in a release build and 56-80 ms in a debug build.

![A topic open](/screenshots/ax-admin-page-memory-intel-open.png)


## How a new chat starts: where work was left

A new chat knows nothing of the project's last sessions, and its first prompt is often too short to find them. So the first `ax_preflight` of a chat gets one more section, whatever the prompt says. An agent whose host runs ax's prompt hook (Claude Code) gets it with its first prompt, without calling preflight:

![ax intel resume --help](/screenshots/cli-help-intel-resume.png)

```text
<ax_section name="where_you_left_off">
Where work in this project was left (you are on branch feat/public-address; sessions on it or on the files changed now first):
- 2026-12-20 session "Public address" (axs_6f0569a1), 4 turn(s), this branch
  Stopped at (turn 5, no outcome kept): "Now add the pictures to the docs page"
  Before that it ended (turn 4): The address works behind an access key. Not checked: the sign-in page on a phone. The docs still need pictures.
  The person asked last: "Put the admin behind an access key"; before that "Open the admin at a public address"
  Commits: 6f1e2d3c Admin: sign in with an access key at the public address
  Changed 3 file(s): crates/ax-admin/src/public.rs, crates/ax-admin/src/server.rs, crates/ax-admin/tests/public_address.rs
- 2026-12-19 session "Fix the ledger total" (axs_22c1b7e0), 2 turn(s), 1 of the files changed now, on branch fix/ledger
  Ended (turn 2): The ledger total is right again. Tests pass.
  The person asked last: "The total is off by a cent"
The last turns of one session in full: ax_intel action=resume sessionId=<id> (CLI: ax intel resume --session-id <id>).
Project notes kept (read one with ax_project_memory action=get topic=<name>):
- ledger: How money is rounded and summed
- release-flow: How ax is released
</ax_section>
```

- **Which sessions.** At most three, of the last 14 days, other than the chat itself. A session that worked on the branch that is checked out, or changed a file that is changed now, comes first; then the sessions about what the prompt asks; then the newest.
- **Sessions about the prompt.** A session is about the prompt when it has at least three of the prompt's own words and half of them by weight, a word counting for more the fewer sessions use it. Its requests, outcomes, branch and file names of its newest eight turns count. It goes before the newest session only when the newest has at most half of its share: the newest session is where a new chat most often goes on. Both then get the room of a first session. A reply ("ja", "go on"), a host's own message (a finished background task, an approved command) and a prompt of fewer than three words of its own name nothing, so there the newest session stays first.
- **The feature the chat starts on.** When the chat's branch is a feature other chats worked on, or its prompt names one (the branch, the number of its merged pull request, or the spec it is bound to), the section opens with `This feature: <branch>`, and the sessions that worked on it come first. A feature of one session that stopped where the feature stopped gets one line (its pull request, what it took, its spec), and that session leads the list. A feature of several sessions, or one whose session went on to something else, gets its own block of up to 45% of the room: the request it stopped at, how its last turn ended, what the person asked last, its commits, files and sessions; the session it stopped in is then not said a second time below. A chat is not handed its own turns. See [What a feature took](#what-a-feature-took).
- **The chat's own branch.** An IDE hook reads the branch in the folder the chat runs in, so a chat in a worktree gets the feature of that worktree. An agent that does not work in the checkout ax runs in names its branch: `ax_preflight` `branch`, `ax preflight --branch <name>`.
- **Other features under way.** Up to four features that had a turn in the last 14 days and no merge commit, one line each: its turns, its last day and how it ended. A feature whose last turn is one of the sessions above is not listed again.
- **How a session ended.** Its newest outcome, on one line: up to 2,000 characters for the first session and 420 for a later one. What is still open or not checked is usually said after the first sentence, so the section does not stop there. A longer outcome is shown with its start and its end and ` […] ` where the middle was left out: an outcome opens with where things stand and closes with what is still open.
- **Where a session stopped.** A request that got no outcome is named first (`Stopped at`): the newest kept turn when it has no outcome, or a turn an IDE hook saw start and never saw end (the prompt it wrote to `.ax/turns`). A message from another agent or a background task says who sent it.
- **What the person asked.** The last one or two requests in the person's own words. The name of a session is only its first prompt. A finished background task and a message from another agent are not the person's request.
- **What it changed.** The branches it worked on when they are not the one checked out, its newest commits and files with how many there are in all.
- **Room.** The section is at most 4,000 characters. Room goes by need: the first session counts for four parts, a later one for two, and a session that needs less than its part leaves the rest to the others. Where a session stopped, how it ended and what the person asked come first; a long outcome is shortened before what the person asked is left out. What is left goes to the commits, then the files. The notes index keeps 800 characters of its own, so long sessions do not push it out.
- **One session in full.** `ax intel resume --session-id <id>` (MCP: `ax_intel action=resume sessionId=<id>`) gives the last six kept turns of that session, oldest first, each with what was asked, the outcome, its commits and files: the newest outcome whole, older ones shorter. `--limit` takes up to 20 turns; the start of an id is enough when one session starts so. It reads every kept turn, not only the last 1 MB.
- **The whole outcome.** The turns file keeps an outcome up to 4,000 characters (it was 1,200). The memory of the turn in the vault keeps up to 20,000, also for turns from before this change, so the section and `--session-id` read the outcome there when the vault holds more. It is taken only when it starts like the outcome the turns file kept: two chats can both have a turn 3.
- **A chat that asks to go on.** When the first prompt of a new chat only says to go on ("ga verder", "continue", "hervat", a bare "ja"), the first session also gets the turns before its last one, oldest first, each with what was asked and its outcome: at most three turns and 2,000 characters more. The chat then needs no second call to see how the session got where it stopped.
- **The branch of a turn.** Every kept turn names the git branch it worked on (`branch`). An IDE hook reads it in the folder its agent ran in, so a worktree counts as its own branch. Turns kept before this have none.
- **Not work to pick up.** A test run (see Earlier work), and a chat of one turn that left no outcome. A longer session whose turns kept no outcome (its hook passed no reply) takes no place among the three: at most two of them are named after the others, one line each, with the request they stopped at and what the person asked last, in at most 600 characters on top of the section.
- **A turn ended twice.** When a hook ends the same turn a second time without the reply, the outcome the first time kept stays.
- **The notes index.** Every topic of the project's notes with its one line, at most twelve, so the agent sees what is kept and opens the note it needs.
- **Once per chat.** Later turns of the chat do not get the section again, and a preflight within two minutes of the hook that sent it leaves it out. `ax intel resume` (MCP: `ax_intel action=resume`) gives it at any time, for the branch checked out or `--branch <name>`, up to ten sessions.
- **Which topic.** A prompt of at most twelve words that fits two or more topics equally gets a `which_topic` section that names them, so the agent asks instead of guessing one.
- **The spec of the turn.** When the prompt names a spec by its path, the files the turn has are a spec's files, or the turns before it on its branch were bound to one, preflight adds a `turn_spec` section of one line: `This turn is bound to specs/<folder>, phase 2: your prompt names it.` A spec the branch only carries is said to a new chat, not again on every later turn. See [What a turn is bound to](#what-a-turn-is-bound-to).

## What the whole history holds

The two sections above look two weeks back. A chat that gets a task on something older, or a question about a month ago, needs what every kept turn and every recorded request holds.

![ax intel subject --help](/screenshots/cli-help-intel-subject.png)

### A task on something older: the subject

When a prompt names a subject the history knows, `ax_preflight` and the prompt hook add the sessions that worked on it, however long ago: first the ones that asked something like the prompt. The history is the turns ax kept and the chats the session registry recorded: the chats of every agent, also the ones ax imported and kept no turn of.

```text
<ax_section name="subject_history">
Earlier work on "csv export", from every kept turn and recorded chat: 13 turn(s) in 3 session(s) that worked on it, 2026-09-12 – 2026-11-29; 3 more turn(s) mention it in passing.
- 2026-11-28, session axs_22c1b7e0, 3 turn(s) on it. Asked there, like this prompt: "The export must also write the totals per month". It ended: "…The totals are in the export. Not done: the header of the month column, and the docs.". Turn: turn-5b1e0c7a93d2f486.
- 2026-09-26 – 2026-09-27, session axs_6f0569a1, 6 turn(s) on it: "Make a plan for an export of the ledger to CSV".
- 2026-09-12, chat cur_4d1e77a0, 4 turn(s) on it: "Which columns does the accountant need in a CSV export?".
- Kept decision: Round money once, at the edge (e9cd7025-...)
All of it: ax_history query="csv export". A turn in full: ax_recall id=<turn>. A session or a chat: ax_history fromSession=<id>.
</ax_section>
```

- **What a subject is.** A name, not an everyday word: a word or a run of words of the prompt that few kept turns hold (at most 3 in 100, at least two), that the history writes as a folder, a file name or an identifier (`obsidian/…`, `GraphView.tsx`, `spec_hierarchy`), and that one session worked on in three turns or more. Counting words is not enough: in a history with Dutch requests and English answers "sneller" is as rare as a feature's name.
- **Not from a document or a link.** A prompt that is a pasted plan, a handoff or a log (more than 120 words that say something, fenced blocks not counted) holds names by the dozen and is about none of them: it names no subject. The path of a web address names none either.
- **A name only the chats know.** When the kept turns know no name of the prompt, a name written as one (`label_printer`, `stock-sync`, `GraphView.tsx`) that fewer than two kept turns hold is looked up in the recorded chats by the same rule: few entries hold it, one chat has three or more of them, and a person asked about it. One joined by `-` or `.` must also be written there as a folder or a file name and have no part of one or two letters, because a hyphenated word ("follow-up", "in-progress") is no name. A name the kept turns hold and did not take as a subject is none in the chats either, and plain words are judged by the kept turns alone.
- **How it may be written.** As the folder or file is (`headless-replication`, `spec_hierarchy`), or as words with a space (`headless replication`). A version or a date is no name.
- **Which sessions.** The ones that worked on it: two turns or more hold it, or the person asked for it. A person asks for it where a request of theirs names it in its first sixty words; the rest of a pasted plan, a notice of the host and another agent's message ask for nothing. They are listed with the session it was last worked on in first (one that asked for it or spent three turns on it), then the one that worked on it most, then the others by how much. A turn that only lists one of its files is counted (`mention it in passing`) and not given.
- **Which of them the first page gives.** The sessions that asked something like the prompt, the most alike first and three at most, each with that request and how its turn ended (`Asked there, like this prompt: …`). A request is like the prompt by the measure of the section `asked_before` below, from 0.25 on: half the bar that section has on its own, because here two things say the same, the session worked on the subject and it asked something like the prompt. One request is one thing asked: a kept turn and the recorded chat of the same request give it once. When no session asked anything alike, the page gives in full the one session the subject was last worked on. The other sessions, up to three on the page in all, are named in one line each with what they asked and no more; `ax_history fromSession=<id>` gives one in full. Then the page says how many more sessions worked on it. Measured on the first prompts of real chats, each asked by a new chat at its own moment and every line judged by reading: of the lines given in full, 13 of 25 were about what the prompt asks (7 of 9 for a session that asked something alike, 6 of 16 for the one it was last worked on), where the three full lines the page gave before had 16 of 66. Of the sessions named in one line, 5 of 41 were. On older first prompts that no rule was built on, a session that asked something alike was about the prompt in 4 of 10 cases.
- **Recorded chats.** A chat of the registry that ax kept no turn of is a line `chat <id>`. Among the first three sessions of the list one is a chat while kept sessions can fill the rest: a kept session says what was changed, a chat what was said. Its turns are its requests that hold the subject and the requests whose answer does, each with the end of the last answer before the next request. A chat the kept turns have too is given once, from the kept turns: by its id (the registry writes an imported chat as `cur_<id>`, `vsc_<id>` and so on), and turn by turn by the request both hold. A chat two importers read is one chat. Up to twelve chats are read for a subject, the ones with the most on it. A long message that an importer stored as several entries is one request, not one per entry.
- **What a session line says.** Its days, its id, how many of its turns are on the subject, the first request that names it, and the end of its last outcome: what is open is usually said there. `Turn:` is the id of that turn; a chat has none and is read by its own id. A session whose requests do not name the subject ("yes, rebuild") says what it began with instead: the first request it kept. Only what a person wrote is shown as asked: a turn that a notice of the host started says `(no request of the person)`. A session that asked something like the prompt says that request and the end of that turn's outcome instead, and `Turn:` is that turn; a request that only a recorded chat holds has no turn. A session with nothing a person asked and no outcome kept names the files of its last turn that changed any (`Files of its last turn: …`).
- **Kept decisions.** Up to three decisions, fixes or notes of the Vault whose title or tags hold the subject.
- **More with every prompt.** A chat gets every session and turn once. The first page names three sessions: in full the ones that asked something like the prompt, or else the one the subject was last worked on, and the others with what they asked. The next page gives the turns of the sessions the chat has, newest first, five on a page, each with what was asked, how it ended and its files; the page after that names up to six more sessions in shorter lines, and so on. A follow-up that names nothing ("welke bestanden hadden we daarvoor aangepast?") is about the subject the chat named before, for three prompts and two hours; a prompt of thirty words or more stands on its own.
- **Four pages, then a pointer.** A chat gets at most four pages of one subject by itself. After that one line says how many turns are left and that `ax_history query=…` lists them.
- **Not the chat's own turns.** The turns of the chat that asks are in its context already. A subject only that chat worked on gives nothing. One chat has more than one id: the host's, under which its hooks record it, ax's, under which the agent asks, and an importer's (`cur_<id>`). The session that recorded this very prompt in the last half hour is the chat that asks (a prompt of a few words: the same words in the last three minutes), and the chat remembers that id for its later prompts.
- **Not twice.** A session the section `where_you_left_off` or `earlier_work` of the same preflight already names is left out. The prompt hook and the agent's own preflight within two minutes get the same page.
- **Only the person's words.** A message from another agent or a finished background task names no subject.
- **Room.** A page is at most 1,800 characters.
- **By hand.** `ax intel subject "<prompt>"` (MCP: `ax_intel action=subject prompt=…`) gives the first page for a prompt, from the kept turns and the recorded chats, and says so when the prompt names no subject.

### A task like an earlier request

Most tasks name what they are about in everyday words ("de korting ontbreekt weer op de kassabon"), not by a name the history writes as a folder or a file. For those, `ax_preflight` and the prompt hook add the requests the person wrote before in other chats that read like the prompt, each with how its turn ended:

![ax intel asked --help](/screenshots/cli-help-intel-asked.png)

```text
<ax_section name="asked_before">
Asked before in other chats (the requests most like this prompt, from every kept turn and recorded chat):
- 2026-10-02, session axs_6f0569a1: "De korting ontbreekt op de laatste regel van de kassabon". It ended: "…De korting staat nu op elke regel van de kassabon. Open: de pakbon heeft dezelfde fout.". Turn: turn-0f3a9c62d47e18b5.
Possibly alike too (the request only):
- 2026-09-18, chat cur_4d1e77a0: "Op de kassabon staat de korting dubbel als een artikel twee keer gescand is".
A turn in full: ax_recall id=<turn>. A session or a chat: ax_history fromSession=<id>.
</ax_section>
```

- **When a request is like the prompt.** The two share two words or more, endings off ("lijsten" is "lijst") and function words, web addresses and pasted blocks left out, and those words are enough of both: of the prompt, each word weighed by how rare it is in what was asked before, and of the request itself. The measure is the geometric mean of the two shares. From 0.5 on a request is given with how its turn ended; from 0.4 to 0.5 it is named under `Possibly alike too`, with the request only. A prompt that finds only such requests gets them under `Possibly asked before in other chats`.
- **Why two bars.** Words alone tell little. Measured on the first prompts of real chats, each asked by a new chat at its own moment: a third of the requests found at 0.32 were about the same thing (19 of 53), half at 0.4 (14 of 26) and nine in ten at 0.5 (9 of 10). So only a request at 0.5 or more is given with how it ended. Between 0.4 and 0.5 one in four was about the same thing on those first prompts (6 of 25), too few to spend an answer on and enough to name: an agent that reads the request can tell. For the later prompts of real sessions about half were, in full (8 of 15) and named (15 of 31).
- **From both stores.** The kept turns and the chats of the session registry, the same as for a subject. Up to three requests with how they ended and up to three more that are named, one per chat, the most alike first.
- **Not twice.** A chat gets a request once. A session or a turn another section of the same preflight names is left out, and so are the turns of the chat that asks.
- **Only the person's words.** A notice of the host, another agent's message and the rest of a long pasted message are no requests. Nor is what ax itself writes for a turn it got no prompt of (`Agent turn changed 2 file(s)`).
- **Not a fixed sentence.** A sentence of five words or more that three chats hold word for word is a fixed text: what a host puts around a plan it hands over, a standing instruction at the end of every request. The prompt is weighed without it, and so is each request that holds the same sentence. Four of the fourteen unrelated requests the section gave for later prompts of real sessions shared only the sentences a host puts around a plan, each held by seven or eight earlier chats.
- **Room.** At most 1,500 characters.
- **By hand.** `ax intel asked "<prompt>"` (MCP: `ax_intel action=asked prompt=…`) gives the same for a prompt and says so when the prompt gives nothing to look for.

### A question about a period

A prompt that only asks about a period ("wat heb ik een maand geleden gedaan?", "what did I work on in October?") gets the work of that period in a `<ax_period_history>` block of at most 4,000 characters, in a new chat too:

![ax history --help](/screenshots/cli-help-history.png)

```text
<ax_period_history>The work of the period this prompt names, from every chat and folder (ax_history gives it in full):
Work from 2026-11-01 – 2026-11-30: 212 request(s) in 31 chat(s) on 14 day(s), 96 commit(s). In short; the chats that asked most come first.
Merged: csv-export; ledger-rounding; month-totals (+4 more)

## 2026-11-16 Mon: 24 request(s) in 5 chat(s), 9 commit(s)
- 14×, chat axs_6f0569a1 (cursor): "Make a plan for an export of the ledger to CSV"
- (+4 chat(s), 10 request(s))

A day in full: ax_history since=<YYYY-MM-DD> until=<YYYY-MM-DD>. A chat: ax_history fromSession=<session>.
</ax_period_history>
```

- **In any words.** ax knows a question about a period by its words for work ("gedaan", "worked on", "bezig"). A question in other words ("wat heb ik vorige week uitgespookt?", "welke dingen heb ik in november opgepakt?") is one too when it opens with what, which or where ("wat", "welke", "waar") and says at most two more words of its own. A task that names a period ("fix de bug van vorige week") and a question that asks why, when or how are none. Of eight such questions written down before the rule was built, two got the period's work before and all eight do now; four tasks and other questions that name a period got none, before and now.
- **Not the chat that asks.** Its own question is no work of the period: the chat is left out under each id it has, also the one a host's hook recorded the question under a moment ago.
- **Every request when that fits.** A day or a quiet week is listed request by request, as `ax history` does.
- **A longer period in short.** When that listing does not fit, every day with work is named with its counts and the chats that asked most, with their ids and what they were called. What does not fit on a day is counted (`+4 chat(s), 10 request(s)`), never dropped in silence. The branches merged in the period come first.
- **By week or month.** A period with more days than fit is grouped by week (`week of 2026-11-16`), a longer one by month. Each week or month says which of its days had work, so every day of a quarter or a year is named too and can be asked for in full:

  ```text
  ## week of 2026-11-16: 61 request(s) in 9 chat(s) on 4 day(s), 22 commit(s)
  Days with work: 16, 17, 19, 20

  ## 2026-10: 190 request(s) in 28 chat(s) on 11 day(s), 71 commit(s)
  Days with work: 1–3, 5, 8, 9, 12–14, 27, 28
  ```

- **Read from the requests alone.** A period too long to list is condensed from the requests as the session registry keeps them. The answers of its chats are not read: the short form names none, and reading them was most of what a month cost. The folders' git histories are read side by side.
- **Which periods.** Every period `ax history` reads: see [Memory](/guides/memory/#history) for the list. "Een maand geleden" is the calendar month before this one, "twee weken geleden" the calendar week two back, "3 dagen geleden" that one day.

## What a feature took

`ax intel features` counts the kept turns per feature: how many turns it took, how many of them the person asked for in their own words and how many of those were a correction, in how many sessions, with how many commits and files, over which days, and which spec it is bound to.

![ax intel features --help](/screenshots/cli-help-intel-features.png)

```text
9 of 14 kept turn(s) belong to a feature (64.3%): 6 name their branch, 3 got it from a commit a pull request merged. 1 more made a commit that no merge commit brought in.
7 turn(s) are bound to a spec (50.0%), 2 spec(s) in all; 0 of them were kept before turns were bound and are told now. 3 of 4 session(s) have a bound turn, 1 of them on more than one spec.
1 of 2 feature(s) are counted over their whole course (50.0%): every turn of theirs named its branch.
- feat/ledger (pull request 7): 6 turn(s), 3 asked by the person, 1 correction(s), 2 session(s), 4 commit(s), 5 file(s), 2026-12-19 to 2026-12-21; spec specs/2026-12-19-ledger, phase 2; 3 turn(s) placed by their commits
- fix/legend: 3 turn(s), 1 asked by the person, 0 correction(s), 1 session(s), 1 commit(s), 2 file(s), 2026-12-22
```

- **A feature is a branch.** A turn belongs to the branch it names (see "The branch of a turn" above). The default branch is no feature: work on it is not one line of work. The pull request is the one that merged the branch with a merge commit, read from the default branch's history of the last 120 days.
- **Turns from before turns named their branch** are placed by their commits: a turn that made a commit a pull request merged belongs to that pull request's branch. The list says how many turns of a feature were placed so. A turn that named no branch and made no commit is not placed: nothing in it says what it worked on.
- **A squashed pull request** leaves no merge commit, so its commits cannot be traced to a branch. The first line counts the turns that made such a commit.
- **Asked by the person** leaves out a finished background task and a message from another agent.
- **A correction** is a request of the person that rejects or redoes the answer before it: it opens with "no", "nee", "wrong" or "fout", or says that something does not work, is not right or has to be done again. The count is a lower bound: a correction in other words is not seen.
- **Whole course.** A feature whose every turn named its branch is counted from its first turn to its last. A feature with turns placed by their commits is counted for those turns only.
- An agent without the ax tools names its branch in an offline event (`payload.branch` of `turn.completed`), and the commits of the turn in `payload.commits`; the branch that is checked out where ax runs is never taken for it.

### The record of a feature

ax keeps one record per feature in `.ax/intel/features/`, and takes a turn into it the moment the turn is kept: where the feature stands, the request it stopped at, how its last turn ended, the three turns before that, the last six requests of the person, its commits, files and sessions. `ax intel feature <name>` shows it in full; the name is the branch, the number of its pull request or a part of the branch name that only one feature has. **What a turn did** is kept only when you ask for it: `ax settings set history.actions=commands` (or `edits`; `off` is the default). ax then reads the Claude Code transcript when a turn ends, and when chats are imported, and keeps each build, test and version-control command on one line with the exit status of its shell call, in `.ax/intel/commands.jsonl`. Only programs on a fixed list are kept (`cargo`, `npm`, `make`, `pytest`, `git`, `gh` and the like); text that looks like a secret is masked; a command that deletes, overwrites, rewrites history or publishes is never kept. The feature's record then ends with its checks: each test, build or lint command by the exit status of its last run, not by what the agent said. A command whose output was piped into another (`cargo test | tail`) has no exit status of its own and counts as neither passed nor failed. After `set -o pipefail` it has one: `set -o pipefail; cargo test 2>&1 | tail -20` is kept as passed or failed, because `tail` never fails on its own (`grep` can, so a check piped into `grep` stays undecided). The Claude Code prompt hook tells the agent this in one `checks` section when a chat starts, and once more after each check of the chat that left no status of its own; a chat whose checks can be told apart hears nothing further. When the chat starts, the section also names `ax how` and `ax fix`, and `ax restore` in a project that keeps edits, with their `ax_intel` actions, so that an agent asks what was kept before it guesses. No seeded rule or skill says this: a project that keeps nothing has no use for it. `ax how <tool>` lists how a tool was run here, and `ax fix <error text>` the failures with that error that were followed by the same check passing. With `edits`, ax also keeps the text each edit replaced for 30 days (`.ax/intel/edits.jsonl`; files inside the project, never a file whose name says it holds secrets): `ax restore <path>` prints what agents replaced in a file and never writes it, and `ax_node` names, under a function, the turns whose edits wrote lines it still holds.

![ax intel feature --help](/screenshots/cli-help-intel-feature.png)

```text
feat/ledger (merged as pull request 7). 6 turn(s) in 2 session(s), 2026-12-19 to 2026-12-21; 3 asked by the person, 1 of them a correction.
Spec: specs/2026-12-19-ledger, phase 2 (named by a request)
Ended (2026-12-21 16:02, "Ledger rounding" (axs_6f0569a1), turn 4): Refunds round down now. Not checked: the yearly report.
What the person asked, newest first:
- 2026-12-21 15:40 (a correction): "No, refunds round down"
- 2026-12-19 10:12: "The total is off by a cent"
Commits: 6f1e2d3c Round refunds down; a1b2c3d4 Round the total half-up
Changed 5 file(s): src/ledger.rs, src/refunds.rs, tests/ledger.rs, docs/ledger.md, specs/2026-12-19-ledger/SPEC.md
```

- **Kept turn by turn.** A turn that is kept twice (a hook and `ax turn finish` both) is counted once; its second line fills in the outcome the first lacked. The record is ordered by when each turn was kept, not by when it arrived, so a turn that comes late (an offline event, an imported chat) lands where it belongs. The records are built from the turns file when there are none yet, and again each time `ax intel features` runs: a turn that named no branch is then placed by a commit a pull request merged since.
- **The whole outcome** of the last turn is read from the vault where it holds more than the turns file, as for a session.
- **Memories its turns left.** With the project database open, the decisions, fixes, lessons and conventions that were written in one of the feature's turns are listed under it.
- **A new chat** on that branch gets the same record as the start of its first preflight (see [How a new chat starts](#how-a-new-chat-starts-where-work-was-left)).

### What a turn is bound to

A kept turn says which spec it worked on and which step of it (`spec`, `step`, `boundBy` in the turns file). A spec is a folder under `specs/` or `docs/specs/`, or a file under `docs/plans/`. The turn is bound by what it says itself, never by the spec its session happens to hang on:

![ax specs --help](/screenshots/cli-help-specs.png)

| `boundBy` | The turn is bound because |
|---|---|
| `named` | the agent named the spec: `spec`, `plan` and `step` in `ax turn finish --input-stdin`, in `ax_session action=turn`, or `references` of an offline event |
| `request` | the request names exactly one spec by its path, and that path exists |
| `files` | the turn changed files of exactly one spec |
| `feature` | the newest earlier turn on the same branch was bound to it; the default branch carries nothing |

- **The step** is the one the request names (`phase 2`, `fase 2`, `step B.1`), when it names exactly one and the spec's own text has that step. Else the step of the turns before it on the branch stays.
- **A session moves between specs.** Two turns of one session can be bound to two specs; `ax intel features` counts the sessions that are.
- **Turns kept before this** have no binding in the file. `ax intel features` tells theirs by the same rule when it counts, and says how many it told so.
- **The session's binding** is still in the `spec` section of preflight. When it came from a scanned plan file, or is another live session's, that section now says so (`binding: implicit …`), so the agent checks that its turn is about that spec.

### What comparable work took

`ax intel estimate "<plan>"` finds the features built before that are most like a plan by their words, and says what they took: turns, the person's requests, corrections, sessions and days, and the middle of those. It counts earlier work; it forecasts nothing.

![ax intel estimate --help](/screenshots/cli-help-intel-estimate.png)

```text
2 of 31 feature(s) are like this plan by their words. What they took:
- feat/ledger (pull request 7): 6 turn(s), 3 asked by the person, 1 correction(s), 2 session(s), 3 day(s); shares 62% of the plan's words; only its turns that committed are counted
- feat/refunds: 9 turn(s), 4 asked by the person, 2 correction(s), 3 session(s), 2 day(s); shares 41% of the plan's words
In the middle: 9 turn(s) (6 to 9), 4 of them asked by the person. These are counts of earlier work, not a forecast.
```

- **Like the plan.** A feature shares at least three of the plan's words and a quarter of them by weight; a word counts for more the fewer features use it. The feature's branch name, spec, the person's requests, commit subjects and file names count.
- **On request only.** Preflight never adds an estimate. `--stdin` reads a long plan; `--limit` takes up to 20 features.

### The rebuild test

The rebuild test shows what an agent does with what ax gives it: a feature that was built before is built again from the commit before it, once with the released ax and once with a new one, and what each run took is counted. ax prepares and counts; a person starts each run by hand.

![ax intel rebuild-prepare --help](/screenshots/cli-help-intel-rebuild-prepare.png)

```bash
ax intel rebuild-prepare 7 ../rebuild-ledger   # task.json, README.md and a checkout per arm: old/ and new/
# in old/: an agent with the released ax; in new/: an agent with the new ax; the prompts of README.md, in order
ax intel rebuild-score ../rebuild-ledger
```

![ax intel rebuild-score --help](/screenshots/cli-help-intel-rebuild-score.png)

```text
Rebuild of feat/ledger (pull request 7) from commit 4c1d2e3f9. When it was built: 6 turn(s), 3 asked by the person, 1 correction(s).
- old: 8 turn(s), 4 asked by the person, 2 correction(s), 3 commit(s), 6 file(s) changed, 4 of the 5 files the feature changed (80.0%)
- new: 5 turn(s), 3 asked by the person, 0 correction(s), 2 commit(s), 5 file(s) changed, 5 of the 5 files the feature changed (100.0%)
These count what a run took, not whether what it built works: run the feature's tests in each arm.
```

- **Only a merged feature.** The commit before a feature is where its branch left the default branch, found from the merge commit of its pull request. A feature without one cannot be prepared.
- **What the person asked then** is in `task.json` and `README.md`, oldest first. For a feature with turns placed by their commits, the turns that only talked are not among them, and both files say so.
- **Each arm** is a git worktree at that commit. Its kept turns are read from its own `.ax/intel/turns.jsonl`, its files and commits from its checkout against that commit.
- **Never for a remote caller.** The folders are on the machine that has the project.

### A turn the agent keeps itself

An agent without an IDE hook and without a shell for `ax turn` (a session over the remote server) keeps its own turns with `ax_session action=turn`: `prompt` and `outcome`, the `branch`, `files` and `commits` of its own work, and `spec`, `plan` and `step` when it knows them.

![ax turn begin --help](/screenshots/cli-help-turn-begin.png)

- **Nothing is read from the checkout** ax runs in when the agent says `elsewhere: true`; over the remote server that is always so, and the call needs memory write access.
- **Without a branch** such a turn belongs to no feature, and the reply says so.
- **Chats of other agents** that no hook saw are read when a new chat starts (at most once in five minutes and for at most 0.4 seconds; `AX_CHAT_IMPORT_ON_PREFLIGHT=0` turns it off). An imported turn that has its answer is a kept turn of the project; a Claude Code turn names the branch its transcript has (`gitBranch`). `AX_INTEL_KEEP_IMPORTED=0` keeps imported turns out of the turns file.

## Artifacts

An artifact is a document that outlives the turn: a plan, report, overview, spec, review, notes or a plain document. Every change is a new version; nothing is overwritten.

![ax track history: every event of a pull request, newest first](/screenshots/cli-track-history.png)

```bash
ax artifact create --title "Ledger rounding plan" --kind plan --topic ledger < plan.md
ax artifact update ledger-rounding-plan --note "half to even and a property test" < plan-v2.md
ax artifact diff ledger-rounding-plan --from 1 --to 2
ax artifact restore ledger-rounding-plan 1
ax artifact list
ax artifact search rounding
```

The MCP tool `ax_artifact` has the same actions: `list`, `search`, `get`, `attachment`, `create`, `update`, `diff`, `restore` and `delete`.

![ax artifact list](/screenshots/cli-run-artifact-list.png)

### Attachments

A version can carry files next to its text: screenshots, an HTML page, a data file. ax copies each file into the artifact (`blobs/<sha256>`, stored once however many versions name it), so the original may go. A version lists its attachments with name, size, type and hash; attaching, replacing (the same name) or removing one is a new version that keeps the text, and `restore` brings back the attachments of the old version too.

![An artifact open](/screenshots/ax-admin-page-memory-artifacts-open.png)

```bash
ax artifact create --title "Footer visual proof" --kind report --body "# Footer" --attach shots/home.png
ax artifact update footer-visual-proof --attach shots/home.png --note "after the fix"
ax artifact attachment footer-visual-proof home.png --version 1 --out /tmp/home-v1.png
```

An attachment is at most 25 MiB; a version holds at most 200 MiB in at most 200 attachments. Over MCP, `attachments` is `[{path}]` or `[{name, dataBase64}]` (a remote server accepts only the bytes, never a path on the server), and `attachment` with `base64: true` returns one inline up to 5 MB. `delete` removes what ax wrote (`meta.json`, the versions and `blobs/`) and keeps anything else in the folder, such as an `assets/` folder made by hand; the answer names what it kept.

![AX Admin: an artifact open in a blade with its version picker](/screenshots/ax-admin-detail-artifact.png)

In AX Admin, **Persistent Memory → Artifacts** lists them (search and filter by kind). A row opens the artifact in a blade: pick a version (its attachments are listed with type and size), see the coloured changes between two versions, restore an old one, edit it into a new version, copy a link to this view or export the version as a `.md` file. There is no public hosting: a link opens AX Admin.

![AX Admin: the coloured changes between two versions](/screenshots/ax-admin-detail-artifact-diff.png)

## Proposed memories and topics in AX Admin

**Persistent Memory → Project intelligence** shows per topic what ax knows. A topic opens in a blade with its note (editable), the memories that name it, its artifacts and its recent turns. Proposed memories can be accepted, edited or dismissed. **What an agent gets** shows the Earlier work section a preflight would add for a prompt you type.

![AX Admin: one topic with its note, memories, artifacts and turns](/screenshots/ax-admin-detail-intel-topic.png)

## Facts from the agents' session folders

Besides their turns, agents keep what they learned in files of their own. ax reads those (never changes them) and proposes the durable facts in them as memories:

![Import agent chats](/screenshots/ax-admin-detail-history-import-agents.png)

| Agent | Read from |
|---|---|
| GitHub Copilot CLI | `~/.copilot/session-state/<session>/checkpoints/*.md` (its technical details), `plan.md` and `files/*.md`; the session's folder comes from its `events.jsonl` |
| Claude Code | `~/.claude/projects/<folder>/memory/*.md` (one fact per file; the index `MEMORY.md` is skipped) and `~/.claude/plans/*.md` |
| Cursor | `~/.cursor/plans/*.md` |
| VS Code Copilot Chat | the memory tool's notes per workspace (`workspaceStorage/<id>/GitHub.copilot-chat/memory-tool/memories/*.md`) |
| Gemini CLI | the `Gemini Added Memories` of `~/.gemini/GEMINI.md` |
| Codex | what its memory pipeline took from each thread (`stage1_outputs` in `~/.codex/memories_<n>.sqlite`, one fact per thread; the thread's folder comes from `threads.cwd` in `~/.codex/state_<n>.sqlite`) and the Markdown under `~/.codex/memories/` (machine-wide). The databases are opened read-only; one whose log holds changes is copied first |

From checkpoints and plans only list lines of durable sections (technical details, decisions, conventions, lessons, notes) count, and only lines that read like a lasting fact (`always`, `never`, `must`, `because`, a fix or a root cause). Left out: pull request and ticket status, to-dos and next steps, anything time-bound (`today`, `currently`), lines that read like a secret, and code or path lists.

![Commit lines with pull request links](/screenshots/ax-admin-detail-history-commit-links.png)

A session belongs to the ax project its folder is in; sessions of another project are left for that project, and plans and machine-wide memories that name no folder are counted as without a project. Each fact gets a stable id from the agent, session, file and text, so a later scan recognises it. A fact is not proposed again when it was proposed before (also when it was dismissed), when the vault already holds it, or when a rule or skill in `.agents/` already says it. Unchanged files are not read again.

![A chat picked up again from its project](/screenshots/cli-session-resume.png)

Proposals are never confirmed by themselves: they wait in **Project intelligence** (and `ax intel proposals --origin session-state`), each with the file it came from. ax runs the scan in the background at most every 6 hours, on preflight and on a history read (`AX_STATE_SCAN_HOURS` sets the hours, `0` or `AX_STATE_SCAN_OFF` turns it off).

![ax intel proposals --help](/screenshots/cli-help-intel-proposals.png)

```bash
ax intel scan-sessions --dry-run          # what would be proposed, per agent
ax intel scan-sessions                    # propose them
ax intel scan-sessions --import-turns     # import new chat turns first
ax intel proposals --origin session-state
```

The report lists per agent the sessions and files found, how many belong to this project, to other projects or to none, the candidates, the new proposals, the duplicates skipped (and how many a rule or skill already covers), and the lines left out.

![Chats ax keeps per project](/screenshots/cli-history-conversations.png)

## CLI and MCP

```bash
ax intel                       # topics, counts
ax intel topic ledger          # note, memories, artifacts, turns of one topic
ax intel turns                 # kept turns, newest first
ax intel earlier "why was the ledger total off?"
ax intel resume                # where work was left: the latest sessions, this branch first
ax intel resume --branch main --limit 10
ax intel resume --prompt "go on with the ledger"   # the sessions about it first, and the feature it names
ax intel features              # what each feature took: turns, the person's requests, corrections, sessions, commits, days, spec
ax intel feature feat/ledger   # one feature in full: where it stands and what it took
ax intel estimate "round the invoice totals per customer"   # what the features most like this plan took
ax intel rebuild-prepare 7 ../rebuild-ledger   # the rebuild test: task and a checkout per arm
ax intel rebuild-score ../rebuild-ledger       # what each arm took
ax intel proposals             # pending proposals
ax intel scan-sessions         # durable facts from the agents' own session folders, as proposals
ax intel accept <id>           # save one as a memory (or merge it)
ax intel dismiss <id>
ax intel dedupe --apply
ax intel promote               # add durable lines to the topic notes now (ax does this after every turn)
```

The MCP tool `ax_intel` (not in the default tool list: `ax_tool`, AX Admin, `AX_MCP_TOOLS=all` or the CLI) has the actions `overview`, `topic`, `turns`, `earlier_work`, `resume`, `features`, `feature`, `estimate`, `rebuild_prepare`, `rebuild_score`, `proposals`, `scan_sessions`, `propose`, `accept`, `dismiss`, `edit`, `dedupe` and `promote`. On a remote server the write actions of `ax_intel` and `ax_artifact` need memory write access.

![ax tool recall: counts from a terminal](/screenshots/cli-memory-count.png)

## Example

A turn asks "Fix the ledger total that was off by one cent". The agent fixes it and, following the capture skill, ends the turn with:

![A proposed rule](/screenshots/ax-admin-page-shared-capture-proposal.png)

```json
{"tool": "ax_remember", "text": "Round money once, at the edge: amounts stay integer cents and Money::from_cents rounds half to even.", "kind": "decision", "triggers": ["ledger-rounding"], "topic": "ledger"}
{"tool": "ax_project_memory", "action": "append", "topic": "ledger", "body": "2026-12-12: fixed the off-by-one-cent total; next: a property test for sums"}
{"tool": "ax_artifact", "action": "create", "title": "Ledger rounding plan", "kind": "plan", "topic": "ledger", "body": "# Ledger rounding plan\n\n1. Store cents\n2. Round once at the edge\n"}
```

ax keeps the turn with its summary and commit. A week later, in a new chat, the prompt "add a property test for ledger sums" gets the Earlier work section for `ledger`: the turn, the decision, the note's newest line and the plan. The agent reads the plan with `ax_artifact action=get` and updates it to v2 when the test is in.

![Results from another period](/screenshots/ax-admin-detail-history-chat-other-period.png)
