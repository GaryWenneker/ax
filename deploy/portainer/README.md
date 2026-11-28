# ax remote MCP server on Portainer

Deployment Center: <https://getax.wenneker.io/deploy/>

Two files:

- [`compose.yaml`](compose.yaml): the stack. Same services as
  [`../docker/compose.yaml`](../docker/compose.yaml) (ax with a volume at `/home/ax`, Caddy
  for HTTPS on 80/443), but self-contained.
- [`templates.json`](templates.json): a Portainer app template (format version 3) with one
  stack template that deploys `deploy/portainer/compose.yaml` from
  `https://github.com/GaryWenneker/ax` and asks for `AX_PUBLIC_URL`, `AX_REPO_URL`,
  `AX_API_KEY` and `AX_API_KEY_WRITE`. JSON has no comments, so this README is its header.

## Why not `deploy/docker/compose.yaml` itself

That file reads its settings with `env_file: ax.env` and mounts `./Caddyfile`. A Portainer
stack deployed from git (or from a template) only has the files of the repository: there is
no `ax.env` (only `ax.env.example`, which holds no key), so Compose stops with "env file not
found". Portainer writes the variables of the stack editor to `stack.env` and uses them for
`${VAR}` substitution, and relative bind mounts such as `./Caddyfile` resolve inside
Portainer's own data folder on Community Edition. So `compose.yaml` here takes the settings
through `${AX_PUBLIC_URL}`-style substitution (required ones stop the deploy when empty) and
starts Caddy with `caddy reverse-proxy --from ${AX_PUBLIC_URL} --to ax:8080`, which needs no
Caddyfile.

## Use

**Stack from git:** Stacks > Add stack > Repository. URL
`https://github.com/GaryWenneker/ax`, reference `refs/heads/main`, compose path
`deploy/portainer/compose.yaml`. Add the environment variables `AX_PUBLIC_URL`,
`AX_REPO_URL`, `AX_API_KEY` (and optionally `AX_API_KEY_WRITE`, `AX_PROJECT_ID`), then deploy.

**Web editor:** paste `compose.yaml` and set the same variables.

**App template:** Settings > App Templates > URL:
`https://raw.githubusercontent.com/GaryWenneker/ax/main/deploy/portainer/templates.json`.
Then App Templates > ax remote MCP server.

Point the domain at the host and keep 80 and 443 free for Caddy first. Agents connect to
`<AX_PUBLIC_URL>/projects/project/mcp` with `Authorization: Bearer <AX_API_KEY>`.

## Limitations

- Portainer shows stack variables, including `AX_API_KEY`, to every Portainer user with
  access to the stack.
- A template deploys the default branch of the repository; the image tag in that file is
  the version pinned on `main`.
- One stack per repository; never scale the `ax` service above one replica.
- Validated with `docker compose config` and as JSON; not deployed on a Portainer instance.
