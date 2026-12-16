# Headless ax (the slim build)

Headless ax is ax going forward: the CLI and the MCP server, without a
built-in interface. It runs on Linux, macOS and Windows, in WSL2, and in
sandboxes and containers (Vercel Sandbox, Azure Container Apps, CI runners). It
is not a fork: it is `crates/ax-cli` built with
`--no-default-features --features "minimal-grammars mimalloc replication orchestration intelligence admin semantic answer"` and the
size-focused `release-slim` profile. The full ax distribution is unchanged and
is being phased out.

| System | Release asset | How |
|---|---|---|
| Linux x86_64 / arm64 | `ax-slim-linux-x64.tar.gz`, `ax-slim-linux-arm64.tar.gz` (static musl) | `install-slim.sh` |
| WSL2 on Windows | the Linux assets | `install-slim.sh` inside the distribution |
| macOS Apple silicon / Intel | `ax-slim-darwin-arm64.tar.gz`, `ax-slim-darwin-x64.tar.gz` | `install-slim.sh` |
| Windows x64 / arm64 | `ax-slim-win32-x64.zip`, `ax-slim-win32-arm64.zip` | `install-slim.ps1` |
| Containers | `ghcr.io/garywenneker/ax-slim` images, `linux/amd64` and `linux/arm64` | `docker run` / `podman run` |

## Install

Releases from v10.1.1 on publish `ax-slim-linux-x64.tar.gz` and
`ax-slim-linux-arm64.tar.gz`; releases from v10.1.3 add
`ax-slim-darwin-arm64.tar.gz`, `ax-slim-darwin-x64.tar.gz`,
`ax-slim-win32-x64.zip` and `ax-slim-win32-arm64.zip` (all in `SHA256SUMS`). Every release also publishes the images
`ghcr.io/garywenneker/ax-slim:<version>` (distroless) and
`ghcr.io/garywenneker/ax-slim:<version>-ubuntu` (with `git` and
`ax-index-repo`) and `ghcr.io/garywenneker/ax-slim:<version>-server` (the same
with `ax-serve-repo` as entry point), for `linux/amd64` and `linux/arm64`. The
newest release is also tagged `latest`, `latest-ubuntu` and `latest-server`.

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

`install-slim.sh` (repository root, served from the website) runs on Linux,
in WSL2 and on macOS. It resolves the newest release that has the asset for the
host's system and CPU through the GitHub API, verifies the checksum and installs
one binary to `/usr/local/bin` (root) or `~/.local/bin`. It works with curl or
wget and needs `tar` and `sha256sum` (or `shasum`). Options: `--version`,
`--bin-dir`, `--force` (replace a full ax) and `--uninstall`.

- A download that does not run on the host is not installed; an existing `ax`
  stays in place.
- When another `ax` comes first on `PATH` (a full ax from `install.sh` or
  Homebrew), the installer names it.
- WSL: the installer installs the Linux binary and reminds you to keep projects
  on the Linux filesystem, not under `/mnt/c`. WSL 1 gets a warning; only WSL2
  is supported.
- macOS: a shell under Rosetta on Apple silicon gets the arm64 binary.
  `~/.local/bin` is not on the default `PATH`; add it to `~/.zprofile` or
  install with `sudo` to `/usr/local/bin`.
- Any other system (Git Bash, MSYS, Cygwin) is refused with a pointer to
  `install-slim.ps1` and to WSL2.

On Windows, `install-slim.ps1` (PowerShell) does the same: `irm
https://getax.wenneker.io/install-slim.ps1 | iex`. It installs
`%LOCALAPPDATA%\ax-slim\bin\ax.exe`, adds that folder to the user `PATH`,
and replaces an `ax.exe` that is running by renaming it aside. An upgrade
keeps the program it replaces as `bin\ax.exe.previous`; `-Rollback` (or
`$env:AX_ROLLBACK = '1'` before `irm … | iex`) swaps the two, for when Windows
refuses the new program after its first start. Options: `-Version`,
`-Uninstall`, `-Rollback`, `AX_SLIM_INSTALL_DIR`.

`scripts/test-install-slim.sh [AX_BINARY]` checks the shell installer against a
local release directory, with a stand-in `uname` for each system, and
`scripts/test-install-slim-ps1.sh [AX_BINARY]` checks the PowerShell installer
under PowerShell 7 (not its `PATH` change, which is Windows-only). CI runs both
on Linux and macOS, and checks that the headless feature set compiles on Linux,
macOS and Windows.

The Release workflow builds the Linux binaries natively on x64 and arm64
runners (`build-slim`) and pushes the images from those same binaries
(`publish-slim-image`, `slim/Dockerfile.release`). `build-slim-macos` builds
both macOS targets on a macOS runner, and `build-slim-windows` both Windows
targets on a Windows runner, with the same features and profile.

## What is in it

| Included | Left out |
|---|---|
| CLI: `init`, `index`, `sync`, `watch`, `status`, `query`, `explore`, `node`, `callers`, `impact`, `report`, `insights`, … | `ax web` and `ax share` (embedded Command Center and its web assets) |
| MCP over stdio (`ax serve --mcp`) and `ax mcp remote serve` (HTTP) | `ax desktop` (native wgpu/egui client) |
| Policy, skills, specs, memory vault, sessions, `preflight` | `ax ship --watch` (dashboard) |
| `ax admin`: the ax-admin interface for a remote Ax, served by ax itself | |
| `ax ship --evaluate` / `--ci`, `diff`, `affected` (need `git` on `PATH`) | `ax upgrade` and the update notice (rebuild the image instead) |
| Neural ranking (pure-Rust runtime, no ONNX) | `ax server …` (standalone knowledge node; it lives in ax-web) |

`web`, `share`, `desktop`, `ship --watch` and `upgrade` still parse and exit 1
with a message that they are not included in this build. `ax server` is
removed entirely, so the CLI reports it as an unknown subcommand.

### Languages

`minimal-grammars` links only the core tree-sitter grammars: Rust, Python, Go,
Java, JavaScript/JSX, TypeScript/TSX, C, PHP, Ruby, Lua, YAML, XML, Vue,
Svelte, Astro, Properties, Liquid and Twig. Kotlin, C#, C++, Swift, Dart,
Scala, Luau, Objective-C, R, Razor and Pascal files are still listed as files,
but get no symbols or call edges. Those grammars are about 40 MB of parse
tables. To keep every language, build without the feature:

```bash
AX_FEATURES="mimalloc replication" slim/build.sh
```

### Cargo features

`web`, `desktop`, `self-update`, `orchestration` and `admin` are on by default in
`crates/ax-cli/Cargo.toml`; the slim build turns them off and turns on the last five:

| Feature | Controls |
|---|---|
| `web` | `ax-web` dependency: `web`, `share`, `ship --watch`. Switches `replication` on |
| `desktop` | `ax-desktop-client` dependency: `ax desktop` |
| `self-update` | `ax upgrade` and the post-command update check |
| `minimal-grammars` | links only the core grammars listed above |
| `mimalloc` | uses mimalloc as the global allocator instead of the platform malloc |
| `replication` | `ax server`, the `ax_replication` tool of `ax mcp remote serve`, and starting a saved replication service again when MCP starts |
| `orchestration` | agent orchestration: `ax agent` definitions and runs, `ax schedule`, `ax run`, `ax event`, `ax workflow`, `ax audit`, `ax vendor`, `ax worker`, the `ax_orchestration` tool and the orchestration service of `ax mcp remote serve` and `ax server`. Without it no orchestration crate is linked and ax-admin says the module is not built in |
| `admin` | `ax admin`: the ax-admin interface (`crates/ax-admin`) served by ax itself, with the same saved connections and key store as the separate `ax-admin` program. It adds the server only (about 0.4 MB); the pages are not in the binary. `ax admin` downloads them on first start as the release asset `ax-admin-ui.tar.gz` and serves them only when their SHA-256 is the `AX_ADMIN_UI_SHA256` the binary was built with. A build without that variable downloads nothing and needs `AX_ADMIN_UI_DIR` |

## Size

Measured from one build of this checkout (ax 10.1.0), sizes in bytes:

| Binary | Build | Size |
|---|---|---|
| Full ax, macOS arm64 | `cargo build --release -p ax-cli` | 161,708,128 |
| Headless features only, macOS arm64 | `cargo build --release -p ax-cli --no-default-features` | 110,418,256 |
| Headless, `release-slim`, all grammars, macOS arm64 | `cargo build --profile release-slim -p ax-cli --no-default-features` | 71,266,960 |
| Headless, `release-slim`, `minimal-grammars`, macOS arm64 | `cargo build --profile release-slim -p ax-cli --no-default-features --features minimal-grammars` | 31,157,520 |
| **Same plus `mimalloc` (the slim default), macOS arm64** | `… --features "minimal-grammars mimalloc"` | **31,277,024** (5.2× smaller) |
| Slim default, Linux arm64, static musl, thin LTO | `AX_LTO=thin slim/build.sh` | 36,047,056 |
| Slim default, Linux x86_64, static-pie musl, thin LTO | `AX_LTO=thin slim/build.sh linux/amd64` | 41,336,176 |
| Release v10.1.1 `ax-slim-linux-arm64` (fat LTO, CI) | Release workflow `build-slim` | 33,163,280 |
| Release v10.1.1 `ax-slim-linux-x64` (fat LTO, CI) | Release workflow `build-slim` | 37,821,680 |
| Distroless image (`runtime` target) | `docker build -f slim/Dockerfile --build-arg AX_LTO=thin .` | 39.1 MB |
| Ubuntu 26.04 image with `git` (`ubuntu` target) | `--target ubuntu` | 268.4 MB |

`release-slim` (workspace `Cargo.toml`) is `opt-level = "s"`, fat LTO,
`codegen-units = 1`, `panic = "abort"` and stripped symbols.

## Speed

Benchmark: `ax index . --force` on a copy of this repository's `crates/`
(625 Rust files, about 98,000 references to resolve), median of three runs.
Wall, user and system seconds from `/usr/bin/time`.

| Binary (macOS arm64, 14 cores) | Wall | User | Sys |
|---|---|---|---|
| Full ax, `--release` (`opt-level = 3`) | 20.4 | 11.1 | 15.4 |
| Slim, `release-slim` (`opt-level = "s"`) | 20.6 | 11.3 | 15.5 |
| Slim plus `mimalloc` (the slim default) | 20.3 | 11.0 | 15.3 |
| Slim with `opt-level = "z"` | 23.0 | 14.5 | 15.5 |

The measurements above are for ax 10.1.1. After 10.1.1, reference resolution
no longer commits once per reference and no longer queries SQLite for every
lookup. The same benchmark (660 indexed files, slim default, macOS arm64,
median of three; edge, node and unresolved rows identical to 10.1.1):

| Change | Wall | User | Sys | Peak RSS |
|---|---|---|---|---|
| ax 10.1.1 | 20.6 | 11.3 | 15.2 | 224 MB |
| Resolved references deleted in one transaction | 17.4 | 10.3 | 12.9 | |
| Resolved edges written in one transaction | 14.3 | 9.4 | 10.6 | |
| Node lookups memoized during resolution | **7.0** | 4.3 | 3.7 | 266 MB |

A one-file `ax sync` stays at 0.5 s. With an MCP server attached, the WAL
left after a full index went from 13.8 MB to 0.75 MB (`wal_checkpoint(TRUNCATE)`
without waiting, `journal_size_limit` 64 MB). These changes are in shared
crates, so the full build gets them too. The Linux container numbers below
are from 10.1.1 and were not re-measured.

| Binary (Linux arm64 static musl, 4 vCPU container, project on the container's own disk) | Wall | User | Sys |
|---|---|---|---|
| Slim, musl malloc | 36.8 | 21.4 | 15.6 |
| Slim plus `mimalloc` (the slim default) | 35.6 | 18.9 | 16.4 |

Where the earlier gap came from: before this change, the same index took
66 s with the full build, 78 s with `"s"` and 143 s with `"z"`. A profile
(`sample` on macOS) showed most CPU time in regex compilation: the Laravel
resolver in `ax-resolution` compiled two regexes for every reference it
checked, in every project. Regex compilation is CPU-heavy and sensitive to the
optimisation level, which is why `"s"` and `"z"` fell behind. Those regexes are
now compiled once, which makes every build faster, the full one included.

In 10.1.1, what was left was mostly reference resolution, which spent its
time in SQLite (system time above user time; `pwrite`, `fsync` and `pread`
led the profile): one commit and several queries per reference. That is the
part the table above removes.
Measured and not taken, because they did not pay off:

- `opt-level = 3` for the C libraries (SQLite, sqlite-vec, tree-sitter,
  zstd): 20.5 s, +0.8 MB.
- The same plus `ax-resolution`, `ax-db`, `ax-extraction`, `ax-graph`, sqlx
  and `regex-automata`: 20.3 s, +1.3 MB.
- `opt-level = 3` for everything: 20.3 s, +7.2 MB.
- `opt-level = "z"`: 4.4 MB smaller but 13% slower (more user CPU in parsing).

`mimalloc` saves 12% user CPU in the musl container at a cost of 0.1 MB.
On macOS the system allocator is already fast, so it makes no difference
there.

On a bind mount from macOS into the Podman VM, the same index took 124 s
with either allocator: SQLite's `fsync` on the shared folder dominates. Keep
the project (or at least `.ax/`) on the container's own disk or a volume.

The x86_64 build targets the baseline `x86-64` CPU. Raising it (for example
`-C target-cpu=x86-64-v3`) would only speed up CPU-bound parts, which are now
a minority of indexing time, and would make the binary crash with an illegal
instruction on hosts without AVX2. It was not measured, because the x86_64
build here runs under emulation.

## Concurrency

Several ax processes can share one project's `.ax/`: an indexer, `ax sync`,
the MCP server, the watcher and CLI queries. Writers take `.ax/ax.lock`, an
advisory `flock` on a file that is never deleted, so the kernel releases it
when a process dies (also after `kill -9` or a stopped container) and a
leftover file never blocks anyone. Readers use SQLite's WAL and do not wait
for writers. `scripts/slim-concurrency.sh [AX_BINARY] PROJECT_DIR` checks this
across processes: reads during an index, a second writer waiting for the
first, and a new writer right after `kill -9`.

Keep `.ax/` on a local disk or a container volume. SQLite's WAL needs shared
memory and working file locks, which network filesystems (Azure Files/SMB,
NFS) do not reliably provide.

## Memory

Fat LTO needs about 6 GB of memory for the final link. In a smaller container
VM, pass `AX_LTO=thin`; the Linux numbers above were built that way.

## Build

For the machine you are on (macOS, Linux or WSL2) with Rust installed, copied
to `slim/dist/ax-<system>-<arch>`. On macOS this is the only way to build a
macOS binary:

```bash
slim/build.sh native
```

Static Linux binary through a container (Docker with BuildKit, or Podman),
copied to `slim/dist/ax-linux-<arch>`:

```bash
slim/build.sh
```

```bash
slim/build.sh linux/amd64
```

The second form builds x86_64 on an arm64 machine through emulation, which is
slow; on an x86_64 host or CI runner the first form already produces x86_64.

Container image (default runtime: distroless static, non-root, no shell),
tagged with the commit:

```bash
docker build -f slim/Dockerfile -t "ax-slim:$(git rev-parse --short HEAD)" .
```

Runtime with a shell and `git` (Ubuntu 26.04), needed for `diff`, `affected`
and `ship`:

```bash
docker build -f slim/Dockerfile --target ubuntu -t "ax-slim:$(git rev-parse --short HEAD)-ubuntu" .
```

`slim/build.sh native` runs this cargo command (`AX_FEATURES` and `AX_LTO`
apply to it as well):

```bash
cargo build --locked -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication orchestration intelligence admin semantic answer" --profile release-slim
```

On Linux that binary links glibc dynamically. For a static binary add
`--target x86_64-unknown-linux-musl` (or `aarch64-unknown-linux-musl`) after
`rustup target add`, with a musl C toolchain and the `CFLAGS` from the
Dockerfile (sqlite-vec uses BSD integer type names that musl lacks).

## Run

The images run as a non-root user (uid 65532 in distroless). A bind-mounted
checkout must be writable by the container user, so on Linux with Docker run
as your own uid and point `HOME` at a writable directory:

```bash
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD:/workspace" "ax-slim:$(git rev-parse --short HEAD)" init
```

```bash
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD:/workspace" "ax-slim:$(git rev-parse --short HEAD)" query "where is the config loaded"
```

MCP over stdio for an agent that launches ax itself (the image's default command):

```bash
docker run --rm -i --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD:/workspace" "ax-slim:$(git rev-parse --short HEAD)"
```

The index lives in `<project>/.ax/`; user-level state (memories, settings)
goes to `$HOME/.ax`. Mount a volume at `HOME` to keep it between runs.

### Vercel Sandbox

A sandbox is a Linux microVM (Ubuntu 26.04), so the static binary runs
directly; no image is needed. With the `sandbox` CLI (`npm i -g sandbox`,
then `sandbox login`):

```bash
sandbox create --name ax-test --timeout 30m
```

```bash
sandbox exec --sudo ax-test -- sh -c "curl -fsSL https://getax.wenneker.io/install-slim.sh | sh"
```

```bash
sandbox exec ax-test -- git clone --depth 1 https://github.com/<owner>/<repo> /vercel/proj
```

```bash
sandbox exec -w /vercel/proj ax-test -- bash -c "time ax init . && ax status"
```

Point the agent's MCP configuration at `ax serve --mcp` (stdio), started in
the project directory. `sandbox remove ax-test` deletes the sandbox. The guide
on the website (Guides → Headless ax) has the full walkthrough,
including an MCP check and the SDK call.

### Hosted remote MCP server (Azure, Render, Koyeb)

`ax-serve-repo` (`slim/ax-serve-repo.sh`, the entry point of the `-server`
image and also in `-ubuntu`) fetches
`AX_REPO_URL` (at `AX_REPO_REF`, the default branch otherwise), runs `ax init`, writes a remote configuration that grants
`AX_API_KEY` (stored only as its SHA-256) and runs
`ax mcp remote serve --bind 0.0.0.0 --port $PORT`. Clients connect to
`https://<service>/projects/project/mcp` with `Authorization: Bearer <key>`.
The public URL comes from `AX_PUBLIC_URL` or is detected on Render, Koyeb,
Railway and Azure Container Apps. An existing checkout in `AX_WORKDIR` is
fetched again on every start, so a restart picks up new commits and a changed
`AX_REPO_REF`. When that fetch fails (a network error, a GitHub outage, an
expired token) the existing checkout is served as it is and a warning names its
commit; only a start without a checkout fails. `ax-index-repo` fails the job
instead. A token in `AX_REPO_URL` is used for the fetch only; the
checkout's `origin` is stored without it. The website's guide (Deploy to the cloud) has
the buttons:

- Azure: `slim/azure/azuredeploy-server.json` (always-on Container App). Nothing
  answers `/health` until the clone and `ax init` finish; the `startupMinutes`
  parameter (5-40, default 40) is how long the startup probe waits for that.
- Render: `render.yaml` at the repository root.
- Koyeb: a deploy URL with the `-server` image and variables, with no command
  override, so the image's `ax-serve-repo` entry point runs
  (`site/src/lib/cloud-deploy.mjs`).

Build the image locally with `docker build -f slim/Dockerfile --target server .`

Locally, the same container:

```bash
docker run --rm -p 8080:8080 -e AX_REPO_URL=https://github.com/<owner>/<repo> -e AX_API_KEY="$(openssl rand -hex 32)" -e AX_PUBLIC_URL=https://ax.example.com ghcr.io/garywenneker/ax-slim:latest-server
```

### Azure Container Apps

**One click:** the website's guide (Guides → Headless ax) has a
*Deploy to Azure* button. It opens `slim/azure/azuredeploy.json` in the Azure
portal; the site serves a copy at `/deploy/azure-slim.json` whose `axVersion`
default is the newest release (`site/scripts/write-azure-template.mjs`, run by
`npm run build`). The template creates a Log Analytics workspace, a Container
Apps environment and the same manual job as the script below; it does not start
a run. The same template from the CLI:

```bash
az deployment group create --resource-group my-rg --template-file slim/azure/azuredeploy.json --parameters repoUrl=https://github.com/<owner>/<repo>
```

**Script:**
`slim/azure/create-job.sh` creates (or updates) a manual job from the
`-ubuntu` image. The job runs `ax-index-repo` (`slim/ax-index-repo.sh`), which
clones `AX_REPO_URL`, runs `ax init` and then `AX_JOB_COMMAND`. The repository
URL is stored as a job secret and reaches `az` through a private temporary file,
not its command line. For a URL with a token, set `AX_REPO_URL` instead of
`--repo` so the token stays out of the process list and shell history.

```bash
slim/azure/create-job.sh --resource-group my-rg --environment my-env --location westeurope --repo https://github.com/<owner>/<repo> --version <version> --start
```

```bash
az containerapp job logs show --name ax-index --resource-group my-rg --container ax-index --follow
```

## Interface

Headless ax has no `ax web`. `ax-admin` is a separate application with the
Command Center look that connects to `ax mcp remote serve` and to nothing else.
It runs on your own computer, has its own installer and needs no `ax` there:

```bash
curl -fsSL https://getax.wenneker.io/install-admin.sh | sh
```

Index, sync, policy reload, the file list, usage reports and the MCP call log
are offered to a credential with the admin grant. `ax mcp remote key --config
<remote configuration>` creates such a key, adds its hash to the configuration
and prints the token for `ax-admin`. By hand it is `"admin": true` on an API key
in the remote MCP configuration (the key also needs `"write": true`). The guide
on the website (Guides → Remote admin) covers connecting and the pages.

The headless ax serves the same interface itself with `ax admin` (the `admin`
feature): same pages, same saved connections (`~/.ax-admin`, `AX_ADMIN_HOME`)
and the same key store. It is for a computer that may run `ax` and refuses a
separate program, such as a managed Windows computer. `ax admin --port 0
--no-open` picks a free port and prints the address; `ax admin connections`
lists the saved connections.

The binary holds the server, not the pages, so it stays small. On first start
`ax admin` downloads `ax-admin-ui.tar.gz` of its own version from the GitHub
release into `~/.ax-admin/ui/<version>/` and serves it only when its SHA-256 is
the one the binary was built with (`AX_ADMIN_UI_SHA256`; `ax admin version`
prints it). `AX_ADMIN_UI_DIR=<folder>` serves an unpacked copy instead and
downloads nothing; `AX_ADMIN_UI_URL` names another address for the same file.

The Release workflow builds the archive once (`scripts/package-admin-ui.sh`,
reproducible), builds every headless binary with its hash, and publishes that
file. `scripts/check-admin-ui.sh <ax> <ax-admin-ui.tar.gz>` checks that a built
ax has that hash, downloads and serves the archive from a local test server,
and starts again from the kept copy without a network; the workflow runs it on
every headless binary it can start, and `--pin-only` on the others. For a
local build:

```sh
(cd crates/ax-admin/web-ui && npm ci && npm run build)
AX_ADMIN_UI_SHA256="$(bash scripts/package-admin-ui.sh | tail -n 1)" slim/build.sh native
```

## Limits

- `ax mcp remote serve` binds to `127.0.0.1` unless you pass `--bind`. It
  serves plain HTTP, so use `--bind 0.0.0.0` only behind an HTTPS ingress or
  proxy (as `ax-serve-repo` does).
- GHCR packages can start out private on their first publish. If Azure cannot
  pull `ghcr.io/garywenneker/ax-slim`, set the package to public in its GitHub
  package settings (or give the job registry credentials).
- `panic = "abort"`: a panic in a background task ends the process instead of
  being contained. Run long-lived servers under a restart policy.
- `jsonwebtoken`/`octocrab` still bring in `aws-lc-rs` next to `ring` (two
  crypto backends, about 3 MB). Unifying them would change the full build, so
  it is left as is here.
