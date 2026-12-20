---
title: Remote Policy Share
description: Sync team rules, skills, and shared memories from any git host (GitHub, GitLab, Azure DevOps, on-prem) or OneDrive via Microsoft Graph — per-project ax.json config and bootstrap seeding.
---

**Remote policy share** lets teams distribute `.ax/policy/shared/` packs and optional `memory/shared.jsonl` from a central location without committing policy to every repo. ax pulls and pushes from **any git host** (GitHub, GitLab, Azure DevOps, on-prem) or **OneDrive / SharePoint** using `ax policy share sync`.

![ax policy share --help](/screenshots/cli-help-policy-share.png)

This is separate from **`ax policy pack export/import`**, the git-based sync inside the same project repo.

![A project rule and a team repository's rule with the same id; the project's is in effect](/screenshots/ax-admin-shared-routes-conflict.png)

Remote share is set up in `ax.json` and run from the CLI. [ax-admin](/guides/remote-admin/) has no policy sync page and no policy review page.

![ax policy managers](/screenshots/cli-run-policy-managers.png)

See also [Policy Engine](/guides/policy-engine/) for rules, skills, and review gates.

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)

---

![Sources: a team policy repository, a synced folder and a shared ax server](/screenshots/ax-admin-shared-routes-sources.png)

## Overview

| Provider | Pull | Push | Auth |
|---|---|---|---|
| **OneDrive / SharePoint** | Yes | Yes | `ax auth microsoft login` (device code) |
| **Git** (GitHub, GitLab, Azure DevOps, on-prem) | Yes (shallow clone) | Yes (commit + push) | Ambient `git` credentials — SSH key or Git Credential Manager, same as any `git clone`/`git push` you already run against that repo |
| **Git via REST API** (GitLab-compatible `/api/v4`) | Yes | Yes | Personal/project access token in `github.token` — used automatically instead of raw git when set |

The REST API transport exists for instances where SSH and git's smart-HTTP endpoint are forced through an interactive SSO login and can't authenticate headlessly, but a scoped `/api/v4` surface is still reachable. Set `github.token` and ax uses GitLab's Repository Files/Commits API (`GET .../repository/tree`, `GET .../repository/files/:path/raw`, `POST .../repository/commits`) instead of `git clone`/`push`. Pull writes each remote file only inside its pull folder: a tree path with `..` or one that resolves outside that folder stops the pull with an error. Push only creates, updates or deletes the content types it exports: with `content.memory` off it never touches the remote `memory/shared.jsonl`, and with both `content.rules` and `content.skills` off it never touches the remote `policy/shared/` pack. If that API is *also* gated behind the same SSO redirect, sync fails fast with a clear error instead of silently following the redirect (which would leak the token to the redirect target) — at that point the fix is on the GitLab/infra side (exempt `/api/v4`, or issue a durable service token / non-purged deploy key), not something ax can work around.

![Sources finds a folder with rules on a synced Google Drive and adds it with one click](/screenshots/ax-admin-shared-routes-found.png)

Remote folder layout (same as local pack export):

![Settings > Policy pack](/screenshots/ax-admin-page-system-settings-section-policy-pack.png)

```text
.ax/                          ← share root (OneDrive folder or GitHub subpath)
├── policy/
│   └── shared/
│       ├── manifest.json
│       ├── rules/
│       └── skills/
└── memory/
    └── shared.jsonl          ← optional team memories
```

---

![The Rules page with Shared with you closed to one line above the project's own rules](/screenshots/ax-admin-shared-routes-closed.png)

## Quick start

### OneDrive (Microsoft Graph)

No Azure app registration needed — ax ships with a built-in Microsoft-owned public
client ID (Microsoft Graph Command Line Tools) for device code sign-in.

![Ax Command Center policy review interface](/screenshots/cc-policy-review-dark.png)

```bash
# 1. Sign in (device code flow) — works out of the box
ax auth microsoft login

# 2. Set the share URL in this project's ax.json (see Configuration below), then check it
ax policy share config

# 3. Pull remote pack + optional memory
ax policy share sync
ax policy share sync --json
```

If your tenant restricts consent for first-party Microsoft apps, register your own
Azure AD app instead (see **Advanced: custom Azure AD app** below) and export
`AX_MS_CLIENT_ID`.

![ax policy export --help](/screenshots/cli-help-policy-export.png)

### Git (GitHub, GitLab, Azure DevOps, on-prem)

Add to project `ax.json`:

![~/.ax/config.json with defaults for every project](/screenshots/cli-config-global.png)

```json
{
  "share": {
    "provider": "github",
    "importMode": "merge",
    "github": {
      "repoUrl": "https://github.com/acme/ax-org-policy.git",
      "branch": "main",
      "subpath": ".ax"
    }
  }
}
```

```bash
ax policy share sync          # pull
ax policy share sync --push   # push
```

Git must be on `PATH`. ax shallow-clones the repo, copies `policy/shared/` and `memory/shared.jsonl` if present, then imports into the local policy store. Push does a full clone, writes the pack under `subpath`, commits, and pushes (retrying once with `pull --rebase` on a non-fast-forward). `repoUrl` must be an `https`, `http`, `ssh`, `git` or `file` URL, an scp-like `user@host:path`, or an absolute local path; a value starting with `-` or using another transport is refused. `subpath` must be a relative path inside the repository (no leading `/`, no `..`, no link that points outside the clone), and `branch` must be a plain branch name.

![A colleague's new agent marked New since your last visit](/screenshots/ax-admin-shared-policy-new.png)

#### GitLab behind Bridge-managed SSH keys (e.g. `gitlab.hosted-tools.com`)

Some managed/SSO-fronted GitLab instances (e.g. `gitlab.hosted-tools.com`) don't let you add SSH keys on GitLab's own **Preferences → SSH Keys** page directly — that page only *reflects* keys synced from a separate identity portal (a "Bridge"). On these instances the `/api/v4` REST API is also gated behind interactive SSO and is explicitly **not** available for AI/automation integrations, so the `github.token` workaround below won't work either. Use plain git+SSH:

![The Agents page with an agent from the repository, from a shared global location and from a shared ax server](/screenshots/ax-admin-shared-routes-agents.png)

1. Generate an SSH key with a genuinely empty passphrase (`ssh-keygen -t ed25519 -f ~/.ssh/id_ed25519_gitlab -N ""` — on PowerShell, `-N ""` not `-N '""'`, the latter sets a literal `""` passphrase and hangs later auth silently).
2. Upload the **public** key at the instance's identity/Bridge portal (for `gitlab.hosted-tools.com`, that's [bridge.hosted-tools.com/myprofile/settings](https://bridge.hosted-tools.com/myprofile/settings)) — not GitLab's own SSH Keys page.
3. Wire `~/.ssh/config` so the host resolves to that key (`IdentitiesOnly yes`), and verify with `ssh -T git@<host>`.
4. Use the **SSH** `repoUrl` (`git@host:group/repo.git`), and do not store an API token for this repo URL.

#### GitLab behind an SSO gate (no Bridge-style portal, no working git/SSH)

If your GitLab instance forces SSH and git-HTTP through a browser SSO login (so a plain `git clone`/`push` can never authenticate headlessly) and has no separate SSH key portal like the above, add a personal or project access token instead. Enter it under **Settings → Policy sharing → API token** in the Command Center. ax keeps it in the OS credential store (macOS Keychain, Windows Credential Manager, or the Linux Secret Service), keyed by the project folder and the exact `repoUrl`. It is never written to `ax.json` or to any other plain-text file, and the settings API only reports `tokenSet: true` or `false`, never the token itself. The field is write-only: once a token is stored the Command Center shows **Token set** with **Replace token** and **Clear token**, and never shows the token again. **Replace token** opens an empty field; the new token is sent only when you press **Save token** (or Enter), and **Cancel** keeps the stored one. Saving the other policy-sharing fields never sends a token. **Clear token** removes the credential-store entry. When the credential store is locked, the card says so and still offers **Replace token** and **Clear token**. When you change `repoUrl`, ax removes the token stored for the old URL from the credential store on that save. A token is never carried over to the new URL, also not one still in `share.github.token` in `ax.json` from an older version: that token belongs to the old URL and is dropped. Enter a token for the new repository if it needs one.

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

Tokens from older versions keep working and move on the next save. Loading the share config never writes anything, so opening the settings (also in read-only mode) leaves `ax.json` and the credential store as they are. A token in `share.github.token` in `ax.json` always wins, also over a different token already in the credential store (for example one you edited by hand). While a project has neither, ax reads the token from the old `~/.ax/auth/git-share.json`. When the credential store is there but refuses the read (for example a keychain or Secret Service that is locked or busy at that moment), ax does not fall back to that file, because the stored token may have replaced the one in it: the settings report `tokenUnreadable: true` (and `tokenSet: false`), and a git sync fails with an error asking you to unlock the store, instead of running with an older token or without one over plain git. Saving the settings at that moment does not copy the old file's token into the store either. The next time you save the policy-sharing settings, ax moves an `ax.json` token to the credential store (replacing the stored one when they differ) and rewrites `ax.json` without it (atomically); a token from the old file is copied when the project has no credential-store entry yet. If the credential store cannot take a token from `ax.json`, the save fails instead of dropping it. The old `git-share.json` file is keyed by `repoUrl` only, so several projects can share one entry: ax leaves that entry in place for the other projects. Clearing the token in one project stores a marker for that project and `repoUrl` in the credential store, so that project stops reading the file's token while other projects keep theirs; changing `repoUrl` leaves the file alone too. Once every project that uses the file has saved its settings, you can delete the file. Clearing the token reports an error when the credential store may still hold it and cannot remove it, for example a keychain item that refuses the delete, or a keychain or Secret Service that is locked or busy at that moment (the token would come back once it is unlocked). ax still removes the token from `ax.json`; unlock the store and clear it again. A save that changes `repoUrl` without clearing the token does not depend on that delete: when the store refuses to remove the old URL's token (for example while it is locked), ax logs a warning and saves the new URL anyway. ax removes the old URL's token only after the new token and `ax.json` are saved, so a save that fails (for example because the store refuses the new token) leaves the old URL and its token in place. No lookup uses the old URL's entry after that, and its token is never used for the new URL. If no credential store exists at all (no keychain on macOS, no logon session on Windows, on Linux no D-Bus session bus or no Secret Service provider on it), ax keeps reading the token from where it is, logs a warning once, and refuses to save a new token instead of writing it in plain text. Clearing the token then still works: ax removes it from `ax.json` and, because there is no credential store to keep the per-project marker in, also the old token file's entry for that `repoUrl`; it logs the same warning, and the save succeeds. A Linux machine with a session bus but no program providing the Secret Service (`org.freedesktop.secrets`, common in containers, WSL and minimal desktops) counts as having no store, so clearing there succeeds too.

![A team server's agent in its blade, with Adopt into this project](/screenshots/ax-admin-shared-routes-item.png)

On macOS the Keychain may ask once whether an ax program may read the token, for example after `ax upgrade` or when the CLI reads a token that `ax web` saved. Choose **Always Allow**. Until the prompt is answered, the settings page and the sync that need the token wait; other requests keep working, because ax reads the credential store off its request threads.

![ax upgrade --help](/screenshots/cli-help-upgrade.png)

For automated runs without a credential store, `AX_SHARE_SECRET_STORE=memory` keeps tokens in memory for the life of the process only.

![ax neural share --help](/screenshots/cli-help-neural-share.png)

When `token` is set (and `repoUrl` is http/https), ax uses GitLab's `/api/v4` REST API instead of raw git — no SSH key or git credential needed.

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

Sync runs unattended. git and Git Credential Manager are told never to prompt (`GIT_TERMINAL_PROMPT=0`, `GCM_INTERACTIVE=never`, no stdin), so missing credentials fail the sync with git's error instead of waiting for input. Use an SSH key without a passphrase prompt (for example through `ssh-agent`): git runs in its own process group, so `ssh` cannot ask for a passphrase in your terminal. Each git command is stopped after 5 minutes, together with the helpers it started (such as `git-remote-https` or `ssh`). A helper that is meant to outlive git, such as an `ssh` ControlPersist master or `git-credential-cache--daemon`, does not hold up the sync: the sync goes on as soon as git itself is done. Each HTTP request (OneDrive, Microsoft sign-in, GitLab API) after 10 seconds to connect or 60 seconds in all. Every sync works in its own scratch folder under `~/.ax/share/cache/run-…`, removed when the sync ends, so syncs of several projects at the same time do not disturb each other. A scratch folder left by a sync that was killed or crashed is removed by the next sync once it is a day old; the fixed `work`, `push` and `push-git` folders of older ax versions are removed on the next sync too. Because git runs in its own process group, the terminal's Ctrl+C does not reach it directly: `ax policy share sync` catches Ctrl+C, stops git and its helpers, removes its scratch folder and exits with "share sync cancelled". A push that was cancelled before git finished sends nothing more: no git command of that sync starts after the cancel, and a push stopped by the cancel is not retried.

![ax policy --help](/screenshots/cli-help-policy.png)

---

![The Rules page with the list of rules](/screenshots/ax-admin-page-shared-rules.png)

## Configuration

Share settings live under the `"share"` key in **`<project>/ax.json` only** — each project has its own remote source, import mode, and sync interval. There is no global share config.

![Global policy](/screenshots/ax-admin-page-system-settings-section-global-policy.png)

Edit the `share` block in `ax.json` with any editor. `ax policy share config` shows the result.

![ax policy guard](/screenshots/cli-run-policy-guard.png)

```json
{
  "share": {
    "provider": "onedrive",
    "importMode": "review",
    "autoSyncMinutes": 15,
    "content": {
      "rules": true,
      "skills": true,
      "memory": false
    },
    "onedrive": {
      "shareUrl": "https://contoso-my.sharepoint.com/:f:/r/personal/user/Documents/.ax"
    },
    "github": {
      "repoUrl": "",
      "branch": "main",
      "subpath": ".ax"
    }
  }
}
```

| Field | Description |
|---|---|
| `provider` | `onedrive` (default) or `github` (any git host, despite the name — kept for config-schema stability) |
| `onedrive.shareUrl` | Required for the OneDrive provider; there is no default. Without it, sync fails with `onedrive.shareUrl is not set in ax.json` |
| `importMode` | `review` (stage pending), `merge` (apply without review), or `force` (overwrite conflicts) |
| `autoSyncMinutes` | Sync interval hint in minutes (default `15`). The CLI does not sync on a timer: run `ax policy share sync` yourself or from a scheduler |
| `content.rules` / `skills` / `memory` | Which remote artifacts to import |
| `github.token` | Optional. GitLab personal/project access token, kept in the OS credential store (never in `ax.json`; see above). When set on an http(s) `repoUrl`, sync uses that host's `/api/v4` REST API instead of raw `git` — for instances where SSH/git-HTTP is forced through SSO **and there's no separate SSH key/identity portal**. Leave it out to use normal `git` credentials. Do not set it for `gitlab.hosted-tools.com`, since that instance requires Bridge-managed SSH instead. |

Show this project's config:

![ax policy managers: who may change policy](/screenshots/cli-policy-managers.png)

```bash
ax policy share config
ax policy share config --json
ax policy share config ./my-project
```

In the `--json` output, `github.tokenSet` says whether a token is stored for `github.repoUrl`, and `github.tokenUnreadable` is `true` when the credential store refused to read it (locked or busy); the token itself is never printed. The field was called `github.hasToken` before, so scripts that read `github.hasToken` must switch to `github.tokenSet`.

![ax policy import --from-host copilot --dry-run: a Copilot agent found in .github/agents](/screenshots/cli-policy-import-host.png)

Sync status is stored per project in `.ax/share/status.json`.

![ax global status](/screenshots/cli-run-global-status.png)

---

![Current and incoming policy content](/screenshots/cc-policy-review-detail.png)

## Import modes

| Mode | `requireReview` | `force` | Use when |
|---|---|---|---|
| `review` | yes | no | Team wants approve/reject queue (`ax policy review`, see [Optional review gate](/guides/policy-engine/#optional-review-gate)) |
| `merge` | no | no | Safe default for trusted shared packs |
| `force` | no | yes | Overwrite local conflicts without staging |

CLI mapping is implemented in `ShareImportMode::import_flags()`.

![ax policy import --help](/screenshots/cli-help-policy-import.png)

---

![Settings > Policy sharing](/screenshots/ax-admin-page-system-settings-section-policy-sharing.png)

## Sync commands

```bash
# Pull from configured remote (default)
ax policy share sync

# Pull explicitly
ax policy share sync --pull

# Push local pack (export + upload/commit) — OneDrive or git/GitLab API
ax policy share sync --push

# Both directions
ax policy share sync --pull --push

# Machine-readable status
ax policy share sync --json
```

After a successful pull, ax imports the pack into `ax.db`, optionally imports shared memories, and re-indexes policy.

![Rules with their detail pane](/screenshots/ax-admin-shared-policy-rules.png)

---

![Global rules and skills](/screenshots/ax-admin-detail-global-policy.png)

## Microsoft authentication

OneDrive/SharePoint uses OAuth **device code flow**. Tokens are stored under `~/.ax/auth/microsoft.json`.

![Rules in one list, each row with its source](/screenshots/ax-admin-shared-routes-rules.png)

```bash
ax auth microsoft login
ax auth microsoft status
ax auth microsoft status --json
ax auth microsoft logout
```

Required Graph scopes (requested automatically): `Files.ReadWrite.All`, `offline_access`, `User.Read`.

![The New skill modal](/screenshots/ax-admin-page-shared-skills-new.png)

---

![Agents with their definitions](/screenshots/ax-admin-shared-policy-agents.png)

## Bootstrap — seed a team share

Use this checklist when standing up a new org-wide policy share. **Azure app
registration is optional** — skip straight to step 2 unless your tenant blocks
consent for Microsoft first-party public clients.

![ax policy skills: the skills from a terminal](/screenshots/cli-policy-skills.png)

### 1. Advanced: custom Azure AD app (optional)

By default ax signs in using a Microsoft-owned public client (Microsoft Graph
Command Line Tools). Register your own app only if your tenant's conditional
access or app-consent policy blocks first-party apps:

![A global rule open](/screenshots/ax-admin-detail-global-policy-blade.png)

1. Open [Azure Portal](https://portal.azure.com) → **Microsoft Entra ID** → **App registrations** → **New registration**.
2. Name: e.g. `ax-policy-share`.
3. Supported account types: **Accounts in any organizational directory** (multitenant) or your tenant only.
4. Redirect URI: leave empty — device code flow does not need one.
5. After create, copy **Application (client) ID**.
6. **Authentication** → enable **Allow public client flows** → Yes.
7. **API permissions** → Add **Microsoft Graph** delegated:
   - `Files.ReadWrite.All`
   - `User.Read`
   - `offline_access`
8. Grant admin consent if your tenant requires it.

Set the client ID for every teammate:

![ax skills list](/screenshots/cli-run-skills-list.png)

```bash
export AX_MS_CLIENT_ID="xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
```

Add to shell profile or CI secret store. The client ID can also be saved as
`share.microsoftClientId` in `~/.ax/config.json`; when `AX_MS_CLIENT_ID` is set, it
takes precedence over the saved value. Never commit client secrets (public client apps
do not use one).

![ax share --help](/screenshots/cli-help-share.png)

### 2. SharePoint / OneDrive folder

1. Create a folder, e.g. `Documents/.ax`, in OneDrive or a SharePoint document library.
2. **Share** the folder with the team (read for consumers; read/write for maintainers who push).
3. Copy the **sharing link** (must point to the folder, not a single file).
4. Put the URL in config:

```json
{
  "share": {
    "provider": "onedrive",
    "onedrive": {
      "shareUrl": "https://tenant-my.sharepoint.com/:f:/r/personal/you/Documents/.ax"
    }
  }
}
```

Commit `ax.json` with the project so teammates get the same defaults when they clone the repo.

![The Skills page](/screenshots/ax-admin-page-shared-skills.png)

Pull and push both work in the drive that holds the shared folder, so a teammate with write access can push to a folder that lives in someone else's OneDrive or in a SharePoint library. Folders with more than 200 entries are read page by page.

![The Agents page with an agent open](/screenshots/ax-admin-page-shared-agents.png)

### 3. Initial pack seed

On a maintainer machine with policy ready to publish:

![Policy review with change classification and readable content](/screenshots/cc-policy-review-desktop-chrome.png)

```bash
cd your-project
ax policy pack export
ax auth microsoft login
ax policy share sync --push
```

Verify structure on OneDrive:

![ax rules list](/screenshots/cli-run-rules-list.png)

```text
policy/shared/manifest.json
policy/shared/rules/…
policy/shared/skills/…
memory/shared.jsonl          ← optional: ax memory export with shared tag
```

### 4. Teammate onboarding

```bash
export AX_MS_CLIENT_ID="…"
ax auth microsoft login
ax init                         # or existing project with .ax/
ax policy share sync
ax policy review list           # if importMode is review
```

`ax policy share config` shows the provider, the last sync time and the last error. `ax policy share sync --json` prints the sync status.

![ax policy sync --help](/screenshots/cli-help-policy-sync.png)

---

![Who manages global policy](/screenshots/ax-admin-detail-global-policy-managers.png)

## Git alternative

For teams that prefer git over Graph:

![Policy](/screenshots/ax-admin-page-system-settings-section-policy.png)

1. Create a dedicated repo (e.g. `ax-org-policy`) with `.ax/policy/shared/` at repo root or under `subpath`.
2. Set `"provider": "github"` and `repoUrl` in `ax.json`. Add `github.token` if the host requires the REST API transport (see above).
3. Teammates run `ax policy share sync` after clone — no Microsoft auth required. A maintainer runs `ax policy share sync --push` to seed/update the shared pack.

Combine with `"policySync": true` in the project repo for git-hook pack sync inside app repos; use remote share for org-wide baseline policy across many repos.

![ax policy pack --help](/screenshots/cli-help-policy-pack.png)

---

![ax policy rules: the rules from a terminal](/screenshots/cli-policy-rules.png)

## Troubleshooting

| Symptom | Fix |
|---|---|
| `AX_MS_CLIENT_ID is not set` | Register Azure AD app; export client ID |
| `Not signed in to Microsoft` | `ax auth microsoft login` |
| `Share URL does not point to a folder` | Use a folder sharing link, not a file |
| `no policy/shared/manifest.json` | Maintainer must push seed pack (`ax policy share sync --push`) |
| `git clone failed` | Check `repoUrl`, branch, network, and git credentials |
| `GitLab API request was redirected (HTTP …) to '…'` | The host's SSO gate is also intercepting `/api/v4`, not just git. This isn't fixable client-side — check for a separate SSH key/identity portal (Bridge-style, e.g. `gitlab.hosted-tools.com`'s [bridge.hosted-tools.com](https://bridge.hosted-tools.com/myprofile/settings)) first; failing that, ask the GitLab/infra admin to exempt `/api/v4` from the SSO proxy, or issue a durable service/CI token or a non-purged SSH deploy key |
| SSH key rejected/hangs right after adding it in GitLab | Some locked-down instances only accept keys uploaded through a separate identity/Bridge portal, not GitLab's own SSH Keys page — check for one before falling back to the `github.token` REST API transport. Also check for an accidental passphrase from shell quoting (e.g. PowerShell `-N '""'` sets a literal `""` passphrase and causes silent SSH hangs) |

---

![ax skills enable --help](/screenshots/cli-help-skills-enable.png)

## Further reading

- [Policy Engine](/guides/policy-engine/) — rules, skills, pack export, review queue
- [CLI reference](/reference/cli/) — `ax policy share` and `ax auth microsoft`
- [Configuration](/getting-started/configuration/) — `ax.json` and global config merge

## Review incoming policy sources

With `importMode: review`, pulled rules and skills wait in a queue and are not matched until you decide:

![ax policy skills --help](/screenshots/cli-help-policy-skills.png)

```bash
ax policy review list
ax policy review show <id>
ax policy review approve <id>
ax policy review reject <id>
```

`list` prints the pending rules and skills. `show` prints the complete incoming text and the current local copy, or says that there is no local counterpart, so you can see whether an item is new, duplicates current content, or replaces it. `list --json` and `show --json` give the same data for scripts. `approve` moves an item into active policy and `reject` drops it. ax-admin has no policy review page.

![ax skills list --help](/screenshots/cli-help-skills-list.png)

New pack and remote-share imports record their source and export time.
Source records persist with the queue and apply only to the exact incoming text;
editing that text invalidates old attribution. Accepting or rejecting clears the
source record for that item. A source label is context for review, never
permission to activate policy automatically.

![ax policy review --help](/screenshots/cli-help-policy-review.png)

The full ax, which is no longer released, also has a Policy Review page with side-by-side comparison and bulk accept or reject in its Command Center; see [Command Center](/guides/command-center/).

![The Specs & plans page](/screenshots/ax-admin-page-policy-specs.png)
