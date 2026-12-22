# ax on Microsoft Azure

Bicep templates for the ax remote MCP server on four Azure services. Each folder holds
`main.bicep` and `azuredeploy.json`, which is generated from it (the Deploy to Azure buttons
on <https://getax.wenneker.io/deploy/> use the JSON). The conventions every template follows
are in [`../README.md`](../README.md); the registry entries are in
[`../registry/registry.json`](../registry/registry.json).

All templates run one instance of `ghcr.io/garywenneker/ax-slim:<axVersion>-server`
(default `2026.13.14`). Clients connect to the `mcpUrl` output with
`Authorization: Bearer <apiKey>`. The first start clones and indexes the repository, which
can take up to 15 minutes. Pass `repoUrl` and `apiKey` on the command line, never in a file.

| Folder | Service | HTTPS | Persistent state |
|---|---|---|---|
| `container-apps/` | Azure Container Apps (optional VNet-internal environment) | platform ingress | no: Azure Files is not safe for SQLite; rebuilt at start |
| `container-instances/` | Azure Container Instances, ax plus Caddy | Caddy (Let's Encrypt) | no: rebuilt at start |
| `app-service/` | Azure App Service for Containers (Linux, B1 or higher) | platform | no: `/home` is SMB and is switched off |
| `virtual-machine/` | Ubuntu 24.04 LTS VM with cloud-init, Podman and Caddy | Caddy (Let's Encrypt) | yes: the VM's managed disk |

## Deploy with the Azure CLI

Create a resource group first (`az group create --name <rg> --location <region>`), then run
the command in the template's folder. Generate a key with `openssl rand -hex 32`.

Container Apps:

```bash
az deployment group create --resource-group <rg> --template-file main.bicep \
  --parameters @main.parameters.json repoUrl=<git url> apiKey=<key>
# VNet-internal environment (subnet at least /27, delegated to Microsoft.App/environments):
az deployment group create --resource-group <rg> --template-file main.bicep \
  --parameters @main.parameters.json repoUrl=<git url> apiKey=<key> \
    internalOnly=true infrastructureSubnetId=<subnet resource id>
```

Container Instances:

```bash
az deployment group create --resource-group <rg> --template-file main.bicep \
  --parameters repoUrl=<git url> apiKey=<key> dnsNameLabel=<unique label>
```

App Service:

```bash
az deployment group create --resource-group <rg> --template-file main.bicep \
  --parameters repoUrl=<git url> apiKey=<key> name=<globally unique app name>
```

Virtual Machine (`architecture=arm64` picks the `server-arm64` image and a `Standard_B2ps_v2` VM):

```bash
az deployment group create --resource-group <rg> --template-file main.bicep \
  --parameters repoUrl=<git url> apiKey=<key> \
    sshPublicKey="$(cat ~/.ssh/id_ed25519.pub)" sshSourceAddress=<your ip>/32
```

Optional on every service except the VM: `apiKeyWrite=true` (the key may write memories and
policy) and `projectId=<id>` (the project ID in the MCP URL). Show the endpoint afterwards:

```bash
az deployment group show --resource-group <rg> --name main --query properties.outputs
```

## Rebuild the ARM templates

After editing a `main.bicep`, or after `deploy/cloud-init/user-data.yaml` changes (the VM
template embeds it), regenerate the JSON next to it:

```bash
for d in container-apps container-instances app-service virtual-machine; do
  az bicep build --file "$d/main.bicep" --outfile "$d/azuredeploy.json"
  az bicep lint --file "$d/main.bicep"
done
```
