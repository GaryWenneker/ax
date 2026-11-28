# Evidence: universal deployment and distribution

All runs on 2026-11-28 on macOS arm64 (Podman 5 machine, applehv), in the worktree of branch
`feat/universal-deployment`, against `ghcr.io/garywenneker/ax-slim:10.1.2-server`. Rerun with
the commands shown.

## Podman

Server image with a volume, exactly as `deploy/docker/run.sh` (same steps as `deploy/tests/smoke.sh podman`):

| Check | Result |
|---|---|
| `GET /health` | `{"ready":true}` |
| MCP `initialize` without a key | HTTP 401 |
| with a wrong key | HTTP 401 |
| with the key | JSON-RPC result with `capabilities.tools` |
| `podman stop -t 30` (SIGTERM) | stopped in 1 s, exit code 0 |
| `podman start` on the same volume | healthy again; checkout HEAD unchanged (`7fd1a60`), `.ax/ax.db` kept |
| image | `arm64`, user `ax` (uid 10001) |

Compose (`deploy/docker/compose.yaml`, ax service, `podman compose` with docker-compose as provider):
`config` valid; the `ax` container reached `healthy` through the Compose health check; the index
(`ax.db`, `ax.db-wal`, `ax.lock`) was on the `ax-data` volume.

Quadlet (`deploy/podman/quadlet/*`): Podman 5.6.2's generator (Fedora 41 container,
`podman-system-generator --dryrun`) turns the four units into `ax-data-volume.service`,
`ax-mcp-network.service`, `ax-mcp.service` and `ax-caddy.service`. A first version used `$` in
`HealthCmd`, which systemd would expand; it was replaced by a TCP check, and the check exits 1
when nothing listens.

## Validators

`bash deploy/scripts/validate.sh` with every tool installed: 39 checks, 0 failed, 0 skipped.

| Area | Tool | Result |
|---|---|---|
| Registry | `check-registry.mjs` (JSON Schema 2020-12, references, files, pins, BOM) | 53 entries, 107 files, 0 errors |
| Registry online | `check-registry.mjs --online` | `10.1.2`, `10.1.2-ubuntu`, `10.1.2-server` each amd64 + arm64; deploy links answer (Azure portal 403 to an anonymous request) |
| cloud-init | `cloud-init schema` (Ubuntu 24.04 container) | Valid schema |
| Shell | `shellcheck` | 0 findings |
| Compose | `docker compose config` | valid |
| YAML / JSON / TOML / XML | `yamllint` relaxed, `json.tool`, `tomllib`, `xmllint` | valid |
| Azure | `az bicep build` + `az bicep lint`, generated ARM compared to the committed file | 4 templates, no diagnostics, ARM up to date |
| AWS | `cfn-lint` 1.61.0 | 0 errors, 0 warnings, 0 informational |
| Terraform / OpenTofu | `fmt -check`, `init -backend=false`, `validate` | 4 modules + shared module valid with both |
| Kubernetes | `kustomize build` + `kubeconform -strict` (1.31.0) | base 6/6, enterprise 7/7, OpenShift 7/7 (Route against its OpenShift schema) |
| Helm | `helm lint --strict`, `helm template` + `kubeconform` | default, AKS, EKS, GKE values valid; `http://` public URL and `latest` tag refused |
| Nomad | `nomad fmt -check`, `nomad job validate` (and against `nomad agent -dev`) | valid |
| Pulumi | `npx tsc --noEmit` | exit 0 |
| Ansible | `ansible-playbook --syntax-check`, `ansible-lint --profile production` | passed, 0 failures |
| Workflows | `actionlint` | no findings in the new workflows |

## Website

`cd site && npm test`: 119 tests, 0 failed, including the 7 tests of `tests/deploy-centre.test.ts`
and the updated container, Azure and Koyeb tests. `npm run build` writes `/deploy/` with
53 cards. A Netlify draft showed:

- `/deploy/` as HTML (a header rule had served everything under `/deploy/` as JSON, which also
  mislabelled the YAML downloads; fixed in `site/netlify.toml`);
- search "kubernetes": 12 of 53; status unsupported: 1 of 53; no horizontal scroll;
- configurator: Azure VM asks for a hostname and offers amd64/arm64 and a Deploy to Azure link;
  Container Apps asks no hostname, offers private networking and shows the storage limitation;
  Synology offers no resource fields and produces `ax.env` and the commands.

## Not verified

- Docker Engine: runs in CI (`deploy-templates.yml`, ubuntu-latest and ubuntu-24.04-arm).
- No cloud deployment was made (no authorisation for billable resources): every cloud entry is
  validated or experimental, never verified.

## Docker Engine (CI)

GitHub Actions run 46195676379 of workflow "Deployment templates" on commit `83d55d55`
(<https://github.com/GaryWenneker/ax/actions/runs/46195676379>), all jobs green:

| Job | Runner | Result |
|---|---|---|
| validate | ubuntu-latest | every validator (`AX_VALIDATE_REQUIRE_ALL=1`), `cloud-init schema`, `check-registry.mjs --online` |
| start-up | ubuntu-latest (amd64) | `deploy/tests/smoke.sh docker` passed; Compose stack healthy and `/health` through Caddy over HTTPS |
| start-up | ubuntu-24.04-arm (arm64) | the same |

The `docker` entry is verified on this evidence.
