// ax remote MCP server on Azure Container Instances: one Linux container group with two
// containers, ax (ghcr.io/garywenneker/ax-slim:<axVersion>-server on localhost:8080) and
// Caddy, which gets a certificate for <dnsNameLabel>.<location>.azurecontainer.io and proxies
// HTTPS to ax. Only ports 80 and 443 are public.
// Deployment Center: https://getax.wenneker.io/deploy/
//
//   az deployment group create --resource-group <rg> --template-file main.bicep \
//     --parameters repoUrl=<git url> apiKey="$(openssl rand -hex 32)"
//
// No volume: Container Instances volumes are Azure Files, where SQLite WAL is not safe. The
// checkout and the index are rebuilt at every start; memories written by clients are lost on
// restart. Caddy's certificate is not kept either and is requested again after a restart.

metadata description = 'ax remote MCP server on Azure Container Instances with Caddy for HTTPS; no volume (state rebuilt at start). Generated from main.bicep; https://getax.wenneker.io/deploy/'

@description('Name of the container group.')
param name string = 'ax-mcp'

@description('Azure region. Defaults to the resource group\'s region.')
param location string = resourceGroup().location

@description('Published ax release; the image is ghcr.io/garywenneker/ax-slim:<axVersion>-server.')
param axVersion string = '2026.13.14'

@description('DNS label of the public IP; the endpoint is <label>.<location>.azurecontainer.io. Must be unique in the region.')
@minLength(3)
@maxLength(63)
param dnsNameLabel string = 'ax-${uniqueString(resourceGroup().id, name)}'

@description('Git URL of the repository to serve. May carry a read token for a private repository.')
@secure()
param repoUrl string

@description('Bearer key clients send: at least 32 characters of letters, digits and ._~+/=- (openssl rand -hex 32).')
@secure()
@minLength(32)
param apiKey string

@description('Let the key write memories and policy. Off: read-only context.')
param apiKeyWrite bool = false

@description('Project ID in the MCP URL: <origin>/projects/<projectId>/mcp.')
param projectId string = 'project'

var image = 'ghcr.io/garywenneker/ax-slim:${axVersion}-server'
var fqdn = '${dnsNameLabel}.${location}.azurecontainer.io'
var publicUrl = 'https://${fqdn}'

resource group 'Microsoft.ContainerInstance/containerGroups@2023-05-01' = {
  name: name
  location: location
  properties: {
    osType: 'Linux'
    sku: 'Standard'
    restartPolicy: 'Always'
    ipAddress: {
      type: 'Public'
      dnsNameLabel: dnsNameLabel
      ports: [
        {
          port: 80
          protocol: 'TCP'
        }
        {
          port: 443
          protocol: 'TCP'
        }
      ]
    }
    containers: [
      {
        name: 'ax'
        properties: {
          image: image
          // 8080 is reachable inside the group only; it is not in ipAddress.ports.
          ports: [
            {
              port: 8080
              protocol: 'TCP'
            }
          ]
          resources: {
            requests: {
              cpu: json('0.5')
              memoryInGB: json('1')
            }
          }
          environmentVariables: [
            {
              name: 'AX_API_KEY'
              secureValue: apiKey
            }
            {
              name: 'AX_REPO_URL'
              secureValue: repoUrl
            }
            {
              name: 'AX_PUBLIC_URL'
              value: publicUrl
            }
            {
              name: 'AX_API_KEY_WRITE'
              value: apiKeyWrite ? '1' : '0'
            }
            {
              name: 'AX_PROJECT_ID'
              value: projectId
            }
            {
              name: 'PORT'
              value: '8080'
            }
          ]
          // The first start clones and indexes; the port opens when that is done (15 minutes).
          livenessProbe: {
            httpGet: {
              path: '/health'
              port: 8080
              scheme: 'http'
            }
            initialDelaySeconds: 900
            periodSeconds: 30
            failureThreshold: 3
            timeoutSeconds: 5
          }
        }
      }
      {
        name: 'caddy'
        properties: {
          image: 'docker.io/library/caddy:2.10.2'
          command: [
            'caddy'
            'reverse-proxy'
            '--from'
            fqdn
            '--to'
            'localhost:8080'
          ]
          ports: [
            {
              port: 80
              protocol: 'TCP'
            }
            {
              port: 443
              protocol: 'TCP'
            }
          ]
          resources: {
            requests: {
              cpu: json('0.25')
              memoryInGB: json('0.5')
            }
          }
        }
      }
    ]
  }
}

@description('MCP endpoint; send Authorization: Bearer <apiKey>.')
output mcpUrl string = '${publicUrl}/projects/${projectId}/mcp'

@description('Public FQDN reported by Azure; matches the name Caddy requests a certificate for.')
output fqdn string = group.properties.ipAddress.fqdn
