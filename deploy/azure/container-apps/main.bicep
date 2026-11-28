// ax remote MCP server on Azure Container Apps (always-on, one replica, HTTPS ingress).
// Bicep source for the same deployment as slim/azure/azuredeploy-server.json (the
// "Deploy to Azure" button), plus optional internal-only networking and a managed identity.
//   az deployment group create -g my-rg -f main.bicep -p main.parameters.json
targetScope = 'resourceGroup'

@secure()
@description('Git URL of the repository to serve (may contain a read-only token).')
param repoUrl string

@secure()
@minLength(32)
@description('Bearer key clients send. At least 32 characters: openssl rand -hex 32')
param apiKey string

@description('Branch or tag; empty = default branch.')
param repoRef string = ''

@description('Project ID in the MCP URL.')
param projectId string = 'project'

@description('Let the key write memories and policy.')
param allowWrites bool = false

@description('ax release (image ghcr.io/garywenneker/ax-slim:<version>-server).')
param axVersion string = '10.1.2'

param appName string = 'ax-mcp'
param environmentName string = 'ax-env'

@allowed(['0.5', '1.0', '2.0'])
param cpu string = '1.0'

@description('Enterprise: no public ingress; the environment joins infrastructureSubnetId.')
param internalOnly bool = false

@description('Subnet (/23 or larger, delegated to Microsoft.App/environments) for internalOnly.')
param infrastructureSubnetId string = ''

param location string = resourceGroup().location

var memoryForCpu = {
  '0.5': '1Gi'
  '1.0': '2Gi'
  '2.0': '4Gi'
}
var image = 'ghcr.io/garywenneker/ax-slim:${axVersion}-server'

resource logs 'Microsoft.OperationalInsights/workspaces@2023-09-01' = {
  name: '${environmentName}-logs'
  location: location
  properties: {
    sku: { name: 'PerGB2018' }
    retentionInDays: 30
  }
}

resource env 'Microsoft.App/managedEnvironments@2024-03-01' = {
  name: environmentName
  location: location
  properties: {
    appLogsConfiguration: {
      destination: 'log-analytics'
      logAnalyticsConfiguration: {
        customerId: logs.properties.customerId
        sharedKey: logs.listKeys().primarySharedKey
      }
    }
    vnetConfiguration: internalOnly ? {
      internal: true
      infrastructureSubnetId: infrastructureSubnetId
    } : null
  }
}

resource app 'Microsoft.App/containerApps@2024-03-01' = {
  name: appName
  location: location
  identity: { type: 'SystemAssigned' }
  properties: {
    managedEnvironmentId: env.id
    configuration: {
      activeRevisionsMode: 'Single'
      ingress: {
        external: !internalOnly
        targetPort: 8080
        transport: 'http'
        allowInsecure: false
      }
      secrets: [
        { name: 'repo-url', value: repoUrl }
        { name: 'api-key', value: apiKey }
      ]
    }
    template: {
      containers: [
        {
          name: 'ax'
          image: image
          env: concat([
            { name: 'PORT', value: '8080' }
            { name: 'AX_REPO_URL', secretRef: 'repo-url' }
            { name: 'AX_API_KEY', secretRef: 'api-key' }
            { name: 'AX_PROJECT_ID', value: projectId }
            { name: 'AX_API_KEY_WRITE', value: allowWrites ? '1' : '0' }
            { name: 'AX_PUBLIC_URL', value: 'https://${appName}.${env.properties.defaultDomain}' }
          ], empty(repoRef) ? [] : [
            { name: 'AX_REPO_REF', value: repoRef }
          ])
          resources: {
            cpu: json(cpu)
            memory: memoryForCpu[cpu]
          }
          probes: [
            {
              type: 'Startup'
              httpGet: { path: '/health', port: 8080 }
              periodSeconds: 60
              failureThreshold: 10
            }
            {
              type: 'Liveness'
              httpGet: { path: '/health', port: 8080 }
              periodSeconds: 30
            }
          ]
        }
      ]
      // One replica: ax keeps its index on the replica's local disk.
      scale: {
        minReplicas: 1
        maxReplicas: 1
      }
    }
  }
}

output mcpUrl string = 'https://${app.properties.configuration.ingress.fqdn}/projects/${projectId}/mcp'
output principalId string = app.identity.principalId
