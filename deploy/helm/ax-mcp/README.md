<!-- Helm chart ax-mcp: the ax headless remote MCP server on Kubernetes. https://getax.wenneker.io/deploy/ -->
# ax-mcp Helm chart

Runs the ax headless remote MCP server (`ghcr.io/garywenneker/ax-slim:<version>-server`) for
one git repository: it clones the repository, indexes it and serves MCP at
`<publicUrl>/projects/<projectId>/mcp` with `Authorization: Bearer <AX_API_KEY>`.
Deployment Center: <https://getax.wenneker.io/deploy/>.

## Install

The repository URL and the API key are not chart values. Create the Secret yourself:

```bash
kubectl create namespace ax
kubectl -n ax create secret generic ax-mcp \
  --from-literal=AX_REPO_URL=<git url> \
  --from-literal=AX_API_KEY="$(openssl rand -hex 32)"
helm install ax-mcp deploy/helm/ax-mcp -n ax --set publicUrl=https://ax.example.com
kubectl -n ax rollout status deployment/ax-mcp --timeout=15m
```

Cloud presets: `-f deploy/helm/values/aks.yaml`, `eks.yaml` or `gke.yaml` (storage class and
ingress for that cloud; see the comments in each file).

## What the chart creates

| Object | Notes |
|---|---|
| Deployment | exactly one replica (not a value), `Recreate`, uid/gid 10001, no privilege escalation, all capabilities dropped, `RuntimeDefault` seccomp, no service account token |
| PersistentVolumeClaim | `ReadWriteOnce`, 5Gi, mounted at `/home/ax` (`HOME`; checkout in `/home/ax/project`) |
| Service | `ClusterIP`, port 80 to 8080 |
| Ingress | off by default; TLS Secret `ax-mcp-tls` when on |
| NetworkPolicy | on by default: ingress on 8080 only from the ingress controller's namespace; egress only DNS, 443 and 22 |

Probes use `GET /health`. The startup probe allows 15 minutes for the first clone and index.

## Values

| Value | Default | Meaning |
|---|---|---|
| `image.repository` / `image.tag` | `ghcr.io/garywenneker/ax-slim` / `2026.13.10-server` | a published release; `latest` is refused |
| `existingSecret` | `ax-mcp` | Secret with the keys `AX_REPO_URL` and `AX_API_KEY` (required) |
| `publicUrl` | none | public `https://` origin without path (required; the render fails otherwise) |
| `apiKeyWrite` | `false` | `true` lets the key write memories and policy |
| `projectId` | `project` | project ID in the MCP URL |
| `repoRef` | empty | branch or tag to check out |
| `persistence.enabled` / `size` / `storageClass` / `existingClaim` | `true` / `5Gi` / cluster default / none | block storage only |
| `resources` | requests 500m / 1Gi, limits 2 / 2Gi | |
| `ingress.enabled` / `className` / `annotations` / `host` / `tls` | `false` / empty / none / `ax.example.com` / enabled, `ax-mcp-tls` | |
| `networkPolicy.enabled` / `ingressNamespace` / `ingressFrom` / `allowSsh` | `true` / `ingress-nginx` / `[]` / `true` | `ingressFrom` replaces the namespace selector with your own peers |
| `nodeSelector`, `tolerations`, `affinity`, `podAnnotations` | empty | |
| `podSecurityContext`, `securityContext` | non-root defaults above | |

## Limits

- One instance per project: never run two releases against one volume.
- Never use an NFS/SMB storage class (Azure Files, EFS, Filestore): SQLite WAL is not safe there.
- `ax-admin` connects to the endpoint, but its management pages need an API key with the admin
  grant, which `ax-serve-repo` (the image's entry point) cannot issue.
- No UDP discovery or replication: the headless image has neither.
- OpenShift: use `deploy/openshift` (restricted-v2 assigns its own uid), or override
  `podSecurityContext` and accept that `/home/ax` is not writable by a random uid.

## Validate

```bash
helm lint --strict deploy/helm/ax-mcp --set publicUrl=https://ax.example.com
helm template ax-mcp deploy/helm/ax-mcp -f deploy/helm/values/aks.yaml \
  --set publicUrl=https://ax.example.com | kubeconform -strict -summary
```
