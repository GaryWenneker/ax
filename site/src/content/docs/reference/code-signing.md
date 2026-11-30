---
title: Code signing and privacy
description: How the ax programs are signed on every platform, who approves a signed release, what ax sends over the network, and how to check where a download was built.
---

Ax is open source under the [MIT license](https://github.com/GaryWenneker/ax/blob/main/LICENSE).

## Signatures per platform

| Platform | Signature | Checked by |
|---|---|---|
| Windows | Authenticode, certificate by SignPath Foundation, on `ax.exe` and `ax-admin.exe` | Windows itself (SmartScreen, Smart App Control, App Control, antivirus) |
| Linux | Sigstore signature of every archive (`<archive>.sigstore.json`) | You, with `cosign verify-blob` |
| macOS | Sigstore signature of every archive, and an ad-hoc signature on the program | You, with `cosign verify-blob`. Gatekeeper does not trust either: that needs a paid Apple Developer ID. The installers download with curl, which macOS does not quarantine, so the program starts |

Every archive on every platform also has a GitHub artifact attestation; see [Check where a download was built](#check-where-a-download-was-built). All of this is free.

## Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/).

The Windows programs `ax.exe` and `ax-admin.exe` of a release are signed with that certificate. Releases published before signing was set up are not signed; the `Get-AuthenticodeSignature` check below shows which you have. Only builds from the [Release workflow](https://github.com/GaryWenneker/ax/blob/main/.github/workflows/release.yml) are signed. It runs on GitHub Actions, on a commit of `main` that passed CI, and sends each program to SignPath, which signs it after a maintainer approves the request. Programs you build yourself are not signed.

### Team roles

| Role | Who |
|---|---|
| Committers and reviewers | [Members of the GaryWenneker/ax repository](https://github.com/GaryWenneker/ax/graphs/contributors) |
| Approvers | [Gary Wenneker](https://github.com/GaryWenneker) |

Every change reaches `main` through a pull request. Committers and approvers must use multi-factor authentication on GitHub and SignPath.

## Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

What that covers in ax:

- **Usage statistics** are sent only after you agree. `ax install` asks once; `ax telemetry on` and `ax telemetry off` change the answer, and `DO_NOT_TRACK=1` or `AX_TELEMETRY=0` switch it off. When on, ax sends anonymous counts of commands and MCP tools with a random installation id, the ax version, the operating system and the CPU type to `https://getax.wenneker.io/v1/events`. It never sends source code, file paths, repository names or queries. See [`ax telemetry`](/reference/cli/#ax-telemetry-onoffstatus).
- **Installers** download releases from GitHub when you run them.
- **ax-admin** connects only to the Ax servers you add to it.
- **Remote MCP and replication** connect only to the servers you configure.

## Check where a download was built

Every release archive carries a GitHub artifact attestation: signed build provenance that ties it to the Release workflow run and the `main` commit it was built from.

```bash
gh attestation verify ax-slim-linux-x64.tar.gz --repo GaryWenneker/ax
```

Without the GitHub CLI, check the Sigstore signature that is published next to every archive, with [cosign](https://docs.sigstore.dev/cosign/system_config/installation/):

```bash
curl -fsSLO https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-linux-x64.tar.gz
curl -fsSLO https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-linux-x64.tar.gz.sigstore.json
cosign verify-blob ax-slim-linux-x64.tar.gz \
  --bundle ax-slim-linux-x64.tar.gz.sigstore.json \
  --certificate-identity-regexp '^https://github.com/GaryWenneker/ax/.github/workflows/release.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

Both checks fail for an archive that the Release workflow did not build, or that was changed afterwards. Releases published before signatures were added have neither.

On Windows, check the signature of an installed program:

```powershell
Get-AuthenticodeSignature "$env:LOCALAPPDATA\ax-slim\bin\ax.exe" | Format-List Status,SignerCertificate
```
