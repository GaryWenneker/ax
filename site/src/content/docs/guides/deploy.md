---
title: Deploy ax
description: Run ax as a remote MCP server on Docker, Podman, a NAS, a Linux host or VM, Kubernetes, Nomad or a cloud provider, with templates for each.
---

The [deployment centre](/deploy/) lists every way to run ax, with a status, its limits, a configurator and a download package for each. This page explains what all of them have in common and the steps that differ per platform. Both come from one registry, [`deploy/registry/registry.json`](https://github.com/GaryWenneker/ax/blob/main/deploy/registry/registry.json).

## What you are deploying

Almost every template runs the **remote MCP server image**, `ghcr.io/garywenneker/ax-slim:<version>-server`, for x86_64 and arm64. On start it clones `AX_REPO_URL`, indexes it and serves `https://<your host>/projects/project/mcp`. Clients send `Authorization: Bearer <AX_API_KEY>`. See [Headless Linux build](/guides/headless-linux/) for the image itself and [Remote MCP](/guides/remote-mcp/) for connecting agents.

| Setting | Meaning |
|---|---|
| `AX_PUBLIC_URL` | Public HTTPS origin, without a path. Detected on Render, Koyeb, Railway and Azure Container Apps. |
| `AX_REPO_URL` | Repository to serve. For a private repository, use a read-only token in the URL. |
| `AX_API_KEY` | Bearer key, at least 32 characters: `openssl rand -hex 32`. The server refuses to start without it. |
| `AX_REPO_REF` | Branch or tag (optional). |
| `AX_API_KEY_WRITE` | `1` lets the key write memories and policy (read-only otherwise). |

The [standalone knowledge node](/guides/standalone-ax/) (`ax server`, primary and replica) is different: it keeps project knowledge in sync between machines, needs persistent storage and has no published image yet. The deployment centre lists it under Enterprise.

## Rules every template follows

- **One instance per repository.** Each instance clones and indexes its own copy. There is no high-availability mode: ax has one primary per store and no election.
- **The index stays on local disk.** SQLite needs working file locks; Azure Files, SMB and NFS do not provide them reliably. Where a platform only has network storage, the index is rebuilt on every start.
- **TLS in front of ax.** ax speaks plain HTTP. HTTPS comes from the platform, an ingress, a load balancer or Caddy.
- **No credentials in templates.** Keys come from the platform's secret store, from a file you fill in, or are generated on the machine at first boot.
- **Pinned versions.** Templates name the current release. To upgrade, download the templates again or change the version.

The statuses on the deployment centre mean: **Validated** — the templates passed a validator, no full deployment; **Experimental** — templates exist, validation is incomplete; **Unsupported** — the platform cannot run ax as published. Nothing is marked Verified until it has been deployed and tested end to end.

## Portainer

Stacks › Add stack › Web editor: paste `compose.yaml` from the [Compose bundle](/deploy/containers/compose.yaml). The bundle mounts `./Caddyfile`, so the file must exist on the Docker host; a Git-based stack from your own repository holding `compose.yaml`, `Caddyfile` and the variables is the simplest. Add `AX_PUBLIC_URL`, `AX_REPO_URL` and `AX_API_KEY` under Environment variables.

## Linux

Without containers: the package for *Linux server (systemd)* contains `install-server.sh`, the `ax-mcp.service` unit, `ax-serve-repo` and a `Caddyfile`.

```bash
sudo sh install-server.sh --public-url https://ax.example.com --repo https://github.com/OWNER/REPO
```

It installs the headless binary for the pinned release, a system user, `/etc/ax-mcp/ax.env` with a fresh key and a hardened service. Keep port 8080 closed in the firewall and put Caddy (or another proxy) in front with the included `Caddyfile`.

## cloud-init

One `#cloud-config` serves every VM template: it installs Docker, writes the Compose bundle with Caddy and starts it. Fill in the three `__AX_…__` values (the infrastructure templates do this for you), point the domain at the machine and open ports 80 and 443. The key is generated at first boot and never leaves the machine:

```bash
sudo cat /opt/ax-mcp/api-key
```

The repository URL is part of the user data, which providers show in their consoles: use a public repository or a read-only token. Hetzner, Oracle Cloud, Scaleway, OVHcloud, Vultr, DigitalOcean Droplets and plain Linux VMs all use this file.

## Proxmox

Create a VM from the Ubuntu 24.04 cloud image with a cloud-init drive, copy the file to a snippets storage and attach it:

```bash
cp ax-mcp.yaml /var/lib/vz/snippets/
qm set <vmid> --cicustom user=local:snippets/ax-mcp.yaml
qm start <vmid>
```

## NAS

Synology (Container Manager › Project), QNAP (Container Station › Applications) and TrueNAS SCALE (Apps › Install via YAML) run the same Compose bundle. Keep any volume on the NAS's own pool, not on a network share. If the NAS already uses ports 80 and 443, remove the Caddy service and publish ax through the NAS's reverse proxy. Unraid has a Docker template in the deployment centre. Only x86_64 and arm64 models can run the image.

## Azure

Container Apps has a **Deploy to Azure** button. The Bicep files in [`deploy/azure/`](https://github.com/GaryWenneker/ax/tree/main/deploy/azure) cover Container Apps (with an internal-only option for private networks), Container Instances (with a Caddy sidecar for HTTPS), App Service for Containers and a VM:

```bash
az group create -n my-rg -l westeurope
az deployment group create -g my-rg -f main.bicep -p repoUrl=https://github.com/OWNER/REPO apiKey="$(openssl rand -hex 32)"
```

App Service storage stays off: its `/home` share is SMB-backed. AKS uses the Helm chart.

## AWS

CloudFormation templates for ECS on Fargate (behind an Application Load Balancer with your ACM certificate, secrets from Secrets Manager) and for one EC2 instance (cloud-init, Session Manager instead of SSH) are in [`deploy/aws/`](https://github.com/GaryWenneker/ax/tree/main/deploy/aws). There is no Launch Stack button, because quick-create links need the template in an S3 bucket; deploy with the AWS CLI or upload the template in the console. App Runner is unsupported: it pulls images only from Amazon ECR. EKS uses the Helm chart.

## GCP

Cloud Run cannot pull from ghcr.io directly, so [`deploy/gcp/cloud-run/main.tf`](https://github.com/GaryWenneker/ax/tree/main/deploy/gcp/cloud-run) creates an Artifact Registry remote repository for it, keeps one always-on instance and stores the key in Secret Manager. Cloud Run's invoker role is open to all users because MCP clients cannot send Google identity tokens; the ax key is what protects the server. Set `public = false` for internal-only ingress. Compute Engine uses cloud-init; GKE uses the Helm chart.

## DigitalOcean

```bash
doctl apps create --spec app.yaml
```

The app spec pulls the image from GHCR and fills in `AX_PUBLIC_URL` from `${APP_URL}`. Replace the two secrets before creating the app. Droplets use cloud-init.

## Railway

New project › Docker Image: the server image for the current release. Add `AX_REPO_URL` and `AX_API_KEY`, then generate a domain for port 8080 under Settings › Networking. ax detects the domain on its own.

## Fly

```bash
fly apps create APP_NAME
fly secrets set --app APP_NAME AX_REPO_URL=https://github.com/OWNER/REPO AX_API_KEY="$(openssl rand -hex 32)"
fly deploy --config fly.toml --ha=false
```

`--ha=false` keeps one Machine; Fly otherwise starts two, each with its own index.

## Kubernetes

The Kustomize base runs one pod (Recreate strategy) as a non-root user with a read-only root filesystem, no service account token and a NetworkPolicy. Overlays add an Ingress with TLS (`overlays/ingress`), remove public access (`overlays/private`) or adapt it to OpenShift's assigned UIDs with an edge-TLS Route (`overlays/openshift`).

```bash
kubectl create namespace ax
kubectl -n ax create secret generic ax-mcp \
  --from-literal=AX_REPO_URL=https://github.com/OWNER/REPO \
  --from-literal=AX_API_KEY="$(openssl rand -hex 32)"
kubectl -n ax apply -k overlays/ingress
```

The Helm chart does the same with values: `ax.publicUrl`, `ax.existingSecret`, `ingress.*`, `persistence.*` (a ReadWriteOnce volume for `$HOME/.ax`) and `fixedUid: false` for OpenShift. It works on AKS, EKS, GKE, Rancher, K3s and MicroK8s.

```bash
helm install ax-mcp ./ax-mcp -n ax --set ax.publicUrl=https://ax.example.com --set ax.existingSecret=ax-mcp
```

## Nomad

```bash
nomad var put nomad/jobs/ax-mcp AX_REPO_URL=https://github.com/OWNER/REPO AX_API_KEY="$(openssl rand -hex 32)"
nomad job run -var public_url=https://ax.example.com ax-mcp.nomad.hcl
```

TLS comes from your Nomad ingress (Traefik, Fabio or Consul API Gateway).

## Terraform

[`deploy/terraform/modules/ax-cloud-init`](https://github.com/GaryWenneker/ax/tree/main/deploy/terraform/modules/ax-cloud-init) renders the cloud-init file for any provider. The Hetzner, Compute Engine and Cloud Run configurations use it and work unchanged with OpenTofu:

```bash
tofu init
tofu apply -var public_url=https://ax.example.com -var repo_url=https://github.com/OWNER/REPO
```

## Pulumi

The TypeScript program in [`deploy/pulumi`](https://github.com/GaryWenneker/ax/tree/main/deploy/pulumi) creates a namespace, generates the key (kept encrypted in the stack) and installs the Helm chart:

```bash
npm install
pulumi config set publicUrl https://ax.example.com
pulumi config set --secret repoUrl https://github.com/OWNER/REPO
pulumi up
```

## Ansible

```bash
ansible-playbook -i inventory ax-mcp.yml -e ax_public_url=https://ax.example.com -e ax_repo_url=https://github.com/OWNER/REPO
```

The playbook installs Docker on Debian or Ubuntu hosts, copies the Compose bundle, generates the key on the host once and starts ax with Caddy.
