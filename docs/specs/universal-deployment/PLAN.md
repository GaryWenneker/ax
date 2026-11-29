# Plan: universal deployment and distribution

Spec: [SPEC.md](SPEC.md). Request: [REQUEST.md](REQUEST.md). Evidence: [EVIDENCE.md](EVIDENCE.md).

## Phases

| # | Phase | Output | Acceptance criteria |
|---|---|---|---|
| 1 | Analysis | facts table in SPEC.md, Podman run of the published server image | AC6 (Podman) |
| 2 | Registry | `deploy/registry/schema.json` (v1), `registry.json`, `deploy/scripts/check-registry.mjs` | AC1, AC2, AC3 |
| 3 | Shared base | `deploy/docker`, `deploy/podman/quadlet`, `deploy/scripts/install-host.sh`, generated `deploy/cloud-init/user-data.yaml` | AC4, AC5 |
| 4 | Platform templates | Azure (Bicep + ARM), AWS (CloudFormation), Kubernetes/Kustomize/OpenShift/Helm/Nomad/Pulumi, Terraform/OpenTofu, Ansible, NAS, Portainer, DigitalOcean, Fly.io, Railway, Koyeb, Render | AC4, AC5 |
| 5 | Validation | `deploy/scripts/validate.sh`, `deploy/tests/smoke.sh`, workflow `deploy-templates.yml` | AC6, AC10 |
| 6 | Release and maintenance | `deploy/scripts/set-version.mjs`, job `deployment-templates` in `release.yml`, workflow `deploy-maintenance.yml` | AC3, AC11, AC12 |
| 7 | Website | `/deploy/` page, configurator, published templates (`site/scripts/write-deploy-assets.mjs`), homepage buttons from the registry | AC7, AC8, AC9, AC14 |
| 8 | Publication | commit, push, Netlify production deploy, checks on desktop and mobile | AC13 |

## Decisions

- One registry file is the source; the site copies it at build time and never keeps its own list.
- Persistence only on block storage; platforms with only network file storage run without a volume and say so.
- Docker is "validated" until the start-up test passes on Docker Engine in CI; Podman is "verified" from the run on 2026-11-28.
- No Launch Stack button (AWS needs S3-hosted templates), no App Runner template (ECR only), no replica or high-availability profile (no image with replication; one writer per project).
- The ax-admin admin grant cannot be issued by `ax-serve-repo`; every server entry names this limitation instead of claiming admin support.

## Open items

- Docker Engine start-up test and Compose-with-Caddy test run in CI (`deploy-templates.yml`, amd64 and arm64); promote `docker` to verified when they pass.
- No cloud entry is verified: that needs a deployment in a paid account, which needs the owner's explicit authorisation.
- `ax-serve-repo` could accept an `AX_API_KEY_ADMIN` setting so hosted servers support the ax-admin management pages; that is a product change for a release.
