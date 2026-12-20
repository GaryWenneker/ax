# ax remote MCP server on DigitalOcean

Deployment Center: <https://getax.wenneker.io/deploy/>

Two ways, with different storage:

| Way | Files | State of ax |
|---|---|---|
| Droplet (recommended) | [`../terraform/digitalocean/`](../terraform/digitalocean/), or [`../cloud-init/user-data.yaml`](../cloud-init/user-data.yaml) as user data | on the Droplet disk, kept across restarts |
| App Platform | [`app.yaml`](app.yaml), [`/.do/deploy.template.yaml`](../../.do/deploy.template.yaml) | none: App Platform has no volumes, the checkout and the index are rebuilt at every start |

## App Platform

The spec runs `ghcr.io/garywenneker/ax-slim:2026.13.11-server` (registry type GHCR) as one
service with one `apps-s-1vcpu-2gb` instance on port 8080, a health check on `/health`
that waits 10 minutes before the first probe, and HTTPS on the app's own domain.
`AX_PUBLIC_URL` is `${APP_URL}`, the app's bindable URL. `AX_REPO_URL` and `AX_API_KEY` are
encrypted `SECRET` variables; the placeholders make the server refuse to start, so set them
first.

```bash
# edit AX_REPO_URL and AX_API_KEY (openssl rand -hex 32) in app.yaml, or set them later in
# the control panel, then:
doctl apps create --spec deploy/digitalocean/app.yaml
```

Or use the Deploy to DigitalOcean button on the Deployment Center, which reads
`.do/deploy.template.yaml` from the repository and shows the variables in a form.

Agents connect to `https://<app>.ondigitalocean.app/projects/project/mcp` with
`Authorization: Bearer <AX_API_KEY>`.

Limitations:

- No persistent state; memories written by clients are lost when the app restarts or
  redeploys. Use the Droplet module if they must survive.
- Never raise `instance_count` above 1: one writer per project.
- The spec is checked as YAML only; `doctl apps spec validate` was not run. If App Platform
  asks for registry credentials for GHCR, add `registry_credentials: "<user>:<read:packages token>"`
  under `image` in the control panel; the image itself is public.
- The Deploy button is designed for repositories with source code; with an image-only spec it
  has not been tested.
