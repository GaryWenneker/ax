# EVIDENCE: Slice D of the remaining settings

Spec: `SPEC-D.md` in this folder (detail of the scope the owner approved on 2026-11-29). Date of the runs: 2026-11-29, macOS, worktree `feat/remote-admin-settings-d`.

## What was built

| Part | Where |
|---|---|
| D1 Theme: Dark and Light under Settings > This browser | `themeModel.ts`, `theme.ts`, `components/ThemePicker.tsx`, light tokens in `styles/design.css` |
| D2 `ship.web_port` and read-only `ship.git_roots` | `crates/ax-mcp/src/settings_tool.rs`, section **Command Center** in the admin |
| D3 Connect an IDE | `connectModel.ts`, section in `pages/settings.tsx` |
| D4 Server facts in Status | `add_remote_status` in `crates/ax-mcp/src/remote/server.rs`, `settingsModel.ts` |

## Deviations from the spec

1. **Light accent.** The spec says text in the accent color uses a darker `--accent-text` in the light theme. Built: the light theme sets a darker `--accent` itself, with white `--accent-ink`. Reason: 33 rules write `color: var(--accent)` directly, and a light lime border or dot on a white ground is hardly visible either. The outcome the spec asks for (readable accent text, readable text on an accent fill) is what the contrast test checks.
2. **Vignettes.** Two background gradients held the dark ground as a fixed color (`rgb(8 10 9 / a)`). They now mix `var(--bg)` with the same share, which is the same color in the dark theme.
3. **Unit on a number row.** The page printed "tokens" behind every number. It now does so only for the context budget; found on a screenshot of the port row.

## Runs

| Layer | Command | Result |
|---|---|---|
| Settings tool | `cargo test -p ax-mcp --lib settings_tool` | 21 passed (5 new) |
| MCP unit tests | `cargo test -p ax-mcp --features replication --lib` | 355 passed |
| Remote server | `cargo test -p ax-mcp --features replication --test remote_admin --test remote_mcp` | 31 and 19 passed (1 new) |
| Admin, Rust | `cargo test -p ax-admin` | 20 and 34 passed |
| Admin UI, unit | `npm test` in `crates/ax-admin/web-ui` | 245 passed (22 new) |
| Types | `npm run typecheck` | clean |
| Lint | `cargo clippy -p ax-mcp --features replication --tests -- -D warnings` | clean |
| Format | `rustfmt --check` on the changed Rust files | clean; five differences remain in `ax-mcp` on lines this slice does not touch, and they are on `origin/main` as well |
| Browser story, release full build | `tools/ax-admin-e2e.sh` without the step named below | 20 of 20 passed |
| Browser story, headless server | same, `ax` built with `--no-default-features --features "minimal-grammars mimalloc"` | 20 of 20 passed |
| Mutation | `python3 tools/remote_admin_settings_mutants.py "D: "` | 23 of 23 killed |
| Look | Screenshots of 16 pages and 7 settings sections in the light theme, read by eye | readable; two defects found and fixed (deviation 3, clipped read-only boxes) |

RED was observed for each group before its code: the settings tests did not compile (the two keys did not exist), the remote test failed on a missing `status.remote`, and the UI tests failed on missing modules.

## Failure model, checked

| Guard | Test |
|---|---|
| The port is not changed under a running Command Center | `the_dashboard_port_is_not_changed_under_a_running_command_center`; the browser story with a real listener |
| A bad port is refused | `a_bad_dashboard_port_names_the_key_and_writes_nothing` |
| A read-only setting is not written | `the_git_repositories_are_shown_one_per_line_and_cannot_be_written` |
| Server facts hold no secret | `settings_report_what_the_server_says_about_itself_and_no_secret`: no key, no key hash, no path, no signing key address, no other project |
| Light theme is readable | `D1: in both themes every text color is readable on every surface` and the accent test, over every pair; the table is compared with `design.css` |
| The theme survives missing storage | `without usable storage the choice still holds for this page view` |
| An IDE entry matches the guide and holds no credential | `connectModel.test.ts` |

## Not covered

- **The focus-light step of the browser story** ("focus lap: a light laps the border of every text box") fails on `origin/main` without this slice: it expects `rgb(185, 255, 106)` and reads a `color(srgb …)` gradient. It was left out of the runs above with `--grep-invert` and is not changed here.
- **The owner's own admin** on port 58784 was not restarted on this build; everything above ran in the sandbox on port 7099.
- **The port guard** only sees a program that listens on 127.0.0.1. A Command Center bound to another address only is not seen.
- **A real IDE** was not connected with a copied entry; the entries are compared with the shapes in the remote MCP guide.
- **The light theme** was checked by contrast computation and by eye on screenshots at one window size (1280 by 800). No check at phone width, no automated check of every component state (hover, disabled, error).
- **Charts and the architecture map** got darker colors for the light theme; they were looked at with one language and an empty map, so most of those colors were never on screen.
- The full mutation run (97 mutants) was not repeated; only the 23 of this slice ran.
- No independent verification, no fuzzing, nothing on Windows or Linux.
