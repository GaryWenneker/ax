# Terraform and OpenTofu modules for the ax remote MCP server

Deployment Center: <https://getax.wenneker.io/deploy/>

| Module | What it creates | State of ax |
|---|---|---|
| [`hetzner/`](hetzner/) | Hetzner Cloud server (Ubuntu 24.04, default `cax11` Arm), firewall, SSH key | on the server disk, kept across restarts |
| [`digitalocean/`](digitalocean/) | DigitalOcean Droplet (Ubuntu 24.04, `s-1vcpu-2gb`), firewall, SSH key | on the Droplet disk, kept across restarts |
| [`gcp-compute/`](gcp-compute/) | Compute Engine VM (Ubuntu 24.04 LTS, shielded), static IP, firewall, service account | on the boot disk, kept across restarts |
| [`gcp-cloud-run/`](gcp-cloud-run/) | Cloud Run service (one instance), Artifact Registry remote repository for ghcr.io, Secret Manager secrets, service account | none: rebuilt at every start |
| [`modules/user-data/`](modules/user-data/) | nothing; fills in `deploy/cloud-init/user-data.yaml` for the three VM modules | |

The VM modules boot the shared cloud-init user data
([`../cloud-init/user-data.yaml`](../cloud-init/user-data.yaml)), which installs Podman,
the Quadlet units for ax (`ghcr.io/garywenneker/ax-slim:2026.13.13-server`) and Caddy, and
`/etc/ax-mcp/ax.env` (mode 600). Caddy gets a certificate for `domain` once the DNS record
points at the machine. Keep the `deploy/` folder together: the modules read
`deploy/cloud-init/user-data.yaml` and `deploy/terraform/modules/user-data/` by relative path.

## Use

The same commands work with `terraform` and `tofu`:

```bash
cd deploy/terraform/hetzner          # or digitalocean, gcp-compute, gcp-cloud-run
export HCLOUD_TOKEN=...              # DIGITALOCEAN_TOKEN, or gcloud auth application-default login
export TF_VAR_api_key="$(openssl rand -hex 32)"
export TF_VAR_repo_url=https://github.com/OWNER/REPO
terraform init
terraform apply -var domain=ax.example.com -var "ssh_public_key=$(cat ~/.ssh/id_ed25519.pub)"
terraform output mcp_url
```

Agents connect to `mcp_url` with `Authorization: Bearer <api_key>`.

## Security notes

- `api_key` and `repo_url` are sensitive variables, but they end up in the state (and, for
  the VM modules, in the user data that the metadata service serves to the VM). Keep the
  state in an encrypted remote backend (OpenTofu: also enable state encryption) and rotate
  the key after the first boot if other software on the VM is not trusted.
- SSH is closed unless you set `ssh_source_cidrs`.
- The VM modules ignore later changes to the user data: a new key or URL would otherwise
  replace the machine and its disk. Change `/etc/ax-mcp/ax.env` on the machine and run
  `systemctl restart ax-mcp` instead.
- One instance per project; never run two servers on one repository's state.

## Validation

`terraform init -backend=false && terraform validate`, `tofu init -backend=false && tofu validate`
in every module and `terraform fmt -check -recursive deploy/terraform`. Nothing here has been
applied to a cloud account. The `.terraform.lock.hcl` files pin the provider builds that were
validated.
