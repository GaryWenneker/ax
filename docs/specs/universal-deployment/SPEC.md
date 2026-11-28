# Universal deployment and distribution

Status: **Draft — awaiting owner review.** Captured 2026-11-28 from the assignment "AX Universal
Deployment & Distribution". Captured, not approved: per the repository's spec rule, implementation
on branch `deploy/universal-deployment` proceeds against this draft and the owner approves or
amends it. The ax MCP server and CLI were not available in the authoring session (Mode: DEGRADED),
so the spec lives here in `docs/specs/` and is not yet registered with `ax spec`.

Plan: [PLAN.md](PLAN.md). Evidence: [EVIDENCE.md](EVIDENCE.md).

## Goal

Anyone can find, configure and run ax on the infrastructure they already use — a laptop, a NAS, a
VM, Kubernetes or a cloud account — from one page on the website (`/deploy/`), with templates that
match the real runtime and an honest status for every platform. One machine-readable registry is the
only list of platforms; the website, the docs and validation read it.

## Runtime facts this spec rests on

Taken from the repository on 2026-11-28 (main `dc3183c`), not from assumptions.

| | Remote MCP server ("server image") | Standalone knowledge node |
|---|---|---|
| Binary | headless ax (`ax-slim`, static musl) | full ax (`ax server`, needs the `web` feature) |
| Image | `ghcr.io/garywenneker/ax-slim:<version>-server`, published by `release.yml` → `publish-slim-image` for `linux/amd64` and `linux/arm64` | **none published**; `Dockerfile.standalone` builds it from source |
| Entry | `ax-serve-repo` (`slim/ax-serve-repo.sh`): clone `AX_REPO_URL`, `ax init`, `ax mcp remote serve` | `ax server run --config FILE` |
| Network | one HTTP port, `$PORT` (default 8080); plain HTTP, TLS by ingress or proxy | TCP 9070 (HTTP API); UDP 9072 authenticated push, LAN only, optional |
| Health | `GET /health` | `GET /health` |
| Auth | bearer `AX_API_KEY` (≥ 32 chars, stored as SHA-256), read-only unless `AX_API_KEY_WRITE=1` | per-project token env vars (≥ 32 chars), names in config |
| State | checkout and index in `AX_WORKDIR` (default `/tmp/project`), user state in `$HOME/.ax`; rebuilt on start | project `.ax/` (SQLite, WAL) and config; must persist |
| Required env | `AX_REPO_URL`, `AX_API_KEY`, `AX_PUBLIC_URL` (auto on Render, Koyeb, Railway, Container Apps) | `AX_SERVER_KNOWLEDGE_TOKEN` (or the names in the config) |
| User | uid 10001 (`ax`) | uid 10001 (`ax`) |

Consequences:

- **R1 — SQLite stays on local disk.** `.ax/` needs working `flock` and WAL shared memory; Azure
  Files/SMB and NFS do not provide them reliably (`slim/README.md`, Concurrency). Templates never put
  `.ax/` on a network filesystem. Where a platform only offers network storage, the server image
  runs on ephemeral local disk and re-indexes on start.
- **R2 — One instance per project.** No template runs more than one replica of a writing ax against
  one store. There is **no High Availability profile**: the architecture has one primary and no
  election (`docs/specs/standalone-ax.md`). Kubernetes uses `replicas: 1` and `strategy: Recreate`.
- **R3 — No UDP discovery in the cloud.** UDP 9072 is a LAN optimisation. Cloud and Kubernetes
  templates disable it (`--push-port 0`); replicas use the static primary URL and HTTPS polling.
- **R4 — TLS outside ax.** `ax mcp remote serve` and `ax server` speak HTTP. Every internet-facing
  template puts TLS in front (platform ingress, load balancer with certificate, or Caddy).
- **R5 — Versions are pinned.** Templates name `ax-slim:<version>-server` for the release in
  `site/public/releases/latest.txt`. `latest` tags appear only where a platform button cannot take
  a version (the existing `render.yaml`), and that is listed as a limitation.
- **R6 — No cloud dependency in ax.** Nothing here changes the ax binary or makes it call a cloud
  service.

## Profiles

| Profile | Runtime | Definition |
|---|---|---|
| `minimal` | server image | One instance, local only (`127.0.0.1`), ephemeral state, for evaluation. |
| `standard` | server image | One instance, HTTPS, bearer key, restart policy, health check, optional state volume for `$HOME/.ax`. |
| `server` | standalone node, role primary | Headless knowledge node with persistent `.ax/` and config volume, TCP 9070 behind TLS; UDP push off unless on a private LAN. |
| `replica` | standalone node, role replica | Connects to an existing primary by static HTTPS URL and per-project token; polling sync. |
| `enterprise` | either | `standard` or `server` plus private networking (no public ingress), secrets from the platform's secret store, logs to the platform, documented backup of the state volume. |
| `high-availability` | — | **Not offered.** See R2. Listed in the registry as unsupported with the reason. |

`server` and `replica` need the standalone image, which is not published. Until the owner decides
to publish it (see Open decisions), those profiles build it with `Dockerfile.standalone` and are
**Experimental**.

## Registry

`deploy/registry/registry.json`, validated by `deploy/registry/registry.schema.json` (JSON Schema
2020-12, `schemaVersion` 1). One entry per deployment method with every field the assignment lists:
id, provider, display name, category, logo, description, profiles, OS/architectures, required
configuration, image, template paths, deploy URL, install commands, docs URL, CPU/memory, storage,
networking, authentication, limitations, support status, validation status and evidence, last
validation date, compatible ax versions. Version-dependent strings use the token `{version}`, which
`deploy/scripts/render.mjs` replaces with the release from `site/public/releases/latest.txt`.

Statuses (assignment §10): `verified` (deployed and tested end to end), `validated` (templates
checked by a validator that ran, no full deployment), `experimental` (exists, validation incomplete
or known limits), `unsupported` (cannot meet the runtime conditions; reason required).

## Repository layout

`deploy/` (registry, templates per platform, `scripts/`, `tests/`, `docs/`) next to the existing
`deploy/standalone/`, `slim/azure/`, `render.yaml` and `site/public/deploy/containers/`, which stay
where they are and are referenced from the registry, so existing buttons and links keep working.

## Website

`/deploy/` on getax.wenneker.io, built from the registry at build time: search, category filters,
compact provider cards (logo, name, services, status, profiles, minimum resources, storage, limits,
docs, one action) and a configurator that offers only the fields valid for the chosen method and
profile and generates the config and commands in the browser. Actions use only official mechanisms
(Deploy to Azure, Deploy to Render, Koyeb deploy URL); there is no simulated one-click. No
credentials are collected; the page sends nothing anywhere. Look: the landing page's near-black
monochrome system (`minimal-home.css`), the owner's mockup of 2026-11-28 (title "Deploy AX
anywhere.", search, filter pills, two-column cards on mobile).

## Validation, release and maintenance

- `deploy/scripts/validate.mjs` (Node, no dependencies) checks the registry against the schema and
  the files on disk, version pins, secure defaults (no `latest`, no baked secrets, no public admin,
  non-root, single replica) and template syntax that can be checked without third-party tools.
- `.github/workflows/deploy-validate.yml` runs that plus Bicep build, ARM/CloudFormation lint,
  Helm lint, Kubernetes schema validation, OpenTofu/Terraform validate, shellcheck and Compose.
- `.github/workflows/deploy-maintenance.yml` checks image availability for the pinned release,
  deploy links and registry freshness, and writes a health report.
- Both are **manual-only** (`workflow_dispatch`) because the owner suspended automatic pipelines on
  2026-10-11. The release pipeline is not changed in this phase; the render script is the step it
  will call (see Open decisions).

## Security defaults

Non-root (uid 10001), least privilege, `allowPrivilegeEscalation: false`, read-only root filesystem
where the runtime allows, secrets only from the platform's secret store or an `.env` the user fills
in, no default key, no public admin endpoint, no anonymous access, loopback binding for local
profiles, explicit confirmation before billable resources (every cloud action happens in the user's
own account, started by the user).

## Acceptance criteria

Each criterion is checked off only with evidence in [EVIDENCE.md](EVIDENCE.md).

| ID | Criterion |
|---|---|
| UD-01 | Every platform in assignment §3 has a registry entry with a status and, if not `verified`, a reason. |
| UD-02 | The registry validates against its schema; every referenced template file exists. |
| UD-03 | No registry entry or template references an image tag other than `ax-slim:{version}-server`, `ax-slim:<pinned>-server` or the standalone image built locally; `latest` only where listed as a limitation. |
| UD-04 | Every template with persistent state keeps `.ax/` on block or local storage (R1). |
| UD-05 | No template runs more than one ax instance per store; no HA profile is offered (R2). |
| UD-06 | Cloud and Kubernetes templates disable UDP push; replica templates use a static primary URL (R3). |
| UD-07 | Every internet-facing template terminates TLS outside ax (R4). |
| UD-08 | No template contains a credential, default key or anonymous access; local profiles bind to loopback. |
| UD-09 | Containers run as a non-root user; Kubernetes pods drop all capabilities and forbid privilege escalation. |
| UD-10 | `node deploy/scripts/validate.mjs` passes. |
| UD-11 | `render.mjs` produces version-pinned templates and download packages under `site/public/deploy/` from the registry. |
| UD-12 | `/deploy/` lists every registry entry, filters by category and search, and shows status, profiles, resources, storage, limits, docs and an action per card. |
| UD-13 | The configurator shows only valid fields and generates config/commands that match the templates. |
| UD-14 | Site tests cover registry ↔ page ↔ files consistency and pass with `npm test`. |
| UD-15 | `deploy-validate.yml` and `deploy-maintenance.yml` exist, pass `actionlint`, and are manual-only. |
| UD-16 | Existing deploy buttons, container downloads and their tests keep working. |
| UD-17 | The site builds and the page is checked at desktop and mobile width. |
| UD-18 | Published to Netlify and verified in production. |

UD-17 and UD-18 depend on steps the repository's `AGENTS.md` reserves for the owner (Netlify) or
that the authoring sandbox could not run (npm registry unreachable); see EVIDENCE.md.

## Open decisions for the owner

1. **Approve this spec** (or amend it) and register it with `ax spec`.
2. **Publish the standalone image** (`ghcr.io/garywenneker/ax-standalone:<version>`, from
   `Dockerfile.standalone`) so `server` and `replica` profiles stop requiring a local build.
3. **Release integration:** add `node deploy/scripts/render.mjs` and `validate.mjs` to
   `release.yml` → `build-docs` (after `latest.txt` is written). Not done here: pipelines are
   suspended.
4. **Schedules:** enable the commented `schedule:` in `deploy-maintenance.yml` when automation
   resumes.
5. **AWS Launch Stack:** CloudFormation quick-create needs the template in an S3 bucket. Provide a
   public bucket or keep CLI/console upload only.
6. **Render:** `render.yaml` uses `latest-server` because the Render button cannot take a version;
   keep, or switch to a pinned tag updated per release.
7. **Production deploy** of the website through the owner's process.
