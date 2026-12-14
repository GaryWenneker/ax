---
title: Configuration
description: ax is zero-config by default. One optional ax.json handles per-project overrides; one optional ~/.ax/config.json sets global defaults across every project.
---

ax is **zero-config by default** — language support is automatic from the file extension, and there is nothing to wire up per language. Two optional config files let you tune behaviour at different scopes:

![ax.json as ax init writes it: no settings needed](/screenshots/cli-init-axjson.png)

| File | Scope | Purpose |
|---|---|---|
| `~/.ax/config.json` | **Global** — every project on your machine | Index defaults (extensions, exclude, includeIgnored) + LLM offload settings |
| `<project-root>/ax.json` | **Per-project** | Overrides or additions on top of the global defaults |

Per-project values always win. Lists (`exclude`, `includeIgnored`) are **unioned** — global entries plus per-project entries are both applied.

![A project ax.json with its own settings](/screenshots/cli-config-project.png)

## What ax skips out of the box

- **Dependency, build, and cache directories** — `node_modules`, `vendor`, `dist`, `build`, `target`, `.venv`, `Pods`, `.next`, and the like across every [supported stack](/reference/languages/) — even with no `.gitignore`.
- **Anything in your `.gitignore`** — honored in git repos via git, and in non-git projects by reading `.gitignore` directly (root and nested).
- **Files larger than 1 MB** — generated bundles, minified JS, vendored blobs.

## Global config (`~/.ax/config.json`)

`ax install` creates this file automatically with an empty scaffold:

![The empty scaffold in ~/.ax/config.json](/screenshots/cli-config-scaffold.png)

```json
{
  "index": {
    "extensions": {},
    "exclude": [],
    "includeIgnored": []
  }
}
```

When the file already exists, ax only adds missing scaffold keys and keeps everything else. If the file is not valid JSON (for example after a hand edit left a trailing comma) or its root is not an object, ax leaves it unchanged and prints a warning naming the file. Saving share settings, in `~/.ax/config.json` or in a project `ax.json`, likewise refuses to rewrite a file it cannot parse and reports the error instead.

![ax install --help](/screenshots/cli-help-install.png)

Edit it to apply defaults to **every project** on your machine. For example, always map `.vue` files and always exclude coverage output:

![~/.ax/config.json with defaults for every project](/screenshots/cli-config-global.png)

```json
{
  "index": {
    "extensions": {
      ".vue": "typescript",
      ".svelte": "typescript"
    },
    "exclude": [
      "**/coverage/**",
      "**/__snapshots__/**"
    ],
    "includeIgnored": []
  }
}
```

The same file holds [LLM offload settings](#llm-offload-offload) under a separate `"offload"` key — the two sections are independent.

![ax offload status: the offload section of that file](/screenshots/cli-offload-status.png)

## Per-project config (`ax.json`)

Place `ax.json` at your project root for project-specific overrides. Values here are merged **on top of** the global config:

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

```json
{
  "extensions": {
    ".dota_lua": "lua",
    ".tpl": "php"
  },
  "exclude": ["static/metronic/**"],
  "includeIgnored": ["packages/", "services/"]
}
```

Commit the file to share settings with your team.

![ax status after the settings changed](/screenshots/cli-status.png)

### Review comment language

`reviews.commentLanguage` chooses the language of comments an agent posts on a pull request. Set it in the project's `ax.json`. The project value wins over the same key in `~/.ax/config.json`. When neither is set, the language is English.

![Settings > Reviews: the comment language](/screenshots/ax-admin-page-system-settings-section-reviews.png)

Allowed codes: `en`, `nl`, `de`, `fr`, `es`, `pt`, `it`, `pl`, `sv`, `da`, `tr`.

![Settings > Review in AX Admin](/screenshots/ax-admin-page-system-settings-section-review.png)

```json
{
  "reviews": { "commentLanguage": "en" }
}
```

Chat replies, website and repo docs, UI strings, and commit messages stay **English** — never Dutch or other non-English product copy. Only pull-request review comments follow `reviews.commentLanguage` (default English when unset).

![Settings > Chat style](/screenshots/ax-admin-page-system-settings-section-chat-style.png)

Re-index (`ax index`) after changing either config file.

![ax index --help](/screenshots/cli-help-index.png)

### Open Knowledge Format (OKF) export

Optional `okf` section controls the portable Markdown OKF bundle written by `ax export okf`. Paths are **relative** to the project root:

![ax export okf --help](/screenshots/cli-help-export-okf.png)

```json
{
  "okf": {
    "enabled": true,
    "outDir": "knowledge",
    "autoExportOnSync": false,
    "kinds": [],
    "azdoWiki": {
      "enabled": false,
      "remote": "",
      "local": ".ax/wiki-okf",
      "subdir": "okf",
      "commitMessage": "chore: refresh Open Knowledge Format (OKF) bundle"
    }
  }
}
```

See [Open Knowledge Format (OKF)](/guides/okf/) for export, `--check`, and optional Azure DevOps Wiki publish.

![Settings > Knowledge export](/screenshots/ax-admin-page-system-settings-section-knowledge-export.png)

---

## Excluding a tracked directory

`.gitignore` only affects files git **doesn't already track** — it can't drop a directory you've committed. For a vendored theme, SDK, or asset bundle that is checked into the repo, list it under `exclude` in `ax.json` (or in the global config to exclude it everywhere):

![ax query --help](/screenshots/cli-help-query.png)

![ax files: the files in the graph](/screenshots/cli-files-list.png)

```json
{
  "exclude": ["static/", "**/vendor/**"]
}
```

Each entry is a gitignore-style pattern matched against project-root-relative paths. It applies to tracked files too and takes precedence over everything else.

![ax files after an exclude](/screenshots/cli-files.png)

## Custom file extensions

If your project uses a non-standard extension for a [supported language](/reference/languages/) — say `.dota_lua` for Lua — map it in `ax.json` or in the global config:

![ax query finding a symbol in the graph](/screenshots/cli-query.png)

```json
{
  "extensions": {
    ".dota_lua": "lua",
    ".h": "cpp"
  }
}
```

Each value is a supported language id. Project-level mappings win over global ones on conflict.

![ax node: one symbol from the graph](/screenshots/cli-node.png)

## Indexing nested git repositories

ax respects `.gitignore`, so a gitignored directory stays out of the graph — including any git repositories nested inside it. To opt a gitignored directory back in (e.g. a super-repo of independent clones), use `includeIgnored`:

![ax sync picking up changed files](/screenshots/cli-sync.png)

```json
{
  "includeIgnored": ["packages/", "services/"]
}
```

ax descends into the listed directories and indexes each embedded repo by its own `git ls-files`, so every child repo's own `.gitignore` is still honored.

![ax insights over the whole graph](/screenshots/cli-insights.png)

A few things to know:

- **Untracked** nested repos (ones you haven't gitignored) are indexed automatically — `includeIgnored` is only for the ones your `.gitignore` excludes.
- Built-in skips like `node_modules` are never re-included, even inside an opted-in directory.

## LLM offload (`"offload"`)

Stored in `~/.ax/config.json` under a separate `"offload"` key. Lets ax delegate heavy reasoning queries to an OpenAI-compatible API.

![ax recall --help: one of the reasoning queries](/screenshots/cli-help-recall.png)

![ax offload --help](/screenshots/cli-help-offload.png)

Offload is off until you switch it on. When it is on, `ax explore` sends the explore text, which contains numbered project source, to that API. `ax init` never switches it on: when it finds a provider key such as `OPENAI_API_KEY` in the environment, it only prints the `ax offload set-endpoint` command that would. `ax explore --json` prints the structured result and never calls the offload API. Turn offload on with `ax offload set-endpoint <url> --key-env <VAR>` and off with `ax offload clear`.

![ax explore, the command offload can send on](/screenshots/cli-explore.png)

```json
{
  "offload": {
    "url": "https://api.openai.com/v1",
    "model": "gpt-4o",
    "key_env": "OPENAI_API_KEY",
    "style": "plain"
  }
}
```

| Key | Default | Description |
|---|---|---|
| `url` | — | OpenAI-compatible base URL. Offload is on only when this (or `AX_OFFLOAD_URL`) is set |
| `model` | the provider's default | Model name. Without it, a known provider uses its default model (OpenAI `gpt-4o`, Cerebras `gpt-oss-120b`, Groq `llama-3.3-70b-versatile`, Ollama `llama3`). Together AI, Fireworks and OpenRouter have no default: offload stays off and `ax offload status` shows a `problem` until you set a model. Other endpoints fall back to `gpt-oss-120b` |
| `key_env` | — | Name of the env var that holds the API key. It is sent only to the configured `url`: when `AX_OFFLOAD_URL` points to a different endpoint, ax sends no key there (set `AX_OFFLOAD_KEY` for it) |
| `effort` | not sent | `low` / `medium` / `high`, sent as `reasoning_effort`. Set it only for a reasoning model: non-reasoning models such as `gpt-4o` reject the parameter |
| `style` | `plain` | Response style hint |

`ax offload set-endpoint`, `ax offload clear` and `ax init` change only their own section of `~/.ax/config.json` and replace the file atomically. When the file is not valid JSON, or its top level is not an object, they stop with an error naming the file and leave it as it is.

![Settings > Local models](/screenshots/ax-admin-page-system-settings-section-local-models.png)

All keys can also be set via environment variables (`AX_OFFLOAD_URL`, `AX_OFFLOAD_MODEL`, `AX_OFFLOAD_KEY`, `AX_OFFLOAD_EFFORT`, `AX_OFFLOAD_STYLE`). Env vars take precedence over the file.

![Settings > API keys](/screenshots/ax-admin-page-system-settings-section-api-keys.png)

Offload is off by default. An API key in your environment (`OPENAI_API_KEY`, `CEREBRAS_API_KEY`, and so on) does not turn it on: ax sends explore context to an outside model only after you save an endpoint with `ax offload set-endpoint <url> --key-env <VAR>` or set `AX_OFFLOAD_URL`. `ax init` and `ax offload status` name a provider whose key they find, as a suggestion. `AX_OFFLOAD_DISABLE=1` turns offload off even when an endpoint is configured.

![Settings > Answer model](/screenshots/ax-admin-page-system-settings-section-answer-model.png)

Request limits are set with environment variables only:

| Variable | Default | Description |
|---|---|---|
| `AX_OFFLOAD_TIMEOUT_MS` | `20000` | Longest wait for one request. Zero or an invalid value uses the default. Connecting to the endpoint (DNS and connect) is limited to 2 seconds |
| `AX_OFFLOAD_MAXTOKENS` | `12000` | `max_tokens` sent with each request. Zero or an invalid value uses the default |
| `AX_OFFLOAD_BACKOFF_MS` | `30000` | After the endpoint cannot be reached (refused, unreachable, or no answer within the 2 s connect timeout) or drops the connection without a reply, explores skip offload for this long and return the plain output at once. A slow reply that hits `AX_OFFLOAD_TIMEOUT_MS` does not start the back-off. `0` retries on every explore |
| `AX_OFFLOAD_STRIP` | off | `1` removes ax's own navigation hints from the explore output before it is sent; retrieved source lines are never changed |

`ax offload status` shows every one of these values.

![ax remember --help](/screenshots/cli-help-remember.png)

![The models ax can use](/screenshots/cli-model-list.png)

When the provider rejects a request or cannot be reached, ax falls back to the plain explore output and logs a warning with the status code and the start of the provider's reply (once per process; every time with `AX_OFFLOAD_DEBUG=1`). The API key is never logged.

![A tool call in ax logs](/screenshots/cli-logs-tool.png)

MCP graph calls log estimated context-token savings in **`~/.ax/usage.db`** (see [Where ax keeps your data](#where-ax-keeps-your-data)). Query with [`ax savings`](/reference/cli/#ax-savings). In [ax-admin](/guides/remote-admin/) the **Usage** page shows cost, tool economics and budget. See [Token savings](/guides/token-savings/). Imported agent turns are quoted separately with [`ax costs`](/reference/cli/#ax-costs) and compared to a local plan with [`ax budget`](/reference/cli/#ax-budget). See [Agent budget](/guides/budget/). Pi runs stay in Pi; Ax can record their estimates with [`ax agent economics`](/reference/cli/#ax-agent-economics). See [Pi integration](/guides/pi/).

![Counts from the stores ax keeps](/screenshots/cli-memory-count.png)

## Where ax keeps your data

Everything that belongs to one project and one person stays in that project's `.ax/` folder. `ax init` adds `.ax/` to `.gitignore`, so none of it is committed. The home folder `~/.ax` holds only what is machine-wide, and what ax writes for a folder that is not an ax project.

![What .ax holds after ax init](/screenshots/cli-init-files.png)

| File | Where | What is in it |
|---|---|---|
| `.ax/ax.db` | project | The code graph, memories, policy and specs |
| `.ax/history.db` | project | This project's chats and sessions: the session registry and its turns, durable conversations (entries, documents, tasks), working-context notes, the context cache of this project's replies, the activity timeline and memory-use counts |
| `.ax/settings.json` | project | Your personal settings for this project (see below) |
| `.ax/backups/` | project | Copies made before `ax session repair` changes this project's sessions |
| `~/.ax/usage.db` | home | Machine-wide: model prices, imported agent sessions and their usage, the MCP call log, the MCP session index, the reuse cache, conversations imported from claude.ai that name no project yet, and the chats of folders without `.ax` |
| `~/.ax/config.json` | home | Global defaults for every project |
| `~/.ax/global.db` | home | The list of projects on this machine and global policy |

A folder without `.ax` is not an ax project: ax keeps its chats in `~/.ax/usage.db` and never creates `.ax` there.

![Chats ax keeps per project](/screenshots/cli-history-conversations.png)

**Moving from one shared file.** Older versions kept every project's chats in `~/.ax/usage.db`. The first time a version with per-project history opens a project, it copies that project's rows (matched by its path, also the forms the path had before, such as `/private/var` and `/var` on macOS) into `.ax/history.db` in one transaction, records that in the table `ax_history_migration`, and only then deletes those rows from `~/.ax/usage.db`. If ax stops between the copy and the delete, the next start finishes the delete and copies nothing twice. Rows that name no project stay in `~/.ax/usage.db`. Features that look across projects (`ax history --all`, `ax_durable` with `all_projects`, the work overview, session lists, replication and the History page of AX Admin) read `~/.ax/usage.db` and the `history.db` of every known project.

![A chat picked up again from its project](/screenshots/cli-session-resume.png)

### Personal settings (`.ax/settings.json`)

Some keys say what one person wants, not what the team agreed: `budget` (with `budget.resetAt`), `agent.budgetMode` and `context.budgetTokens`. In a project with `.ax`, ax writes them to `.ax/settings.json`, and a value there wins over the same key in `ax.json`. The first time ax writes one of these keys, it moves the values that are still in `ax.json` into `.ax/settings.json`. `ax_settings` (and the settings of AX Admin) report where each value comes from: `.ax/settings.json`, `ax.json` or the default. A project without `.ax` keeps them in `ax.json`.

![Budgets in AX Admin](/screenshots/ax-admin-page-agent-budgets.png)

## Policy rules and skills

ax stores agent instructions in the project's agents folder, `.agents/` unless `policy.agentsDir` in `ax.json` names another folder:

![ax policy rules](/screenshots/cli-policy-rules.png)

| Path | Format |
|---|---|
| `.agents/rules/*.mdc` | YAML frontmatter + markdown rule body |
| `.agents/skills/*/SKILL.md` | YAML frontmatter + skill workflow |
| `.agents/agents/*.md` | An agent definition: name, description, model, tools and instructions |

Rules and skills in `.ax/policy/rules/` and `.ax/policy/skills/`, where older versions kept them, are still indexed.

![ax policy skills](/screenshots/cli-policy-skills.png)

Run `ax policy index` after editing policy files (or let `ax init` / `ax sync` re-index automatically). List what is indexed with [`ax policy rules`](/reference/cli/#ax-policy-rules-path) and [`ax policy skills`](/reference/cli/#ax-policy-skills-path), and test which rules a prompt matches with [`ax policy match`](/reference/cli/#ax-policy-match-prompt-path). In [ax-admin](/guides/remote-admin/#rules-and-skills) the **Rules** and **Skills** pages browse them, and with the admin grant they also create, edit, switch off and delete the project's rules and skills.

![ax policy index](/screenshots/cli-policy-index.png)

### Policy storage mode

Policy can live in **files** (the agents folder on disk) or **database** (`ax.db` tables). Set per project in `ax.json` or globally in `~/.ax/config.json`:

![Settings > Policy: files or database](/screenshots/ax-admin-page-system-settings-section-policy.png)

```json
{
  "policy": {
    "storage": "database"
  }
}
```

```bash
ax policy storage status           # show effective mode (project + global)
ax policy storage database         # scan policy folders, show per-item interview (no import)
ax policy storage database --yes   # import all candidates into ax.db, then switch
ax policy storage files --yes      # export DB → files, then switch
```

The migration scan walks the **entire codebase** for `.mdc` rules and `SKILL.md` skills — including `.cursor/rules/`, `.cursor/skills/`, and other paths — not only `.ax/policy/`. Bootstrap files (e.g. `.cursor/rules/ax.mdc`) are skipped. Each candidate includes interview questions (import yes/no, id, level, triggers, globs, priority, storage destination).

![ax policy --help](/screenshots/cli-help-policy.png)

In **database** mode, edits via `ax policy capture` (or the MCP tool `ax_policy_capture`) write to SQLite; run `ax policy export` to materialize files for git. In **files** mode, `ax policy index` syncs disk → DB for delivery.

![ax policy capture --help](/screenshots/cli-help-policy-capture.png)

See the full [Policy Engine](/guides/policy-engine/) guide.

![Rules in AX Admin](/screenshots/ax-admin-page-shared-rules.png)

<a id="command-center-axshiptoml"></a>

## Quality gate (`.ax/ship.toml`)

ax seeds `.ax/ship.toml` on `ax init` when missing. It configures the ship quality-gate pipeline that [`ax ship --evaluate` and `ax ship --ci`](/reference/cli/#ax-ship-path) run, optional SonarQube, and the PR remote (Azure DevOps by default):

![.ax/ship.toml as ax init seeds it](/screenshots/cli-config-ship.png)

| Section | Purpose |
|---|---|
| `[ship]` | Target branch, and the dashboard port of `ax ship --watch` (full ax only) |
| `[quality_gate]` | Pipeline steps and test runner |
| `[remote]` | GitHub or Azure DevOps draft PR provider (`provider` defaults to `azure_devops`, also when the file has no `[remote]` table) |
| `[sonar]` | Optional local SonarQube via Podman |
| `[reviewers]` | Map git blame emails to reviewer identities |
| `[retention]` | Opt-in deletion of old activity events, durable transcripts and MCP verbose logs (off by default) |

If `.ax/ship.toml` cannot be read or parsed (for example `web_port = "7070"` with quotes, or an unclosed string), ax logs the error with the file name and runs with default ship settings. While the file is broken, ax never writes to it: saving settings from the Command Center and the automatic update of `git_roots` are refused with that error, so your `[remote]`, `[sonar]` and other settings stay on disk. Fix or remove the file to save again.

![ax ship --help](/screenshots/cli-help-ship.png)

Saving settings (from the Command Center, or the automatic update of `git_roots`) edits the file in place: comments, commented-out sections such as `# [remote.github]`, and the order of your keys stay as they are. Only changed values are rewritten, keys the settings no longer have are removed (sections the settings page does not manage, such as `[retention]`, are always kept), and new keys are added after the keys already in their section (a section the file did not have yet is placed where the settings layout puts it). When ax creates the file, the entries of `[reviewers]` and `[ship.target_branches]` are written in sorted order; later saves keep the order already in the file and add new entries after the existing ones. Saving the same settings twice gives the same file. The file is replaced atomically, so a crash during a save never leaves a half-written file.

![Settings > Ship](/screenshots/ax-admin-page-system-settings-section-ship.png)

A missing `[remote]` table gives provider `azure_devops`, the same as a `[remote]` table without the `provider` key. Without a `[remote.azure_devops]` section `ax ship --draft` then reports `missing [remote.azure_devops] config`, and saving settings writes `[remote]` with `provider = "azure_devops"` into the file.

![Settings > PR provider](/screenshots/ax-admin-page-system-settings-section-pr-provider.png)

For the draft PR provider: the PR link that `ax ship --draft` reports is the page you open in the browser (for Azure DevOps the `.../_git/<repo>/pullrequest/<id>` page, not the REST API address). Each Azure DevOps request gives up after 30 seconds, and a refused request reports the server's reason (for example that an active pull request for the branch already exists), not only the status code.

![ax doctor checks the setup](/screenshots/cli-doctor.png)

The keys of each section are listed in [Configuration (`.ax/ship.toml`)](/guides/command-center/#configuration-axshiptoml) of the Command Center guide. That guide describes the full ax, which is no longer released; the file and its quality-gate keys are the same in headless ax.

## Where data lives

Per-project data lives in `.ax/` at your project root (SQLite database `ax.db`, schema v8). Global config lives in `~/.ax/config.json`. Nothing leaves your machine.

![Settings > Vault folders](/screenshots/ax-admin-page-system-settings-section-vault-folders.png)


![ax version and ax doctor](/screenshots/cli-version-doctor.png)