# Universal deployment and distribution

Status: draft, in progress. Owner request of 2026-11-28 ("AX Universal Deployment & Distribution").
Plan: [PLAN.md](PLAN.md). Evidence: [EVIDENCE.md](EVIDENCE.md).

## Goal

Every way to run Ax that actually works is described in one machine-readable registry
(`deploy/registry/registry.json`), has a template in `deploy/`, is validated in CI, and is
offered on the website's deployment centre (`/deploy/`) with an honest status.

## What Ax is when deployed (facts from the repository and the published images)

These facts decide what each platform can offer. They were checked on 2026-11-28 against
`origin/main`, `slim/README.md`, `slim/ax-serve-repo.sh`, `slim/Dockerfile.release` and
`ghcr.io/garywenneker/ax-slim`.

| Fact | Value | Source |
|---|---|---|
| Published container image | `ghcr.io/garywenneker/ax-slim`, tags `<v>`, `<v>-ubuntu`, `<v>-server` and `latest*`, `linux/amd64` and `linux/arm64` | GHCR tag list and image index |
| Newest published release | v10.1.2 (`site/public/releases/latest.txt`); v10.1.3 is merged but has no release or images | `gh release list`, GHCR |
| Server workload | `-server` image, entry point `ax-serve-repo`: clones `AX_REPO_URL`, runs `ax init`, serves `ax mcp remote serve` | `slim/ax-serve-repo.sh` |
| Network | one TCP port, `PORT` (default 8080), plain HTTP; TLS is terminated by a proxy or ingress | same |
| Endpoint | `<AX_PUBLIC_URL>/projects/<AX_PROJECT_ID>/mcp`, `Authorization: Bearer <AX_API_KEY>` | same |
| Health | `GET /health` answers `{"ready":true}` | `crates/ax-mcp/src/remote/server.rs` |
| Shutdown | graceful on SIGTERM (measured: 1 s, exit 0) | server.rs, Podman run |
| User | non-root `ax`, uid 10001, `HOME=/home/ax` | `slim/Dockerfile.release` |
| State | checkout and `.ax/` (SQLite WAL + `flock`) under `AX_WORKDIR` (default `/tmp/project`); user state under `$HOME/.ax` | README, entry script |
| Storage rule | `.ax/` must be on a local disk or a block volume; SQLite WAL is not safe on SMB/NFS (Azure Files, EFS, Filestore, Cloud Storage FUSE) | `slim/README.md` (Concurrency) |
| Writers | one server per project; several containers must never share one `.ax/` | same |
| Authentication | API key (SHA-256 stored), read-only unless `AX_API_KEY_WRITE=1`; built-in OAuth is configured but nobody can approve it in the headless build | entry script |
| Admin interface | `ax-admin` is a desktop client (`install-admin.sh`), not a server component; management pages need an API key with the admin grant, which `ax-serve-repo` in 10.1.2 cannot issue | `crates/ax-mcp/src/remote/api_keys.rs` |
| Replication, Primary/Replica, UDP discovery, passkeys | full ax only (`ax server`, `ax web`), which is being phased out; no full-ax image is published | `slim/README.md`, `guides/phase-out.md` |
| Native binaries | `install-slim.sh` / `install-slim.ps1`: Linux x64/arm64 (static musl), macOS, Windows, WSL2 | `slim/README.md` |

Consequences that every template follows:

1. One instance per project. No platform gets more than one replica of the server.
2. Persistent state only on block storage (Docker/Podman volume, Kubernetes `ReadWriteOnce`
   on a block storage class, a VM disk). Where a platform offers only network file
   storage, the template runs without persistent state: the checkout and index are rebuilt
   at every start, and memories written by clients are lost on restart. The registry says so.
3. With a volume, `HOME=/home/ax` and `AX_WORKDIR=/home/ax/project` on the volume, so the
   checkout, the index and user state survive restarts (verified on Podman).
4. TLS always: `AX_PUBLIC_URL` must be `https://`. Platforms with HTTPS ingress use it;
   self-hosted templates put Caddy in front.
5. The API key is a secret of the platform (secret, Key Vault reference, Secrets Manager,
   Kubernetes Secret, env file with mode 600). No template contains a key.
6. Images are pinned to a published version (`<v>-server`); `latest` is never written.

## Profiles

| Profile | Meaning | Available |
|---|---|---|
| minimal | one server, no volume, evaluation | everywhere the server runs |
| standard | one server, volume (where possible), HTTPS, restart policy, health check | where block storage exists; elsewhere marked "state rebuilt on restart" |
| server | standard plus write access for agents and connection from `ax-admin` | where standard is |
| enterprise | standard plus private networking (no public endpoint), platform secret store, central logs | Kubernetes (AKS, EKS, GKE, generic), Azure Container Apps (internal) |
| replica | connect to an existing Ax server | unsupported: no published image has replication |
| high-availability | several instances | unsupported: one writer per project |

## Status values

- verified: deployed and tested end to end (health, auth, restart, persistence) with evidence.
- validated: templates pass the platform's own validator (and schema checks); not deployed.
- experimental: a template exists, with a known gap that is named.
- unsupported: the platform cannot meet Ax's runtime needs today; the reason is named.

No template is deployed to a paid cloud account without the owner's explicit authorisation.

## Acceptance criteria

Each criterion is checked by the command or evidence named in EVIDENCE.md.

- AC1 Registry: `deploy/registry/registry.json` validates against `deploy/registry/schema.json` (versioned, `$id` with version) and holds every platform in the request, including the unsupported ones with a reason.
- AC2 No fiction: every image reference in the registry and templates resolves on GHCR for linux/amd64 and linux/arm64; every template path in the registry exists.
- AC3 Pinning: no template or generated command uses a `latest` tag; one script sets the pinned version everywhere.
- AC4 Templates: every entry with status verified, validated or experimental has template files that pass the validator named in the registry.
- AC5 Security defaults: non-root, no credentials in files, admin endpoints not public by default, key read-only unless asked, one replica, network restricted where the platform allows.
- AC6 Verified entries: Docker/Podman server with volume verified on a real engine (health 200, 401 without key, MCP initialize with key, SIGTERM stop, restart keeps state).
- AC7 Website: `/deploy/` is generated from the registry: categories, search, filters, provider cards with status, profiles, resources, storage, limitations, docs and source links, and the deployment action.
- AC8 Configurator: picks platform, version, profile, architecture, resources, hostname, networking, auth, admin, write access; offers only valid options; generates the configuration and commands and downloads a package; no credential leaves the browser.
- AC9 One-click: buttons only where the provider supports them (Deploy to Azure, Render, Koyeb, DigitalOcean); none simulated.
- AC10 CI: a workflow validates the registry, all templates, the container start-up test and the site build on every change to `deploy/` or `site/`.
- AC11 Release: the release flow sets the registry version only after the images exist, then validates.
- AC12 Maintenance: a scheduled workflow checks images, links, newer releases and validators, writes a health report and opens a pull request or issue.
- AC13 Website published to Netlify and the production `/deploy/` page checked on desktop and mobile.
- AC14 The homepage deploy buttons and the docs read from the registry; no second hand-kept list.
