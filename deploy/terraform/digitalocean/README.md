# ax remote MCP server on a DigitalOcean Droplet (Terraform / OpenTofu)

Deployment Center: <https://getax.wenneker.io/deploy/>

Creates one Droplet (Ubuntu 24.04, `s-1vcpu-2gb`, monitoring agent on), a tag, a cloud
firewall attached through that tag (80/tcp, 443/tcp, 443/udp in; 22/tcp only from
`ssh_source_cidrs`, empty by default; all outbound), and the SSH key for root. The shared
cloud-init user data installs Podman, ax (`ghcr.io/garywenneker/ax-slim:2026.13.11-server`) and
Caddy. The checkout, the index and the memories live on a Podman volume on the Droplet disk.

```bash
export DIGITALOCEAN_TOKEN=...
export TF_VAR_api_key="$(openssl rand -hex 32)" TF_VAR_repo_url=https://github.com/OWNER/REPO
terraform init      # or: tofu init
terraform apply -var domain=ax.example.com -var "ssh_public_key=$(cat ~/.ssh/id_ed25519.pub)"
```

Then create the records from `terraform output dns_records`. Caddy gets the certificate once
they resolve; the first start indexes the repository (up to 15 minutes).

| Variable | Default | Meaning |
|---|---|---|
| `domain` | (required) | DNS name; `AX_PUBLIC_URL` is `https://<domain>` |
| `repo_url` | (required, sensitive) | `AX_REPO_URL` |
| `api_key` | (required, sensitive) | `AX_API_KEY`, at least 32 characters |
| `ssh_public_key` | (required) | root's key; no root password is e-mailed |
| `api_key_write` | `false` | `AX_API_KEY_WRITE=1` |
| `project_id` | `project` | `AX_PROJECT_ID` |
| `size` / `region` | `s-1vcpu-2gb` / `ams3` | DigitalOcean has no Arm Droplets |
| `ssh_source_cidrs` | `[]` | networks allowed to reach SSH |
| `name`, `tags`, `do_token` | `ax-mcp`, `[]`, from `DIGITALOCEAN_TOKEN` | |

Outputs: `mcp_url`, `ipv4_address`, `ipv6_address`, `dns_records`. Validated with
`terraform validate` and `tofu validate`; not applied. For App Platform (no Droplet, no
persistent state) see [`../../digitalocean/`](../../digitalocean/).
