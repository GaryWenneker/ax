# ax remote MCP server on Railway

Deployment Center: <https://getax.wenneker.io/deploy/>

Railway runs the published server image directly. There is no file to import: Railway
templates live in a Railway account and cannot be published from this repository, so these
are the steps in the Railway dashboard. They have not been run.

1. Open <https://railway.com/new> and choose **Empty project**, then **Create > Docker Image**
   (or **Deploy a Docker Image**), and enter
   `ghcr.io/garywenneker/ax-slim:2026.13.13-server` (a pinned release; never a floating tag).
2. In the service's **Variables** tab add:

   | Variable | Value |
   |---|---|
   | `AX_REPO_URL` | `https://github.com/OWNER/REPO` (a private repository needs a token in the URL) |
   | `AX_API_KEY` | a random key of at least 32 characters (`openssl rand -hex 32`); use **Sealed** so it is not shown again |
   | `AX_PROJECT_ID` | `project` (optional) |
   | `AX_API_KEY_WRITE` | `0` (set `1` only if agents must write memories) |
   | `PORT` | `8080` |

   `AX_PUBLIC_URL` is not needed: `ax-serve-repo` uses `https://$RAILWAY_PUBLIC_DOMAIN` when
   it is not set. Set it only for a custom domain.
3. In **Settings > Networking** choose **Generate Domain** (target port 8080). This sets
   `RAILWAY_PUBLIC_DOMAIN`; redeploy once so the server picks it up.
4. In **Settings > Deploy** set the healthcheck path to `/health` and the healthcheck timeout
   to `900` seconds (the first start clones and indexes the repository). Keep **Replicas** at
   1 and leave **Serverless** (app sleeping) off.
5. Deploy. Agents connect to `https://<generated domain>/projects/project/mcp` with
   `Authorization: Bearer <AX_API_KEY>`.

## Limitations

- No persistent state: a Railway volume is mounted owned by root, and the image runs as
  uid 10001, which cannot write to it without changing the image. The checkout and the index
  are rebuilt at every start; memories written by clients are lost on restart.
- One replica only: ax allows one writer per project.
- With Serverless on, the service sleeps when idle and the next request waits for a new clone
  and index.
- No UDP discovery or replication: the headless image has neither.
- ax-admin connects to the endpoint, but its management pages need an API key with the admin
  grant, which `ax-serve-repo` in 2026.13.13 cannot issue.
