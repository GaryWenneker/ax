// ax remote MCP server on Azure App Service for Containers (Linux, one instance, HTTPS only).
// App Service storage is off (WEBSITES_ENABLE_APP_SERVICE_STORAGE=false): its /home share is
// SMB-backed and unsuitable for SQLite. ax keeps its index on the container's local disk and
// rebuilds it on restart.
//   az deployment group create -g my-rg -f main.bicep -p repoUrl=... apiKey="$(openssl rand -hex 32)" appName=my-ax
targetScope = 'resourceGroup'

@secure()
param repoUrl string

@secure()
@minLength(32)
param apiKey string

@description('Globally unique app name.')
param appName string

param repoRef string = ''
param projectId string = 'project'
param allowWrites bool = false
param axVersion string = '10.1.2'

@description('B2 (2 cores, 3.5 GB) or larger: indexing needs about 2 GB of memory.')
@allowed(['B2', 'B3', 'P0v3', 'P1v3', 'P1mv3'])
param skuName string = 'B2'

@description('Enterprise: disable public access and reach the app through a private endpoint.')
param publicNetworkAccess bool = true

param location string = resourceGroup().location

resource plan 'Microsoft.Web/serverfarms@2023-12-01' = {
  name: '${appName}-plan'
  location: location
  kind: 'linux'
  sku: { name: skuName }
  properties: { reserved: true }
}

resource site 'Microsoft.Web/sites@2023-12-01' = {
  name: appName
  location: location
  kind: 'app,linux,container'
  identity: { type: 'SystemAssigned' }
  properties: {
    serverFarmId: plan.id
    httpsOnly: true
    publicNetworkAccess: publicNetworkAccess ? 'Enabled' : 'Disabled'
    siteConfig: {
      linuxFxVersion: 'DOCKER|ghcr.io/garywenneker/ax-slim:${axVersion}-server'
      alwaysOn: true
      numberOfWorkers: 1
      healthCheckPath: '/health'
      minTlsVersion: '1.2'
      ftpsState: 'Disabled'
      http20Enabled: true
    }
  }
}

// Separate resource so AX_PUBLIC_URL can use the host name App Service assigned.
resource settings 'Microsoft.Web/sites/config@2023-12-01' = {
  parent: site
  name: 'appsettings'
  properties: union({
    WEBSITES_PORT: '8080'
    PORT: '8080'
    WEBSITES_ENABLE_APP_SERVICE_STORAGE: 'false'
    WEBSITES_CONTAINER_START_TIME_LIMIT: '1800'
    DOCKER_REGISTRY_SERVER_URL: 'https://ghcr.io'
    AX_PUBLIC_URL: 'https://${site.properties.defaultHostName}'
    AX_PROJECT_ID: projectId
    AX_API_KEY_WRITE: allowWrites ? '1' : '0'
    AX_REPO_URL: repoUrl
    AX_API_KEY: apiKey
  }, empty(repoRef) ? {} : { AX_REPO_REF: repoRef })
}

output mcpUrl string = 'https://${site.properties.defaultHostName}/projects/${projectId}/mcp'
output principalId string = site.identity.principalId
