---
title: Signatures and privacy
description: How every ax release is attested and signed, how to check where a download was built, and what ax sends over the network.
---

Ax is open source under the [MIT license](https://github.com/GaryWenneker/ax/blob/main/LICENSE).

## Check where a download was built

Every release archive carries a GitHub artifact attestation: signed build provenance that ties it to the [Release workflow](https://github.com/GaryWenneker/ax/blob/main/.github/workflows/release.yml) run and the `main` commit it was built from. Check one with the [GitHub CLI](https://cli.github.com/):

```bash
gh attestation verify ax-slim-linux-x64.tar.gz --repo GaryWenneker/ax
```

The command fails for an archive that the Release workflow did not build, or that was changed afterwards. Releases published before attestations were added have none.

## Signatures per platform

| Platform | What a release carries | Checked by |
|---|---|---|
| All | GitHub artifact attestation of every archive | You, with `gh attestation verify` |
| All | Sigstore signature of every archive (`<archive>.sigstore.json`) | You, with `cosign verify-blob` |
| macOS | An ad-hoc signature on the program | macOS, to run it on Apple silicon. Gatekeeper does not trust it: that needs a paid Apple Developer ID. The installers download with curl, which macOS does not quarantine, so the program starts |

The Windows programs carry no Authenticode signature, so Windows SmartScreen can warn about a file downloaded in a browser. The installers (`install-slim.ps1`, `install-admin.ps1`) download with PowerShell and check the archive against the release's `SHA256SUMS`.

Only the Release workflow attests and signs. It runs on GitHub Actions, on a commit of `main` that passed CI. Programs you build yourself carry neither.

### Without the GitHub CLI

Check the Sigstore signature that is published next to every archive, with [cosign](https://docs.sigstore.dev/cosign/system_config/installation/):

```bash
curl -fsSLO https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-linux-x64.tar.gz
curl -fsSLO https://github.com/GaryWenneker/ax/releases/latest/download/ax-slim-linux-x64.tar.gz.sigstore.json
cosign verify-blob ax-slim-linux-x64.tar.gz \
  --bundle ax-slim-linux-x64.tar.gz.sigstore.json \
  --certificate-identity-regexp '^https://github.com/GaryWenneker/ax/.github/workflows/release.yml@' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```

## Privacy policy

This program will not transfer any information to other networked systems unless specifically requested by the user or the person installing or operating it.

What that covers in ax:

- **Usage statistics** are sent only after you agree. `ax install` asks once; `ax telemetry on` and `ax telemetry off` change the answer, and `DO_NOT_TRACK=1` or `AX_TELEMETRY=0` switch it off. When on, ax sends anonymous counts of commands and MCP tools with a random installation id, the ax version, the operating system and the CPU type to `https://getax.wenneker.io/v1/events`. It never sends source code, file paths, repository names or queries. See [`ax telemetry`](/reference/cli/#ax-telemetry-onoffstatus).
- **Installers** download releases from GitHub when you run them.
- **ax-admin** connects only to the Ax servers you add to it.
- **Remote MCP and replication** connect only to the servers you configure.
