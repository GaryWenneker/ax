# MCP dual-era protocol support (2026-07-28 + legacy)

Status: **DRAFT**, not approved. Written 2026-12-04 from the plan in this chat. Capturing it here does not mean it is approved. Implementation starts after the user approves.

Goal: the ax MCP server (local stdio and remote Streamable HTTP) serves the latest MCP specification, 2026-07-28, to modern clients. It keeps serving the stable legacy specifications to clients that still use the `initialize` handshake. It uses the dual-era model from the 2026-07-28 spec ("Versioning and Compatibility").

References:
- https://modelcontextprotocol.io/specification/2026-07-28/changelog
- https://modelcontextprotocol.io/specification/2026-07-28/basic/lifecycle
- https://modelcontextprotocol.io/specification/2026-07-28/basic/transports
- https://modelcontextprotocol.io/specification/2026-07-28/server/discover

## Current state

- `crates/ax-mcp/src/server.rs:152`: local versions `2025-11-25`, `2025-06-18`, `2025-03-26`, `2024-11-05`. Only `initialize` is supported.
- `crates/ax-mcp/src/remote/server.rs:37`: a separate remote list (`2025-11-25`, `2025-06-18`, `2025-03-26`). Every non-`initialize` request requires `Mcp-Session-Id` (`remote/server.rs:2487`) and a matching `MCP-Protocol-Version`. Only `ping`, `tools/list` and `tools/call` are answered.
- `crates/ax-mcp/src/proxy_pump.rs`: records `initialize` and `notifications/initialized` and replays them on reconnect.
- `crates/ax-admin/src/mcp.rs:20`: an MCP client with its own pinned version list.

## API gates

Scope: the MCP protocol surface of `ax-mcp` (stdio and remote HTTP). The tool set and tool arguments do not change.

- Boring: there are no new tools. One new protocol method, `server/discover`, is required by the spec.
- Compatibility: legacy clients (2025-11-25, 2025-06-18, 2025-03-26) see no change in behavior. `2024-11-05` is dropped on purpose (see Behavior 12).
- Authentication and authorization: remote bearer auth, principal and project checks apply to modern requests exactly as they do to legacy ones. Removing the MCP session does not widen access.
- Idempotency: modern requests are stateless. The ax chat `session` tool argument (from preflight) is an ax concept, not an MCP session, and is unaffected.
- Blast radius: remote engine lifetime changes for modern clients. Engines are keyed by principal and project rather than by MCP session id. Existing session limits (`session_room`) keep applying to legacy sessions. Modern engines get a separate bounded cache with the same TTL and a per-principal rate limit (Behavior 17).
- No leakage: `server/discover` returns only what `initialize` returns today (server info, capabilities, instructions).

## Design

1. **Single version registry**: a new module, `crates/ax-mcp/src/protocol.rs`.
   - It defines `enum Era { Legacy, Modern }` and `SUPPORTED: &[SpecVersion { id, era }]`, ordered newest first.
   - It has helpers `latest(Era)`, `is_supported(id)` and `supported_ids()`.
   - It defines the error codes from 2026-07-28 as constants: `UNSUPPORTED_PROTOCOL_VERSION = -32022`, `HEADER_MISMATCH = -32020`, `MISSING_REQUIRED_CLIENT_CAPABILITY = -32021`.
   - `server.rs`, `remote/server.rs` and `ax-admin` use this registry. No other version list remains.
2. **Era detection on every request**, in this order:
   - Modern: `params._meta["io.modelcontextprotocol/protocolVersion"]` is present.
   - Legacy: the method is `initialize`, or a legacy `Mcp-Session-Id` (remote) or a completed handshake (stdio) exists.
   - Otherwise the server returns a modern error. On the remote server this is `-32022` with HTTP 400, so that dual-era clients recognize a modern server and do not fall back.
3. **Modern request path**: stateless.
   - The server validates the version against the Modern entries of `SUPPORTED`.
   - It reads client info and capabilities from `_meta` on each request and does not rely on stored state.
   - Every result carries `resultType: "complete"`.
4. **Legacy path**: today's code, unchanged. `initialize` negotiates only among Legacy entries.
5. **Deferred**: MRTR (`input_required`), `subscriptions/listen`, extensions and tasks. ax offers only tools and sends no server-initiated requests. The server declares no `extensions` and reports no `subscriptions` capability. This needs a follow-up spec once ax needs any of them.

## Behaviors

1. A local stdio request `tools/list` with `params._meta["io.modelcontextprotocol/protocolVersion"] = "2026-07-28"` and `clientCapabilities = {}`, sent with no prior `initialize`, returns the tool list. The result has `resultType: "complete"`, `ttlMs` and `cacheScope`.
2. `server/discover` (stdio and remote) returns:
   - `resultType: "complete"`
   - `supportedVersions` equal to every id in `SUPPORTED` (modern and legacy), newest first
   - `capabilities: { "tools": {} }`, with no `extensions` key
   - `_meta["io.modelcontextprotocol/serverInfo"]` with name `ax` and the crate version
   - `instructions` identical to what `initialize` returns for the same project
   - `ttlMs` and `cacheScope`
3. A modern request whose `_meta` protocolVersion is `1900-01-01` returns error `-32022` with `data: { "supported": [...all SUPPORTED ids...], "requested": "1900-01-01" }`. On the remote server this is HTTP 400.
4. A remote modern `POST` with `MCP-Protocol-Version: 2026-07-28`, `Mcp-Method: tools/call`, `Mcp-Name: <tool>` and matching `_meta`, and with no `Mcp-Session-Id`, runs the tool under the caller's principal and project permissions. No `Mcp-Session-Id` header is set on the response.
5. A remote modern request whose `MCP-Protocol-Version` or `Mcp-Method` header disagrees with the body returns HTTP 400, error `-32020`.
6. A remote modern request that is missing `Mcp-Method`, or missing `Mcp-Name` on `tools/call`, returns HTTP 400 with a modern JSON-RPC error.
7. A remote modern request that carries a stale or unknown `Mcp-Session-Id` header is served normally. The header is ignored.
8. Remote `GET` and `DELETE` on the MCP endpoint with modern headers return 405. Legacy session `DELETE` keeps today's behavior.
9. A legacy client that sends `initialize` with `protocolVersion: "2025-11-25"` gets `2025-11-25` back, an `Mcp-Session-Id` (remote), and the same `tools/list` and `tools/call` behavior as today. `ping` still works for legacy sessions.
10. A legacy `initialize` that requests `2026-07-28`, or an unknown version, is answered with the latest Legacy version, `2025-11-25`. A modern-only version is never negotiated through `initialize`.
11. A remote request with no `_meta` protocolVersion, not `initialize`, and no `Mcp-Session-Id` returns HTTP 400 with error `-32022` listing `supported`. Today it returns the plain-text "Mcp-Session-Id is required".
12. `2024-11-05` is not in `SUPPORTED`. A stdio `initialize` that requests it is answered with `2025-11-25`.
13. Over stdio, the proxy (`proxy_pump.rs`) forwards modern requests after a reconnect without sending a handshake. Legacy replay of `initialize` and `notifications/initialized` is unchanged.
14. `ax-admin`'s MCP client imports its version list from the shared registry. Its connection test against a legacy-only server still succeeds.
15. A scheduled CI workflow lists the dated spec folders under `schema/` in `modelcontextprotocol/modelcontextprotocol`. When the newest one is not in `SUPPORTED`, it opens one tracking issue naming the missing version, or updates the existing issue. It does not fail the build.
16. `SUPPORTED` records a `sunset` date of `2027-07-28` for `2025-06-18` and `2025-03-26`. A unit test fails once the current date is past an entry's sunset while that entry is still in the list, so the removal cannot be forgotten.
17. Remote modern engines live in their own cache, bounded per principal and project, with the legacy session TTL. A principal that exceeds the modern request rate limit gets HTTP 429. The legacy `session_room` cap is unaffected by modern traffic.

## Tests

- A protocol matrix test runs over every entry in `SUPPORTED`. It sends a modern stateless request for Modern entries and `initialize` followed by `tools/call` for Legacy entries, on both stdio (`crates/ax-mcp/src/server.rs` tests) and remote (`crates/ax-mcp/tests/remote_mcp.rs`).
- Unit tests in `protocol.rs` cover era detection and version validation.
- The existing assertions that `2025-11-25` is the default (`remote_mcp.rs:102`, `remote_mcp.rs:541`, `ax-admin/tests/admin.rs:467`) are updated to state the era they test. They are not deleted.
- `crates/ax-cli/tests/daemon_lifecycle.rs:229` sends `2024-11-05`. It is updated to expect `2025-11-25` (Behavior 12).

## Must keep

- Remote bearer auth, the principal and project checks, `can_write` and `can_admin` gating, and the remote tool allowlist.
- Legacy session limits and TTL.
- Server icons and `instructions` content.
- The ax chat `session` argument semantics and preflight behavior.

## Decisions (user, 2026-12-04)

1. **Legacy span:** keep `2025-11-25`, `2025-06-18` and `2025-03-26`. Remove `2025-06-18` and `2025-03-26` after the deprecation window ends on 2027-07-28 (see Behavior 16). `2024-11-05` is dropped now.
2. **CI check (Behavior 15):** open or update a single tracking issue. Do not fail the build.
3. **Remote modern cap:** modern engines get their own bounded cache per principal and project, with the legacy TTL and a per-principal request rate limit. The legacy session cap is unchanged.
4. **Deferred features:** MRTR, `subscriptions/listen` and extensions get a follow-up spec only when a feature needs them. Before that spec, confirm the MRTR field shapes and the stdio fallback details against the 2026-07-28 schema.

These answers settle the open questions. They do not approve the spec.
