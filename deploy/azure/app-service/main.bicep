// ax remote MCP server on Azure App Service for Containers: a Linux App Service plan and one
// Web App running ghcr.io/garywenneker/ax-slim:<axVersion>-server, HTTPS only on
// <name>.azurewebsites.net. Deployment Center: https://getax.wenneker.io/deploy/
//
//   az deployment group create --resource-group <rg> --template-file main.bicep \
//     --parameters repoUrl=<git url> apiKey="$(openssl rand -hex 32)"
//
// The key and the repository URL become app settings. For production, replace them with
// Key Vault references (@Microsoft.KeyVault(SecretUri=...)) and a managed identity.
// No persistent storage: the checkout and the index are rebuilt at every start; memories
// written by clients are lost on restart.

metadata description = 'ax remote MCP server on Azure App Service for Containers (Linux), HTTPS only, one instance, no persistent storage. Generated from main.bicep; https://getax.wenneker.io/deploy/'

@description('Name of the Web App; the endpoint is https://<name>.azurewebsites.net. Must be globally unique.')
@minLength(2)
@maxLength(60)
param name string = 'ax-${uniqueString(resourceGroup().id)}'

@description('Azure region. Defaults to the resource group\'s region.')
param location string = resourceGroup().location

@description('App Service plan SKU. Free and Shared plans do not run containers.')
@allowed([
  'B1'
  'B2'
  'B3'
  'S1'
  'S2'
  'P0v3'
  'P1v3'
  'P1mv3'
])
param sku string = 'B1'

@description('Published ax release; the image is ghcr.io/garywenneker/ax-slim:<axVersion>-server.')
param axVersion string = '2026.13.12'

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

var publicUrl = 'https://${name}.azurewebsites.net'

resource plan 'Microsoft.Web/serverfarms@2023-12-01' = {
  name: '${name}-plan'
  location: location
  kind: 'linux'
  sku: {
    name: sku
    // One writer per project: exactly one instance.
    capacity: 1
  }
  properties: {
    reserved: true
  }
}

resource site 'Microsoft.Web/sites@2023-12-01' = {
  name: name
  location: location
  kind: 'app,linux,container'
  properties: {
    serverFarmId: plan.id
    httpsOnly: true
    clientAffinityEnabled: false
    siteConfig: {
      linuxFxVersion: 'DOCKER|ghcr.io/garywenneker/ax-slim:${axVersion}-server'
      alwaysOn: true
      http20Enabled: true
      minTlsVersion: '1.2'
      scmMinTlsVersion: '1.2'
      ftpsState: 'Disabled'
      healthCheckPath: '/health'
      numberOfWorkers: 1
      appSettings: [
        {
          name: 'DOCKER_REGISTRY_SERVER_URL'
          value: 'https://ghcr.io'
        }
        {
          name: 'WEBSITES_PORT'
          value: '8080'
        }
        {
          // /home would be an SMB share, where SQLite WAL is not safe: keep it off.
          name: 'WEBSITES_ENABLE_APP_SERVICE_STORAGE'
          value: 'false'
        }
        {
          // The first start pulls the image, clones and indexes: allow 30 minutes (the maximum).
          name: 'WEBSITES_CONTAINER_START_TIME_LIMIT'
          value: '1800'
        }
        {
          name: 'AX_PUBLIC_URL'
          value: publicUrl
        }
        {
          name: 'AX_REPO_URL'
          value: repoUrl
        }
        {
          name: 'AX_API_KEY'
          value: apiKey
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
    }
  }
}

// No FTP or basic-auth publishing: the app is deployed from the image only.
resource ftpPublishing 'Microsoft.Web/sites/basicPublishingCredentialsPolicies@2023-12-01' = {
  parent: site
  name: 'ftp'
  properties: {
    allow: false
  }
}

resource scmPublishing 'Microsoft.Web/sites/basicPublishingCredentialsPolicies@2023-12-01' = {
  parent: site
  name: 'scm'
  properties: {
    allow: false
  }
}

@description('MCP endpoint; send Authorization: Bearer <apiKey>.')
output mcpUrl string = '${publicUrl}/projects/${projectId}/mcp'
