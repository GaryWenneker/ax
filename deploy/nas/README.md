# ax remote MCP server on a NAS

Deployment Center: <https://getax.wenneker.io/deploy/>

Synology, QNAP and TrueNAS SCALE run the Compose package:
[`../docker/compose.yaml`](../docker/compose.yaml), [`../docker/Caddyfile`](../docker/Caddyfile)
and [`../docker/ax.env.example`](../docker/ax.env.example) (saved as `ax.env`, filled in,
never shared). Unraid uses its own template, [`unraid/ax-mcp.xml`](unraid/ax-mcp.xml).
Every NAS runs `ghcr.io/garywenneker/ax-slim:2026.13.10-server` (amd64 and arm64).

Rules for every NAS:

- The checkout, the index and user state live in the volume at `/home/ax`. Keep it on a
  local disk or pool of the NAS, never on an SMB or NFS share mounted from elsewhere:
  SQLite's WAL is not safe on a network filesystem.
- One container per repository. Never run two against the same volume.
- `AX_PUBLIC_URL` must be an `https://` address. The Compose package includes Caddy, which
  needs ports 80 and 443 and a domain pointing at the NAS. NAS web interfaces often use
  80/443 themselves; then remove the `caddy` service, publish `8080` from `ax` instead
  (for example `ports: ["127.0.0.1:8080:8080"]`, or the LAN address if the proxy runs
  elsewhere) and use the NAS's own reverse proxy with a certificate.

## Synology (DSM 7.2+, Container Manager)

1. Create `/volume1/docker/ax-mcp/` (File Station) and put `compose.yaml`, `Caddyfile` and
   your `ax.env` in it.
2. DSM uses 80/443: delete the `caddy` service from `compose.yaml` and add
   `ports: ["8080:8080"]` to `ax`.
3. Container Manager > Project > Create: path `/volume1/docker/ax-mcp`, source "Use existing
   docker-compose.yml" (`compose.yaml`), then build and start.
4. Control Panel > Login Portal > Advanced > Reverse Proxy: source `HTTPS`, your host name,
   port 443; destination `HTTP`, `localhost`, port 8080. Add a certificate for the host name
   under Control Panel > Security > Certificate. Set `AX_PUBLIC_URL` to that `https://`
   address and restart the project.

## QNAP (QTS / QuTS hero, Container Station 3)

1. Container Station > Applications > Create. Name `ax-mcp`; paste `compose.yaml`.
2. Container Station applications have no `ax.env` next to them: replace `env_file: ax.env`
   in both services with an `environment:` list holding `AX_PUBLIC_URL`, `AX_REPO_URL`,
   `AX_API_KEY` (or copy the files to a shared folder and use the absolute path of `ax.env`
   and `Caddyfile`).
3. If QTS uses 80/443, remove `caddy`, publish 8080 and put the QTS reverse proxy (Control
   Panel > Network & File Services > Network Access > Reverse Proxy) with a certificate in
   front. Create.

## TrueNAS SCALE (24.10 or newer)

1. Create a dataset, for example `tank/apps/ax-mcp`, and put `compose.yaml`, `Caddyfile` and
   `ax.env` in it (shell or SMB, then keep the volume itself on the pool).
2. The TrueNAS web interface uses 80/443 by default: either move it (System > General >
   GUI) or remove `caddy` and publish 8080 behind your own proxy.
3. Apps > Discover Apps > (menu) Install via YAML. Name `ax-mcp`, and as YAML:

   ```yaml
   include:
     - /mnt/tank/apps/ax-mcp/compose.yaml
   ```

   Save. The named volumes are created on the apps pool.

## Unraid (6.12 or newer)

1. Create the appdata folder for the container's user (uid 10001), on a pool disk:

   ```bash
   mkdir -p /mnt/user/appdata/ax-mcp && chown 10001:10001 /mnt/user/appdata/ax-mcp
   ```

   Keep the `appdata` share on the cache pool only (or use `/mnt/cache/appdata/ax-mcp`).
2. Copy `unraid/ax-mcp.xml` to `/boot/config/plugins/dockerMan/templates-user/my-ax-mcp.xml`.
3. Docker > Add Container > Template: `ax-mcp`. Fill in `AX_REPO_URL`, `AX_API_KEY` (both
   masked) and `AX_PUBLIC_URL`. The template runs with `--cap-drop ALL` and
   `--security-opt no-new-privileges`.
4. Unraid has no HTTPS of its own for containers: put a reverse proxy (Nginx Proxy Manager,
   SWAG, Tailscale Serve) in front of port 8080 and set `AX_PUBLIC_URL` to its address.

Agents connect to `<AX_PUBLIC_URL>/projects/project/mcp` with
`Authorization: Bearer <AX_API_KEY>`.

None of these steps have been run on a real NAS. The Compose file is validated with
`docker compose config`; the Unraid template is checked as well-formed XML (Unraid has no
published schema).
