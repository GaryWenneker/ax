# ax remote MCP server with Ansible

Deployment Center: <https://getax.wenneker.io/deploy/>

[`playbook.yml`](playbook.yml) installs the ax remote MCP server on Linux hosts (bare metal
or VMs): Podman, the Quadlet units for ax (`ghcr.io/garywenneker/ax-slim:2026.13.11-server`)
and Caddy, the Caddyfile, and `/etc/ax-mcp/ax.env` (mode 600). It copies the unit files
from [`../podman/quadlet/`](../podman/quadlet/) and the Caddyfile from
[`../docker/`](../docker/), then runs [`../scripts/install-host.sh`](../scripts/install-host.sh)
with `--units-dir`, so nothing is downloaded from the website. Run it from a checkout of
the repository.

Hosts need Ubuntu 24.04+, Debian 13+, Fedora 39+ or RHEL/Rocky/Alma 9.3+ (Podman 4.4+), a
DNS name pointing at them, and ports 80 and 443 open.

## Run

```bash
cp deploy/ansible/inventory.example.ini inventory.ini      # one host per repository
mkdir -p group_vars/ax
ansible-vault create group_vars/ax/vault.yml
#   ax_api_key: "<openssl rand -hex 32>"
#   ax_repo_url: "https://github.com/OWNER/REPO"
ansible-playbook -i inventory.ini deploy/ansible/playbook.yml --ask-vault-pass
```

Put `group_vars/` next to the inventory file. Agents then connect to
`https://<ax_domain>/projects/<ax_project_id>/mcp` with `Authorization: Bearer <ax_api_key>`.

| Variable | Default | Meaning |
|---|---|---|
| `ax_domain` | (required) | DNS name of the host; `AX_PUBLIC_URL` is `https://<ax_domain>` |
| `ax_repo_url` | (required, Vault) | `AX_REPO_URL` |
| `ax_api_key` | (required, Vault) | `AX_API_KEY`, at least 32 characters |
| `ax_project_id` | `project` | `AX_PROJECT_ID` |
| `ax_api_key_write` | `false` | `AX_API_KEY_WRITE=1` |
| `ax_repo_ref` | none | `AX_REPO_REF` |
| `ax_reconfigure` | `false` | rewrite `ax.env` on hosts that already have one, then restart |

## Behaviour

- The settings are checked first; a failed check names the variable, never its value.
- Tasks that see the key run with `no_log`.
- A host that already has `/etc/ax-mcp/ax.env` keeps it unless `ax_reconfigure=true`, so a
  second run changes nothing. Changed unit files (for example a new ax version) are copied
  and `ax-mcp` and `ax-caddy` are restarted; the volume with the index stays.
- Runs `--check` cleanly; the install step is skipped in check mode.

Validated with `ansible-playbook --syntax-check` and `ansible-lint --profile production`;
not run against a real host.
