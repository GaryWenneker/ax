# Koyeb

Deploys the ax remote MCP server image (`ghcr.io/garywenneker/ax-slim:2026.13.12-server`) as a
Koyeb web service. Deployment Center: <https://getax.wenneker.io/deploy/#koyeb>.

The **Deploy to Koyeb** button on the Deployment Center opens Koyeb's deploy page with the
image, port 8080, the health path and the variables filled in. The link is the `deploy.url`
of the `koyeb` entry in [`../registry/registry.json`](../registry/registry.json).

Before you deploy, replace in the Koyeb form:

- `AX_REPO_URL`: the git URL of the repository to serve (store it as a Koyeb secret when it
  holds a token);
- `AX_API_KEY`: a random key of at least 32 characters (`openssl rand -hex 32`), as a secret.

The service refuses to start while `AX_API_KEY` is the placeholder. ax-serve-repo detects the
public URL from `KOYEB_PUBLIC_DOMAIN`. Clients connect to
`https://<service>.koyeb.app/projects/project/mcp` with `Authorization: Bearer <key>`.

Limitations: one instance only (keep scaling at 1), no volume (the checkout and index are
rebuilt when the service restarts), no UDP discovery or replication.
