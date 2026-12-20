---
title: Local models
description: Small local models that ax downloads and checks for you. Embedding models find memories by meaning, also across languages. Answer models write short answers from what ax found.
---

ax can use two kinds of small local model. Both run inside ax, on the CPU; no text leaves the machine.

![ax model status](/screenshots/cli-run-model-status.png)

| Kind | What it can do | What it cannot do | Used by |
|---|---|---|---|
| Embedding model | **Search by meaning**: a Dutch question finds an English memory, a question in plain words finds the function that does it | Write text | `ax recall`, `ax_recall`, `ax neural search`, the History search, Code → Search, `ax_search` with `semantic: true`, `ax query --meaning` |
| Answer model | **Writes answers**: a short Markdown answer from what ax found, with a reaction emoji | Search on its own; it only words what ax found | `ax answer`, `ax_answer`, the History answer in AX Admin, search terms and the answer on Code → Search, preflight search terms |

:::note[The answer model never replaces your agent]
An answer model never replaces the agent in your IDE (Copilot, Claude, Cursor and others). It is an internal helper of ax, to find and present ax's own information faster and better. Your agent still does the work.
:::

## Semantic search

Recall matches the words of a question by default. With semantic search on, `ax recall`, `ax_recall`, `ax neural search` and `ax_neural_search` also rank memories by meaning. A Dutch question then finds an English memory: "wanneer onderzochten we database vergrendeling" finds the memory about SQLite lock contention.

**Exact hits come first and stand alone.** When a memory holds every content word of the question, recall answers with the word matches only: "russet heron rampart" with one memory that holds those three words gives that one memory, not five. Memories that are close in meaning but hold none of the words are added only when no memory holds all the words, as for "where do we store the compliance log" when the memory says "We settled on Postgres for the audit trail". A memory without text gets no vector and is never a hit. `ax neural search` says whether it ranks by meaning in `semanticActive`: `true` with a model that is on, `false` when it fell back to words.

![ax recall with the model on: three words that one memory holds give that memory alone, and a question in other words finds the decision by meaning](/screenshots/cli-semantic-exact-first.png)

![ax recall finds nothing for a Dutch question until the model is on; then it finds the English memory about the SQLite lock](/screenshots/cli-semantic-recall.png)

The model runs inside ax. There is no extra program, library or service, and no text leaves the machine.

![Answer model](/screenshots/ax-admin-page-system-settings-section-answer-model.png)

Semantic search is in the headless ax for macOS, Linux and Windows on x64. The Windows on Arm build does not have it yet: there `ax model` says that search stays lexical.

![ax model --help](/screenshots/cli-help-model.png)

A recall within a period, a session or a kind uses meaning too: `ax recall "database vergrendeling" --since "vorige week"` finds the lock memory of last week and leaves out older ones. The History page in AX Admin searches its period the same way.

![ax recall --help: one of the reasoning queries](/screenshots/cli-help-recall.png)

## Code search by meaning

With a search model on, **Code → Search** in AX Admin also finds code by what it does. Type a question in plain words, in English or Dutch ("where is a payment written to the ledger", "waar wordt het wachtwoord gecontroleerd") and the functions, types and doc pages whose name, signature or doc comment mean that come up, next to the symbols whose name matches. A result found by meaning has a **by meaning** mark; the preview shows how close it is.

![AX Admin Code Search: a question in plain words, results marked by meaning, the models used and the written answer with links to the symbols](/screenshots/ax-admin-detail-search-meaning.png)

The row under the search box says what the search used: **by name** always, **by meaning** with the name of the search model, and **terms and answer** with the answer model when one is on. While ax is still embedding the symbols of the project it says how many are in ("1,200 of 3,400 symbols indexed, indexing…") and the results fill in as it goes.

![Search results for record](/screenshots/ax-admin-page-code-search.png)

With an answer model on as well, a question in plain words gets two more things:

![A question to the notes](/screenshots/ax-admin-detail-project-memory-ask.png)

- **Search terms.** The answer model turns the question into a few search terms for code names, in English and Dutch (`password, verify_password, wachtwoord`). ax looks those up by name too; their results are marked **via terms**, and a term can be clicked to search for it on its own.
- **A short answer.** Over the top results the answer model writes a few bullets on which symbols do it and how they fit together, citing them as [1], [2]. It streams in while it writes; the symbols it cites are listed under it and open with one click.

With no model on, Code → Search is exactly the name search it always was.

![A search result opened as a symbol](/screenshots/ax-admin-page-code-search-open.png)

Agents and scripts get the same: `ax_search` with `"semantic": true` adds a `meaning` block (the model, how many symbols are indexed, and the hits by meaning) and lines marked `[meaning 0.84]` to the text; without a model the block says `available: false` and the name results are unchanged. On the command line:

![ax query: symbols by name from a terminal](/screenshots/cli-query.png)

```bash
ax query "where is a payment written to the ledger" --meaning
```

`ax_answer` has the two code actions: `{"action":"terms","question":"…"}` (poll returns `terms`) and `{"action":"code","question":"…","symbols":[{kind,name,file,signature}]}` (poll returns the answer).

![An answer in Explore](/screenshots/ax-admin-page-code-explore.png)

Symbols are embedded lazily and never while you type: the first search by meaning starts a background task in the ax server that embeds the functions, methods, types, modules, routes, components, tests, tables and doc pages of the project, a few at a time, and every search ranks the vectors that are there already. A symbol is embedded as its kind, its name in words (`parseConfigFile` reads as "parse config file"), its qualified name, its signature and its doc comment. The vectors are kept in the project database (`.ax`, table `neural_embedding`, kind `code`), so they survive a restart; a symbol whose text changed is embedded again, and vectors of removed symbols are dropped. `ax query --meaning` embeds up to 400 symbols per run before it searches.

![ax query --help](/screenshots/cli-help-query.png)

## Turn it on

In AX Admin, open **Settings → Local models** and press **Download and turn on**. The card shows whether GitHub can be reached first, then the download progress. The Vault shows a link to this section while semantic search is off.

![AX Admin, Settings, Semantic search: the two models, whether GitHub and Hugging Face can be reached, the Download and turn on button and the folder field](/screenshots/ax-admin-detail-semantic-search.png)

From a terminal:

![ax tool recall: counts from a terminal](/screenshots/cli-memory-count.png)

```bash
ax model list
ax model check
ax model pull multilingual-e5-small --use
```

![ax model list shows the two models; ax model check says whether GitHub and Hugging Face can be reached](/screenshots/cli-model-list.png)

`ax model use <id>` turns an installed model on, `ax model off` turns semantic search off, `ax model remove <id>` deletes a model and `ax model status` says what is on. Every command takes `--json`. Agents use the MCP tool `ax_neural_model` with the same actions.

![ax model remove --help](/screenshots/cli-help-model-remove.png)

## The models

| Model | Can do | Size | Speed | Languages | License |
|---|---|---|---|---|---|
| `multilingual-e5-small` (recommended) | Search by meaning | 135 MB | Fast | About 100, Dutch and English among them | MIT |
| `paraphrase-multilingual-minilm-l12-v2` | Search by meaning | 128 MB | Fastest | About 50, Dutch and English among them | Apache-2.0 |
| `qwen2.5-1.5b-instruct` (recommended) | Writes answers | 1124 MB | About 60 tokens a second on a Mac GPU (Metal), 10 to 40 on a laptop CPU | About 30, Dutch and English among them | Apache-2.0 |
| `qwen2.5-0.5b-instruct` | Writes answers | 498 MB | Fastest: about 85 tokens a second | About 30, Dutch and English among them | Apache-2.0 |

The embedding models are int8 ONNX models with 384 dimensions; they cannot write text. The answer models are Qwen2.5 Instruct models in GGUF format with Q4_K_M quantisation. The 1.5B model writes better answers; the 0.5B model is faster and follows instructions less well.

![Settings > Local models](/screenshots/ax-admin-page-system-settings-section-local-models.png)

On a Mac the answer model runs on the GPU (Metal), so a busy CPU (an agent compiling, say) does not slow it down; elsewhere, or with `AX_ANSWER_DEVICE=cpu`, it runs on the CPU. `ax_answer` `status` names the device as `device`. The model stays loaded between questions, and a follow-up in the same chat reuses what the model already read of the same facts, so it starts within a fraction of a second. A summary of a period is kept short (at most four bullets): ax lists the period's chats and commits itself, and groups them by feature ("groepeer qua functionaliteit") without the model. An answer that starts to repeat a line is stopped there, and repeated lines are dropped before the check against the facts.

![ax model check](/screenshots/cli-run-model-check.png)

## Where the model comes from

ax downloads every file (the model, its tokenizer and its licence, for search and answer models alike) from the `models-1` release of the ax repository on GitHub: `https://github.com/GaryWenneker/ax/releases/download/models-1/`. Only when GitHub cannot be reached does it fall back, silently, to the same files on Hugging Face, pinned to a fixed revision. A network that blocks Hugging Face is therefore no problem: `ax model check` and **Settings → Local models** then say "GitHub reachable · the source" and show Hugging Face muted as "fallback, not needed"; Hugging Face is not even asked. Each file is checked against the SHA-256 that is built into ax before it is used, so a changed or broken file is refused. Downloads use the proxy settings of the environment and the system, the same as other ax downloads.

![ax model check --help](/screenshots/cli-help-model-check.png)

A managed Windows laptop works: ax needs no admin rights, installs nothing outside `~/.ax/models`, and only needs to reach github.com (and the GitHub download host it redirects to). Run `ax model check` to see whether that works from your network.

![ax model list --help](/screenshots/cli-help-model-list.png)

## Load from a folder

When downloads are blocked, copy the files from another computer and load them from a folder:

![Explore answering where totals are rounded](/screenshots/ax-admin-page-code-explore-another.png)

```bash
ax model pull multilingual-e5-small --from D:\ax-models --use
```

The folder may hold the release names (`multilingual-e5-small-int8.onnx`, `multilingual-e5-small-tokenizer.json`) or the Hugging Face names (`onnx/model_qint8_avx512_vnni.onnx`, `onnx/tokenizer.json`). ax checks the same SHA-256. AX Admin has a folder field for this in the same card.

![Neural intelligence](/screenshots/ax-admin-page-system-settings-section-neural-intelligence.png)

## How it works

The model lives in `~/.ax/models/<id>/` with a `manifest.json`. Memory vectors are stored in the project database, in `neural_embedding`, per memory and model. A memory gets its vector on the next search, a few dozen per search, and again when its text changes. Recall fuses the word ranking and the meaning ranking; with no model on, recall works as before.

![ax recall finds the turn of a long request by a word from its middle](/screenshots/cli-recall-long-request.png)

## Answers

An answer model writes a short answer to a question about your work: what you did yesterday, which decision was made about a topic, what a memory says. ax finds the facts first (history, memories), the model only words them. It answers in the language of the question, puts code, JSON and XML in fenced blocks, and starts with one reaction emoji (👍 🎉 🤔 🔍 ✅ …) that AX Admin shows as a reaction on your question.

![A topic open](/screenshots/ax-admin-page-memory-intel-open.png)

Turn it on in AX Admin (**Settings → Local models → Writes answers**) or from a terminal. Each group has one active model: it is listed first, with a green **Active** badge and a check. An installed model that is not active shows **Installed** and an **Activate** button; pressing it switches at once, and the server loads the model in the background. `ax model use <id>` (MCP: `ax_neural_model` with `action: "use"`) does the same; `ax model list` marks the active model `ACTIVE`.

![ax model use --help](/screenshots/cli-help-model-use.png)

```bash
ax model pull qwen2.5-1.5b-instruct --use
ax answer "wat heb ik gisteren gedaan?"
```

![AX Admin, Settings, Local models: the answer models with their Writes answers badge, size, languages, speed and licence, and the preflight setting](/screenshots/ax-admin-detail-local-models.png)

![AX Admin History: the model's answer, with its reaction on the question](/screenshots/ax-admin-detail-history-model-answer.png)

`ax answer` streams the answer to the terminal and prints the speed at the end. `ax model off --answers` turns answers off; the files stay. Without an answer model, the History page keeps its written summary.

![ax model off --help](/screenshots/cli-help-model-off.png)

The model is loaded once in the ax server and kept in memory, so later answers start at once. The fixed instructions it gets are computed once too, so only the question and the found facts are read per answer. The found facts are capped at about 3600 characters, so the first words come within a second or two.

![The preview for a prompt](/screenshots/ax-admin-detail-project-memory-preview.png)

Agents and AX Admin use the MCP tool `ax_answer`. An MCP call returns once, so an answer is a job: `{"action":"start","question":"…"}` returns `{"job":"ans_…"}` at once, and `{"action":"poll","job":"ans_…"}` returns `{text, reaction, done}`. Without an answer model `start` returns `{"available":false}`. `cancel` stops a job; `jobs` lists running model jobs. A read grant is enough.

![A written answer in History](/screenshots/ax-admin-detail-history-answer.png)

## Answers from a vendor CLI

Instead of the local model, the coding CLI you already use can word ax's answers on History, Search, Ask ax and Project memory: **Claude Code**, **GitHub Copilot CLI**, **OpenAI Codex CLI** or the **Cursor CLI**. ax never uses an API key for this. It runs the CLI that is installed and signed in on this machine, with the login you made with that CLI (your subscription or your work account).

![A note open](/screenshots/ax-admin-detail-project-memory-note.png)

Choose it under **Settings → Answer model**, per machine. The page shows each CLI with its path, version and whether it is signed in, a **Test** button that sends "Say OK" through it, and, for a CLI that is missing or signed out, the official install and sign-in commands for this machine (macOS, Linux or Windows), with a link to the vendor's docs and the commands for other systems folded away. ax never runs those commands for you. The local model stays the default.

![AX Admin, Settings, Answer model: ax's local model and the vendor CLIs with their state, a Test button and the install commands for this machine](/screenshots/ax-admin-detail-answer-model.png)

What stays the same:

![Settings, Neural Intelligence: each part with its own switch and the key it sets](/screenshots/ax-admin-settings-neural.png)

- **ax gathers the evidence, the CLI only writes.** Every line it writes is checked against what ax found; a line the evidence does not back is left out, exactly as with the local model.
- **The CLI cannot act.** ax starts it in an empty temporary folder with every tool, file edit, shell command and MCP server switched off by the vendor's own flags, and stops it after two minutes or when you press Stop.
- **No keys.** The CLI gets a short allow-list of environment variables (home, path, locale, proxy); `ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `CODEX_API_KEY`, `CURSOR_API_KEY`, `GH_TOKEN`, `GITHUB_TOKEN`, `COPILOT_GITHUB_TOKEN` and every other `*_API_KEY` or `*_TOKEN` never reach it, so it cannot fall back to a key.
- **Fallback.** When the CLI fails, is not signed in or times out, the local model answers; without one, ax answers on its own. Each answer says who wrote it: *by Claude CLI*, *by Copilot CLI*, *by ax's local model* or *by ax, not the model*.

:::caution[What leaves the machine]
With a vendor CLI chosen, ax sends the evidence it gathered for a question (chat titles and requests, commits, memories, code snippets) to that vendor. A Copilot or other CLI signed in with a work account falls under your employer's policy.
:::

| CLI | How ax runs it |
|---|---|
| Claude Code | `claude -p --output-format json --tools "" --strict-mcp-config --setting-sources "" --permission-mode dontAsk --disable-slash-commands --no-session-persistence`, the prompt on stdin |
| GitHub Copilot CLI | `copilot -s --no-ask-user --no-custom-instructions --disable-builtin-mcps --deny-tool=shell --deny-tool=write --deny-tool=read --deny-tool=url --deny-tool=memory -p …` |
| OpenAI Codex CLI | `codex exec --sandbox read-only -c approval_policy="never" -c web_search="disabled" -c features.shell_tool=false --ignore-user-config --ignore-rules --skip-git-repo-check --ephemeral -`, the prompt on stdin |
| Cursor CLI | `cursor-agent -p --output-format json --mode ask --sandbox enabled --trust --workspace .` (never `--force`) |

On Windows ax finds `.exe` installs and npm `.cmd` shims; for an npm shim it runs the package's script with Node directly, so a long prompt is passed safely. Agents and scripts use the same choice through `ax_answer`: `{"action":"backends"}` lists the CLIs, `{"action":"backend","backend":"claude"}` chooses one (`local` goes back), `{"action":"test","backend":"claude"}` runs the probe; choosing and testing need the admin grant. `AX_ANSWER_BACKEND` overrides the choice for one ax process.

![The Vault with a memory open](/screenshots/ax-admin-page-memory-vault.png)

## The answer model in preflight

With an answer model on, `ax_preflight` asks it for search terms in both languages (for "waarom faalt de login test" also "login, test, failing, inloggen"), and recalls the memories those terms find too. A line `<ax_model_context terms="…">` in the preflight says which terms it used.

![ax model preflight --help](/screenshots/cli-help-model-preflight.png)

Preflight waits at most 250 ms for this step. It runs only where the model is already loaded; preflight never loads the model itself:

![ax model status --help](/screenshots/cli-help-model-status.png)

- The MCP server loads it in the background when it starts.
- On the command line, `ax preflight` uses a warm worker (`ax model-job --serve`). The first `ax preflight` starts the worker and runs without the model; later ones use it. The worker stops 15 minutes after its last step, or when you choose another model.

Terms are kept per model and prompt, so the same prompt again is instant.

![ax model pull --help](/screenshots/cli-help-model-pull.png)

When the step needs longer and your MCP client can ask you itself (it declares `elicitation`), ax asks there: "ax's model needs longer for "…". Wait for it, or go on without it?" with **Wait** and **Go on without it**. The agent's preflight call stays open meanwhile. When the model finishes first, ax withdraws the question and the agent gets the full preflight. **Go on without it** (or closing the question) gives the agent the standard preflight. This works over stdio, through the shared daemon too. The remote HTTP server cannot ask a client, so remote clients get the text below.

![An artifact open](/screenshots/ax-admin-page-memory-artifacts-open.png)

Other clients get no rules yet, only:

![ax memory get --help](/screenshots/cli-help-memory-get.png)

```text
<ax_model_pending job="pf_…">ax's answer model needs longer for this prompt. …</ax_model_pending>
```

The agent tells you in one line that ax is still searching and that you can say skip. It keeps its turn and calls `ax_preflight {"modelJob":"pf_…","choice":"wait"}` (CLI: `ax preflight --model-job pf_… --wait`), which blocks up to 7 seconds; it calls again while the model is still working. When you say skip, it calls with `"choice":"skip"` (CLI: `--skip`) and gets the standard preflight at once. AX Admin shows the same choice in a banner (**Wait** / **Go on without it**); when the model finishes first, the banner goes away and the agent's next call gets the full preflight. That banner is only for an agent's preflight: an answer you asked for in a chat (History, Search's **Ask ax**, the project memory question) shows its own writing cursor and **Stop** button in the chat, never a bar in the page header. A new prompt in the same chat stops the old step. The follow-up calls do not count as a new turn. A step is kept as a small file in `~/.ax/models/jobs/` that holds your prompt, so it lives only as long as it is needed: it is removed as soon as the step is skipped or cancelled or its result reaches the preflight, and a step nobody collected is removed after an hour at the latest.

![ax preflight](/screenshots/cli-run-preflight.png)

The step keeps working while nobody answers. Settings:

![The History timeline](/screenshots/ax-admin-page-memory-history.png)

```bash
ax model preflight            # show the setting
ax model preflight off        # never
ax model preflight mcp        # in the MCP server only
ax model preflight all        # in the MCP server and in ax preflight (default; the CLI uses the warm worker)
ax model preflight --budget 500
```

`modelWaitMs` (0 to 7000) on one `ax_preflight` call sets its quick wait. The prompt hook (`UserPromptSubmit`) does not run preflight: it matches policy only, so it never waits for the model and never shows the pending text; the agent's own `ax_preflight` call does. Without an answer model, with the step off, or with an empty prompt, preflight is exactly as before.

![ax memory list](/screenshots/cli-run-memory-list.png)
