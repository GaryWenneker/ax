---
title: Signatures and privacy
description: How every ax release is attested and signed, how to check where a download was built, and what ax sends over the network.
---

Ax is open source under the [MIT license](https://github.com/GaryWenneker/ax/blob/main/LICENSE).

## Check where a download was built

![An archive downloaded, checked against SHA256SUMS and run](/screenshots/cli-download-by-hand.png)

Every release archive carries a GitHub artifact attestation: signed build provenance that ties it to the [Release workflow](https://github.com/GaryWenneker/ax/blob/main/.github/workflows/release.yml) run and the `main` commit it was built from. Check one with the [GitHub CLI](https://cli.github.com/):

```bash
gh attestation verify ax-slim-linux-x64.tar.gz --repo GaryWenneker/ax
```

The command fails for an archive that the Release workflow did not build, or that was changed afterwards. Releases published before attestations were added have none.

## Signatures per platform

![install-slim.sh checking the archive it installs](/screenshots/cli-installer-run.png)

| Platform | What a release carries | Checked by |
|---|---|---|
| All | GitHub artifact attestation of every archive | You, with `gh attestation verify` |
| All | Sigstore signature of every archive and of `SHA256SUMS` (`<file>.sigstore.json`) | The installers, and you, with `cosign verify-blob` |
| Containers | Sigstore signature of every `ghcr.io/garywenneker/ax-slim` image | You, with `cosign verify` |
| macOS | An ad-hoc signature on the program | macOS, to run it on Apple silicon. Gatekeeper does not trust it: that needs a paid Apple Developer ID. The installers download with curl, which macOS does not quarantine, so the program starts |

The Windows programs carry no Authenticode signature, so Windows SmartScreen can warn about a file downloaded in a browser. The installer (`install-slim.ps1`) downloads with PowerShell and check the archive against the release's `SHA256SUMS`.

The Release workflow checks every signature and attestation before it uploads a release, and checks the uploaded `SHA256SUMS` again before it publishes; a signature that does not verify stops the release.

Only the Release workflow attests and signs. It runs on GitHub Actions, on a commit of `main` that passed CI. Programs you build yourself carry neither.

### Without the GitHub CLI

![install-slim.sh --help](/screenshots/cli-installer-help.png)

Check the Sigstore signature that is published next to every archive, with [cosign](https://docs.sigstore.dev/cosign/system_config/installation/):

```bash
curl -fsSLO https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-linux-x64.tar.gz
curl -fsSLO https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-linux-x64.tar.gz.sigstore.json
cosign verify-blob ax-slim-linux-x64.tar.gz \
  --bundle ax-slim-linux-x64.tar.gz.sigstore.json \
  --certificate-identity-regexp '^https://github.com/GaryWenneker/ax/.github/workflows/release.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

## What the installers check

![AX_VERIFY=require refuses an install it cannot check](/screenshots/cli-installer-verify.png)

`install-slim.sh` and `install-slim.ps1` always check the download against the release's `SHA256SUMS`. The environment variable `AX_VERIFY` sets the signature check on top of that:

| `AX_VERIFY` | What happens |
|---|---|
| `auto` (default) | With [cosign](https://docs.sigstore.dev/cosign/system_config/installation/) on `PATH`, the installer checks the Sigstore signature of `SHA256SUMS`; together with the checksum that covers the archive. Without cosign but with the [GitHub CLI](https://cli.github.com/) signed in, it checks the archive's attestation. Without either, it installs on the checksum and says so. |
| `require` | As `auto`, but the install stops when neither tool is there or the release has no signature. |
| `off` | Checksum only. |

A signature that does not verify always stops the install, and the installed program stays as it was. Releases published before `SHA256SUMS` was signed install on the checksum under `auto`.

```bash
curl -fsSL https://getax.wenneker.io/install-slim.sh | AX_VERIFY=require sh
```

```powershell
$env:AX_VERIFY = 'require'; irm https://getax.wenneker.io/install-slim.ps1 | iex
```

## Check a container image

![ax mcp remote serve --help: what the container image runs](/screenshots/cli-help-mcp-remote-serve.png)

The images on GHCR are signed by digest, so every tag of an image is covered:

```bash
cosign verify ghcr.io/garywenneker/ax-slim:latest \
  --certificate-identity-regexp '^https://github.com/GaryWenneker/ax/.github/workflows/release.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

Images published before signing was added have no signature.

## Privacy policy

![ax telemetry](/screenshots/cli-run-telemetry.png)

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

What that covers in ax:

- **Usage statistics** are sent only after you agree. `ax install` asks once; `ax telemetry on` and `ax telemetry off` change the answer, and `DO_NOT_TRACK=1` or `AX_TELEMETRY=0` switch it off. When on, ax sends anonymous counts of commands and MCP tools with a random installation id, the ax version, the operating system and the CPU type to `https://getax.wenneker.io/v1/events`. It never sends source code, file paths, repository names or queries. See [`ax telemetry`](/reference/cli/#ax-telemetry-onoffstatus).
- **Installers** download releases from GitHub when you run them.
- **ax-admin** connects only to the Ax servers you add to it.
- **Remote MCP and replication** connect only to the servers you configure.
