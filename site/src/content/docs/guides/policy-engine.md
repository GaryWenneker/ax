---
title: Policy Engine
description: IDE-agnostic rules and skills for AI agents — stored in .agents/, indexed locally, delivered via MCP without reading source files.
---

ax ships a **policy engine**: project-local rules and skills that work in any IDE or agent harness — not tied to Cursor rules or a single vendor format.

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)

Policy files live under `.agents/rules/` and `.agents/skills/`, are indexed into SQLite (`ax.db`), and reach the agent through **MCP tools** or the **prompt-hook**. Agents should **not** open `.mdc` / `SKILL.md` files on disk when policy MCP tools are available — the matched text is returned in the `inject` field. Private overlays stay under `.ax/policy-private/` and `~/.ax/private_policy/`. Disabled items move to `.ax/policy-inactive/` (gitignored). Legacy `.ax/policy/{rules,skills}` is still read for one release and migrated into `.agents/` on index/init.

![A call scored from the agent's transcript, with the files it read and the items it used](/screenshots/ax-admin-detail-preflight-scored.png)

## Quick start

```bash
ax init                    # creates .agents/ and seeds default preflight rules/skills
ax policy index            # index policy files into ax.db
ax policy sync [--fix] [--force]  # verify; --fix creates an unseen template; --force writes a removed or drifted one back
ax policy history                 # removal record
ax policy restore-item <id>       # put one removed rule or skill back
ax policy match "deploy"   # test which rules/skills match
ax policy capture "always use mobile-first CSS"   # propose rule from directive language
ax policy storage status   # show effective files vs database mode
ax policy rules            # list the indexed rules
ax policy skills           # list the indexed skills
```

Rules and skills are files. Edit them with any editor, then run `ax policy index`. To browse them, use `ax policy rules` and `ax policy skills`, or the **Rules** and **Skills** pages of [ax-admin](/guides/remote-admin/), which also edit the project's rules and skills with the admin grant; see [Editing and browsing](#editing-and-browsing).

![ax policy skills --help](/screenshots/cli-help-policy-skills.png)

On **`ax init`** and **`ax install`**, ax also seeds machine-wide policy. Existing files are left alone **unless** the template has a higher `seedVersion` than the on-disk copy, or gained `alwaysApply: true` or a `require-skill` guard the copy does not have yet. In those cases ax rewrites the file from the template, including local edits:

![ax init --help](/screenshots/cli-help-init.png)

| Location | Content |
|---|---|
| `~/.ax/global_policy/rules/` | `old-coder-mandatory` (CRITICAL, **alwaysApply**, `guard: require-skill: "old-coder"`) — agents must follow the old-coder workflow for implementation work, including the review loop before EVIDENCE |
| `~/.ax/global_policy/skills/` | `old-coder` (**alwaysApply**, injects on every turn including empty prompts), `old-coder-api` (matched on API triggers; load full body via `ax_skill`), `review-loop` (code review loop, see below), `pr-review-comments` (review of a colleague's pull request, see below), `pr` (draft pull request, then review until a round has zero findings), `dotnet-code-review`, `typescript-review`, `react-review` |
| `~/.cursor/skills/` | Same skill bundles for Cursor agent discovery |

**Enforcement model:** Rules and skills with `alwaysApply: true` are injected on **every** `ax_preflight` turn (including empty or one-word prompts). Always-apply inject is never hard-truncated. `ax_guard` blocks Write/Delete when a CRITICAL rule declares `guard: require-skill: "old-coder"` unless that skill is indexed, approved, enabled, and `alwaysApply`. A rule that is switched off (`enabled: false`) blocks nothing: the guard skips it, as preflight does. Policy files under `.ax/policy/` and `crates/ax-policy/templates/` are exempt so seed/index can repair a missing skill.

![The figures: calls, with a score, relevance, noise, missing and always-apply policy](/screenshots/ax-admin-detail-preflight-stats.png)

Every `ax init` re-imports all policy layers (including global) into `ax.db`. After install alone, run `ax init` or `ax policy index --force` in any project once.

![ax policy index --help](/screenshots/cli-help-policy-index.png)

Source: [AmazingAng/old-coder](https://github.com/AmazingAng/old-coder) (MIT). Project init also copies rollout skills into `<project>/.agents/skills/` (linked from `.cursor/skills/`): `pr`, `old-coder`, `old-coder-api`, `dotnet-code-review`, `typescript-review`, and `react-review`. `review-loop` and `pr-review-comments` stay machine-wide (`~/.ax/global.db` and `~/.cursor/skills/`) so a project copy does not duplicate them. The `pr` skill reviews the draft it opened and keeps fixing until a review round has zero findings.

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

### Review loop

`old-coder-mandatory` adds a **review loop** between the gauntlet and EVIDENCE: SPEC → RED → GREEN → REFACTOR → GAUNTLET → REVIEW LOOP → EVIDENCE. The agent loads it with `ax_skill({ name: "review-loop" })`. Each round does four things:

![ax policy import --from-host copilot --dry-run: a Copilot agent found in .github/agents](/screenshots/cli-policy-import-host.png)

1. **Skill check.** It works out the stacks from the diff and `ax.json` `policy.stacks`, then loads each stack's review skill (for example `rust-review`) through `ax_skill`. Each skill is recorded as `usable`, `missing`, or `empty`.
2. **Stack review.** It reviews the diff against every usable skill plus a generic checklist. Findings get an id (`R<round>-<n>`), a severity, a `file:line`, and the skill section they come from.
3. **Process findings.** Behavioral findings start with a RED test. The user decides any disputed finding.
4. **Repeat.** It runs a new round until a round has zero findings. There is no round cap.

EVIDENCE includes a table of review rounds. `review-loop` is also stored as a company skill in `~/.ax/global.db`, so `ax_skill("review-loop")` works in projects that have no local copy. If that store fails, install and init print a note and carry on.

![ax global init --help](/screenshots/cli-help-global-init.png)

### Reviewing a colleague's pull request

The review loop fixes findings, which is right for your own change but wrong for someone else's pull request. For a colleague's PR, the agent loads `ax_skill({ name: "pr-review-comments" })` instead. It runs the same skill check and stack review, but it does not change any code. Every finding becomes a draft comment, and the agent asks you one question per comment (`AskQuestion` in Cursor, `AskUserQuestion` in Claude Code). Each question offers one or more proposed texts (`Post: …`), `Do not post`, and free text for your own wording. The agent posts only the comments you chose, then lists what it posted and what it skipped. Before the comments, it always tries to link the work item to the pull request (`az repos pr work-item add` on Azure DevOps, or an artifact link on GitHub) and reports the error when that attempt fails. `pr-review-comments` is seeded next to `review-loop` and stored in `~/.ax/global.db` the same way. Comments the agent posts on a pull request use `reviews.commentLanguage` from ax settings (`dutch-pr-comments` documents that override). Chat with the user, website docs, commit messages, and other product copy stay **English** (`english-only`).

![Preflight quality: the trend per agent and every preflight call of the period](/screenshots/ax-admin-preflight-quality.png)

Restart your agent so MCP exposes `ax_preflight`, `ax_rules`, `ax_skill`, `ax_guard`, and `ax_policy_capture`.

![A colleague's new agent marked New since your last visit](/screenshots/ax-admin-shared-policy-new.png)

---

![The Rules page with Shared with you closed to one line above the project's own rules](/screenshots/ax-admin-shared-routes-closed.png)

## Policy capture

When a user gives a **durable directive** — phrases like `always`, `you must`, `never`, `@rule`, or Dutch equivalents — agents can turn it into a team rule without hand-authoring YAML. A hedged suggestion (`maybe you should…`, `misschien moet je…`) is not a directive, and neither is a directive in a message another agent sent.

![A project rule and a team repository's rule with the same id; the project's is in effect](/screenshots/ax-admin-shared-routes-conflict.png)

**Flow:** detect directive → propose rule + interview questions → confirm with user → save.

![The rule style from Cursor and from Copilot in the conflict view](/screenshots/ax-admin-shared-policy-conflict.png)

```bash
# Preview proposal (no write)
ax policy capture "always run tests before committing"

# Save with defaults (skip interview — use in scripts only)
ax policy capture "you must not commit secrets" --yes
```

In Cursor/Claude, call **`ax_policy_capture`** with `action: "propose"` first. Ask each item in `questions[]` (level, globs, triggers, etc.), then `action: "save"` only after explicit user confirmation.

![ax policy capture --help: capture a rule from a terminal](/screenshots/cli-help-policy-capture.png)

The prompt-hook may inject `<ax_capture_hint>` when a directive is detected. Disable with `AX_NO_POLICY_CAPTURE=1`.

![ax policy managers: who may change policy](/screenshots/cli-policy-managers.png)

Saved rules go to **database** or **files** depending on `policy.storage` in `ax.json` — see [Policy storage](#policy-storage) below.

![Global rules and skills](/screenshots/ax-admin-detail-global-policy.png)

`ax_policy_capture` saves skills and agents too (`kind: "skill"` or `"agent"`), in the scope their frontmatter names: `project`, `private_user` (yours only, in `~/.ax/private_policy`) or, for a skill, `company`. See [MCP server](/reference/mcp-server/#policy-tools).

![The Agents page with an agent from the repository, from a shared global location and from a shared ax server](/screenshots/ax-admin-shared-routes-agents.png)

### Policy lives in ax

Rules, skills and agents are made and changed in ax: with `ax_policy_capture`, `ax_policy_manage`, the `ax policy` commands or AX Admin. They are not written by hand into an IDE folder (`.github/agents`, `.github/skills`, `~/.copilot/agents`, `~/.agents/skills`, `.claude/agents`). The machine rule **`policy-lives-in-ax`** (CRITICAL, always applied) tells agents this. `ax init --with policy` switches it on, and so does `ax rules enable policy-lives-in-ax --machine`; a plain `ax install` or `ax init` writes no rule. A user who switched it off keeps it off (`ax rules disable policy-lives-in-ax --machine`).

![ax policy --help](/screenshots/cli-help-policy.png)

The IDE files are generated from the ax copy. A skill or agent with `exportTo: [copilot]` (or `claude`) in its frontmatter gets a copy in that host's folder, marked with a `generated by ax` comment that names its source:

![Sources: a team policy repository, a synced folder and a shared ax server](/screenshots/ax-admin-shared-routes-sources.png)

| Item | Host copy |
|---|---|
| Personal agent (`~/.ax/private_policy/agents/<name>.md`) | `~/.copilot/agents/<name>.agent.md`, `~/.claude/agents/<name>.md` |
| Personal skill (`~/.ax/private_policy/skills/<name>/`) | `~/.agents/skills/<name>/`, `~/.claude/skills/<name>/` |
| Project agent (`.agents/agents/<name>.md`) | `.github/agents/<name>.agent.md` |
| Project skill (`.agents/skills/<name>/`) | `.github/skills/<name>/`, `.claude/skills/<name>/` |

ax writes a copy again on every save and on `ax policy index`, and removes it when the item is switched off, deleted or no longer names that host. A file without the marker is somebody's own: ax never writes over it and reports it as a conflict. A new personal agent gets `exportTo: [copilot]` when GitHub Copilot is used on the computer. Project agents still get their Claude Code file in `.claude/agents` as before.

![ax policy agents-dir --help](/screenshots/cli-help-policy-agents-dir.png)

Skills and agents that already live in a host folder move into ax once with `ax policy import --from-host copilot --user` (personal folders) or `ax policy import --from-host copilot` (the project's `.github` folders). They keep their names, skills move before agents, the originals are backed up under `~/.ax/backups/host-import/`, and the host files become generated copies. An item ax already holds under that name is reported as a conflict, never duplicated. `ax doctor` (`host_policy`, `host_policy_shadows`) and the Agents page list what is still outside ax.

![ax policy import --help](/screenshots/cli-help-policy-import.png)

```bash
ax policy import --from-host copilot --user --dry-run
ax policy import --from-host copilot --user
ax policy index
```

---

![Sources finds a folder with rules on a synced Google Drive and adds it with one click](/screenshots/ax-admin-shared-routes-found.png)

## Policy storage

| Mode | Source of truth | Typical workflow |
|---|---|---|
| `files` | `.agents/rules/*.mdc` and `.agents/skills/*/SKILL.md` on disk | Edit in git, `ax policy index` syncs to DB |
| `database` | `ax.db` policy tables | Add rules via capture; `ax policy export` writes them to files for git |

**Hybrid storage:** `ax.json` sets the **project default**. Each rule/skill may override with frontmatter `storage: files|database` (set with `ax policy storage set-item`). Delivery to agents remains via MCP from `ax.db` either way — the toggle chooses where edits are authoritative.

![ax policy storage](/screenshots/cli-run-policy-storage.png)

```bash
ax policy storage status                 # show project + global default (files vs database)
ax policy storage database               # preview: scan rules/skills (no writes)
ax policy storage database --yes         # import all into ax.db and delete .agents/.ax/policy files
ax policy storage database --yes --keep-files
ax policy storage files                  # preview export
ax policy storage files --yes            # export ax.db → .agents/ (files become source of truth)
ax policy storage database --global      # set default in ~/.ax/config.json
ax policy storage set-item utf8-no-bom database
ax policy storage set-item startup files --keep-file
```

Configure in `ax.json`:

![~/.ax/config.json with defaults for every project](/screenshots/cli-config-global.png)

```json
{
  "policy": {
    "storage": "files",
    "roots": [
      {
        "id": "team-shared",
        "path": "D:/ax-policy-shared",
        "scope": "workspace"
      },
      {
        "id": "api-rules",
        "path": "../other-repo/.ax/policy",
        "scope": "project",
        "member": "api"
      }
    ]
  }
}
```

### External roots and stubs

- **`policy.roots`** — mount directories (absolute or relative to the config file) as extra policy layers. Optional `member` limits a root to one workspace member name/path. Roots appear in `ax policy storage status`.
- **Stubs** — a committed file under `.ax/policy/` can point elsewhere:

```yaml
---
id: utf8-no-bom
level: CRITICAL
alwaysApply: true
storage: files
source: "root:team-shared/rules/utf8-no-bom.mdc"
---
<!-- ax:stub — body loaded from source -->
```

Index loads the body from `source` (`root:<id>/…`, a project-relative path, or an absolute path). Broken sources are skipped with a soft warning — preflight never crashes. Saving updates the external file and keeps the stub metadata.

![Every preflight call, scrolled into view](/screenshots/ax-admin-detail-preflight-calls.png)

A `source` must name a `.mdc` or `.md` policy file inside the project, a configured policy root or a policy scope folder, and not inside a `.git` folder. Links are followed before the check. Any other `source`, including an absolute path to a folder outside those, is rejected for both reading and saving. To use a folder outside the project, add it under `policy.roots`.

![A team server's agent in its blade, with Adopt into this project](/screenshots/ax-admin-shared-routes-item.png)

Both modes support the same **scopes**. Frontmatter field `scope` (and the DB column) records where an item lives. Capture interviews ask for scope; in a file, set `scope` in the frontmatter.

![A proposed rule](/screenshots/ax-admin-page-shared-capture-proposal.png)

### Policy scopes

| Scope | Path | Pack / git |
|---|---|---|
| `company` | `~/.ax/global_policy/` | Never packed |
| `workspace` | `<workspace>/.agents/` | Included in default pack export |
| `project` | `<project>/.agents/` | Included in default pack export |
| `private_user` | `~/.ax/private_policy/` | Never packed |
| `private_project` | `<project>/.ax/policy-private/` | Never packed (gitignored) |
| inactive (local) | `<project>/.ax/policy-inactive/` | Never packed (gitignored) |

Merge order on index: company → workspace → project → inactive overlay → private_user → private_project (later wins on the same id/name).

![ax policy index](/screenshots/cli-policy-index.png)

**Agent lookup (`ax_preflight`, `ax_skill`, `ax policy skill`):** merge the current project `ax.db` with `~/.ax/global.db` (`global_policy_skills`). A **global** row with the same name wins.

![ax policy skill --help](/screenshots/cli-help-policy-skill.png)

### One copy per name (dedup)

Who may change the global level, and how an owner appoints a manager for it, is in [Global rules and skills](/guides/global-policy/).

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

A rule or skill stored at the global level is not kept again in a project `ax.db`. Rows in `global.db` have a `level`: `global` rows are the machine-wide copies agents load, and `mirror` rows are the per-project copies written by `ax global sync`. Sync never writes a mirror for a name that already has a global row, and only global rows are loaded or counted.

![ax global sync --help](/screenshots/cli-help-global-sync.png)

`ax policy dedup` applies the cleanup (`--dry-run` only lists it). The checks that run on their own during `ax install`, `ax global sync` and indexing are dry runs: they report how many duplicates they found and change nothing. Run `ax policy dedup` to remove them.

![ax policy dedup --help](/screenshots/cli-help-policy-dedup.png)

The cleanup compares each duplicate with the global copy:

![Global policy](/screenshots/ax-admin-page-system-settings-section-global-policy.png)

| Case | Result |
|---|---|
| Same text as the global copy (surrounding whitespace and `\r\n` vs `\n` ignored) | The project row is removed |
| Global copy is longer (trimmed text, line endings ignored) | The project row is removed |
| Project copy is longer | The project copy replaces the global body as a new version, then the project row is removed |
| Equal length, different text | The copy changed most recently wins (file time for the project copy, last global revision for the global copy) |
| Several global rows with one name | The winner by the same rules stays; the others are removed |

Every change is versioned. Global bodies keep up to 20 versions in `global_policy_revisions` (sources `save`, `dedup-promote`, `dedup-removed`, `delete`, and `baseline` for the body a row had before versioning existed); a removed project row gets a project revision with source `dedup`, so `ax policy restore` can bring it back. Files on disk are never edited or deleted: the import skips names that exist at the global level instead.

![ax policy restore --help](/screenshots/cli-help-policy-restore.png)

The cleanup runs after `ax sync`, `ax index` and the watch sync, after every policy index (`ax init`, `ax policy index`, MCP `ax_policy_index`), after `ax global sync`, and at the end of `ax install`. Run it by hand with `ax policy dedup [--dry-run] [--json]`. Without a `~/.ax/global.db` it does nothing. A run that stops on an error (an unreadable row, for example) changes nothing further: the CLI exits non-zero, and the sync hooks log a warning. `AX_GLOBAL_DB` points all of this at another global database.

![ax sync --help](/screenshots/cli-help-sync.png)

`ax init` does not write the skills stored in `global.db` (`review-loop`, `pr-review-comments`) into a project's `.agents/skills/`; they reach every project from the global level.

![Agents with their definitions](/screenshots/ax-admin-shared-policy-agents.png)

### Database migration scan

When switching to **database** (`ax policy storage database`), ax scans the project's policy folders, not only `.ax/policy/`:

![ax policy storage --help](/screenshots/cli-help-policy-storage.png)

| Kind | Folders |
|---|---|
| Rules (`*.mdc` with YAML frontmatter) | the agents folder (`policy.agentsDir`, default `.agents/rules/`), `.ax/policy/rules/` (legacy), `.cursor/rules/` (also in nested packages) |
| Skills (`SKILL.md` with frontmatter) | the agents folder (`.agents/skills/`), `.ax/policy/skills/` (legacy), `.cursor/skills/`, `.claude/skills/` and `.github/skills/` (GitHub Copilot; also in nested packages) |

Rule and skill files anywhere else (templates, fixtures, docs) are ignored. Pending items (`.ax/policy/pending/`), disabled items (`.ax/policy-inactive/`) and private items (`.ax/policy-private/`) are listed as skipped and never imported: approve or enable them first. Also skipped: `node_modules`, `target`, `dist`, IDE bootstrap (`.cursor/rules/ax.mdc`) and invalid frontmatter.

![A global rule open](/screenshots/ax-admin-detail-global-policy-blade.png)

When two files share a rule id or skill name, the one in the higher-precedence folder wins: the agents folder, then `.ax/policy/`, then `.cursor/`, then `.claude/`, then `.github/`, then nested packages. The others are listed as duplicates.

![ax policy agents](/screenshots/cli-run-policy-agents.png)

**Two-step flow:**

![Settings > Policy pack](/screenshots/ax-admin-page-system-settings-section-policy-pack.png)

1. **Propose** — `ax policy storage database` (no `--yes`): prints each candidate. Does **not** change storage or import yet.
2. **Apply exclusive** — `ax policy storage database --yes` switches to database mode, upserts candidates into `ax.db`, and **deletes** `.agents/` / `.ax/policy/` markdown. `--keep-files` skips deletion. `.cursor/` bootstrap files stay.

Use `--json` on either step for agent-driven interviews.

![The trend of missing context per day](/screenshots/ax-admin-detail-preflight-missing-trend.png)

---

![Import agent chats](/screenshots/ax-admin-detail-history-import-agents.png)

## How policy flows — overview

```text
  .ax/policy/rules/*.mdc  ──┐
  .ax/policy/skills/*/SKILL.md ──┼──►  ax policy index  ──►  ax.db (SQLite)
                                 │
                                 │     MatchInput: prompt + open files
                                 │              │
                                 │              ▼
                                 │     deterministic matcher
                                 │              │
                                 │              ▼
                                 └──►  inject: <ax_policy>…full bodies…</ax_policy>
                                              │
                    ┌─────────────────────────┼─────────────────────────┐
                    ▼                         ▼                         ▼
              ax_preflight              ax_rules / ax_skill         ax_guard
              (MCP — turn start)        (MCP — list / load)       (MCP — pre-write)
                    │
                    └──► optional: ax prompt-hook auto-inject (Claude Code)
```

**Filesystem = source of truth.** **SQLite = delivery index.** The agent consumes policy from MCP responses, not from Read on `.ax/policy/`.

![Settings > Policy sharing](/screenshots/ax-admin-page-system-settings-section-policy-sharing.png)

---

![A question about rules](/screenshots/ax-admin-detail-ask-ax-rules.png)

## Single turn — step by step

```text
 1. User sends prompt
         │
         ▼
 2. Agent calls ax_preflight({ prompt, files })
         │
         ▼
  3. ax matches rules (alwaysApply, globs, triggers) and skills (alwaysApply, triggers, description)
         │
         ▼
 4. MCP returns:
      • rules[]   — id, level, score, full body
      • skills[]  — name, description, full body (all alwaysApply skills, then up to 2 trigger-matched)
      • inject    — ready-to-apply <ax_policy> markdown block
         │
         ▼
 5. Agent applies CRITICAL rules before editing
         │
         ▼
 6. For code structure: ax_explore or ax_context  (NOT policy)
         │
         ▼
 7. Before Write/Delete: ax_guard({ path }) when CRITICAL rules exist
         │
         ▼
 8. Agent responds to user
```

## Relevance gate and bodies once per context

A preflight sends what concerns the prompt and the open files, and little else. Each block (rule body, skill, memory, project note, earlier turn, audit, spec, budget notice, nudge) is scored against the prompt and files: words of its name, tags, triggers and title count most, a shared topic (UI, policy, release, docs, Rust, history, testing, git) next, words in its text least. A block below the threshold is not sent; the reply names it in one line with how to fetch it:

![Try a prompt: a test prompt with what ax sends for it](/screenshots/ax-admin-detail-preflight-probe.png)

```text
<ax_left_out>Left out as unrelated to this prompt: rule nextjs-app-router (ax_rules name=nextjs-app-router); open audits of domain, startup (ax skill brief <name>).</ax_left_out>
```

- **Rules and skills.** A rule or skill the prompt is about is sent with its body even when no trigger matched (at most 8 are added). At most 12 CRITICAL and 4 other rule bodies go out, the closest first. A CRITICAL or always-apply rule the prompt is not about still applies but is sent as one line in `<ax_policy_refs>` (`- id (CRITICAL): title`; body with `ax_rules name=<id>`, CLI `ax rules show <id>`).
- **Earlier on this topic.** `<ax_earlier>` lists the approved specs (`docs/specs/<id>/SPEC.md`) this work touches: the ones a sent rule names, and the closest by title, scenarios and goal. Each line has the approval date, its Vault decision, a short summary and the path; that decision is then not listed again under the memories. See [Approved specs are decisions](#approved-specs-are-decisions).
- **Audits** only for the skills and rules matched for this prompt, once per session (later a one-line note), never in a `--model-job` follow-up. Example paths in a skill (`acme`, `example`, `path/to`, `…:line`) are not reported as missing files.
- **Spec section** only when the session is bound to the spec or the prompt is about it. **Budget notice** at most once per session, in one compact line, unless the prompt is about cost.
- **Noise.** The reply carries `noise` (`ratio`, `noiseChars`, `totalChars`, `leftOut`, `overheadChars`, `overheadBlocks`): the share of the reply that had no relation to the prompt. The `<ax_policy_refs>` pointers go with every reply whatever the prompt; they are policy overhead (`overheadChars`), not noise, so a prompt that matches nothing no longer shows a high noise figure. The call log shows it per preflight.
- **Feedback.** Pass `used` (CLI `--used rule:wcag-contrast,skill:startup`, or `ax turn finish --used …` at the end of a turn) with the blocks of the last preflight you used. ax keeps per project, in `.ax/preflight-feedback.json`, how often a block was shown and used, halving every two weeks, and moves a block's score by up to ±30 %. Without a `used` report nothing is recorded.
- **Turned off** per project with `"preflight": { "relevanceGate": false }` in `ax.json`, or `AX_PREFLIGHT_GATE=0`. An agent run (`ax_run`) and an empty prompt are never gated.

### Bodies once per context window

A rule or skill body is sent once per agent context window, then as a one-line reference. Every preflight ends with a marker:

![Preflight quality per agent](/screenshots/ax-admin-hooks-preflight-quality.png)

```text
<ax_ctx id="c_c9e1c43c728c" held="38">Pass ctx="c_c9e1c43c728c" (CLI --ctx c_c9e1c43c728c) on your next preflight in this context window …</ax_ctx>
```

Only a caller that passes that id back as `ctx` (CLI `--ctx`) gets references for bodies it already holds. No marker, or one ax does not know, means full bodies. So a subagent, a second client in the same session, and an agent after a compaction get the bodies again. The Claude Code hooks `PreCompact` and `SessionStart` (source `compact`, `clear`, `resume`) run `ax context-hook`, which marks every context of the project as reset in `.ax/ctx-resets.json`; the next preflight with an old marker gets full bodies. Earlier, bodies were withheld per session: a subagent that joined its parent's session got only "Unchanged since earlier in this session" and never saw the rules.

![The ax_inbox block of a preflight for claude](/screenshots/cli-bridge-preflight.png)

**How a CLI preflight picks its chat.** In order: `--session`, `AX_SESSION`, the hook turn in `.ax/turns/current.json` (written by the prompt hook of the IDE chat in that folder; a marker not written for 24 hours is ignored), then `.ax/cli-session.json` when used in the last 240 minutes, else a new chat. A subagent's `ax preflight` therefore used to join the parent's chat through the hook turn. Now, when the prompt does not match the hook turn's prompt and no `--session` was given, the CLI starts its own chat (registered with the parent as `parent_session_id`, origin `subagent`). Pass `--session` to join a chat on purpose.

![ax preflight](/screenshots/cli-run-preflight.png)

### Approved specs are decisions

An approved spec is also a Vault memory of kind `decision` (source `spec:<id>`): approval date, approver and their words from the spec's status line, the goal, the files it names, and triggers from its title. `ax_recall`, `ax_history` and preflight find it by topic. `ax_specs action=approve` writes it; a changed spec updates the same memory. For existing specs:

![ax spec --help: specs and plans from a terminal](/screenshots/cli-help-spec.png)

```bash
ax tool ax_specs --args '{"action":"decisions"}'               # dry run: what would be created or updated
ax tool ax_specs --args '{"action":"decisions","apply":true}'  # write
```

The seeded `startup` and `subagents` skills tell agents to ask ax for the past on a topic (`ax_specs`, `ax_recall`, `ax_history`) before feature or UI work, to follow approved specs and decisions, and to ask the user when something is unclear. A rule that names the topic is the safety net.

![The Agents page with an agent open](/screenshots/ax-admin-page-shared-agents.png)

### Before and after (call #47440)

Prompt: `admin polish: budgets page and all AX Admin pages professional layout`, on a copy of this repository's index.

![Policy](/screenshots/ax-admin-page-system-settings-section-policy.png)

| | Before | After |
|---|---|---|
| Subagent in the parent's session | names only: "Unchanged since earlier in this session (bodies not resent): slim-ax-only, … wcag-contrast, outline-badges …" (4.8k chars) | its own chat and full bodies |
| Rule bodies | 18 CRITICAL bodies, most unrelated (UTF-8, Dutch PR comments, MCP call shape, …) | 11 CRITICAL + 4 related bodies: wcag-contrast, outline-badges, modal-forms, admin-focus-lap, ax-admin-infinite-scroll, first-row-open, english-only, …; 10 unrelated as one-line refs |
| Audits | domain, java-review, startup on every call | none (not related); java-review's `acme` example no longer flagged |
| Approved spec | none | `<ax_earlier>`: admin-focus-lap, approved 2026-11-27, with its Vault decision |
| Size | 40.7k chars | 30.4k chars, noise 5 % |

Ten turns in one context window (UI, Rust, docs prompts), characters of preflight text:

![The trend with a dashed bridge, calls per day and the note](/screenshots/ax-admin-detail-preflight-trend.png)

| Scheme | Chars | ≈ tokens |
|---|---|---|
| Full bodies every turn (old, fresh session per call) | 397,523 | 99k |
| Old per-session dedupe (wrong for subagents) | 99,208 | 25k |
| Relevance gate, no `ctx` (every call full bodies) | 281,070 | 70k |
| Relevance gate + `ctx` | 101,751 | 25k |

### Regression set

`crates/ax-mcp/tests/fixtures/preflight-eval.json` holds real prompts (calls #47434, #47440, #47444, a Rust MCP change, a docs change, a Dutch history question, a release) with the blocks each must and must not get (`rule:<id>`, `skill:<name>`, `spec:<id>`, `decision:<id>`, `audit:<name>`, `budget`, `*` wildcards) and a noise ceiling. The test runs it against the repository's own rules, skills and specs; run it against any project with:

![The New skill modal](/screenshots/ax-admin-page-shared-skills-new.png)

```bash
ax preflight --eval crates/ax-mcp/tests/fixtures/preflight-eval.json
```

---

![Rules in one list, each row with its source](/screenshots/ax-admin-shared-routes-rules.png)

## Delivery by agent type

| Channel | Cursor | Claude Code | CLI-only |
|---|---|---|---|
| MCP — agent calls `ax_preflight` | Required | Supported | — |
| Prompt-hook — auto `<ax_policy>` inject | No | Yes | — |
| `ax_skill(name)` on demand | Yes | Yes | `ax policy skill <name>` |
| `ax_guard(path)` before writes | Yes | Yes | `ax policy guard <path>` |
| Turn / preflight without MCP | — | — | `ax preflight` / `ax turn begin` |

In **Cursor**, policy is **pull-only**: the agent must call `ax_preflight` at turn start. MCP server instructions include this when `.ax/policy/` is indexed. On **CLI-only** projects (`ax install --mode cli-only`), agents use the CLI equivalents — see [CLI-only mode](/guides/cli-only/).

![ax install --help](/screenshots/cli-help-install.png)

Set `AX_NO_POLICY=1` to skip prompt-hook injection. Set `AX_POLICY_MAX_CHARS` to cap **contextual** inject size (default `16000`). Always-apply rules are never hard-truncated: if they exceed the cap, the inject grows so `ax_preflight` still delivers a complete `Rules (always apply)` block. Oversized skills are omitted with an `ax_skill` hint instead of cutting always-apply rules mid-body.

![Rules with their detail pane](/screenshots/ax-admin-shared-policy-rules.png)

---

![IDE connection status](/screenshots/cc-settings-agents-dark.png)

## Policy tools vs code tools

| Tool | Layer | Use for |
|---|---|---|
| `ax_preflight` | Policy | Turn-start rules + skills + `inject` |
| `ax_rules` | Policy | List or match rules |
| `ax_skill` | Policy | Load one skill by name |
| `ax_guard` | Policy | UTF-8 BOM, secrets paths, other CRITICAL checks |
| `ax_explore` | Code graph | How does X work, call paths, blast radius |
| `ax_context` | Code graph | Task-oriented markdown from the graph |

**`ax_context` is not policy.** Do not read `.ax/policy/` skill files when MCP policy tools work.

![Ax Command Center policy review interface](/screenshots/cc-policy-review-dark.png)

### Enforcing graph-first reads

The `explore-before-grep` rule asks agents to use the graph. The `ax read-guard` hook enforces it in every IDE with a blocking tool hook: Cursor, Claude Code, VS Code Copilot, Codex, Gemini CLI, and Windsurf. `ax install` adds it. The first whole-file read of an indexed source file, or the first search for a symbol the graph knows, is denied with the matching `ax_node` / `ax_callers` calls. Repeating the same call is allowed, so an agent is never blocked from the raw file. Turn it off with `AX_READ_GUARD=off`. See [`ax read-guard`](/reference/cli/#ax-read-guard).

![ax agent list and ax schedule list](/screenshots/cli-agents.png)

---

![A preflight call open](/screenshots/ax-admin-detail-preflight-quality-blade.png)

## Authoring rules

Rules live in `.agents/rules/<id>.mdc` — YAML frontmatter plus a markdown body:

![Compact Rules rows on a wide screen](/screenshots/cc-policy-rules-dark.png)

```yaml
---
id: mobile-first
level: CRITICAL
scope: project
alwaysApply: false
globs: ["**/*.css", "**/*.tsx"]
triggers: ["mobile", "responsive"]
priority: 100
enabled: true
status: approved
tags: ["ui"]
group: design
---
# Rule body (markdown)
```

| Field | Purpose |
|---|---|
| `id` | Stable identifier (filename without `.mdc`) |
| `level` | `CRITICAL`, `WARNING`, or `INFO` |
| `scope` | `company`, `workspace`, `project`, `private_user`, or `private_project` (default `project`) |
| `alwaysApply` | Inject on every turn when `true` |
| `globs` | Match when listed files are in scope |
| `triggers` | Match when user intent contains these phrases |
| `notWhen` | Phrases that keep the rule out: when the prompt contains one (whole word or phrase, any case), the rule is not matched by its triggers, globs or relevance. `alwaysApply` still applies |
| `priority` | Higher wins when multiple rules match |
| `enabled` | When `false`, matcher/preflight skip the rule (default `true`) |
| `status` | `approved` (active, the default), `pending` (review queue), or `rejected`. Any other value, and any unknown `scope`, fails validation, so the file is skipped on index and any row it produced before is removed, instead of being treated as approved |
| `tags` | Free-form labels; give every rule at least one. `ax policy pack export --tag <tag>` selects by tag. Use `local` or `noshare` to opt out of pack export |
| `group` | Optional catalog folder id that groups rules (same catalog as skills). Matching ignores this field |
| `share` | Optional alias — normalized to tag `shared` on parse (legacy; default export no longer requires it) |

Any other frontmatter key is kept as an extra property (`files`, `kind`, `aliases`, a checkbox, a list). ax stores it, writes it back, and includes it in `ax_preflight`, `ax_rules`, and `ax_skill` under a `Properties:` block when the rule matches. The same applies to skills. Empty values are dropped. Known fields above stay schema fields and are not repeated as properties.

![ax skills list](/screenshots/cli-run-skills-list.png)

To add a property, write the key in the frontmatter of the rule file and run `ax policy index`. The value can be text, a list, a number, or a checkbox (`true` / `false`). A key with the name of a built-in field (for example `tags`) is that field, not an extra property.

![ax policy guard](/screenshots/cli-run-policy-guard.png)

Disable without deleting:

![ax skills disable --help](/screenshots/cli-help-skills-disable.png)

```bash
ax policy disable mobile-first
ax policy enable mobile-first
```

The same fields are stored in `ax.db` (`policy_rules.enabled`, `policy_rules.status`). `enabled` is separate from `alwaysApply` (matching): give a rule `alwaysApply`, globs, or triggers, otherwise matching never fires.

![ax policy rules --help](/screenshots/cli-help-policy-rules.png)

---

![Current and incoming policy content](/screenshots/cc-policy-review-detail.png)

## Authoring skills

Skills live in `.agents/skills/<name>/SKILL.md`:

![A skill offered as a command](/screenshots/ax-admin-detail-skill-command.png)

```yaml
---
name: deploy
description: Use when the user says deploy or push to production.
scope: project
alwaysApply: false
triggers: ["deploy", "production"]
enabled: true
status: approved
tags: ["ops"]
group: deploy-ops
---
# Workflow steps (markdown)
```

The `name` is also the folder name, so it must be kebab-case (lowercase letters, digits and `-`), like a rule `id`. A `SKILL.md` with another name is skipped on index, a save with one is refused, and `ax policy export` never writes a skill or rule whose name is not a plain folder or file name.

![ax policy export --help](/screenshots/cli-help-policy-export.png)

When `alwaysApply` is `true`, `ax_preflight` injects the skill body on **every** turn (including empty prompts) under **Skills (always apply)** — the same contract as always-apply rules. Otherwise the skill matches on triggers/description and appears under **Suggested skills**. A trigger matches only as a whole word or phrase, the same as a rule trigger: `pr` matches "open a pr" but not "improve". At most two suggested skills are sent per turn: the ones that match the prompt best (each trigger hit counts more than description words), with `priority` and then the name breaking a tie. Load a specific workflow anytime with `ax_skill({ name: "deploy" })`.

![A spec open with its revisions](/screenshots/ax-admin-detail-spec.png)

A negative trigger keeps a skill out of a prompt it would otherwise match. `notWhen:` (also `not_when:`) takes the same phrases as `triggers`; when the prompt contains one, the skill is not suggested, also not by its description:

![ax policy match](/screenshots/cli-run-policy-match.png)

```yaml
---
name: deploy
description: Use when the user says deploy or push to production.
triggers: ["deploy", "production"]
notWhen: ["deploy preview", "dry run"]
---
```

Give every skill at least one `tags` value (same as rules).

![ax rules list](/screenshots/cli-run-rules-list.png)

Extra frontmatter keys on a skill work the same way as on a rule. A skill can carry `globs`, `files`, `kind`, or any other key the rule schema does not use. When the skill is injected, those properties are sent with the body. `ax_skill` returns them on the skill row as `properties`. Add them in the frontmatter of `SKILL.md`.

![ax skill add --help](/screenshots/cli-help-skill-add.png)

## Authoring agents

An agent definition is the third kind of policy. Agents live in `.agents/agents/<name>.md`, in the format Claude Code uses for a subagent, plus the fields every policy item has:

![ax policy agents --help](/screenshots/cli-help-policy-agents.png)

```yaml
---
name: spec-validator
description: Validates implementation against specifications.
tools: Read, Grep, Glob
model: sonnet
maxTurns: 30
enabled: true
status: approved
scope: project
---
You are ... (the agent's instructions, markdown)
```

The `name` is 1 to 64 characters of `a-z`, `0-9` and `-`, and is also the file name. `description` is required. `tools` is one text or a list of names; `model` and `maxTurns` are optional. Any other frontmatter key is kept as it is. Agents are project scope only. The same file is the agent that [agent orchestration](/guides/agent-orchestration/) runs: keys such as `vendor`, `parent`, `permissions` and `budget` are read there, and a save through either interface is refused when it widens a restriction the agent inherits. Each changed save raises the agent's version, and agent history is not capped. A rule, a skill and an agent may share a name; each is read, saved, disabled and deleted on its own.

![ax skill list --help](/screenshots/cli-help-skill-list.png)

An agent is not matched to a prompt, and `ax_preflight` does not inject it. It reaches the IDE as a file: when an agent is saved or enabled, Ax writes `.claude/agents/<name>.md` (without the three policy fields and without the orchestration keys), and removes it when the agent is disabled or deleted. Ax touches that file only when it is absent or still exactly what Ax last wrote there. Any other file with that name is a conflict: it is reported and left alone, and the save in `.agents/agents/` still succeeds. A project without a `.claude` folder gets no file and no folder. Install, init, upgrade and `ax policy sync --fix` never write an agent file.

![ax policy sync --help](/screenshots/cli-help-policy-sync.png)

A file that is already in `.claude/agents/` and has no agent of that name in policy is shown as not managed. Importing it (`ax_policy_manage` with `action: "import"`, or **Import** in ax-admin) copies it into `.agents/agents/` and makes Ax its owner. Nothing is imported without that action. Ax also finds agent files in subfolders of `.claude/agents/`, under names it has to rewrite, in `~/.claude/agents/` and in the agent folders of other clients (`.cursor/agents/`, `.github/agents/` and others); `ax_agents` lists them as `found`, and **Import agents** in ax-admin or `ax_policy_manage` with `action: "import"`, `source` and `path` brings one in. See [Import agents you already have](/guides/remote-admin/#import-agents-you-already-have).

![Import agents](/screenshots/ax-admin-agents-import.png)

### Personal agents

An agent that is yours and not the team's lives in `~/.ax/private_policy/agents/<name>.md` with scope `private_user`, next to your personal rules and skills. It is the same file format, available in every project and never part of a project or its repository. Make one with `ax_policy_capture` (`kind: "agent"`, `frontmatter.scope: "private_user"`); importing a found file from `~/.copilot/agents` or `~/.claude/agents` makes a personal agent too, so a personal agent never turns into a project agent by accident. When a project has an agent of the same name, your personal one shadows it for you: `ax_agents`, `ax policy agents` and the Agents page say so. Over remote MCP (AX Admin) a personal agent changes only with the global policy capability, as personal rules and skills do.

![ax policy history](/screenshots/cli-run-policy-history.png)

With policy storage `database`, agents are kept in `ax.db` like rules and skills, and no file is written in `.agents/agents/`. After a switch back to `files`, each agent changed in the database is written to its file, however the setting was changed.

![ax policy skills: the skills from a terminal](/screenshots/cli-policy-skills.png)

Ax treats the policy file the way it treats the IDE file: it writes, replaces or removes `.agents/agents/<name>.md` only while that file is absent or still exactly what Ax last wrote or read. A file somebody else changed (a pull, a hand edit) is read in when it is a valid agent, and its new text also reaches `.claude/agents/`. When the database and the file both changed, Ax keeps both and reports it; delete the file to keep the database text, or delete the agent to keep the file. A file that cannot be read keeps the agent as it was indexed before and is never written over. A symbolic link in `.agents/agents/` is not followed, and a folder that cannot be listed removes no agent. `ax_agents`, `ax policy agents` and the Agents page in ax-admin list every such file with the reason.

![ax policy pull --help](/screenshots/cli-help-policy-pull.png)

### Linking rules, skills and memories

A rule, skill, or memory body can link to another item Obsidian-style: `[[pre-pr-check]]`, `[[skills/pr]]`, `[[global/skills/review-loop]]`, or `[[pr|the PR skill]]`. When `ax_preflight` delivers an item, it also delivers what that item links to: one hop, at most five items per turn, and never a disabled or unapproved one. A rule delivered this way has the match reason `link:rule/<id>` (or `link:skill/…`, `link:memory/…`). Links in code blocks are ignored. Name lookup and the vault side are in the [Obsidian Vault](/guides/obsidian-vault/#links) guide.

![Who manages global policy](/screenshots/ax-admin-detail-global-policy-managers.png)

The shipped `pr` skill opens the pull request as a draft, then reviews that draft. It keeps fixing findings on the same branch until a review round has zero findings. That review follows `review-loop`. Comments are not posted for the author to approve.

![Policy review with change classification and readable content](/screenshots/cc-policy-review-desktop-chrome.png)

### Guard directives

Any **CRITICAL** rule can opt into the static `ax_guard` gate by putting one of these lines in its body (quotes required):

![ax policy guard --help](/screenshots/cli-help-policy-guard.png)

```text
guard: forbid-path: "**/*.pem"
guard: forbid-content: "eval("
guard: require-content: "requireAuth("
guard: require-skill: "old-coder"
```

| Directive | When it blocks |
|---|---|
| `forbid-path` | Path matches the glob (Write or Delete) |
| `forbid-content` | Write content contains the substring or `/regex/`. Scoped to the rule's `globs` when it declares any, project-wide when it declares none — so a rule can ban a pattern in one directory without blocking the code next door that legitimately needs it |
| `require-content` | Write to a path matching the rule's `globs` is missing the substring or `/regex/` |
| `require-skill` | Write/Delete unless that skill is indexed, enabled, approved, and `alwaysApply: true`. Exempt: `.agents/**`, `.ax/policy/**`, and `crates/ax-policy/templates/**` |

`old-coder-mandatory` ships with `require-skill: "old-coder"` so implementation writes fail closed if the skill is missing or not always-apply.

![ax skill search --help](/screenshots/cli-help-skill-search.png)

Before matching, `ax_guard` resolves the path: `.` and `..` segments and symbolic links are followed, and a relative path is taken from the project root. A path that ends up outside the project is refused (rule id `outside-project`). On macOS and Windows, glob matching ignores case, like the file system.

![A preflight call](/screenshots/ax-admin-detail-call-preflight.png)

A directive whose `/regex/` or glob does not compile, or a rule glob that does not compile on a rule with content directives, blocks every write and delete until the rule is fixed; the violation names the broken value. Writes to policy files (`.agents/**`, `.ax/policy/**`) stay allowed with a warning so the rule can be repaired. Content that is not valid UTF-8 is still checked, with invalid bytes replaced. When a write comes without content and a content directive applies, the result carries a `warnings` entry saying the content was not checked.

![The Specs & plans page](/screenshots/ax-admin-page-policy-specs.png)

Two built-in checks need no directive. A CRITICAL rule tagged `utf8` or `encoding` (or with `utf8` as a word in its id) blocks content with a UTF-8 BOM, a UTF-16 BOM, or null-padded ASCII. A CRITICAL rule tagged `secrets` (or with `secret` or `secrets` as a word in its id) blocks writing or deleting files that usually hold secrets: `.env`, `.env.*` and names ending in `.env` (such as `prod.env`), `id_rsa`, `id_dsa`, `id_ecdsa`, `id_ed25519`, files ending in `.pem`, `.key`, `.p12`, `.pfx`, `.jks` or `.keystore`, and files with `secrets` or `credentials` as a whole word in the name, split on `-`, `_` and `.` (such as `secrets.json`, `aws-credentials.json` or `.aws/credentials`), and any file inside a folder named exactly `secrets` or `credentials` (such as `config/credentials/prod.json`). Files with a source-code or documentation extension (`credentials_form.tsx`, `src/credentials/form.tsx`, `secrets-handling.md`) are not blocked by these name and folder checks, and committed templates with an `example`, `sample`, `template` or `dist` part in the name (`.env.example`, `example.env`, `credentials.example.json`) stay writable.

![ax global status](/screenshots/cli-run-global-status.png)

The full ax, which is no longer released, also has label filters, catalog groups and Auto-group for rules and skills in its Command Center; see [Command Center](/guides/command-center/).

![ax skills enable --help](/screenshots/cli-help-skills-enable.png)

---

![ax policy stack](/screenshots/cli-run-policy-stack.png)

## Per-project pack sync

Share selected rules/skills with teammates via **git** (same project repo), not through a cloud registry.

![ax policy share --help](/screenshots/cli-help-policy-share.png)

1. Export the pack → commit `.ax/policy/shared/`
2. Colleagues pull and import

Default export (`--tag shared`) includes all **project** and **workspace** rules/skills that are enabled and approved. Company and private scopes are never packed. Opt out of the team pack with tags `local` or `noshare`. A custom `--tag foo` still filters to items that carry that tag.

![ax skills list --help](/screenshots/cli-help-skills-list.png)

```bash
ax policy pack export
# commit .ax/policy/shared/
ax policy pack import
ax policy pack status
```

`ax policy pack export --out <folder>` writes the pack somewhere else. The folder must be new, empty, or an earlier pack (it holds a `manifest.json`). Export replaces only `rules/`, `skills/` and `manifest.json` there and leaves other files alone; any other non-empty folder is refused.

![ax policy pack --help](/screenshots/cli-help-policy-pack.png)

On import, each manifest entry must match the file it points to: a rule whose frontmatter `id` (or a skill whose `name`) differs from its manifest entry is skipped and listed under `invalid`, so a pack cannot overwrite a different local item under another name.

![ax policy match --help](/screenshots/cli-help-policy-match.png)

Set `"policySync": true` in project `ax.json` so git hooks run export on post-commit and import on post-merge (run `ax sync` once after enabling).

![ax policy managers](/screenshots/cli-run-policy-managers.png)

### Built-in packs

Install optional project packs shipped with ax (does not enable them in the ax product repo by default):

![ax rules enable --help](/screenshots/cli-help-rules-enable.png)

```bash
ax policy pack install --list
ax policy pack install azdo-fullstack
ax policy pack install azdo-fullstack --force
```

`azdo-fullstack` adds Azure DevOps ticket-to-release **skills** (full workflows with checklists — refinement → development → testing → PR → pipelines → release) and matching **rules**. The `azdo-code-review` skill reviews against the Story: scope creep, sibling patterns in the repo, both ends of a bound (not only the max), and a named test for each gap. It complements built-in methodology skills (`design-first`, `tdd`, `systematic-debugging`) rather than replacing them. Re-run with `--force` after upgrading ax to refresh expanded skill bodies.

![ax rules list --help](/screenshots/cli-help-rules-list.png)

### Stacks

Core policy (startup, debugging, TDD, design-first, and the preflight rules) is seeded for every project. Language, frontend, and CMS skills are **not** copied on init. The on-disk folder is `policy.agentsDir` in `ax.json` (default `.agents`); it must be a single folder name inside the project, and an unsafe value (a path, `..`, `.ax`, `.git`) is ignored in favor of `.agents`. `ax init` asks for that name when it is not set yet. Change it later with `ax policy agents-dir <name>`.

![ax policy stack --help](/screenshots/cli-help-policy-stack.png)

```bash
ax policy stack detect
ax policy stack apply dotnet nextjs
```

Save the choice in project `ax.json`:

![ax policy disable --help](/screenshots/cli-help-policy-disable.png)

```json
{
  "policy": {
    "stacks": ["dotnet", "react"],
    "stackDetect": "off"
  }
}
```

`ax init` asks which stacks to install on every run when stdin is a terminal, including a second init. The list is a colored checkbox menu, grouped into Platforms, Web, PHP, CMS, Systems, and Languages. Up and down arrows (or j and k) move through the stacks, Space toggles one, and Enter confirms. Installed stacks and newly detected stacks start checked. Clear every box for core policy only. If the menu cannot open, type ids separated by spaces, or `none`. A non-interactive run keeps the saved `policy.stacks` and does not block.

![ax policy quality](/screenshots/cli-run-policy-quality.png)

`ax policy stack apply` writes `.ax/stacks.lock.json` (template version and content hash per file). Re-apply skips a file you edited unless you pass `--force`. A file that was already in the folder before the first apply, with other content, stays yours: apply, upgrade and `remove` leave it alone, and only `--force` replaces it with the stack's copy. Applying more stacks adds them: `policy.stacks` in `ax.json` always lists every installed stack, the same set as the lock. `ax policy stack status` reports a file as drifted only when it is neither what ax wrote nor the current template; an unedited file from an older template shows as an available upgrade. `ax policy stack upgrade` refreshes files that still match the lock. Stack detection skips folders such as `node_modules`, `vendor` or `target` below the project, never the project folder itself.

![ax policy review --help](/screenshots/cli-help-policy-review.png)

Language stacks follow the languages ax indexes: `rust`, `python`, `go`, `typescript`, `javascript`, `c`, `cpp`, `ruby`, `swift`, `kotlin`, `dart`, `svelte`, `astro`, `scala`, `lua`, `luau`, `objc`, `r`, and `pascal`, in addition to `dotnet` (C#), `java`, and `php`. C# stays on the `dotnet` stack. Config formats ax also parses (YAML, XML, properties) are not stacks.

![ax capture-git --help](/screenshots/cli-help-capture-git.png)

The `dotnet` stack ships the `dotnet-code-review` skill. It has twelve sections, and each rule appears once:

![ax skill remove --help](/screenshots/cli-help-skill-remove.png)

1. naming and casing (Framework Design Guidelines)
2. layout and syntax
3. design (SOLID, DDD, CQRS)
4. dependency injection lifetimes
5. CLR and memory
6. async and concurrency
7. EF Core
8. ASP.NET Core
9. security
10. observability and errors
11. resilience and testability
12. a fixed output format with a verdict, a score, and a severity per finding

The `nextjs` stack (which pulls in `react`) ships the `nextjs-review` skill. It also has twelve sections:

![ax skill audit --help](/screenshots/cli-help-skill-audit.png)

1. structure and naming
2. TypeScript
3. server and client components
4. Server Actions
5. data fetching and caching
6. client state and React 19
7. performance and assets
8. styling and UI (only when the repo already uses Tailwind or a headless UI library)
9. security
10. errors and observability
11. testing
12. the same output format

It does not repeat rules that are already in `react-review`.

![ax rules disable --help](/screenshots/cli-help-rules-disable.png)

Every other stack ships a review skill of the same depth: 10 to 12 stack-specific review sections with 73 to 103 concrete rules, and the same output format. Each rule appears once. Some skills build on another skill: `laravel` and `drupal` build on `php-review`, `sitecore` and `optimizely` on `dotnet-code-review`, `typescript` on `javascript-review`, `luau` on `lua-review`, and `cpp` and `objc` on `c-review`. Such a skill names its base, tells the agent to load it too, and repeats none of its rules. Where the two conflict, the building skill's rule wins.

![ax skill --help](/screenshots/cli-help-skill.png)

`ax policy stack upgrade` (or the next `ax init`) replaces an older copy you have not edited.

![ax policy history --help](/screenshots/cli-help-policy-history.png)

Install writes project files under `.ax/policy/`, then **imports into `ax.db`** when `policy.storage` is `database` (so MCP/`ax policy skill` show the new bodies without a separate `ax policy index --force`).

![ax policy test --help](/screenshots/cli-help-policy-test.png)

### Portable zip packages

Sitecore-style **item pick → zip → restore with conflict preview**. This is not git pack sync and not OneDrive.

![ax model preflight --help](/screenshots/cli-help-model-preflight.png)

A package is refused when the zip is larger than 8 MiB, when one file in it unpacks to more than 8 MiB, when all files together unpack to more than 32 MiB, or when it holds more than 4096 files. Very large files still get a compare view, but past about four million line pairs it shows the differing middle part as removed and added instead of a line-by-line match.

![ax notes preflight --help](/screenshots/cli-help-notes-preflight.png)

```bash
ax policy pack zip --out team.ax-policy.zip --name "Team pack" --rules utf8-no-bom --skills startup
ax policy restore --preview team.ax-policy.zip
ax policy restore team.ax-policy.zip --decisions decisions.json
```

1. **Package.** `ax policy pack zip` builds a `*.ax-policy.zip` of the rules and skills you name. Only shareable items go in: project and workspace scope, enabled. Private and disabled items are never packed.
2. **Preview.** On the other machine, `ax policy restore --preview <zip>` compares every item in the package with the local file. Each item is new, identical or a conflict, and the preview JSON says which side is newer (`newer`). Packs include a blake3 `contentHash` per file so “changed” does not depend on zip timestamps; a mismatched hash is invalid.
3. **Restore.** `ax policy restore <zip>` installs the package. **New** items are installed. Conflicts are skipped (including local-newer files), so an older package does not replace a newer local file unless you say so. Pass `--decisions decisions.json` to choose per item.

`decisions.json` maps `"rule:<id>"` / `"skill:<name>"` to `overwrite`, `skip`, `{ "action": "merge", "acceptHunks": [0, 2] }`, or `{ "action": "merge", "hunks": [{ "index": 0, "take": "both" }] }`. Missing keys: **new** → install, **conflict** → skip (never overwrite a newer local file unless listed as overwrite).

![ax skill update --help](/screenshots/cli-help-skill-update.png)

A restore writes into `.agents/`, then re-indexes policy. Files that are not ax schema (typical Cursor `.mdc` / `SKILL.md` without ax `id`/`level` or skill `description`) stay on disk and are **skipped** during index and during MCP session policy refresh (`ensure_policy_ready`); they do not abort restore or `ax_preflight` as `validation_failed`. Parsed disabled or private-scope files under `.agents/` still fail the leak gate.

![The preflight quality tile](/screenshots/ax-admin-detail-preflight-quality-tile.png)

Team-wide moderation stays on git: merge a PR, then pack a zip (or attach the zip as a CI artifact). A restore is a local accept or skip per item, not a substitute for pull-request review.

![ax specs](/screenshots/cli-run-specs.png)

### Local revision history

ax keeps a **local revision log** of up to 20 snapshots per rule or skill (blake3 hash-on-change). A snapshot is stored only when the serialized file hash changes, for example when `ax policy restore` writes an accepted item. Edits you make directly in the files are not recorded; use git for those. This is not git history.

![ax policy enable --help](/screenshots/cli-help-policy-enable.png)

The headless CLI has no command that lists these snapshots. The full ax, which is no longer released, shows them under **History** in its Command Center; see [Command Center](/guides/command-center/). For a rule or skill that was removed, use `ax policy history` and `ax policy restore-item <id>` (see [Preserve customized rules and skills](#preserve-customized-rules-and-skills)).

![ax policy shared --help](/screenshots/cli-help-policy-shared.png)

### IDE-agnostic delivery (Cursor ↔ Continue ↔ …)

Team rules live in `.ax/policy/` + `ax.db` and are delivered by MCP `ax_preflight` — not by copying rule bodies into each IDE. Pack sync is therefore agent-independent:

![ax policy stats](/screenshots/cli-run-policy-stats.png)

```text
You (Cursor)  →  pack export  →  git  →  pack import  →  colleague (Continue)
colleague     →  pack export  →  git  →  pack import  →  you (Cursor)
```

On every `ax policy pack import` (including the post-merge hook), ax:

![ax policy stats --help](/screenshots/cli-help-policy-stats.png)

1. Indexes shared rules/skills into the local policy store
2. Re-seeds the IDE bootstrap files (`.cursor/rules/ax.mdc`, `.continue/rules/ax.md`, Claude, AGENTS.md, …) of the IDEs `ax init` connected (`agents.connected` in `ax.json`; every IDE for a project from before that key). In CLI mode the MCP-only files (`.cursor/rules/mcp-callmcp-shape.mdc`, `.continue/mcpServers/ax.json`) are left out
3. Writes Continue MCP at `.continue/mcpServers/ax.json` (project-scoped, commit-friendly) and refreshes MCP for any other detected agents. An edited `.continue/mcpServers/ax.json` (for example another `command` path) is kept; `ax policy sync --fix --force` replaces it with the template. Files ax owns as a whole, such as `.cursor/rules/ax.mdc`, are refreshed when they drift.

Colleagues only need `ax` on PATH and their IDE open on the project. Continue is included in init seeding (`ax init` / `ax policy sync --fix`).

![ax policy quality --help](/screenshots/cli-help-policy-quality.png)

**Context for teammates** stays on the existing memory path: tag memories `shared`, use `ax memory export` / `import` and optional `"memorySync": true`.

![ax memory export --help](/screenshots/cli-help-memory-export.png)

### Optional review gate

```json
{
  "policySync": true,
  "policy": {
    "requireReview": true
  }
}
```

When `requireReview` is true, pack imports land under `.ax/policy/pending/` and are not matched until approved. A rule or skill stored elsewhere with `status: pending` in its frontmatter waits too; the review commands list it next to the queue (`pending in place: <path>`) and approve or reject it where it is stored:

![ax global status --help](/screenshots/cli-help-global-status.png)

```bash
ax policy review list
ax policy review show <id>
ax policy review approve <id>
ax policy review reject <id>
```

A pending file with broken frontmatter does not block the queue: `review list` still lists the other items and names the bad file with its failing fields (for example `level: required`). `review show`, `approve` and pack import report the same detail. Fix the file or reject it.

![The Preflight quality page](/screenshots/ax-admin-page-activity-preflight.png)

Pack sync, the review queue, remote share and enabling all go through the CLI: `ax policy pack …`, `ax policy review …`, `ax policy share …`, `ax policy enable|disable`. `ax_policy_manage` lists and decides them too (`action: "pending"`, `"approve"`, `"reject"`). In ax-admin the Rules and Skills pages mark an item that waits with a **pending** badge, filter on it with **Review: Pending**, and show **Approve** and **Reject** in its details. ax-admin has no policy sync page. Every rule and skill should carry at least one `tags` value so you can filter (e.g. `azdo`, `cicd`, `workflow`).

![ax rules --help](/screenshots/cli-help-rules.png)

For org-wide sync outside the project repo, see [Remote Policy Share](/guides/policy-sharing/).

![ax policy managers --help](/screenshots/cli-help-policy-managers.png)

---

![ax preflight --help](/screenshots/cli-help-preflight.png)

## MCP tools (policy)

When `.ax/policy/` is indexed, the MCP server also lists:

![ax global --help](/screenshots/cli-help-global.png)

| Tool | Purpose |
|---|---|
| `ax_preflight` | Turn-start: matched rules + skills + full `inject` text |
| `ax_rules` | List or match rules |
| `ax_skill` | Load a skill by name |
| `ax_agents` | List agent definitions, or load one by name |
| `ax_guard` | Pre-write checks for CRITICAL rules (UTF-8, secrets paths) |
| `ax_policy_capture` | Propose or save a rule from directive language in a prompt |

Code-structure tools (`ax_explore`, etc.) are unchanged. See [MCP Server](/reference/mcp-server/).

![ax specs --help](/screenshots/cli-help-specs.png)

Call `ax_preflight` at the start of each agent turn when policy is enabled. Call `ax_guard` with the target file path before editing project files.

![ax skills --help](/screenshots/cli-help-skills.png)

---

![ax skill publish --help](/screenshots/cli-help-skill-publish.png)

## CLI

```bash
ax policy index [--force]
ax policy sync [--fix]     # verify/restore managed preflight instruction files
ax policy match "prompt text" [--file path] [--json]
ax policy rules [--json]
ax policy skills [--json]
ax policy skill <name>
ax policy agents [--json]
ax policy enable <id-or-name>
ax policy disable <id-or-name>
ax policy pack export|import|status|install|zip
ax policy restore [--preview] <zip> [--decisions decisions.json]
ax policy review list|show|approve|reject
ax policy share config|sync
ax policy guard path               # test CRITICAL guard on a path
ax policy capture <prompt> [--yes] [--json] [--file path]
ax policy storage status [--json]
ax policy storage database [--yes] [--keep-files] [--global] [--json]
ax policy storage files [--yes] [--global] [--json]
```

---

![ax offline inspect --help](/screenshots/cli-help-offline-inspect.png)

## Editing and browsing

![ax policy rules in a terminal](/screenshots/cli-policy-rules.png)

![ax-admin: the Rules page with a rule open](/screenshots/ax-admin-page-shared-rules.png)

![ax-admin: the Skills page with a skill open](/screenshots/ax-admin-page-shared-skills.png)

Rules and skills are files. Edit them where they live, or in ax-admin (below):

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

1. Open `.agents/rules/<id>.mdc` or `.agents/skills/<name>/SKILL.md` in any editor and change the frontmatter or the markdown body.
2. Run `ax policy index` to bring the change into `ax.db`. An agent can call `ax_policy_index` instead, and in [ax-admin](/guides/remote-admin/) **Operations → Reload policy** does the same for the connected project (admin grant needed).
3. Check the result with `ax policy match "<prompt>"`.

To browse what is indexed:

![Project browser — browse your disk for indexed ax projects, filter, initialize, and switch workspace](/screenshots/cc-project-browser-dark.png)

```bash
ax policy rules [--json]
ax policy skills [--json]
ax policy skill <name>
```

In ax-admin, the **Rules** page lists the policy rules and shows which rules match a prompt, and the **Skills** page lists the skills with their text. With the admin grant (`ax_policy_manage`) both pages have an on/off switch per item and **New**, **Edit** and **Delete** for the project's own rules and skills; agents get the change on their next turn. Company and private policy can be changed there too by a connection that may change global policy; both pages have a right-click menu per row. See [Rules and skills in ax-admin](/guides/remote-admin/#rules-and-skills).

![ax sessions get with a page of three turns and the line that names the next page](/screenshots/cli-sessions-get-pages.png)

**Project vs global database:** `ax global sync` copies each project’s `policy_rules` / `policy_skills` into `~/.ax/global.db`. Those copies are storage, not agent-wide matching: agents still match only the current project database.

![Extras ticked: rules and skills open their profiles](/screenshots/ax-admin-init-extras.png)

The full ax, which is no longer released, also has rule and skill editors in its Command Center; see [Command Center](/guides/command-center/).

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

## Policy search

![ax-admin: Capture turns a sentence into a rule](/screenshots/ax-admin-page-shared-capture.png)

Policy search looks through rules and skills that are already indexed. It is separate from skill search ([`ax skill search`](/reference/cli/#ax-skill)), which queries the public catalog.

![An approval sent through the CLI is refused](/screenshots/cli-bridge-refused.png)

`ax policy match` previews which rules and skills would inject for a given prompt — the same matcher that runs during `ax_preflight`:

![ax notes lists the project memory notes and previews the preflight block for a prompt](/screenshots/cli-notes.png)

```bash
ax policy match "deploy to production" --file src/ship.rs
ax policy match "utf8 bom" --json
ax policy rules
ax policy skills
```

Agents match rules with `ax_rules`. In ax-admin, the **Rules** page shows which rules match a prompt.

![ax history today --limit 1 shows one request and the line with the cursor of the earlier page](/screenshots/cli-history-pages.png)

---

![ax recall finds nothing for a Dutch question until the model is on; then it finds the English memory about the SQLite lock](/screenshots/cli-semantic-recall.png)

## Parallel instruction sources

ax policy does not replace other systems:

![Results from another period](/screenshots/ax-admin-detail-history-chat-other-period.png)

| Source | Loaded by |
|---|---|
| `.agents/` | ax MCP + prompt-hook |
| `.cursor/rules`, `.cursor/skills` | Cursor (separate) |
| Recall MCP | Recall OS projects (separate) |

**Do not duplicate ax team policy in `.cursor/rules/`.** Rules and skills under `.agents/` are indexed into `ax.db` and delivered via `ax_preflight` MCP inject. Cursor skill folders may symlink to `.agents/skills/`.

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

**Exception — IDE bootstrap:** `ax init` seeds each agent's native instructions surface (create or repair). These files only tell the agent to call `ax_preflight`; they are not team policy.

![The call log with the calls the agent hooks recorded](/screenshots/ax-admin-hooks-call-log.png)

| IDE | Dedicated file | Default instructions link |
|-----|------------------|---------------------------|
| Cursor | `.cursor/rules/ax.mdc` | — (`alwaysApply` rule) |
| Claude Code | `.claude/rules/ax.md` | marker block in `.claude/CLAUDE.md` |
| Codex / opencode | — | marker block in `AGENTS.md` |
| Gemini CLI | — | marker block in `GEMINI.md` |
| Cline | — | marker block in `.clinerules` |

In a shared instruction file (`CLAUDE.md`, `AGENTS.md`, `GEMINI.md`, `.clinerules`, …) `ax init` only replaces or appends the block between `<!-- AX_START -->` and `<!-- AX_END -->`. Text before and after that block is kept. A `.clinerules/` folder is left alone.

![A folder that was never initialized: Not initialized, with Initialize instead of Start](/screenshots/ax-admin-init-not-initialized.png)

Legacy `.cursor/rules/ax-agent-workflow.mdc` is migrated to `ax.mdc` on init.

![ax mcp remote serve in a folder without a configuration names the places it looked and suggests ax mcp remote init](/screenshots/cli-remote-serve-no-config.png)

Cursor-only conveniences (e.g. a local dev reinstall skill) may stay in `.cursor/skills/`.

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

Run `ax policy sync` to verify managed policy files and warn about duplicate `.cursor/rules/` entries.

![Sync asks first](/screenshots/ax-admin-page-system-operations-confirm.png)

---

![A search result opened as a symbol](/screenshots/ax-admin-page-code-search-open.png)

## Environment

| Variable | Effect |
|---|---|
| `AX_NO_POLICY=1` | Skip policy injection in prompt-hook |
| `AX_NO_POLICY_CAPTURE=1` | Skip directive capture hints in prompt-hook |
| `AX_POLICY_MAX_CHARS` | Cap **contextual** policy inject (default 16000). Always-apply rules **and** always-apply skills are never hard-truncated. |
| `AX_READ_GUARD=off` | Disable the read-guard hook |

---

![Tokens over time, saved tokens split by tool](/screenshots/ax-admin-detail-usage-chart-split.png)

## Troubleshooting

### MCP `ax_rules` returns empty or preflight only shows IDE bootstrap

1. Reload ax MCP in Cursor (Settings → MCP) after `ax` upgrade or reinstall.
2. Check DB: `ax policy rules` — should list indexed rules.
3. If DB is empty but `.ax/policy/` exists: `ax policy import` or `ax policy index --force`.
4. Restart daemon: `ax daemon stop`, then reload MCP.

### A rule or skill file has a typo

When a policy file exists but cannot be read or its frontmatter is not valid YAML (a typo mid-edit, for example), the index skips it and keeps the version it indexed before, so a broken edit never removes a CRITICAL rule. A file whose YAML parses but fails validation (an unknown `status` or `scope`, a skill name that is not kebab-case, a missing `id` or `level`) is skipped too, and the row it produced before is removed, so an invalid rule never stays active as approved. `ax policy index` prints each skipped file with the reason and says whether its previous version was kept or its indexed row was removed. `ax_policy_index` returns them in `skipped`, each with `path`, `reason` and `kept`. In database mode, a rule or skill with `storage: files` whose file is missing, unparseable or now holds another id keeps its stored row the same way. Fix the file and index again; delete the file to remove the rule.

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

### `ax policy guard` CLI errors

Use file-first syntax (write check is default):

![Add connection with Browser sign-in: client ID, write and admin access](/screenshots/ax-admin-detail-browser-sign-in-form.png)

```bash
ax policy guard crates/ax-cli/src/main.rs
ax policy guard path/to/file.rs --delete
ax policy guard -p /path/to/project file.rs
```

Do not pass `write` as a positional argument — it was parsed as project path in older versions.

![The changes between two versions](/screenshots/ax-admin-detail-artifact-diff.png)

### Policy smoke tests

```bash
ax policy test          # index, match, inject, guard and bootstrap checks
ax policy test --json   # machine-readable output
```

### Bootstrap vs team policy

| Layer | Location | Purpose |
|---|---|---|
| IDE bootstrap | `.cursor/rules/ax.mdc`, `AGENTS.md` | Reminder to call `ax_preflight` |
| Team policy | `.ax/policy/` → MCP inject | Full CRITICAL rules and skills |

Do not duplicate team rules in `.cursor/rules/` — delivery is MCP-only.

![ax delivery manifest and ax delivery replay in a terminal](/screenshots/cli-delivery.png)

---

![New memory modal — centered modal with blurred backdrop, title, kind selector, body field, and save action](/screenshots/cc-modal-composer-dark.png)



## Preserve customized rules and skills

Install, `ax init`, and `ax policy sync --fix` create a bundled rule or skill only when this project has never had it. A file you deleted stays deleted. The removal is kept in `.ax/policy-history.jsonl` (and `policy_history` in the project database), also when `policy.agentsDir` names another folder: the history is per person and never goes into the shared agents folder and, for machine-wide policy, in `~/.ax/global_policy/history.jsonl`. Hand-edited files that are still on disk are left alone. `ax policy history` lists those events. `ax policy restore-item <id>` or `ax policy sync --fix --force` writes one item back and records `restored`. A template added in a later ax version, which the history has never seen, is still created once. The graph, memories, and other rows in `.ax/ax.db` are not replaced by an upgrade.

![ax history today --all lists per day the chats of every folder with their requests and answers, and the commits](/screenshots/cli-history-period.png)

## Related

- [Configuration](/getting-started/configuration/#policy-rules-and-skills) — where policy files live
- [CLI](/reference/cli/) — full command list including `ax policy`
- [Agent hooks](/guides/agent-hooks/) — the prompt hook, read guard, stop hook and context hook per agent
- [MCP Server](/reference/mcp-server/) — policy tools alongside code tools
- Maintainer architecture notes: [POLICY_ENGINE.md](https://github.com/GaryWenneker/ax/blob/main/docs/POLICY_ENGINE.md) on GitHub
