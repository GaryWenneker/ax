# PR 564: everything Gary asked for on 2026-12-12

Status per ask. "On Mac" = installed on Gary's Mac and checked there. Times are Amsterdam.
Last update: 12:10 (installed build: c6dd110f2).

| # | Ask (time asked) | Status | Commit / note |
|---|---|---|---|
| 1 | XML in the call log written out properly (10:25) | On Mac | 4daa03199 |
| 2 | File tree in History, only highlighting what's in it, non-included files grey (10:25) | On Mac | 4daa03199 |
| 3 | Colour coding + copy icon on hover for every command and preview (10:27) | On Mac | 4daa03199 |
| 4 | History answers link to sources: chat, commit diff, PR, Azure DevOps, other forges (10:33) | On Mac | b5b766d6a, 0ef6284ba, 508d1e36f |
| 5 | Prettier preflight output (10:35) | On Mac | 4daa03199 |
| 6 | Vault: file tree, git colours, links to GitHub/Azure DevOps/GitLab/Bitbucket (10:36) | On Mac | 5e0a29fb7, 0ef6284ba |
| 7 | Code Search with a model when active; without one, as before (10:38) | On Mac | 3e8b36963, 13e527214, 36c715371 |
| 8 | All models downloadable from Gary's GitHub release, Hugging Face only fallback (10:38) | On Mac | 18e39e4d5 |
| 9 | Chocolatey packages carry the changelog of their version (10:39) | Done, applies from the next release | e0a1ab654 |
| 10 | Chat under History and Search answers: follow-ups, emoji, hover actions (10:43) | On Mac; layout redo 14:30 | ae7f7b294, 9155fbdd7, e25ef25b0 |
| 11 | Jump to: a full question opens the History chat when a model is active (10:44) | On Mac | ae7f7b294 |
| 12 | Models answer only from what ax found, never invent (10:53) | On Mac (rule + checks); keeps being tested | c19f2c9ac, 5e0a29fb7 |
| 13 | Every tree view also has a list view (10:54) | On Mac | 40423432b |
| 14 | Raw data in the call log scrollable (10:55) | On Mac | e38d81764 |
| 15 | Vault memory files as tree / list (10:57) | On Mac, please check | 40423432b |
| 16 | Budgets page and all orchestration pages redone, professional (10:58/10:59) | On Mac | f1abd469a |
| 17 | All other AX Admin pages professional | In progress, 16:30 | feature/admin-polish |
| 18 | Three failing orchestration tests (designer, Runs scrolling) fixed | In progress, 16:30 | feature/admin-polish |
| 19 | Project memory page redesign (11:01) | On Mac | 614e53449 |
| 20 | Model in the Project memory search box, grounded (11:01) | Committed, on Mac at 13:15 | 49a18c217 |
| 21 | Call log: prompt visible, prompt icons, follow-up linked to its origin, session relation (11:08, #47441) | In progress, 16:30 | feature/preflight-quality |
| 22 | Preflight nearly noise-free: relevance gate, noise metric, real-prompt test set, feedback (11:10) | In progress, 16:30 | feature/preflight-quality |
| 23 | Full context once per agent, then references; compaction detected (11:11) | In progress, 16:30 | feature/preflight-quality |
| 24 | #47445 wrong skills, in the test set (11:14) | In progress, 16:30 | feature/preflight-quality |
| 25 | "Could not answer" in the History chat (11:15) | Partly on Mac; rest 13:15 | 6c0189672, 508d1e36f |
| 26 | Compact chat (11:15) | On Mac; superseded by #33 | 6c0189672 |
| 27 | Search and Clear the same height; one button height everywhere (11:15) | Search on Mac; Clear at 13:15 | 8f91ef875 in f1abd469a |
| 28 | Model asked more broadly, grounded in ax's real functions (11:17) | On Mac | 5b5487a5a, b8df63b0b |
| 29 | Model comparison on the real-prompt set, LoRA only if it helps (11:23) | After 16:30, report ~17:30 | |
| 30 | Model knows every MCP/CLI interface; catalogue from the tool registry with tests (11:24) | On Mac | 5b5487a5a |
| 31 | Commits link to the remote git; PR numbers link (11:26) | On Mac; links inside tables broken, fix 13:15 | 508d1e36f |
| 32 | Focus lap on the chat input; why preflight missed the spec (11:43) | On Mac; answered | 1f29bd471 |
| 33 | Topic history in preflight (specs, Vault decisions, earlier chats); specs become Vault decisions; seeded skills make agents ask (11:46) | In progress, 16:30 | feature/preflight-quality |
| 34 | Claude-like wide chat layout and composer in every AI chat (11:50) | In progress, 14:30 | |
| 35 | Emoji reactions by ax only when meaningful (11:52) | In progress, 14:30 | |
| 36 | Table with clickable links that really works; empty answer; model summary survives (11:54) | In progress, 13:15 | |
| 37 | Rich AX Admin components in answers: file tree, commit rows, session links, code (11:55) | In progress, 14:30 | |
| 38 | Sessions/turns as threads, PR chips with state, hover cards (11:57) | In progress, 14:30 | |
| 39 | Per-project history.db, claude.ai importer, project intelligence | Built, review with Gary 15:00 | feature/project-intelligence |
| 40 | Import this project's chats into history | With the 15:00 review | export in .ax/imports |
| 42 | Line numbers (old and new) in every diff view (12:05) | In progress, 13:30 | |
| 43 | Replies in the user's language; corrections answered; "vandaag" follow-up works (12:04) | In progress, 13:15 | |
| 41 | Merge PR 564 | Only on Gary's word | |
