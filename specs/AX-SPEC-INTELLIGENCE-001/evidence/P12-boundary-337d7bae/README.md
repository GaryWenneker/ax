# P12 boundary and recheck (OD-32, OD-34)

All runs used `AX_SKIP_WEB_BUILD=1`, `CARGO_INCREMENTAL=0` and an isolated HOME, and skipped the three root-only tests. From the targeted rerun on, a disk guard ran before every build (OD-34). All build output was deleted afterwards.

**First run at `f6c4ef02` (head after P12-C02).** No compile errors.
- Both clippy runs were clean after the P12-C02 lint fixes.
- Nine tests failed because of P12 code or P12 tests (`first-run-failures.txt`). Three daemon lifecycle tests also failed, because the disk filled up during the CLI step (`No space left on device`). That led to OD-34.
- The nine failures were fixed in P12-C03 (`d1a94ba0`):
  - **REST shared chat state (F11, confirmed).** A REST call without a chat id took the engine's current chat, so an earlier REST preflight's skill cache answered "unchanged". A REST call without a chat id now gets a new chat and never moves the engine's current chat.
  - **Idempotency replay.** A `status` read under the same Idempotency-Key was hashed as a different request and got 409. A `status` call now neither checks nor binds the key.
  - **Routing off.** The code already took the pre-P12 path. The two byte-identity tests compared a `json!` reply against the struct's field order. They now compare against `json!(today)`.
  - **Docs.** `prohibited` was added to the 403 entry of the REST status table. Two generator tests still expected text an earlier round had deliberately changed; they were updated.
  - **Test isolation.** `capabilities_cli.rs` and `parity_cli.rs` now use a temporary home.
  - **N01 and N06.** A GET of an unsupported action answers 501. The docs say that `sessionId` is not a chat alias for tools that declare it.
- A targeted rerun of every failing target passed, including the three daemon tests (`recheck-targeted-summary.txt`).

**Full recheck at `51b71204`.** Code is the same as `d1a94ba0`.

| Step | Result |
|---|---|
| fmt | exit 1, with the same 8 files that were unformatted before (`fmt-remaining-files.txt`) |
| clippy `-D warnings`, plain, 9 crates, all targets | pass |
| clippy `-D warnings`, intelligence, 9 crates, all targets | pass |
| tests: ax-capability, ax-offline, ax-memory, ax-policy, ax-knowledge, ax-training, ax-installer | 1,735 passed, 0 failed, 4 ignored |
| tests: ax-mcp with intelligence | 769 passed, 0 failed |
| tests: ax-mcp plain | 757 passed, 0 failed |
| tests: ax-cli (replication and intelligence) | 492 passed, 0 failed |
| check: slim with intelligence, slim, default | pass |
| `tools/ax_agent_e2e.py` on the debug binary | 47 of 48 at first, 48 of 48 after P12-C04 |

In total, 3,753 tests pass and none fail (`test-results.txt`, `summary.txt`).

The one end-to-end failure was in the check script itself (`e2e-first.txt`). It called `ax_callers` twice with identical arguments in the same chat, so the second call correctly got a cache hit instead of the full answer. P12-C04 (`337d7bae`) folds both expectations into one call. The run on the same binary then passed 48 of 48 (`e2e.txt`). No product code changed after the full recheck.

**Carried.**
- N07 (P4). Every REST call without a chat id registers a new chat in a set capped at 4,096 per principal and project. Heavy REST traffic without a session id could push out an MCP chat of the same principal, which would then get "Unknown chat id". MCP already registers a chat on every `ax_preflight`.
- From P12-R07: F10 (by design), the SV-F05a remainder, and the F03 test gap. The P5 items N02–N05 also carry over.
