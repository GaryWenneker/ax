# deploy/

Templates for running ax on your own infrastructure. The website's deployment centre
(<https://getax.wenneker.io/deploy/>) is built from the same files.

**Source of truth:** [`registry/registry.json`](registry/registry.json), validated by
[`registry/registry.schema.json`](registry/registry.schema.json) (schema version 1). Every
platform, its status, limits and template files are listed there and nowhere else. The design and
acceptance criteria are in [docs/specs/universal-deployment](../docs/specs/universal-deployment/SPEC.md).

## What runs

Almost every template runs the **remote MCP server image**
`ghcr.io/garywenneker/ax-slim:<version>-server` (amd64 and arm64): it clones `AX_REPO_URL`,
indexes it and serves `<AX_PUBLIC_URL>/projects/project/mcp` to clients that send
`Authorization: Bearer <AX_API_KEY>`. One instance per repository, TLS in front, index on local
disk. `standalone/` runs the **standalone knowledge node** (`ax server`, primary/replica), which has
no published image yet.

## Layout

| Path | Contents |
|---|---|
| `registry/` | registry and schema |
| `cloud-init/` | `ax-mcp.tpl.yaml` → generated `ax-mcp.yaml`, used by every VM template |
| `linux/` | systemd unit, installer and Caddyfile for a host without containers |
| `kubernetes/` | Kustomize base and overlays (`ingress`, `private`, `openshift`) |
| `helm/ax-mcp/` | Helm chart |
| `azure/` | Bicep: Container Apps, Container Instances, App Service, VM |
| `aws/` | CloudFormation: Fargate/ECS, EC2 (`ax-mcp-ec2.yaml` is generated) |
| `gcp/` | Cloud Run (Terraform and service YAML), Compute Engine |
| `terraform/` | reusable `ax-cloud-init` module and a Hetzner configuration (Terraform and OpenTofu) |
| `digitalocean/`, `fly/`, `nomad/`, `nas/unraid/` | platform-native files |
| `ansible/`, `pulumi/` | playbook, Pulumi program |
| `standalone/` | Compose file for the standalone knowledge node |
| `scripts/` | `render.mjs`, `validate.mjs`, shared `lib.mjs` |
| `tests/` | `check_syntax.py` |

Existing files elsewhere stay where they are and are referenced from the registry:
`site/public/deploy/containers/` (Compose and Podman Quadlet bundle), `slim/azure/` (the Deploy to
Azure templates) and `render.yaml`.

## Commands

```bash
node deploy/scripts/render.mjs           # generated templates + site/public/deploy output
node deploy/scripts/render.mjs --bump    # after latest.txt moves: re-pin every template
node deploy/scripts/render.mjs --check   # generated files up to date?
node deploy/scripts/validate.mjs         # registry, files, pins, secure defaults
python3 deploy/tests/check_syntax.py     # YAML/TOML/XML/JSON syntax + JSON Schema
```

CI: `.github/workflows/deploy-validate.yml` adds Bicep, cfn-lint, Helm, kubeconform, OpenTofu,
shellcheck and actionlint. `.github/workflows/deploy-maintenance.yml` checks image availability and
links and writes a health report. Both are manual-only while automatic pipelines are suspended.

## Adding a platform

1. Add the template files under `deploy/<platform>/`.
2. Add an entry to `registry/registry.json` with an honest `status` and `statusReason`.
3. Pin the image to the release in `site/public/releases/latest.txt`; add a pattern to
   `PIN_PATTERNS` in `scripts/lib.mjs` if the pin has a new shape.
4. Run the commands above. The website picks the entry up on the next build.

Provider logos in `site/public/logos/providers/` come from [Simple Icons](https://simpleicons.org)
(CC0; trademarks belong to their owners), except `azure.svg` (existing site asset), and the
`aws`, `oracle` and `cloudinit` marks, which are plain text or generic glyphs.
