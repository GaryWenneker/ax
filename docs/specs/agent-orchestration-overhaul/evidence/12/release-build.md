# Release build after phase 12

The owner said yes to a release build after phase 12 (2026-12-07). It is a local build in the cloud container: nothing was published, uploaded or deployed.

- Commit: `b481de38`.
- Commands (the project's release build for slim ax):
  ```bash
  slim/build.sh native
  CARGO_TARGET_DIR=target-slim cargo build --locked --release -p ax-admin
  ```
  `AX_SKIP_WEB_BUILD` was set, so `ax-admin` embeds the `web-ui/dist` that the final gate run's `vite build` wrote; the web-ui source has not changed since.
- Result, Linux x86_64:

| File | Size | SHA-256 | Version |
|---|---|---|---|
| `slim/dist/ax-linux-x86_64` | 46,662,480 bytes | `ea5c1da0bf53c1c4e627bc9524036c4243fa715c263ed620d85defcb62ad3ced` | `ax 2026.3.0 (headless)` |
| `target-slim/release/ax-admin` | 15,103,344 bytes | `ffed13ff8ca8730e5e0c952d4d722ebf9a59316fbefb3f1930f7e0f8480a6cc2` | `ax-admin 2026.3.0` |

- Check: `lifecycle.sh --ax slim/dist/ax-linux-x86_64` passed 9 of 9 steps on the release binary ([lifecycle-release.log](lifecycle-release.log)).
- Both binaries and `target-slim` were deleted afterwards, as the build rule asks; nothing of them is in the repository. A macOS or Windows release binary was not built (`native` builds only this machine's system).
