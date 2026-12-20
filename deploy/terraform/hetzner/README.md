# ax remote MCP server on Hetzner Cloud (Terraform / OpenTofu)

Deployment Center: <https://getax.wenneker.io/deploy/>

Creates one Hetzner Cloud server (Ubuntu 24.04, default `cax11`: 2 Arm vCPU, 4 GB), a
firewall that allows only 80/tcp, 443/tcp and 443/udp (and 22/tcp from `ssh_source_cidrs`,
empty by default), and the SSH key for root. The shared cloud-init user data installs
Podman, ax (`ghcr.io/garywenneker/ax-slim:2026.13.11-server`) and Caddy. The checkout, the index
and the memories live on a Podman volume on the server disk.

```bash
export HCLOUD_TOKEN=...
export TF_VAR_api_key="$(openssl rand -hex 32)" TF_VAR_repo_url=https://github.com/OWNER/REPO
terraform init      # or: tofu init
terraform apply -var domain=ax.example.com -var "ssh_public_key=$(cat ~/.ssh/id_ed25519.pub)"
```

Then create the A and AAAA records from `terraform output dns_records`. Caddy gets the
certificate once they resolve; the first start indexes the repository (up to 15 minutes).

| Variable | Default | Meaning |
|---|---|---|
| `domain` | (required) | DNS name; `AX_PUBLIC_URL` is `https://<domain>` |
| `repo_url` | (required, sensitive) | `AX_REPO_URL` |
| `api_key` | (required, sensitive) | `AX_API_KEY`, at least 32 characters |
| `ssh_public_key` | (required) | root's key; no root password is e-mailed |
| `api_key_write` | `false` | `AX_API_KEY_WRITE=1` |
| `project_id` | `project` | `AX_PROJECT_ID` |
| `server_type` / `location` | `cax11` / `fsn1` | a `cx`/`cpx` type for x86 |
| `ssh_source_cidrs` | `[]` | networks allowed to reach SSH |
| `name`, `labels`, `hcloud_token` | `ax-mcp`, `{}`, from `HCLOUD_TOKEN` | |

Outputs: `mcp_url`, `ipv4_address`, `ipv6_address`, `dns_records`. Validated with
`terraform validate` and `tofu validate`; not applied.
