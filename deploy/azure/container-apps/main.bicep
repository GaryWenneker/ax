// ax remote MCP server on Azure Container Apps: a Log Analytics workspace, a Container Apps
// environment (public, or VNet-internal with internalOnly) and one Container App running
// ghcr.io/garywenneker/ax-slim:<axVersion>-server behind the platform's HTTPS ingress.
// Deployment Center: https://getax.wenneker.io/deploy/
//
//   az deployment group create --resource-group <rg> --template-file main.bicep \
//     --parameters repoUrl=<git url> apiKey="$(openssl rand -hex 32)"
//
// No volume: Container Apps volumes are Azure Files (SMB/NFS), where SQLite WAL is not
// safe. The checkout and the index live on the container disk and are rebuilt at every
// start; memories written by clients are lost on restart.
// AX_PUBLIC_URL is not set: ax-serve-repo derives it from CONTAINER_APP_NAME and
// CONTAINER_APP_ENV_DNS_SUFFIX, which Container Apps sets.
// main.parameters.json holds the non-secret values; JSON has no comments, so this header
// stands for it too. Pass repoUrl and apiKey on the command line, never in a file.

metadata description = 'ax remote MCP server on Azure Container Apps: one replica, HTTPS ingress, no volume (state rebuilt at start). Generated from main.bicep; https://getax.wenneker.io/deploy/'

@description('Name of the Container App; also the prefix of the environment and the workspace.')
@minLength(2)
@maxLength(26)
param name string = 'ax-mcp'

@description('Azure region. Defaults to the resource group\'s region.')
param location string = resourceGroup().location

@description('Published ax release; the image is ghcr.io/garywenneker/ax-slim:<axVersion>-server.')
param axVersion string = '2026.13.14'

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

@description('Branch or tag to check out. Empty: the default branch.')
param repoRef string = ''

@description('Keep the environment inside a VNet: no public endpoint. Needs infrastructureSubnetId.')
param internalOnly bool = false

@description('Subnet for a VNet-internal environment (only used when internalOnly is true): at least /27, delegated to Microsoft.App/environments.')
param infrastructureSubnetId string = ''

var image = 'ghcr.io/garywenneker/ax-slim:${axVersion}-server'

var optionalEnv = empty(repoRef) ? [] : [
  {
    name: 'AX_REPO_REF'
    value: repoRef
  }
]

resource workspace 'Microsoft.OperationalInsights/workspaces@2023-09-01' = {
  name: '${name}-logs'
  location: location
  properties: {
    sku: {
      name: 'PerGB2018'
    }
    retentionInDays: 30
  }
}

resource environment 'Microsoft.App/managedEnvironments@2024-03-01' = {
  name: '${name}-env'
  location: location
  properties: {
    appLogsConfiguration: {
      destination: 'log-analytics'
      logAnalyticsConfiguration: {
        customerId: workspace.properties.customerId
        sharedKey: workspace.listKeys().primarySharedKey
      }
    }
    workloadProfiles: [
      {
        name: 'Consumption'
        workloadProfileType: 'Consumption'
      }
    ]
    vnetConfiguration: internalOnly
      ? {
          internal: true
          infrastructureSubnetId: infrastructureSubnetId
        }
      : null
  }
}

resource app 'Microsoft.App/containerApps@2024-03-01' = {
  name: name
  location: location
  properties: {
    environmentId: environment.id
    workloadProfileName: 'Consumption'
    configuration: {
      activeRevisionsMode: 'Single'
      ingress: {
        // With an internal environment the endpoint is reachable from the VNet only.
        external: true
        targetPort: 8080
        transport: 'auto'
        allowInsecure: false
      }
      secrets: [
        {
          name: 'ax-api-key'
          value: apiKey
        }
        {
          name: 'ax-repo-url'
          value: repoUrl
        }
      ]
    }
    template: {
      terminationGracePeriodSeconds: 30
      containers: [
        {
          name: 'ax'
          image: image
          resources: {
            cpu: json('0.5')
            memory: '1Gi'
          }
          env: concat(
            [
              {
                name: 'AX_API_KEY'
                secretRef: 'ax-api-key'
              }
              {
                name: 'AX_REPO_URL'
                secretRef: 'ax-repo-url'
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
            ],
            optionalEnv
          )
          probes: [
            {
              // The first start clones and indexes; the port opens when that is done.
              // 10 x 90 s = 15 minutes before the start counts as failed.
              type: 'Startup'
              httpGet: {
                path: '/health'
                port: 8080
              }
              periodSeconds: 90
              failureThreshold: 10
              timeoutSeconds: 5
            }
            {
              type: 'Liveness'
              httpGet: {
                path: '/health'
                port: 8080
              }
              periodSeconds: 30
              failureThreshold: 3
              timeoutSeconds: 5
            }
            {
              type: 'Readiness'
              httpGet: {
                path: '/health'
                port: 8080
              }
              periodSeconds: 10
              failureThreshold: 3
              timeoutSeconds: 5
            }
          ]
        }
      ]
      // One writer per project: exactly one replica, never scaled to zero.
      scale: {
        minReplicas: 1
        maxReplicas: 1
      }
    }
  }
}

@description('MCP endpoint; send Authorization: Bearer <apiKey>.')
output mcpUrl string = 'https://${app.properties.configuration.ingress.fqdn}/projects/${projectId}/mcp'
