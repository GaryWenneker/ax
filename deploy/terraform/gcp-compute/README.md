# ax remote MCP server on Google Compute Engine (Terraform / OpenTofu)

Deployment Center: <https://getax.wenneker.io/deploy/>

Creates one shielded VM (Ubuntu 24.04 LTS, default `e2-small`, 20 GB `pd-balanced` boot
disk), a static external IP, a firewall rule for 80/tcp, 443/tcp and 443/udp on the VM's
network tag, an optional SSH rule (only when `ssh_source_cidrs` is set), and a dedicated
service account that may only write logs and metrics (`roles/logging.logWriter`,
`roles/monitoring.metricWriter`, scopes `logging-write` and `monitoring-write`). OS Login is
on and project-wide SSH keys are blocked. The shared cloud-init user data installs Podman, ax
(`ghcr.io/garywenneker/ax-slim:2026.13.12-server`) and Caddy; the checkout, the index and the
memories live on a Podman volume on the boot disk.

```bash
gcloud auth application-default login
gcloud services enable compute.googleapis.com --project MY_PROJECT
export TF_VAR_api_key="$(openssl rand -hex 32)" TF_VAR_repo_url=https://github.com/OWNER/REPO
terraform init      # or: tofu init
terraform apply -var project=MY_PROJECT -var domain=ax.example.com
```

Then create the A record from `terraform output dns_records`.

| Variable | Default | Meaning |
|---|---|---|
| `project` | (required) | Google Cloud project ID |
| `domain` | (required) | DNS name; `AX_PUBLIC_URL` is `https://<domain>` |
| `repo_url` / `api_key` | (required, sensitive) | `AX_REPO_URL` / `AX_API_KEY` (32+ characters) |
| `api_key_write` / `project_id` | `false` / `project` | `AX_API_KEY_WRITE` / `AX_PROJECT_ID` |
| `region` / `zone` | `europe-west4` / `europe-west4-a` | |
| `machine_type` | `e2-small` | `t2a-*` and `c4a-*` select the arm64 image (`c4a` needs a Hyperdisk boot disk: not supported by this module) |
| `boot_disk_size_gb` | `20` | |
| `network` / `subnetwork` | `default` / null | |
| `ssh_source_cidrs` | `[]` | for example `35.235.240.0/20` for IAP TCP forwarding |

The auto-mode `default` network comes with a `default-allow-ssh` rule open to `0.0.0.0/0`.
This module does not delete it; use a custom network or remove that rule.

Outputs: `mcp_url`, `ipv4_address`, `dns_records`, `ssh_command`. Validated with
`terraform validate` and `tofu validate`; not applied.
