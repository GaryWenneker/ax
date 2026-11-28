# Universal deployment — evidence

Session of 2026-11-28 on branch `deploy/universal-deployment` (base `dc3183c`). Mode: DEGRADED (no
ax MCP or CLI in the session). Everything below was run in the authoring sandbox unless marked.

## Environment limits

- **Blocked hosts:** ghcr.io, registry-1.docker.io and registry.npmjs.org. Images could not be pulled
  or inspected; site dependencies could not be installed, so `astro build` did not run.
- **Third-party binaries** (bicep, kubeconform, actionlint, shellcheck, OpenTofu) were not executed;
  those checks live in `deploy-validate.yml`.
- **No cloud accounts:** no infrastructure was created, so no platform is `verified`.
- **Repository rules:** `AGENTS.md` reserves Netlify builds/deploys for the owner and keeps every
  workflow manual-only; nothing was deployed or dispatched.

## Runtime facts (spec, "Runtime facts")

| Fact | Source checked |
|---|---|
| Server image `ax-slim:<v>-server`, amd64 + arm64 | `release.yml` → `publish-slim-image` (build-push for `linux/amd64,linux/arm64`, tags `<v>-server`, `latest-server`) |
| Release v10.1.2 exists with `ax-slim-linux-{x64,arm64}.tar.gz` | GitHub API; both archives downloaded and matched `SHA256SUMS` |
| Entry point, env, port 8080, `/health`, bearer key ≥ 32 chars | `slim/ax-serve-repo.sh`, `slim/Dockerfile.release`, `render.yaml` |
| SQLite must stay off SMB/NFS | `slim/README.md` (Concurrency) |
| Standalone node: TCP 9070, UDP 9072, no published image | `Dockerfile.standalone`, `deploy/standalone/compose.yaml`, `docs/specs/standalone-ax.md` |
| Full Linux binary needs glibc ≥ 2.43 | running `ax-linux-x64/ax version` on Ubuntu 24.04 failed with `GLIBC_2.43 not found` (the standalone image builds on Debian from source, so it is unaffected) |

Not verified: the GHCR tags themselves (blocked). The smoke job in `deploy-validate.yml` checks the
manifest for both architectures and starts the image.

## Acceptance criteria

| ID | Result | Evidence |
|---|---|---|
| UD-01 | met | 50 registry entries; every assignment §3 platform present; App Runner `unsupported` with reason; HA profile `supported: false` |
| UD-02 | met | `validate.mjs` (built-in schema subset) and `check_syntax.py` (jsonschema Draft 2020-12): 0 errors; all template paths exist |
| UD-03 | met | `validate.mjs`: every pin = 10.1.2, no `latest` in templates; `render.yaml`/Koyeb `latest-server` listed as limitations |
| UD-04 | met | `validate.mjs` rejects ReadWriteMany/NFS and Azure Files outside the ACI Caddy sidecar; Helm PVC is ReadWriteOnce for `$HOME/.ax` only |
| UD-05 | met | Deployments `replicas: 1` + Recreate, Container Apps/Cloud Run max 1, Fargate desired 1 / max 100 %, Nomad count 1, Fly `--ha=false`, DO 1 instance |
| UD-06 | met | server image has no UDP; standalone Compose keeps `--push-port 0`; check in `validate.mjs` |
| UD-07 | met | `https` is platform/caddy/ingress/user-proxy everywhere except the loopback-only `minimal` Docker/Podman commands (enforced) |
| UD-08 | met | no key literals (≥ 32-char scan), placeholders fail ax's length check, VM keys generated at first boot, local profiles on 127.0.0.1 |
| UD-09 | met | uid 10001 / distroless nonroot; pods: runAsNonRoot, drop ALL, no privilege escalation, read-only root FS, no SA token; systemd unit hardened |
| UD-10 | met | `node deploy/scripts/validate.mjs` → OK |
| UD-11 | met | `render.mjs`: 2 generated templates (drift check passes), `registry.json`, 60 template files, 45 zip packages (zip integrity checked with Python `zipfile`) |
| UD-12 | met (preview) | page markup + tests; screenshots below are from a static preview built from the same modules and CSS, not from `astro build` |
| UD-13 | met | `fieldsFor` + `generate` per method; configurator renders commands/files in the preview; tests cover loopback minimal, key handling, template paths |
| UD-14 | met | `tests/deploy-center.test.ts`: 10/10 pass; full suite 109 pass, 8 fail — the same 8 that fail on `main` here (zsh and Puppeteer not installed) |
| UD-15 | partial | both workflows exist and parse; manual-only; `actionlint` runs inside the workflow, not yet executed |
| UD-16 | met | existing tests for Azure buttons, container downloads, deploy buttons and homepage pass |
| UD-17 | open | `astro build` not run (npm registry unreachable); Chrome screenshots of the preview at 412 px and 1280 px, no horizontal overflow |
| UD-18 | open | owner's Netlify process (`AGENTS.md`) |

## Commands run

```text
node deploy/scripts/render.mjs && node deploy/scripts/render.mjs --check      OK
node deploy/scripts/validate.mjs                                               OK (50 platforms, 60 files, 10.1.2)
python3 deploy/tests/check_syntax.py                                           OK (33 files)
docker compose -f site/public/deploy/containers/compose.yaml config --quiet    OK
docker compose -f deploy/standalone/compose.yaml config --quiet                OK
sh -n deploy/linux/install-server.sh slim/ax-serve-repo.sh                     OK
node deploy/scripts/health-report.mjs                                          ran; GitHub API reached (newest 10.1.2 = pinned); ghcr and other hosts blocked by the sandbox
cd site && node --test tests/*.test.ts                                         109 pass / 8 pre-existing failures
```

## Screenshots (preview)

![Mobile](evidence/deploy-centre-preview-mobile.png)
![Desktop](evidence/deploy-centre-preview-desktop.png)
![Details](evidence/deploy-centre-preview-details.png)
