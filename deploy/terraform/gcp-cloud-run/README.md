# ax remote MCP server on Google Cloud Run (Terraform / OpenTofu)

Deployment Center: <https://getax.wenneker.io/deploy/>

Creates:

- an Artifact Registry **remote repository** `ghcr` (format Docker, custom upstream
  `https://ghcr.io`), because Cloud Run only pulls from Artifact Registry and Docker Hub. The
  service image is `<region>-docker.pkg.dev/<project>/ghcr/garywenneker/ax-slim:2026.13.11-server`;
- Secret Manager secrets `<name>-api-key` and `<name>-repo-url`, with versions from the
  sensitive variables;
- a service account `<name>-run` that may read only those two secrets;
- a Cloud Run (v2) service: exactly one instance (`min = max = 1`), CPU always allocated
  (`cpu_idle = false`), 1 vCPU and 2 GiB, port 8080, a startup probe on `/health` that
  allows 15 minutes for the first clone and index, and a liveness probe;
- with `allow_unauthenticated = true` (default): `roles/run.invoker` for `allUsers`.

```bash
gcloud auth application-default login
export TF_VAR_api_key="$(openssl rand -hex 32)" TF_VAR_repo_url=https://github.com/OWNER/REPO
terraform init      # or: tofu init
terraform apply -var project=MY_PROJECT
terraform output mcp_url
```

## Why the service is public to IAM

ax checks the bearer key itself. MCP clients send `Authorization: Bearer <AX_API_KEY>`, the
same header in which Cloud Run IAM expects a Google ID token, so with IAM enforced no MCP
client can connect. The module therefore grants `allUsers` the invoker role, and only when
`allow_unauthenticated` is true; the API key is the protection. If your organisation policy
forbids `allUsers` (domain restricted sharing), clients must send an ID token in
`X-Serverless-Authorization`, which common MCP clients do not do.

`ingress = "internal"` keeps the service off the internet: only VPC networks of the project
(Direct VPC egress, Serverless VPC Access, internal load balancer) reach it.

## AX_PUBLIC_URL

By default it is the service's deterministic run.app URL,
`https://<name>-<project number>.<region>.run.app`, so one `apply` is enough. If you map a
domain or put a load balancer in front, set `public_url` to that `https://` origin.

## Limitations

- No volume: Cloud Run only offers in-memory volumes, Cloud Storage FUSE and NFS, and the
  SQLite WAL of the index is not safe on the last two. The checkout and the index are rebuilt
  at every start (in the in-memory file system, which counts against `memory`), and memories
  written by clients are lost when the instance restarts.
- One instance always runs and is billed while idle.
- The remote repository was validated, not pulled through on a real project.
- `deletion_protection` is on by default; set it to false before `terraform destroy`.
- The state holds the API key and the repository URL; use an encrypted backend.

Validated with `terraform validate` and `tofu validate`; not applied. The same service as
YAML for `gcloud run services replace` is in [`../../gcp/cloud-run/`](../../gcp/cloud-run/).
