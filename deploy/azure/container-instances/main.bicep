// ax remote MCP server on Azure Container Instances. ACI has no HTTPS ingress, so a Caddy
// sidecar in the same container group terminates TLS for <dnsLabel>.<region>.azurecontainer.io
// with a Let's Encrypt certificate and forwards to ax on localhost:8080 (not exposed).
// Caddy's certificates live on an Azure Files share (Caddy data only; ax's index stays on the
// container's local disk and is rebuilt on restart).
//   az deployment group create -g my-rg -f main.bicep -p repoUrl=... apiKey="$(openssl rand -hex 32)" dnsLabel=my-ax
targetScope = 'resourceGroup'

@secure()
param repoUrl string

@secure()
@minLength(32)
param apiKey string

@description('DNS label: the server becomes https://<dnsLabel>.<region>.azurecontainer.io')
@minLength(3)
@maxLength(63)
param dnsLabel string

param repoRef string = ''
param projectId string = 'project'
param allowWrites bool = false
param axVersion string = '10.1.2'
param caddyImage string = 'docker.io/library/caddy:2.10.2'
param groupName string = 'ax-mcp'
param location string = resourceGroup().location

var fqdn = '${dnsLabel}.${location}.azurecontainer.io'
var caddyfile = '${fqdn} {\n\treverse_proxy localhost:8080\n}\n'

resource storage 'Microsoft.Storage/storageAccounts@2023-05-01' = {
  name: take('axcaddy${uniqueString(resourceGroup().id, groupName)}', 24)
  location: location
  sku: { name: 'Standard_LRS' }
  kind: 'StorageV2'
  properties: {
    minimumTlsVersion: 'TLS1_2'
    allowBlobPublicAccess: false
    supportsHttpsTrafficOnly: true
  }
}

resource share 'Microsoft.Storage/storageAccounts/fileServices/shares@2023-05-01' = {
  name: '${storage.name}/default/caddy-data'
  properties: { shareQuota: 1 }
}

resource group 'Microsoft.ContainerInstance/containerGroups@2023-05-01' = {
  name: groupName
  location: location
  identity: { type: 'SystemAssigned' }
  dependsOn: [ share ]
  properties: {
    osType: 'Linux'
    sku: 'Standard'
    restartPolicy: 'Always'
    ipAddress: {
      type: 'Public'
      dnsNameLabel: dnsLabel
      ports: [
        { port: 80, protocol: 'TCP' }
        { port: 443, protocol: 'TCP' }
      ]
    }
    containers: [
      {
        name: 'ax'
        properties: {
          image: 'ghcr.io/garywenneker/ax-slim:${axVersion}-server'
          resources: { requests: { cpu: 1, memoryInGB: 2 } }
          environmentVariables: concat([
            { name: 'PORT', value: '8080' }
            { name: 'AX_PUBLIC_URL', value: 'https://${fqdn}' }
            { name: 'AX_PROJECT_ID', value: projectId }
            { name: 'AX_API_KEY_WRITE', value: allowWrites ? '1' : '0' }
            { name: 'AX_REPO_URL', secureValue: repoUrl }
            { name: 'AX_API_KEY', secureValue: apiKey }
          ], empty(repoRef) ? [] : [
            { name: 'AX_REPO_REF', value: repoRef }
          ])
          ports: []
          livenessProbe: {
            httpGet: { path: '/health', port: 8080, scheme: 'http' }
            initialDelaySeconds: 900
            periodSeconds: 30
            failureThreshold: 3
          }
        }
      }
      {
        name: 'caddy'
        properties: {
          image: caddyImage
          command: [ 'caddy', 'run', '--config', '/etc/caddy/Caddyfile', '--adapter', 'caddyfile' ]
          resources: { requests: { cpu: json('0.5'), memoryInGB: json('0.5') } }
          ports: [
            { port: 80, protocol: 'TCP' }
            { port: 443, protocol: 'TCP' }
          ]
          volumeMounts: [
            { name: 'caddyfile', mountPath: '/etc/caddy', readOnly: true }
            { name: 'caddy-data', mountPath: '/data' }
          ]
        }
      }
    ]
    volumes: [
      {
        name: 'caddyfile'
        secret: { Caddyfile: base64(caddyfile) }
      }
      {
        name: 'caddy-data'
        azureFile: {
          shareName: 'caddy-data'
          storageAccountName: storage.name
          storageAccountKey: storage.listKeys().keys[0].value
        }
      }
    ]
  }
}

output mcpUrl string = 'https://${fqdn}/projects/${projectId}/mcp'
