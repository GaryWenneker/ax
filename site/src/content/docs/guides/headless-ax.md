---
title: Headless ax
description: Install or build headless ax, the CLI and MCP server without a built-in interface, on Linux, macOS, Windows and WSL2, and in sandboxes and containers.
---

Headless ax is ax: the CLI and the MCP server, without a built-in interface. It runs on Linux, macOS and Windows, in WSL2 and in containers, including places with no screen and no browser: a server, a Vercel Sandbox, an Azure Container Apps job, a CI runner. Its interface is [ax-admin](/guides/remote-admin/): run `ax admin` on your own computer.

![ax admin --help](/screenshots/cli-help-admin.png)

:::note[The only ax that is released]
The full ax is no longer released. Headless ax is ax on Linux, macOS, Windows and WSL2 and in containers, with [ax-admin](/guides/remote-admin/) as the only visual interface. See [Headless ax and ax-admin](/guides/phase-out/).
:::

It keeps the CLI, MCP over stdio (`ax serve --mcp`), `ax mcp remote serve`, indexing, graph queries, policy, specs, sessions and the memory vault. It leaves out `ax web`, `ax share`, `ax desktop`, `ax ship --watch`, `ax upgrade` and `ax server`. The first five still parse and exit with a message that they are not part of this build; `ax server` is removed entirely.

![ax server --help](/screenshots/cli-help-server.png)

## What is in it

| Included | Left out |
|---|---|
| CLI: `init`, `index`, `sync`, `watch`, `status`, `query`, `explore`, `node`, `callers`, `impact`, `report`, `insights`, … | `ax web` and `ax share` (the built-in web interface of the full ax and its web assets) |
| MCP over stdio (`ax serve --mcp`) and `ax mcp remote serve` (HTTP) | `ax desktop` (native desktop client) |
| Policy, skills, specs, memory vault, sessions, `preflight` | `ax ship --watch` (dashboard) |
| `ax ship --evaluate` / `--ci`, `diff`, `affected` (need `git`) | `ax upgrade` and the update notice |
| Neural ranking (pure-Rust runtime) | |
| [`ax admin`](/guides/remote-admin/#ax-admin-in-headless-ax): the ax-admin interface, served by ax itself | |
| `ax server` (replication Primary or Replica) and the `ax_replication` tool | |
| Core tree-sitter languages (see [Languages](#languages)) | Grammars for Kotlin, C#, C++, Swift, Dart, Scala, Luau, Objective-C, R, Razor and Pascal |

## Size

The headless binary is about five times smaller than the full ax. Sizes in megabytes (10⁶ bytes), from the v10.1.1 release:

![install-slim.sh installing headless ax](/screenshots/cli-installer-run.png)

| Build | Size |
|---|---|
| Full ax, macOS arm64 | 161.7 MB |
| Headless, macOS arm64 (local build) | 31.3 MB |
| Headless, Linux arm64 (static) | 33.2 MB, 12.0 MB download |
| Headless, Linux x86_64 (static) | 37.8 MB, 12.9 MB download |
| Container image, distroless (`ax-slim:<version>`) | about 41 MB |
| Container image, Ubuntu 26.04 with `git` (`ax-slim:<version>-ubuntu`) | about 268 MB |

Most of the saving comes from leaving out the built-in web interface, the desktop client and the less common language grammars. Grammar parse tables make up most of a binary's data, so a headless build with every language (`AX_FEATURES="mimalloc replication" slim/build.sh`) is about 71 MB.

![Add connection with Browser sign-in: client ID, write and admin access](/screenshots/ax-admin-detail-browser-sign-in-form.png)

Indexing is as fast as with the full ax; see [Speed](#speed).

![ax mcp remote init without flags writes .ax/remote-mcp.json and prints the key once and the serve command](/screenshots/cli-remote-init-defaults.png)

## Install

One shell installer covers Linux, WSL2 and macOS; Windows has its own [PowerShell installer](#windows). Each picks the newest release that has a binary for your system and CPU, verifies the SHA-256 checksum and installs a single binary:

![Adopting a global rule whose id the project already has asks first](/screenshots/ax-admin-shared-routes-replace.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

Without curl:

![ax mcp remote serve in a folder without a configuration names the places it looked and suggests ax mcp remote init](/screenshots/cli-remote-serve-no-config.png)

```bash
wget -qO- https://getax.wenneker.io/install-slim.sh | sh
```

As root it installs to `/usr/local/bin`, otherwise to `~/.local/bin`. Options: `--version vX.Y.Z` (or `AX_VERSION`) pins a release, `--bin-dir DIR` (or `AX_BIN_DIR`) picks the directory, and `--uninstall` removes the binary. Pass them after `sh -s --`:

![ax admin in a terminal: the version, the saved connections and the options](/screenshots/cli-admin.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh -s -- --bin-dir /opt/ax/bin
```

The installer does not touch agent configuration or create an `~/.ax` install tree, and headless ax never updates itself: run the installer again to upgrade. On a machine that still runs the full ax, it replaces that ax, removes its program folders (`~/.ax/current`, `~/.ax/versions`) and runs `ax init --all`; `AX_SKIP_PROJECT_INIT=1` skips that last step. Data in `~/.ax` stays. `--uninstall --force` also removes a full ax. A download that does not run on the machine is not installed, so an existing `ax` keeps working.

![ax init --help](/screenshots/cli-help-init.png)

| System | Release asset | Released |
|---|---|---|
| Linux x86_64, and WSL2 on Windows x64 | `ax-slim-linux-x64.tar.gz` (static) | from v10.1.1 |
| Linux arm64, and WSL2 on Windows arm64 | `ax-slim-linux-arm64.tar.gz` (static) | from v10.1.1 |
| macOS, Apple silicon | `ax-slim-darwin-arm64.tar.gz` | from v10.1.3 |
| macOS, Intel | `ax-slim-darwin-x64.tar.gz` | from v10.1.3 |
| Windows x64 | `ax-slim-win32-x64.zip` | from v10.1.3 |
| Windows arm64 | `ax-slim-win32-arm64.zip` | from v10.1.3 |

After installing, connect your agent with `ax install` and set up a project with `ax init`, as in [Installation](/getting-started/installation/#2-run-ax-install).

![ax install --help](/screenshots/cli-help-install.png)

### Linux

The Linux binary is static, so it runs on any distribution, including Alpine and distroless images. Nothing else is needed; `ax diff`, `ax affected` and `ax ship` call `git`.

![ax affected](/screenshots/cli-run-affected.png)

### Windows

Run this in PowerShell:

![A workflow run on the canvas](/screenshots/ax-admin-page-agent-workflows-open.png)

```powershell
irm https://getax.wenneker.io/install-slim.ps1 | iex
```

It installs `%LOCALAPPDATA%\ax-slim\bin\ax.exe` and adds that folder to your user `PATH`; open a new terminal afterwards. Run it again to upgrade. If `ax.exe` is running at that moment, for example as an agent's MCP server, the new program is put in place and the running one keeps the old version until it restarts.

![A run open](/screenshots/ax-admin-page-agent-runs-open.png)

With options, download the script first: `.\install-slim.ps1 -Version vX.Y.Z` pins a release (or set `AX_VERSION`), `-Uninstall` removes the program and its `PATH` entry, and `AX_SLIM_INSTALL_DIR` picks another folder.

![install-slim.sh --version: one specific build](/screenshots/cli-installer-pinned.png)

An older full ax under `%LOCALAPPDATA%\ax` is replaced: the installer stops it, removes its program folders and `PATH` entries, replaces a full ax in `%USERPROFILE%\.cargo\bin`, and runs `ax init --all` (skip with `AX_SKIP_PROJECT_INIT=1`). When another `ax` still comes first on `PATH`, the installer names it.

![ax mcp remote init --help: the configuration and the first API key](/screenshots/cli-help-mcp-remote-init.png)

`ax diff`, `ax affected` and `ax ship` call `git`, so they need Git for Windows on `PATH`. The program carries no Authenticode signature; `gh attestation verify` checks that a downloaded archive was built by the Release workflow. See [Signatures and privacy](/reference/code-signing/).

![ax ship --help](/screenshots/cli-help-ship.png)

#### A managed Windows computer

On a computer with device policy (a company laptop with AppLocker or App Control for Business, attack surface reduction rules, a proxy or a restricted PowerShell), the installer is built to work without administrator rights:

![A re-run keeps the skills, rules and policy that are there](/screenshots/ax-admin-init-keep.png)

- It writes only under `%LOCALAPPDATA%\ax-slim` and to the `PATH` of your own account (`HKCU\Environment`). When policy blocks the .NET registry calls it uses `reg.exe`; when the `PATH` cannot be changed at all it says so, prints the full path of `ax.exe` and the command to add the folder yourself, and ax works by its full path in the meantime.
- It checks the download against the release's `SHA256SUMS`, and the signature as well when `cosign` is installed or the GitHub CLI is signed in ([what the installers check](/reference/code-signing/#what-the-installers-check)). `AX_VERIFY=require` refuses an install it cannot check that way.
- It runs the new `ax.exe` once (`ax version`) inside the install folder, not in `%TEMP%`, and replaces the installed program only when that worked. A program that policy blocks is not installed; the message names the folder.
- When it upgrades an installed ax, it keeps the program it replaces as `bin\ax.exe.previous`, so there is [a way back](#back-to-the-previous-ax).
- When the GitHub API is blocked or rate-limited it reads the newest version from `https://getax.wenneker.io/releases/latest.txt`, then from GitHub's latest-release page.

The computer must reach these hosts over HTTPS; ask for them when a proxy blocks one:

![Ax on this computer on the connect screen: a started environment with its pid, version, uptime and health](/screenshots/ax-admin-environments.png)

| Host | Used for |
|---|---|
| `getax.wenneker.io` | the installer script and the newest version number |
| `api.github.com` | the newest release (optional; see above) |
| `github.com` and the host it redirects downloads to (`release-assets.githubusercontent.com`, earlier `objects.githubusercontent.com`) | the release archive, `SHA256SUMS` and the signature; later also the pages of [`ax admin`](/guides/remote-admin/#the-interface-is-downloaded-on-first-start), once, on its first start |

Check the PowerShell session before you start:

![A folder that was never initialized: Not initialized, with Initialize instead of Start](/screenshots/ax-admin-init-not-initialized.png)

```powershell
$ExecutionContext.SessionState.LanguageMode
Get-ExecutionPolicy -List
```

`FullLanguage` runs the installer as it is. `irm … | iex` does not start a script file, so the execution policy does not apply to it. When your organization does not allow `irm … | iex`, download the script, read it and run the file:

![A colleague's new agent marked New since your last visit](/screenshots/ax-admin-shared-policy-new.png)

```powershell
Invoke-WebRequest https://getax.wenneker.io/install-slim.ps1 -OutFile install-slim.ps1 -UseBasicParsing
powershell -ExecutionPolicy Bypass -File .\install-slim.ps1
```

`-ExecutionPolicy Bypass` applies to that one process. An execution policy set by Group Policy (`MachinePolicy` or `UserPolicy` in the list) wins over it; the script is not Authenticode-signed, so `AllSigned` refuses it.

![AX_VERIFY=require refuses an install it cannot check](/screenshots/cli-installer-verify.png)

In `ConstrainedLanguage` mode PowerShell refuses most .NET calls, and the installer can stop with "Method invocation is supported only on core types in this language mode". Nothing is installed then. Install by hand instead; these steps use only built-in cmdlets:

![The installed ax](/screenshots/cli-installer-version.png)

```powershell
$base = 'https://github.com/GaryWenneker/ax/releases/latest/download'
$asset = 'ax-slim-win32-x64'          # ax-slim-win32-arm64 on an arm64 computer
$dir = "$env:LOCALAPPDATA\ax-slim"
New-Item -ItemType Directory -Force "$dir\bin", "$dir\download" | Out-Null
Invoke-WebRequest "$base/$asset.zip" -OutFile "$dir\download\$asset.zip" -UseBasicParsing
Invoke-WebRequest "$base/SHA256SUMS" -OutFile "$dir\download\SHA256SUMS" -UseBasicParsing
Get-FileHash "$dir\download\$asset.zip" -Algorithm SHA256
Select-String -Path "$dir\download\SHA256SUMS" -Pattern "$asset.zip"
```

The hash that `Get-FileHash` prints must be the one on the `SHA256SUMS` line (capitals do not matter). Stop when they differ. Then unpack, put the program in place and try it:

![The Rules page with Shared with you closed to one line above the project's own rules](/screenshots/ax-admin-shared-routes-closed.png)

```powershell
Expand-Archive "$dir\download\$asset.zip" -DestinationPath "$dir\download" -Force
Copy-Item "$dir\download\$asset\ax.exe" "$dir\bin\ax.exe" -Force
& "$dir\bin\ax.exe" version
```

`ax version` prints the version, ending in `(headless)`. Add `%LOCALAPPDATA%\ax-slim\bin` to your `PATH`: Start, **Edit environment variables for your account**, **Path**, **New**. Open a new terminal afterwards. To upgrade, repeat the steps; stop the programs that run `ax.exe` first (an agent's MCP server, `ax watch`), because Windows does not overwrite a running program.

![ax version --help](/screenshots/cli-help-version.png)

To install a specific release instead of the newest, use `https://github.com/GaryWenneker/ax/releases/download/vX.Y.Z` as `$base`. An archive downloaded with a browser is marked as coming from the internet; run `Unblock-File` on the zip before you unpack it. With the GitHub CLI signed in, `gh attestation verify "$dir\download\$asset.zip" --repo GaryWenneker/ax` checks that the archive was built by the Release workflow.

![ax doctor --help: checks after any way of installing](/screenshots/cli-help-doctor.png)

When `& "$dir\bin\ax.exe" version` answers "Access is denied" or "This program is blocked by group policy", application control covers that folder too. Set `AX_SLIM_INSTALL_DIR` (or `$dir` in the steps above) to a folder where programs may run, or ask your IT department to allow `ax.exe`. The program has no Authenticode signature, so a publisher rule cannot allow it; a file hash rule or a path rule can. The SHA-256 of `ax.exe` changes with every release. See also [Troubleshooting](/troubleshooting/#windows-access-is-denied-during-install).

![Sources: a team policy repository, a synced folder and a shared ax server](/screenshots/ax-admin-shared-routes-sources.png)

The visual interface needs no second program: start it from ax itself with [`ax admin`](/guides/remote-admin/#ax-admin-in-headless-ax). There is only `ax.exe` to allow. ax downloads the pages of the interface on the first start, as files for the browser and not as a program.

![ax admin connections: the saved connections that ax admin and ax-admin share](/screenshots/cli-help-admin-connections.png)

##### Back to the previous ax

A device policy can refuse a new program some seconds after its first start. Reputation checks (Smart App Control, Microsoft Defender, other antivirus) let an unknown program start and decide afterwards, so the new `ax.exe` passes the installer's trial start and its last check, and then Windows answers:

![install-admin.sh --help: the separate ax-admin program](/screenshots/cli-installer-admin-help.png)

```text
Program 'ax.exe' failed to run: Access is denied
```

The installer cannot see that coming. That is why an upgrade keeps the ax it replaces, one copy, as `%LOCALAPPDATA%\ax-slim\bin\ax.exe.previous`, and ends with the command that puts it back:

![Settings > Command Center sign-ins](/screenshots/ax-admin-page-system-settings-section-command-center-sign-ins.png)

```powershell
$env:AX_ROLLBACK = '1'; irm https://getax.wenneker.io/install-slim.ps1 | iex
```

With the downloaded script file it is a switch:

![Settings, Neural Intelligence: each part with its own switch and the key it sets](/screenshots/ax-admin-settings-neural.png)

```powershell
.\install-slim.ps1 -Rollback
```

A rollback downloads nothing. It swaps the two programs, runs `ax version` on the one it put back and says what it did. The same command swaps them again, so you can return to the new ax once your IT department allows it. Programs that were already running (an agent, an MCP server) keep their version until they restart. When there is no previous program (a first install, or after an uninstall) it says so and changes nothing; install a release by name instead, for example `$env:AX_VERSION = 'v2026.5.0'`.

![install-slim.ps1 upgrades ax and names the rollback command; -Rollback puts the previous ax back](/screenshots/install-slim-ps1-rollback.png)

The picture is the real installer, run with PowerShell 7 against a local test release of two test versions; on Windows the folder is `%LOCALAPPDATA%\ax-slim` and the lines about the `PATH` follow.

![A local ax with Connect, its address and its folder](/screenshots/ax-admin-connect-local.png)

Installing the same version again leaves the kept copy alone, and `-Uninstall` removes it. A new program that Windows refuses usually needs its file hash or its publisher allowed; send your IT department the SHA-256 from the release's `SHA256SUMS`.

![ax version in a new terminal](/screenshots/cli-version.png)

### WSL2 on Windows

To run ax inside WSL2 instead, for projects that live there, install the Linux binary in the distribution.

![The install commands on getax.wenneker.io](/screenshots/home-install-desktop.png)

1. If you have no distribution yet, install one from PowerShell with `wsl --install` and restart.
2. Check that it uses WSL2: `wsl -l -v` shows `2` in the `VERSION` column. Convert a WSL 1 distribution with `wsl --set-version <distribution> 2`.
3. Open the distribution's terminal (for example Ubuntu) and run the installer there, not in PowerShell or Git Bash.

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

Keep your projects, and with them each project's `.ax/` folder, on the Linux filesystem (`~/…`). Under `/mnt/c/…` every file access crosses to Windows: indexing is much slower and SQLite's file locks are not reliable there. The installer prints this reminder in WSL, and a warning in WSL 1, which is not supported.

![Keep one file, trash the other](/screenshots/ax-admin-conflict-files.png)

Run `ax install` inside the distribution to connect the agents installed there. If you also run ax on Windows itself, give each side its own checkout, or at least do not open one project's `.ax/` from both.

![The Agents page with an agent open](/screenshots/ax-admin-page-shared-agents.png)

### macOS

Run the same command in Terminal. The installer picks the Apple silicon or the Intel binary; in a terminal that runs under Rosetta on an Apple silicon Mac it still installs the Apple silicon one.

![ax mcp remote login --help: the same sign-in from a terminal](/screenshots/cli-help-mcp-remote-login.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sh
```

Without `sudo` the binary goes to `~/.local/bin`, which macOS does not put on `PATH`. Add it once:

![Settings > Local models](/screenshots/ax-admin-page-system-settings-section-local-models.png)

```bash
echo 'export PATH="$HOME/.local/bin:$PATH"' >> ~/.zprofile
```

To install to `/usr/local/bin` instead, which is on `PATH` already:

![Local MCP controls with consistent spacing and dropdown chevron](/screenshots/cc-settings-remote-dark.png)

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | sudo sh
```

With Homebrew instead of the installer:

![install-slim.sh --uninstall](/screenshots/cli-installer-uninstall.png)

```bash
brew install garywenneker/ax/ax
```

Homebrew puts `ax` on its own `PATH` (`/opt/homebrew/bin` on Apple silicon, `/usr/local/bin` on Intel) and upgrades it with `brew upgrade`. Use Homebrew or the installer on one Mac, not both.

![A topic open](/screenshots/ax-admin-page-memory-intel-open.png)

An older full ax in the install directory, in `~/.cargo/bin` or under `~/.ax/current` is replaced. An older full ax installed with Homebrew stays where it is. When it comes before the headless one on `PATH`, the installer names the `ax` your shell will run. Put the headless directory first, or remove the full ax (`brew uninstall ax` for Homebrew; otherwise delete its binary).

![A rule opened, with the rules and skills it names](/screenshots/ax-admin-shared-policy-item.png)

The binary is not notarized. The installer downloads it with curl, which macOS does not quarantine. If you download the archive with a browser instead, remove the quarantine mark before the first run: `xattr -d com.apple.quarantine ax`.

![Settings > This browser: theme, accent and mode](/screenshots/ax-admin-page-system-settings-section-this-browser.png)

### Container images

Docker Desktop and Podman on macOS and Windows run Linux containers, so the same images work there. Container images, for `linux/amd64` and `linux/arm64`, are tagged with the release version without the `v`, and the newest release also as `latest`, `latest-ubuntu` and `latest-server`:

![Settings > Status: the version of ax and the interface](/screenshots/ax-admin-page-system-settings-section-status.png)

| Image | Contents |
|---|---|
| `ghcr.io/garywenneker/ax-slim:<version>` | distroless, non-root, no shell; default command `ax serve --mcp` |
| `ghcr.io/garywenneker/ax-slim:<version>-ubuntu` | Ubuntu 26.04 with `git` and the `ax-index-repo` job entry point |
| `ghcr.io/garywenneker/ax-slim:<version>-server` | the same, with `ax-serve-repo` as entry point: a hosted remote MCP server ([Deploy to the cloud](#deploy-to-the-cloud)) |

Every image is signed with Sigstore; `cosign verify` checks one ([Signatures and privacy](/reference/code-signing/#check-a-container-image)).

![Settings > Sign-ins: who signed in to the environment](/screenshots/ax-admin-page-system-settings-section-sign-ins.png)

To add ax to your own image, copy the binary from the published image:

![The Add a limit modal](/screenshots/ax-admin-page-agent-budgets-new.png)

```dockerfile
COPY --from=ghcr.io/garywenneker/ax-slim:<version> /usr/local/bin/ax /usr/local/bin/ax
```

## Languages

By default headless ax links only the core tree-sitter grammars: Rust, Python, Go, Java, JavaScript/JSX, TypeScript/TSX, C, PHP, Ruby, Lua, YAML, XML, Vue, Svelte, Astro, Properties, Liquid and Twig. Files in other languages (Kotlin, C#, C++, Swift, Dart, Scala, Luau, Objective-C, R, Razor, Pascal) are listed as files but get no symbols. Those grammars account for most of the binary size. To keep every language:

![A call scored from the agent's transcript, with the files it read and the items it used](/screenshots/ax-admin-detail-preflight-scored.png)

```bash
AX_FEATURES="mimalloc replication" slim/build.sh
```

`AX_FEATURES` replaces the whole feature list. Leave `replication` out and the build has no `ax server` and no replication in ax-admin.

![ax server status](/screenshots/cli-run-server-status.png)

## Build it yourself

To build it yourself instead of installing a release: the repository's `slim/` directory holds the Dockerfile and a build script.

![The Agents page with an agent from the repository, from a shared global location and from a shared ax server](/screenshots/ax-admin-shared-routes-agents.png)

On macOS, or on Linux or WSL2 with Rust installed, build for the machine you are on. The binary lands in `slim/dist/ax-<system>-<cpu>`:

![Settings > Skills and rules in AX Admin](/screenshots/ax-admin-page-system-settings-section-skills-rules.png)

```bash
slim/build.sh native
```

For a static Linux binary, with Docker or Podman installed, run from the repository root:

![A project rule and a team repository's rule with the same id; the project's is in effect](/screenshots/ax-admin-shared-routes-conflict.png)

```bash
slim/build.sh
```

The script builds a static musl binary for the container engine's architecture and copies it to `slim/dist/ax-linux-<arch>`. Pass a platform to build another architecture:

![The map with the domain overlay](/screenshots/ax-admin-page-code-architecture-tab-domain.png)

```bash
slim/build.sh linux/amd64
```

`slim/build.sh native` runs this cargo command, which you can also run directly; on Windows it is the way to build:

![ax mcp remote serve --help: the server a cloud deploy runs](/screenshots/cli-help-mcp-remote-serve.png)

```bash
cargo build --locked -p ax-cli --no-default-features --features "minimal-grammars mimalloc replication orchestration" --profile release-slim
```

`--no-default-features` turns off the `web`, `desktop` and `self-update` features of `ax-cli`; `minimal-grammars` links only the core grammars, `mimalloc` replaces the platform allocator (musl's malloc is slow under parallel indexing), `replication` adds `ax server`, and `orchestration` adds agent orchestration (leave it out for a binary without it). The `release-slim` profile optimizes for size with fat LTO, one codegen unit, `panic = "abort"` and stripped symbols.

![ax server apply --help](/screenshots/cli-help-server-apply.png)

## Container image

To build the image from source:

![Rules in one list, each row with its source](/screenshots/ax-admin-shared-routes-rules.png)

```bash
docker build -f slim/Dockerfile -t "ax-slim:$(git rev-parse --short HEAD)" .
```

The default image is distroless and runs as a non-root user without a shell. Its default command is `ax serve --mcp`. For `ax diff`, `ax affected` and `ax ship`, which call `git`, build the Ubuntu variant:

![ax serve --help](/screenshots/cli-help-serve.png)

```bash
docker build -f slim/Dockerfile --target ubuntu -t "ax-slim:$(git rev-parse --short HEAD)-ubuntu" .
```

The image runs as a non-root user, so a bind-mounted project must be writable by it. On Linux with Docker, run as your own user and point `HOME` at a writable directory:

![Initialize a project: MCP or CLI, no extras ticked](/screenshots/ax-admin-init-blade.png)

```bash
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD:/workspace" "ax-slim:$(git rev-parse --short HEAD)" init
```

```bash
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -v "$PWD:/workspace" "ax-slim:$(git rev-parse --short HEAD)" query "where is the config loaded"
```

## Speed

Headless ax indexes as fast as the full ax. In ax 10.1.1, a 660-file Rust project took 20.6 seconds on a 14-core Apple silicon Mac (20.4 seconds with the full ax). Since then, reference resolution batches its database writes and caches node lookups, which brings the same index to 7.0 seconds, with the same graph. A one-file `ax sync` takes about half a second.

![ax sync --help](/screenshots/cli-help-sync.png)

Keep the project's `.ax/` folder on the container's own disk or a volume. A bind mount from a macOS host made the same index take over two minutes, and network filesystems such as Azure Files do not give SQLite reliable locks. `slim/README.md` has the measurements.

![Everything stays in .ax/ in the project](/screenshots/cli-init-files.png)

Several ax processes can share one project: an index, `ax sync`, the MCP server and CLI queries. Writers wait for each other through `.ax/ax.lock`, which the system releases when a process dies, so a stopped container never leaves a lock behind that needs `ax unlock`.

![ax unlock --help](/screenshots/cli-help-unlock.png)

## Test it remotely

The Linux binary is static, so any Linux machine can run it. The installer picks the right architecture. To test a local build instead, copy the binary that matches `uname -m` on the remote side: `x86_64` needs `ax-linux-x86_64`, `aarch64` needs `ax-linux-aarch64` (`slim/build.sh linux/amd64` builds x86_64, slowly under emulation on an arm64 Mac).

![ax mcp remote proxy --help: the bridge for an IDE that speaks only stdio](/screenshots/cli-help-mcp-remote-proxy.png)

Keep the project and its `.ax/` folder on the machine's own disk. On a network or shared mount, SQLite's `fsync` makes indexing several times slower.

![Sources finds a folder with rules on a synced Google Drive and adds it with one click](/screenshots/ax-admin-shared-routes-found.png)

### Vercel Sandbox

A Vercel Sandbox is a Linux microVM (Ubuntu 26.04, internet access on by default), so the binary runs directly, without an image. Install the `sandbox` CLI and log in:

![ax bridge push without an ax remote server](/screenshots/cli-bridge-no-remote.png)

```bash
npm i -g sandbox
```

```bash
sandbox login
```

Create a sandbox that stays up for 30 minutes and check its architecture:

![The architecture map](/screenshots/ax-admin-page-code-architecture.png)

```bash
sandbox create --name ax-test --timeout 30m
```

```bash
sandbox exec ax-test -- uname -m
```

Install ax with the installer. With `--sudo` it runs as root and lands in `/usr/local/bin`, which is on `PATH`:

![The Runs page](/screenshots/ax-admin-page-agent-runs.png)

```bash
sandbox exec --sudo ax-test -- sh -c "curl -fsSL https://getax.wenneker.io/install-slim.sh | sh"
```

Clone a project, index it and ask the graph something:

![A question to the notes](/screenshots/ax-admin-detail-project-memory-ask.png)

```bash
sandbox exec ax-test -- git clone --depth 1 https://github.com/<owner>/<repo> /vercel/proj
```

```bash
sandbox exec -w /vercel/proj ax-test -- bash -c "time ax init . && ax status && ax query main"
```

Check the MCP server over stdio. The reply lists the server info and its tools:

![Users & roles: what a connection may do is decided by the server](/screenshots/ax-admin-page-system-settings-section-users-roles.png)

```bash
sandbox exec -w /vercel/proj ax-test -- bash -c 'printf "%s\n" "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"initialize\",\"params\":{\"protocolVersion\":\"2025-06-18\",\"capabilities\":{},\"clientInfo\":{\"name\":\"t\",\"version\":\"1\"}}}" "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}" "{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}" | ax serve --mcp'
```

With the `@vercel/sandbox` SDK, the same install is one command:

![ax-admin Usage: plan limits according to Claude, the same week in ax's tokens, and the top threads](/screenshots/ax-admin-detail-usage-limits.png)

```ts
await sandbox.runCommand({
  cmd: 'sh',
  args: ['-c', 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh'],
  sudo: true,
});
```

To try a local build instead of a release, copy it in with `sandbox copy slim/dist/ax-linux-x86_64 ax-test:/vercel/ax` and run it as `/vercel/ax`.

![Try a prompt: a test prompt with what ax sends for it](/screenshots/ax-admin-detail-preflight-probe.png)

`sandbox connect ax-test` opens an interactive shell. When you are done, `sandbox stop ax-test` keeps a snapshot and `sandbox remove ax-test` deletes it. On the Hobby plan a session lasts at most 45 minutes.

![A session opened from the call log](/screenshots/ax-admin-page-activity-logs-open.png)

### Any Linux host over SSH

```bash
ssh user@host 'curl -fsSL https://getax.wenneker.io/install-slim.sh | sh && cd <project> && ~/.local/bin/ax init . && ~/.local/bin/ax status'
```

### Azure Container Apps

The `-ubuntu` image contains `ax-index-repo`, a job entry point that clones `AX_REPO_URL` (optionally `AX_REPO_REF`), runs `ax init` and then `AX_JOB_COMMAND` (default `ax status`).

![ax status --help](/screenshots/cli-help-status.png)

#### Deploy with one click

<div class="ax-deploy-row">
<a class="ax-deploy" data-provider="azure" href="https://portal.azure.com/#create/Microsoft.Template/uri/https%3A%2F%2Fgetax.wenneker.io%2Fdeploy%2Fazure-slim.json" target="_blank" rel="noopener noreferrer">Deploy to Azure</a>
</div>

The button opens a custom deployment in the Azure portal. Pick a subscription and resource group, enter the repository URL, and choose **Review + create**. It creates:

![Review](/screenshots/ax-admin-page-system-settings-section-review.png)

- a Log Analytics workspace (`<environment>-logs`) for the job's output;
- a Container Apps environment (default `ax-env`);
- a manual Container Apps job (default `ax-index`) running `ghcr.io/garywenneker/ax-slim:<version>-ubuntu` with the command `ax-index-repo`.

The repository URL is stored as a job secret, so a URL with a token for a private repository stays out of plain environment variables. The version field defaults to the newest release. Other fields: branch or tag, the command to run after indexing, the job and environment names, CPU (0.5, 1 or 2 vCPU with twice that in GiB of memory) and the maximum run time. If the resource group already has an environment with the chosen name, the deployment updates it.

![ax isn't running · Start ax, with the folder and port of the environment](/screenshots/ax-admin-start-ax.png)

The deployment does not start a run. Open the job in the portal and choose **Run now**, or use the `startCommand` and `logsCommand` from the deployment's **Outputs**:

![Extras ticked: rules and skills open their profiles](/screenshots/ax-admin-init-extras.png)

```bash
az containerapp job start --name ax-index --resource-group my-rg
```

The template is `slim/azure/azuredeploy.json` in the repository; you can also deploy it with `az deployment group create --resource-group my-rg --template-file slim/azure/azuredeploy.json --parameters repoUrl=https://github.com/<owner>/<repo>`.

![ax.json as ax init writes it: no settings needed](/screenshots/cli-init-axjson.png)

#### Deploy from the command line

`slim/azure/create-job.sh` in the repository creates a manual Container Apps job around it, stores the repository URL as a job secret (so a URL with a token stays out of plain environment variables) and can start the first run. The URL reaches `az` through a private temporary file, not its command line. For a URL with a token, set `AX_REPO_URL` instead of passing `--repo`, so the token stays out of the process list and shell history too. It needs the Azure CLI, logged in with `az login`:

![An environment in your list, running](/screenshots/ax-admin-environments-page.png)

```bash
slim/azure/create-job.sh --resource-group my-rg --environment my-env --location westeurope --repo https://github.com/<owner>/<repo> --version <version> --command "ax status && ax query main" --start
```

`--location` creates the environment when it does not exist yet. Running the script again updates the job. Follow the output with:

![The Agent output section](/screenshots/ax-admin-page-system-settings-section-agent-output.png)

```bash
az containerapp job logs show --name ax-index --resource-group my-rg --container ax-index --follow
```

Without the script, create a job from `ghcr.io/garywenneker/ax-slim:<version>-ubuntu` with the command `ax-index-repo` and the environment variables above.

![The MCP call log of an environment](/screenshots/ax-admin-logging.png)

## Deploy to the cloud

The [Deployment Center](/deploy/) lists every platform ax runs on (containers, Kubernetes, virtual machines, NAS and cloud providers), with its compatibility status, templates and a configurator. These buttons run headless ax as a hosted **remote MCP server** for one repository. The `-server` image's entry point, `ax-serve-repo`, clones the repository, runs `ax init` and starts `ax mcp remote serve --bind 0.0.0.0 --port $PORT` behind the platform's HTTPS ingress. Agents and IDEs then connect to:

![ax mcp remote --help](/screenshots/cli-help-mcp-remote.png)

```text
https://<your service>/projects/project/mcp
Authorization: Bearer <AX_API_KEY>
```

### Azure Container Apps

<div class="ax-deploy-row">
<a class="ax-deploy" data-provider="azure" href="https://portal.azure.com/#create/Microsoft.Template/uri/https%3A%2F%2Fgetax.wenneker.io%2Fdeploy%2Fazure%2Fcontainer-apps%2Fazuredeploy.json" target="_blank" rel="noopener noreferrer">Deploy to Azure</a>
</div>

Log Analytics workspace, Container Apps environment and an always-on Container App (one replica) with HTTPS ingress. The MCP URL is in the deployment's **Outputs**. The template is [`deploy/azure/container-apps/main.bicep`](https://github.com/GaryWenneker/ax/blob/main/deploy/azure/container-apps/main.bicep); Container Apps offers only Azure Files for volumes, which is not safe for the index, so the checkout and index are rebuilt when the app restarts.

![ax-admin — sync and rebuild index on a connected environment](/screenshots/ax-admin-operations.png)

The app answers `/health` only after the clone and `ax init` finish. The Container Apps template above allows 15 minutes for that; a start that runs longer is restarted and starts the clone and index again, so for a large repository choose more CPU. The single-file template at `/deploy/azure-slim-server.json` sets this limit with its `startupMinutes` parameter (default and maximum 40, the longest startup probe Container Apps allows).

![Choose the project folder](/screenshots/ax-admin-init-folder-picker.png)

### Render

<div class="ax-deploy-row">
<a class="ax-deploy" data-provider="render" href="https://render.com/deploy?repo=https://github.com/GaryWenneker/ax" target="_blank" rel="noopener noreferrer">Deploy to Render</a>
</div>

A web service from `render.yaml` in the repository (plan `starter`). Render generates `AX_API_KEY`; copy it from the service's **Environment** tab.

![Settings > API keys](/screenshots/ax-admin-page-system-settings-section-api-keys.png)

Render waits for `/health` before it marks a deploy live, and fails a deploy whose health check does not pass within its deploy timeout (about 15 minutes). A repository that takes longer to clone and index on the chosen plan needs a larger plan or the Azure template.

![ax doctor: the wider health check](/screenshots/cli-doctor.png)

### Koyeb

<div class="ax-deploy-row">
<a class="ax-deploy" data-provider="koyeb" href="https://app.koyeb.com/deploy?type=docker&amp;name=ax-mcp&amp;image=ghcr.io%2Fgarywenneker%2Fax-slim%3A2026.13.14-server&amp;ports=8080%3Bhttp%3B%2F&amp;env%5BPORT%5D=8080&amp;env%5BAX_REPO_URL%5D=https%3A%2F%2Fgithub.com%2FOWNER%2FREPO&amp;env%5BAX_API_KEY%5D=CHANGE_ME&amp;env%5BAX_PROJECT_ID%5D=project" target="_blank" rel="noopener noreferrer">Deploy to Koyeb</a>
</div>

A web service from the image. Replace `AX_REPO_URL` and `AX_API_KEY` in the form before you deploy; the placeholder key is rejected on purpose.

![The connect screen: address and key](/screenshots/ax-admin-connect.png)

Every deployment asks for:

![Sync asks first](/screenshots/ax-admin-page-system-operations-confirm.png)

- **`AX_REPO_URL`**: the git URL to serve. For a private repository, include a read-only token in the URL. Azure stores it as a secret. The token is used to fetch only; the checkout's `.git/config` keeps the URL without it.
- **`AX_API_KEY`**: the bearer key clients send, at least 32 characters (letters, digits and `._~+/=-`). Generate one with `openssl rand -hex 32`. Only its SHA-256 is written to the server configuration.

Optional variables: `AX_REPO_REF` (branch or tag; when the checkout survives a restart, for example on a mounted `AX_WORKDIR`, the restart fetches this ref again; if that fetch fails, the existing checkout is served and the log shows a warning with its commit), `AX_API_KEY_WRITE=1` (let the key write memories and policy; read-only otherwise), `AX_PROJECT_ID` (the `project` part of the URL) and `AX_PUBLIC_URL`. The public URL is detected on Azure Container Apps, Render, Koyeb and Railway; set it yourself anywhere else.

![An existing project: refused until Re-run on an existing project is ticked](/screenshots/ax-admin-init-rerun.png)

The checkout and index live on the container's disk. A restart or redeploy clones and indexes again, so the first requests after a start wait for `ax init`. Nobody can approve a browser (OAuth) sign-in on this server: approving one is done in the Command Center of the full ax, which headless ax does not have. The API key is the only way in.

![A project initialized](/screenshots/ax-admin-init-done.png)

The container pulls `ghcr.io/garywenneker/ax-slim:<version>-server`; Render and Koyeb use the `latest-server` tag, and Azure lets you pick a version.

![A team server's agent in its blade, with Adopt into this project](/screenshots/ax-admin-shared-routes-item.png)

Not offered as a button: Vercel and Netlify do not run containers (use [Vercel Sandbox](#vercel-sandbox) instead), Google Cloud Run's button builds from a Dockerfile rather than running a published image, and a Railway button needs a template created in Railway's dashboard. On Railway, a service from the `latest-server` image works the same way.

![ax neural status](/screenshots/cli-run-neural-status.png)

To index once and run a command instead of serving, use the [Azure Container Apps job](#deploy-with-one-click).

![The Index & sync page](/screenshots/ax-admin-page-system-operations.png)

## Run it yourself with Docker or Podman

On your own server or VM, the same `-server` image runs with [Caddy](https://caddyserver.com/) in front of it. Caddy gets an HTTPS certificate for your domain on its own, which the server needs because it only accepts an `https://` address.

![A chat with your own requests](/screenshots/ax-admin-detail-history-chat-gary.png)

| File | Use |
|---|---|
| [`compose.yaml`](/deploy/containers/compose.yaml) | Docker Compose or Podman Compose: the ax server and Caddy |
| [`Caddyfile`](/deploy/containers/Caddyfile) | HTTPS for `AX_PUBLIC_URL`, forwarded to the ax container |
| [`ax.env`](/deploy/containers/ax.env) | Your settings: public address, repository and API key |
| [`ax-mcp.container`](/deploy/containers/ax-mcp.container) | Podman Quadlet: the ax server as a systemd service |
| [`ax-caddy.container`](/deploy/containers/ax-caddy.container) | Podman Quadlet: Caddy as a systemd service |
| [`ax-mcp.network`](/deploy/containers/ax-mcp.network) | Podman Quadlet: the network both containers share |
| [`ax-data.volume`](/deploy/containers/ax-data.volume) | Podman Quadlet: the volume that keeps the checkout and the index |

Before you start, point your domain's DNS at the host and open ports 80 and 443. The files pin the ax release they were published with and an exact Caddy version; change the image version in them to upgrade. The checkout, the index and memories live on a volume (`ax-data`, mounted at `/home/ax`), so they survive restarts and upgrades. The sources are in [`deploy/docker`](https://github.com/GaryWenneker/ax/tree/main/deploy/docker) and [`deploy/podman`](https://github.com/GaryWenneker/ax/tree/main/deploy/podman); on a fresh Linux server, [`install-host.sh`](/deploy/scripts/install-host.sh) installs Podman and these units in one step.

![A file open](/screenshots/ax-admin-page-code-files-file.png)

### Docker or Podman Compose

```bash
mkdir ax-mcp && cd ax-mcp
for f in compose.yaml Caddyfile ax.env; do curl -fsSLO "https://getax.wenneker.io/deploy/containers/$f"; done
```

Edit `ax.env`: set `AX_PUBLIC_URL` to your domain (`https://ax.example.com`), `AX_REPO_URL` to the repository and `AX_API_KEY` to the output of `openssl rand -hex 32`. Then start it:

![Settings on Agent output](/screenshots/ax-admin-page-system-settings.png)

```bash
docker compose up -d
```

With Podman:

![Sessions with their calls, next to the Vault and the Call log](/screenshots/ax-admin-hooks-sessions.png)

```bash
podman compose up -d
```

Rootless Podman may bind ports 80 and 443 only after `sudo sysctl net.ipv4.ip_unprivileged_port_start=80` (add the setting to `/etc/sysctl.d/` to keep it after a reboot). `docker compose logs -f ax` shows the clone and the index. The server is ready when it prints `serving https://…/projects/project/mcp`.

![A note open](/screenshots/ax-admin-detail-project-memory-note.png)

### Podman as a systemd service

Quadlet turns the four unit files into systemd services that start at boot (rootless shown):

![Files changed yesterday](/screenshots/ax-admin-detail-history-files.png)

```bash
mkdir -p ~/.config/containers/systemd ~/.config/ax-mcp
cd ~/.config/containers/systemd
for f in ax-mcp.container ax-caddy.container ax-mcp.network ax-data.volume; do curl -fsSLO "https://getax.wenneker.io/deploy/containers/$f"; done
cd ~/.config/ax-mcp
for f in Caddyfile ax.env; do curl -fsSLO "https://getax.wenneker.io/deploy/containers/$f"; done
```

Edit `~/.config/ax-mcp/ax.env` as above. Rootless Podman may bind ports 80 and 443 only after `sudo sysctl net.ipv4.ip_unprivileged_port_start=80`; to keep services running after you log out, run `sudo loginctl enable-linger "$USER"`. Then start it:

![The call log with the calls the agent hooks recorded](/screenshots/ax-admin-hooks-call-log.png)

```bash
systemctl --user daemon-reload
systemctl --user start ax-caddy
```

Starting `ax-caddy` starts `ax-mcp` and the network first. `journalctl --user -u ax-mcp -f` shows the clone and the index.

![A restart asks first](/screenshots/ax-admin-environments-confirm.png)

Clients connect to `https://<your domain>/projects/project/mcp` with `Authorization: Bearer <AX_API_KEY>`, the same as for the cloud buttons above. To try it on your own computer, set `AX_PUBLIC_URL=https://localhost`: Caddy then uses its own local certificate, which clients do not trust until you add Caddy's root certificate.

![ax mcp remote key --help](/screenshots/cli-help-mcp-remote-key.png)

## An interface for headless ax

[ax-admin](/guides/remote-admin/) is the interface of headless ax, and the only visual interface of Ax. It runs on your own computer and manages the environment through `ax mcp remote serve`. Start it with headless ax on your own computer, not in the container:

![ax mcp --help](/screenshots/cli-help-mcp.png)

```bash
ax admin
```

The first start downloads the pages of the interface. It runs on Windows, macOS and Linux (see [`ax admin` in headless ax](/guides/remote-admin/#ax-admin-in-headless-ax)). It connects to a hosted server from the section above with that server's address and `AX_API_KEY`. Its pages cover status, search, nodes, explore, insights, rules, skills, memory and sessions. To re-index, sync and read the MCP call log from it, the key needs the [admin grant](/guides/remote-mcp/#admin-access) in the server's remote MCP configuration; the configuration that `ax-serve-repo` writes does not grant it.

![The Call log](/screenshots/ax-admin-page-activity-logs.png)

## Limits

An agent in a sandbox or container usually starts `ax serve --mcp` itself and talks to it over stdio. `ax mcp remote serve` listens on `127.0.0.1` by default; pass `--bind 0.0.0.0` only behind an HTTPS ingress or proxy, as `ax-serve-repo` does. It serves plain HTTP.

![ax mcp audit](/screenshots/cli-run-mcp-audit.png)

See `slim/README.md` in the repository for measured sizes and more run examples.

![ax server run --help](/screenshots/cli-help-server-run.png)
