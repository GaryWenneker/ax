// ax remote MCP server on an Azure Linux VM (Ubuntu 24.04) via cloud-init: Docker, the Compose
// bundle and Caddy (HTTPS for <dnsLabel>.<region>.cloudapp.azure.com or your own domain).
// The API key is generated on the VM at first boot: ssh in and run  sudo cat /opt/ax-mcp/api-key
//   az deployment group create -g my-rg -f main.bicep -p repoUrl=... dnsLabel=my-ax sshPublicKey="$(cat ~/.ssh/id_ed25519.pub)" sshSourceCidr=203.0.113.4/32
targetScope = 'resourceGroup'

@secure()
param repoUrl string
param repoRef string = ''

@minLength(3)
param dnsLabel string

@description('Public https:// origin. Default: the VM\'s Azure DNS name. A custom domain must point at the VM\'s IP.')
param publicUrl string = ''

param adminUsername string = 'azureuser'

@description('SSH public key for adminUsername. Password login is disabled.')
param sshPublicKey string

@description('Source range allowed to SSH, e.g. your IP/32. Never 0.0.0.0/0 or *.')
param sshSourceCidr string

@description('Standard_B2s (2 vCPU, 4 GB) or larger; Standard_B2ps_v2 for arm64 (Ampere).')
param vmSize string = 'Standard_B2s'

@allowed(['x64', 'arm64'])
param architecture string = 'x64'

param name string = 'ax-mcp'
param location string = resourceGroup().location

var origin = empty(publicUrl) ? 'https://${dnsLabel}.${location}.cloudapp.azure.com' : publicUrl
var cloudInit = replace(replace(replace(loadTextContent('../../cloud-init/ax-mcp.yaml'), '__AX_PUBLIC_URL__', origin), '__AX_REPO_URL__', repoUrl), '__AX_REPO_REF__', repoRef)

resource nsg 'Microsoft.Network/networkSecurityGroups@2023-11-01' = {
  name: '${name}-nsg'
  location: location
  properties: {
    securityRules: [
      {
        name: 'https'
        properties: { priority: 100, direction: 'Inbound', access: 'Allow', protocol: 'Tcp', sourceAddressPrefix: 'Internet', sourcePortRange: '*', destinationAddressPrefix: '*', destinationPortRanges: [ '80', '443' ] }
      }
      {
        name: 'http3'
        properties: { priority: 110, direction: 'Inbound', access: 'Allow', protocol: 'Udp', sourceAddressPrefix: 'Internet', sourcePortRange: '*', destinationAddressPrefix: '*', destinationPortRange: '443' }
      }
      {
        name: 'ssh'
        properties: { priority: 120, direction: 'Inbound', access: 'Allow', protocol: 'Tcp', sourceAddressPrefix: sshSourceCidr, sourcePortRange: '*', destinationAddressPrefix: '*', destinationPortRange: '22' }
      }
    ]
  }
}

resource vnet 'Microsoft.Network/virtualNetworks@2023-11-01' = {
  name: '${name}-vnet'
  location: location
  properties: {
    addressSpace: { addressPrefixes: [ '10.40.0.0/24' ] }
    subnets: [
      {
        name: 'default'
        properties: { addressPrefix: '10.40.0.0/26', networkSecurityGroup: { id: nsg.id } }
      }
    ]
  }
}

resource pip 'Microsoft.Network/publicIPAddresses@2023-11-01' = {
  name: '${name}-ip'
  location: location
  sku: { name: 'Standard' }
  properties: {
    publicIPAllocationMethod: 'Static'
    dnsSettings: { domainNameLabel: dnsLabel }
  }
}

resource nic 'Microsoft.Network/networkInterfaces@2023-11-01' = {
  name: '${name}-nic'
  location: location
  properties: {
    ipConfigurations: [
      {
        name: 'ipconfig1'
        properties: {
          subnet: { id: vnet.properties.subnets[0].id }
          publicIPAddress: { id: pip.id }
          privateIPAllocationMethod: 'Dynamic'
        }
      }
    ]
  }
}

resource vm 'Microsoft.Compute/virtualMachines@2024-03-01' = {
  name: name
  location: location
  identity: { type: 'SystemAssigned' }
  properties: {
    hardwareProfile: { vmSize: vmSize }
    osProfile: {
      computerName: name
      adminUsername: adminUsername
      customData: base64(cloudInit)
      linuxConfiguration: {
        disablePasswordAuthentication: true
        ssh: {
          publicKeys: [
            { path: '/home/${adminUsername}/.ssh/authorized_keys', keyData: sshPublicKey }
          ]
        }
      }
    }
    storageProfile: {
      imageReference: {
        publisher: 'Canonical'
        offer: 'ubuntu-24_04-lts'
        sku: architecture == 'arm64' ? 'server-arm64' : 'server'
        version: 'latest'
      }
      osDisk: {
        createOption: 'FromImage'
        diskSizeGB: 64
        managedDisk: { storageAccountType: 'StandardSSD_LRS' }
      }
    }
    networkProfile: { networkInterfaces: [ { id: nic.id } ] }
    securityProfile: { securityType: 'TrustedLaunch', uefiSettings: { secureBootEnabled: true, vTpmEnabled: true } }
  }
}

output publicUrl string = origin
output mcpUrl string = '${origin}/projects/project/mcp'
output ssh string = 'ssh ${adminUsername}@${pip.properties.dnsSettings.fqdn}'
