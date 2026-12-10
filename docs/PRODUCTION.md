# ax — Production & ops

This guide completes the **ops / production** setup for ax: GitHub Releases, install scripts, telemetry ingest, and explore offload.

## Quick bootstrap (one command)

```powershell
cd C:\gary\ax
.\scripts\bootstrap-ops.ps1
```

Legacy bootstrap for repository setup only. For production releases use the trunk-based flow below.

## Prerequisites

| Item | You need |
|------|----------|
| GitHub repo | `GaryWenneker/ax` (or set `AX_GITHUB_REPO`) |
| Cloudflare account | For telemetry worker (optional) |
| PostHog project | API key for telemetry ingest (optional) |
| OpenAI-compatible API | For explore offload (optional, per user) |

---

## 1. GitHub Releases (`ax upgrade` + install scripts)

### Versions

Headless ax and ax-admin are numbered by year and build: `YEAR.BUILD.0`. The first build of a year is `YEAR.1.0`; every release in that year raises the build number by one (`2026.1.0`, `2026.2.0`, …). A fix on top of a published build raises the last part (`2026.4.1`). Release often: a build may carry one finished change.

Set the next version in the release PR:

```bash
python3 scripts/set-version.py --next      # 2026.4.0 -> 2026.5.0, or YEAR.1.0 in a new year
python3 scripts/set-version.py --show
```

It sets every workspace crate, the ax-admin web UI package and their Cargo.lock entries. The old ax (`ax-web`, `ax-desktop-client`, the Command Center web UI) keeps its version.

### Required assets (nineteen — no partial releases)

Every release publishes, for `linux-x64`, `linux-arm64`, `darwin-x64`, `darwin-arm64`, `win32-x64` and `win32-arm64`:

| Asset | Contents |
|---|---|
| `ax-slim-<platform>.tar.gz` / `.zip` | Headless ax, for `install-slim.sh` / `install-slim.ps1` |
| `ax-admin-<platform>.tar.gz` / `.zip` | ax-admin, for `install-admin.sh` / `install-admin.ps1` |
| `ax-<platform>.tar.gz` / `.zip` | Migration bundle: the same headless ax under the name the retired full ax's `ax upgrade` downloads, so a full ax upgrades to headless |

And once, for every platform:

| Asset | Contents |
|---|---|
| `ax-admin-ui.tar.gz` | The pages of the ax-admin interface, which `ax admin` in headless ax downloads on first start. The job `build-admin-ui` builds it once (`scripts/package-admin-ui.sh`, reproducible) and every headless build gets its SHA-256 as `AX_ADMIN_UI_SHA256`; ax serves no archive with another hash. Each build job stops when the hash is missing, `scripts/check-admin-ui.sh` checks every headless binary against the archive, and the release job checks the file it publishes against the same hash |

`scripts/package-migration-bundles.sh dist` creates the migration bundles from the `ax-slim-*` archives. Verify locally:

```bash
bash scripts/verify-release-assets.sh dist/
```

The Release workflow also signs every release, for free:

- **Build provenance** for every archive and `SHA256SUMS` (`actions/attest-build-provenance`, permission `attestations: write`); `gh attestation verify <archive> --repo GaryWenneker/ax` checks one.
- **Sigstore signature** for every archive and `SHA256SUMS` (`cosign sign-blob`, keyless through the workflow's OIDC identity): `<file>.sigstore.json` is published next to it, and the publish step fails when one is missing. The installers check `SHA256SUMS.sigstore.json` (`AX_VERIFY`; `scripts/test-install-signature.sh` tests that).
- **Self-check**: before upload the job verifies every signature (`cosign verify-blob`) and a sample of attestations (`gh attestation verify`); before publishing it downloads the uploaded `SHA256SUMS`, its signature and one archive and checks them again. A failure stops the release.
- **Images**: `publish-slim-image` signs each pushed image by digest (`cosign sign`, permission `id-token: write`) and verifies it.
- **Operating-system signatures**, so ax installs on managed laptops (App Control, AppLocker, Smart App Control, Gatekeeper, MDM): Windows programs (`ax.exe`, `ax-admin.exe`) through Azure Trusted Signing (`.github/actions/sign-windows`), macOS programs through a Developer ID with notarization (`.github/actions/sign-macos`). Each runs once its account is set up (below); until then Windows programs stay unsigned and macOS programs get an ad-hoc signature, with a warning in the job. Set the repository variable `AX_REQUIRE_SIGNING` to `true` once both are set up: a release then fails instead of shipping an unsigned program.

#### Code signing setup (once)

Windows, Azure Trusted Signing (about $10 a month, Basic plan):

1. In an Azure subscription, create a Trusted Signing account (region, for example West Europe) and complete identity validation (Public Trust). Check first that Microsoft accepts you: individual developers have been limited to some countries; otherwise validate as an organization.
2. Create a certificate profile of type Public Trust.
3. Create an app registration in Entra ID with a client secret, and give it the role **Trusted Signing Certificate Profile Signer** on the account.
4. Repository variables: `AZURE_SIGNING_ENDPOINT` (the account's endpoint, for example `https://weu.codesigning.azure.net/`), `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE`. Repository secrets: `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`.

macOS, Apple Developer Program ($99 a year):

1. Join the Apple Developer Program and create a **Developer ID Application** certificate. Export it with its private key as `.p12`.
2. Create an app-specific password for the Apple ID at appleid.apple.com.
3. Repository variable: `MACOS_SIGNING_IDENTITY`, the full name, for example `Developer ID Application: Your Name (TEAMID)`. Repository secrets: `MACOS_CERTIFICATE_P12` (`base64 -i cert.p12`), `MACOS_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD`.

After the first signed release, update `site/src/content/docs/reference/code-signing.md` (Signatures per platform) and the Signatures section of the installation guide, which until then say that the Windows programs carry no Authenticode signature. Check a download with `Get-AuthenticodeSignature ax.exe` on Windows, and `codesign -dv --verbose=2 ax` and `spctl --assess --type install -vv ax` on macOS.

The verifier fails when an asset is missing, or when a migration bundle holds anything other than the headless binary of the matching `ax-slim-*` archive. Partial uploads break installs: **never** bump `site/public/releases/latest.txt` until every asset passes verification.

### Trunk-based releases

Production source must be merged into `main` through a PR. Feature branches validate and preview only; never publish production from them.

1. Update source and documentation in the same PR, with the next version from `python3 scripts/set-version.py --next`. Keep the download pointer at the last complete published release.
2. Merge only after Linux, Windows, macOS, Clippy, browser tests, and the docs build pass.
3. Successful push CI on `main` starts the Release workflow automatically when its CLI version has not been published yet.
4. The workflow checks out the exact validated main commit, builds the headless ax and ax-admin archives, repacks the migration bundles, uploads a draft, verifies every asset and checksum file, then publishes the release.
5. Only after that does it advance the deployed download pointer and publish the main documentation and Netlify functions. Set repository secrets `NETLIFY_AUTH_TOKEN` and `NETLIFY_SITE_ID` for production deployment; missing secrets fail visibly.
6. Published releases are immutable. Fix a published binary through a new version and PR.

For a retry, run the Release workflow on `main`, optionally supplying the matching version tag:

```bash
gh workflow run release.yml --ref main -f tag=v2026.1.0
```

The maintainer wrapper `scripts/release-tag.ps1` dispatches this guarded workflow. It rejects feature branches, dirty checkouts, local commits outside origin/main, direct version bumps and force-retagging. Production `scripts/deploy-netlify.ps1` likewise requires clean validated main and a fresh build; previews remain available.

### User install (after release exists)

**Windows (PowerShell):**

```powershell
irm https://getax.wenneker.io/install.ps1 | iex
```

**Linux / macOS:**

```bash
curl -fsSL https://getax.wenneker.io/install.sh | sh
```

**Upgrade:**

```bash
ax upgrade
```

**Custom repo:**

```powershell
$env:AX_GITHUB_REPO = "your-org/ax"
```

### Local packaging (maintainer)

Build and package **all six** targets before manual publish, or use Release CI artifacts:

```bash
bash scripts/verify-release-assets.sh dist/
bash scripts/publish-getax-releases.sh v2.0.0   # after dist/ is complete
```

---

## 2. Telemetry ingest (Cloudflare Worker)

Client default endpoint: `https://getax.wenneker.io/v1/events` (Netlify Function on the docs site).

### Netlify (site + telemetry)

The Astro site and telemetry ingest live in `site/`:

```powershell
cd site
.\scripts\deploy-netlify.ps1
```

- **Site:** https://getax.wenneker.io (add custom domain in Netlify + DNS CNAME to your `*.netlify.app` hostname)
- **Telemetry:** `POST https://getax.wenneker.io/v1/events` (redirect to Netlify Function)
- **Env vars** (Netlify UI): `POSTHOG_KEY`, optional `POSTHOG_HOST`

A website change is no application change, so it does not wait for workspace CI. `deploy-netlify.ps1` deploys production from a clean `main` that equals `origin/main` after the site's own `npm run build` and `npm test` pass; it does not ask for a CI run.

### What a website-only change runs

- **CI** (`ci.yml`, started by hand) compares the commit against the newest commit that already passed CI, through `scripts/ci-changes.py`, and runs only the jobs for what changed since: Rust (`backend`), the admin and web UI (`frontend`), the installers (`installers`). A change under `site/` alone runs none of them. When no earlier passing commit is found, everything runs.
- **Rust tests** run with `cargo nextest` on the shipped programs: headless ax (`--no-default-features --features "ax-cli/replication ax-cli/admin ax-admin/embed-ui"`), ax-admin and the library crates, on Linux, macOS and Windows. `ax-web` and `ax-desktop-client` are excluded; clippy still compiles the full build with its tests on Linux. Settings are in `.config/nextest.toml` (profile `ci`).
- **Release gate**: `release.yml` accepts a green CI run on main HEAD or on any commit with the same source tree. Run CI on a pull request branch that is up to date with main; after the merge the release can start without another CI run.
- **Dependency Policy** runs only on pull requests that change a lockfile or manifest, a workflow or Dockerfile (PHP pins), or its own scripts. A website change to `site/package.json` or `site/package-lock.json` is a dependency change and still runs it.
- **CodeQL** uses GitHub's default setup and scans every pull request and push, the site's JavaScript included.

### Cloudflare Worker (optional alternate)

Legacy/alternate ingest at `telemetry.getax.wenneker.io` via `telemetry-worker/`:

1. Add domain zone `wenneker.io` (or edit `telemetry-worker/wrangler.jsonc` to your domain).
2. Install Wrangler: `npm i -g wrangler` and `wrangler login`.

### Deploy locally

```powershell
cd telemetry-worker
npm ci
wrangler secret put POSTHOG_KEY   # paste PostHog project API key
npm run deploy
```

Or use the script:

```powershell
.\scripts\deploy-telemetry.ps1
```

Requires env `CLOUDFLARE_API_TOKEN` (and `POSTHOG_KEY` as wrangler secret).

### Deploy via GitHub Actions

1. Repo secrets: `CLOUDFLARE_API_TOKEN`, `POSTHOG_KEY` (set once via wrangler on account).
2. Actions → **Deploy telemetry worker** → Run workflow.

### Dev without custom domain

Edit `telemetry-worker/wrangler.jsonc`:

- Set `"workers_dev": true`
- Remove or comment `routes`

Deploy, then set on clients:

```powershell
$env:AX_TELEMETRY_ENDPOINT = "https://ax-telemetry.<your-subdomain>.workers.dev/v1/events"
```

### User controls

```bash
ax telemetry status
ax telemetry off
```

---

## 3. Explore offload (BYO endpoint)

No central service required. Each machine configures its own endpoint:

```bash
ax offload set-endpoint https://api.openai.com/v1 --key-env OPENAI_API_KEY
export OPENAI_API_KEY=sk-...
ax explore "how does auth work"
```

Or via env only (no file):

```powershell
$env:AX_OFFLOAD_URL = "https://api.cerebras.ai/v1"
$env:AX_OFFLOAD_KEY = "your-key"
```

Disable for one session:

```powershell
$env:AX_OFFLOAD_DISABLE = "1"
```

### Context savings tracking (v2.1.5+)

Each ax MCP graph call logs response size and an estimated counterfactual file-read cost in `~/.ax/usage.db` (local SQLite, global across projects).

```bash
ax savings                              # month to date (default)
ax savings --period week --json
ax savings import --all                 # Cursor + Claude Code session logs
ax web                                  # Savings tab in the sidebar (enable in Settings)
```

Period filters: `week`, `month_to_date`, `month` (30 days), `year`, `custom` (with `--from` / `--to`).

See [Token savings guide](https://getax.wenneker.io/guides/token-savings/) for the estimation formula.

---

## 4. Docs site

```bash
cd site
npm ci
npm run build    # output in site/dist
npm run dev      # local preview
```

Deploy `site/dist` to Netlify, Cloudflare Pages, or GitHub Pages.

---

## 5. Checklist

| Step | Command / action |
|------|------------------|
| Tests green | CI on the up-to-date PR branch (`cargo nextest run --workspace --exclude ax-web --exclude ax-desktop-client --no-default-features --features "ax-cli/replication ax-cli/admin ax-admin/embed-ui"`) |
| Release validated main | `gh workflow run release.yml --ref main`; it accepts CI on main HEAD or on a commit with the same tree |
| Verify all 6 assets | `bash scripts/verify-release-assets.sh dist/` |
| Verify GH + getax URLs | Each `https://getax.wenneker.io/releases/<tag>/ax-*` returns 200 |
| Docs updated | installation.md, PRODUCTION.md, README, npm docs |
| Install smoke test | `install.sh` / `install.ps1` on macOS, Linux/WSL2, Windows |
| Telemetry deploy | `scripts/deploy-telemetry.ps1` or GH workflow |
| Offload smoke test | `ax offload set-endpoint ...` + `ax explore` |

---

## Environment variables (reference)

| Variable | Purpose |
|----------|---------|
| `AX_GITHUB_REPO` | `owner/repo` for upgrade/install (default `GaryWenneker/ax`) |
| `AX_TELEMETRY_ENDPOINT` | Override telemetry ingest URL |
| `AX_TELEMETRY=0` | Disable telemetry this process |
| `DO_NOT_TRACK=1` | Disable telemetry (standard) |
| `AX_OFFLOAD_URL` | OpenAI-compatible base URL (`…/v1`) |
| `AX_OFFLOAD_KEY` | API key for offload |
| `AX_OFFLOAD_DISABLE=1` | Disable offload this session |
| `CLOUDFLARE_API_TOKEN` | Wrangler deploy (maintainer) |
