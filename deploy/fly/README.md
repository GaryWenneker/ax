# ax remote MCP server on Fly.io

Deployment Center: <https://getax.wenneker.io/deploy/>

[`fly.toml`](fly.toml) runs `ghcr.io/garywenneker/ax-slim:2026.13.10-server` on one shared-CPU
Machine with 1 GB, always on (`auto_stop_machines = "off"`, `min_machines_running = 1`),
HTTPS on `<app>.fly.dev`, and an HTTP check on `/health` with a 15-minute grace period for
the first clone and index.

```bash
sed -i.bak 's/ax-mcp-change-me/my-ax/g' deploy/fly/fly.toml     # your app name, twice
fly apps create my-ax
fly secrets set --app my-ax --stage \
  AX_REPO_URL=https://github.com/OWNER/REPO AX_API_KEY="$(openssl rand -hex 32)"
fly deploy --config deploy/fly/fly.toml --ha=false
```

Agents connect to `https://my-ax.fly.dev/projects/project/mcp` with
`Authorization: Bearer <AX_API_KEY>`. With a custom domain (`fly certs add`), change
`AX_PUBLIC_URL` in `[env]`.

Limitations:

- No volume: Fly mounts volumes owned by root and the image runs as uid 10001. The checkout
  and the index are rebuilt at every start; memories written by clients are lost on restart.
- One Machine only: deploy with `--ha=false` and never `fly scale count` above 1.
- The file is checked as TOML only; `flyctl config validate` was not run.
