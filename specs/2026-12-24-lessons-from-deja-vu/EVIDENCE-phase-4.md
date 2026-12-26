# Evidence: Phase 4, a smaller catalog

Built on 2026-12-24 in a cloud sandbox. This note says what the spec asked, what is there, what was measured and what is not shown.

The owner's last word before this phase was "jij neemt mijn beslissingen." (you take my decisions), 2026-12-24, in answer to the open decisions of Phase 3. The assistant went on with the next phase of the approved spec on that word, and took decision 3 ("Does the lean catalog become the default?") as proposed: opt-in first. The section "Decisions taken for the owner" lists what else was decided. Each is the owner's to reverse.

## What the spec asked and what is there

| The spec | What is there |
|---|---|
| `AX_MCP_TOOLS=lean` advertises the turn contract, the graph read surface, memory and one tool `ax_tool`. | `lean` lists the 30 tools the default lists, eight of them in a short form (`crates/ax-mcp/src/lean_catalog.rs`). It combines with names: `lean,ship`. |
| `ax_tool` takes a name and arguments and returns a tool's schema on request, as `ax tool <name> --schema` does in the CLI. | `crates/ax-mcp/src/any_tool.rs`. Without `name` it lists the tools that `tools/list` leaves out, one line each. With `schema: true` it returns the named tool's description and every argument, from the renderer `ax tool <name> --schema` now shares. Otherwise the local server runs the named tool with `arguments`. |
| The eight `ax_neural_*` tools, `ax_tool_economics`, `ax_optimization_advice`, `ax_cache_status` and `ax_cost` leave the default catalog and stay callable. | `ON_REQUEST_TOOLS` in `tool_filter.rs`. Each runs by its own name as before, and through `ax_tool`. `AX_MCP_TOOLS=all` or their names list them. A remote server lists what it listed before. |
| The eight longest descriptions each keep their required arguments in the schema and move the rest to the text `ax_tool` returns. | In the lean catalog only. None of the eight has a formally required argument, so "required" was read as the arguments of the tool's ordinary use (see the decisions). Each short form ends with `More arguments: ax_tool.`, and the tool takes every argument as before. |
| The aim for the lean catalog is 12,000 characters, half of today's. | 13,967 characters: 1,967 over the aim (16%). The next section says why. |
| Lean becomes the default only when graph calls per turn on the replay do not fall (decision 3). | Lean is opt-in. The replay was not run: it needs real sessions, which this sandbox does not have. |

Two things are there that the spec does not name:

- **`ax_tool` is in every catalog, the default included.** The spec moves twelve tools out of the default list. A client that only lets its model call a listed tool would lose them without it. It also reaches `ax_index`, `ax_lsp`, `ax_ship` and `ax_policy_index`, which the `prefer-mcp-ops` rule tells agents to use and `tools/list` never showed (the "known gap" of the MCP reference).
- **The setting is each client's own.** See "Found by running the built server".

## Measured

Characters of the `tools/list` payload, by `crates/ax-mcp/tests/catalog_payload_size.rs` (tokens at 4 characters each, as that test prints them).

| Catalog | Before (main `fd95dd1`) | After |
|---|---|---|
| Default | 41 tools, 24,937 characters (about 6,234 tokens) | 30 tools, 21,233 characters (about 5,308 tokens): 3,704 fewer, 14.9% |
| Lean (`AX_MCP_TOOLS=lean`) | did not exist | 30 tools, 13,967 characters (about 3,491 tokens): 44.0% under the old default, 34.2% under the new one |
| Everything (`AX_MCP_TOOLS=all`) | 89 tools, 76,594 characters | 90 tools, 76,953 characters |

The eight short forms:

| Tool | Default | Lean | Arguments the lean list shows |
|---|---|---|---|
| `ax_history` | 2,348 | 472 | `query`, `since`, `until`, `id`, `depth`, `limit` |
| `ax_preflight` | 1,923 | 663 | `prompt`, `files`, `session`, `ctx`, `known_context`, `modelJob`, `choice` |
| `ax_remember` | 1,563 | 571 | `body`, `triggers`, `kind`, `files`, `topic`, `action`, `id` |
| `ax_session` | 1,414 | 767 | `action`, `objective`, `facts`, `files`, `symbols`, `decisions`, `open_questions`, `session` |
| `ax_artifact` | 1,197 | 539 | `action`, `slug`, `title`, `kind`, `body`, `query` |
| `ax_guard` | 1,088 | 312 | `path`, `operation`, `content` |
| `ax_recall` | 1,020 | 445 | `cue`, `query`, `id`, `depth`, `since`, `limit` |
| `ax_durable` | 1,014 | 532 | `action`, `kind`, `body`, `query`, `name`, `session` |
| Together | 11,567 | 4,301 | |

What `ax_tool` costs when it is used, on the docs' sample project: its list of the 60 unlisted tools is 4,972 characters (5,129 under `lean`, which also names the eight short forms), and the full arguments of `ax_history` are 1,934.

## Why the lean list is 13,967 and not 12,000

The lean list is three parts: the eight short forms (4,301), the 21 tools the spec leaves as they are (9,267: the graph read surface, policy, project memory and the context cache), and `ax_tool` with the list's own brackets (399). The 21 and `ax_tool` are 9,666 on their own, which leaves 2,334 for the eight: 292 characters a tool. With a short description and no argument of their own they are 265 a tool.

What would reach the aim, measured on the lists the built binary printed:

| Change | Lean list | Why it was not done |
|---|---|---|
| The eight show no argument of their own (the spec's sentence read to the letter: none of them is formally required) | 11,787 | `ax_preflight` would show no `prompt`, `ax_remember` no `body`. An agent would have to fetch the arguments through `ax_tool` before its first call (1,934 characters for `ax_history` alone) or guess them, which is how the audit of 2026-08-19 found agents going wrong. |
| `ax_durable`, `ax_artifact` and `ax_stash` leave the lean list | 12,488 | Lean would list other tools than the default, and two of the three are memory, which the spec keeps listed. Still over the aim. |
| `projectPath` and `fresh` shown on `ax_preflight` only | 12,728 | A workspace with more than one project needs `projectPath` on every tool. Still over the aim. |

The second and third together come to 11,283. That is a decision about what lean gives up, and it is left to the owner. The test holds the lean list under 14,200 so it cannot grow unseen.

## Found by running the built server

The first end-to-end run, against the built `ax` over stdio, showed that `AX_MCP_TOOLS` did nothing for two of three clients: a client with `lean` and one with `all` both got the default list (30 tools, 21,225 characters as that script counts). One daemon serves every MCP client of a project, the daemon read the variable from its own environment, and its environment is that of the client that happened to start it. This was already so for `all` and for names on main; no test or page said it.

It is fixed here, because an opt-in catalog that depends on which editor was opened first cannot be tried or measured. A client's stdio proxy now tells the daemon its own `AX_MCP_TOOLS` on every connection (`tool_filter::client_announcement`, a notification), and the daemon lists by that per connection. After the fix, on one daemon:

| Client | `tools/list` | `ax_tool` without a name |
|---|---|---|
| no setting | 30 tools, 21,225 characters | 60 tools not listed |
| `lean` | 30 tools, 13,965 characters | 60 tools not listed, and the eight short forms named |
| `all` | 90 tools, 76,941 characters | 0 tools not listed |

The same figures came back in two rounds with all three attached at the same time (one daemon process), in the order default, lean, all, lean, default. A connection that says nothing (an older proxy) gets the daemon's own setting, as before.

The same run showed the rest working in the built binary:

- A tool run through `ax_tool` gives the reply of a direct call (`ax_status` both ways, `ax_cache_status` both ways) and is in the call log under its own name: 6 `ax_status` and 7 `ax_cache_status` rows, and `ax_tool` rows only for the list, a schema and a refusal.
- Under `lean`, `ax_history` still takes `vendor`, an argument its short form does not show.
- An unknown name, `ax_tool` naming itself and arguments that are no object are tool errors the agent can read, not protocol errors.
- `ax tool --list` names the 30 listed tools and says 60 more exist; `ax tool --list --all` names all 90; `ax tool <name> --schema` prints every argument also under `AX_MCP_TOOLS=lean`.

## A remote server

A remote MCP server decides by the tool's name what a caller may run (context, write and admin tools). A tool named inside `ax_tool`'s arguments would pass those checks unseen, so:

- The remote server does not list `ax_tool` and refuses it with `403 Tool is unavailable remotely`: tested for a context, a write and an admin key, each with five forms of the call (`crates/ax-mcp/tests/remote_admin.rs`).
- The unwrapping itself never happens for a remote engine, also if the refusal above were lost (`any_tool::unwrap`).
- Outside the local server, `ax_tool` runs nothing: called directly, it answers a list or a schema, or an error.
- Keys the server owns (`__ax…`) are stripped from the wrapped arguments as from direct ones, so a caller cannot send them through `ax_tool`.
- A remote caller never gets the lean list, whatever the server's environment says: its short forms point at `ax_tool`.
- The remote tool list is what it was: `ax_cache_status`, which AX Admin's Stats page needs, stays listed there, and the recorded lists of the existing tests are unchanged.

Each guard was removed once to see its test fail, then put back: the remote refusal in `unwrap`, the stripping of private keys, the remote `ax_cache_status` entry, the per-connection setting in the daemon, the remote exception to lean, and the catalog `ax_tool` lists by. Every removal failed at least one test.

## Decisions taken for the owner

| Question | Decision | Why |
|---|---|---|
| Decision 3: does the lean catalog become the default? | No: opt-in, as proposed. | The replay that decides it was not run. |
| Is `ax_tool` only in the lean catalog? | In every catalog. | Twelve tools leave the default list; without it a client that only calls listed tools loses them. |
| Do the short forms change the default catalog? | No, lean only. | Otherwise lean and the default would be the same list and decision 3 would be taken by this change. |
| "Keeps its required arguments": which are those? | The arguments of the tool's ordinary use. | None of the eight has a formally required argument; see the table above for what the letter of the sentence costs. |
| Reach 12,000 by giving up more? | No. | Each way to get there removes something an ordinary turn uses. The figure and the ways are above. |
| One catalog per daemon, or per client? | Per client. | Found broken in the built server; see above. |
| Do the IDE rule files change? | No. Only the MCP server instructions, by two sentences, and one reply that names `ax_cache_status`. | The rule files name no tool that left the list. |

## Checks that were run

All after the last change to the code, in the sandbox, release build.

- `cargo fmt --all --check` and `cargo clippy -p ax-mcp -p ax-cli -p ax-usage --release --all-targets -- -D warnings`: clean.
- `cargo test -p ax-mcp --release`: 914 passed, 0 failed, in the library (641) and all 40 integration programs, among them `catalog_payload_size`, `remote_admin` (51), `remote_mcp` and `remote_modern`. 35 of the tests are new.
- `cargo test -p ax-usage --release`: 941 passed, 0 failed.
- `cargo test -p ax-cli --release`: 498 passed, 1 failed. The failure is `uninit_confirm` test `a_hook_that_cannot_be_cleaned_keeps_the_ax_directory`: it expects a read-only file to refuse a write, and the sandbox runs as root. `daemon_lifecycle`, which runs the real daemon and proxy, passes (4).
- `cargo test -p ax-admin --release`: 136 passed, 0 failed. AX Admin reads a server's tool list, and the list of a remote server is unchanged.
- AX Admin interface unit tests (`npm test` in `crates/ax-admin/web-ui`): 1,138 passed.
- Site tests (`npm test` in `site`): 163 passed, 0 failed, 2 skipped because they need PowerShell. They include the check that every picture a page shows exists and that every generated terminal picture is shown.
- The end-to-end run of "Found by running the built server", with the final binary.
- Three terminal pictures retaken from the final binary with the docs' own script on its sample project: `cli-tool-list.png`, `cli-help-tool.png` and the new `cli-tool-by-name.png`. Each was looked at.

Not run: the site build, the AX Admin story, and the tests of crates this change does not touch.

## Not built or not shown

- **Graph calls per turn on a replay.** The measure the spec sets for this phase. It needs real sessions, old build against new, with the default and the lean list. Until then lean stays opt-in.
- **That agents use `ax_tool` well.** That an agent asks it for the list when a tool is not there, and calls a tool through it, is not shown. The tests show the tool works, not that a model reaches for it.
- **The default list changes for every agent at merge.** The twelve reports are no longer listed. An agent reaches them through `ax_tool`, the CLI or `AX_MCP_TOOLS`. The effect on real sessions is not measured.
- **Clients that do not go through the stdio proxy** get the daemon's own setting, as before.
- **The lean list in an agent.** No agent session was run with `AX_MCP_TOOLS=lean`.
