// ax remote MCP server on an Azure Virtual Machine: Ubuntu 24.04 LTS (x64 or arm64) with a
// managed disk, a VNet, a network security group (80 and 443 from anywhere, SSH only from
// sshSourceAddress) and a public IP with a DNS name. cloud-init
// (deploy/cloud-init/user-data.yaml) installs Podman and runs ax and Caddy as systemd
// services; the checkout, the index and user state live on the VM's disk.
// Deployment Center: https://getax.wenneker.io/deploy/
//
//   az deployment group create --resource-group <rg> --template-file main.bicep \
//     --parameters repoUrl=<git url> apiKey="$(openssl rand -hex 32)" \
//       sshPublicKey="$(cat ~/.ssh/id_ed25519.pub)" sshSourceAddress=<your ip>/32
//
// The user data is embedded at build time (loadTextContent): rebuild azuredeploy.json after
// deploy/cloud-init/user-data.yaml changes. Custom data is readable through the VM's
// metadata service: rotate the key after the first boot if other software on the VM is not
// trusted.

metadata description = 'ax remote MCP server on an Ubuntu 24.04 LTS VM with cloud-init, Podman, Caddy and a persistent disk. Generated from main.bicep; https://getax.wenneker.io/deploy/'

@description('Name of the VM; also the prefix of the network resources.')
@minLength(1)
@maxLength(50)
param name string = 'ax-mcp'

@description('Azure region. Defaults to the resource group\'s region.')
param location string = resourceGroup().location

@description('CPU architecture: x64 uses the Ubuntu "server" image, arm64 the "server-arm64" image.')
@allowed([
  'x64'
  'arm64'
])
param architecture string = 'x64'

@description('VM size. Empty: Standard_B2s for x64, Standard_B2ps_v2 for arm64 (2 vCPU, 4 GiB).')
param vmSize string = ''

@description('OS disk size in GiB; holds the image, the checkout and the index.')
@minValue(30)
param osDiskSizeGB int = 30

@description('Admin user for SSH.')
param adminUsername string = 'azureuser'

@description('SSH public key (for example the contents of ~/.ssh/id_ed25519.pub). Password login is disabled.')
param sshPublicKey string

@description('Source address or CIDR allowed to reach SSH (port 22), for example 203.0.113.7/32.')
param sshSourceAddress string

@description('DNS label of the public IP: <label>.<location>.cloudapp.azure.com. Must be unique in the region.')
@minLength(3)
@maxLength(63)
param dnsNameLabel string = 'ax-${uniqueString(resourceGroup().id, name)}'

@description('Own domain for the endpoint (point its A record at the public IP). Empty: the VM\'s Azure DNS name.')
param domain string = ''

@description('Git URL of the repository to serve. May carry a read token for a private repository.')
@secure()
param repoUrl string

@description('Bearer key clients send: at least 32 characters of letters, digits and ._~+/=- (openssl rand -hex 32).')
@secure()
@minLength(32)
param apiKey string

var size = !empty(vmSize) ? vmSize : (architecture == 'arm64' ? 'Standard_B2ps_v2' : 'Standard_B2s')
var imageSku = architecture == 'arm64' ? 'server-arm64' : 'server'

// The three value lines of /etc/ax-mcp/ax.env in the user data, matched with their
// indentation and line end so that the usage comment in the install script stays untouched.
var userDataTemplate = loadTextContent('../../cloud-init/user-data.yaml')

resource nsg 'Microsoft.Network/networkSecurityGroups@2024-01-01' = {
  name: '${name}-nsg'
  location: location
  properties: {
    securityRules: [
      {
        name: 'Allow-HTTP'
        properties: {
          priority: 100
          direction: 'Inbound'
          access: 'Allow'
          protocol: 'Tcp'
          sourceAddressPrefix: '*'
          sourcePortRange: '*'
          destinationAddressPrefix: '*'
          destinationPortRange: '80'
        }
      }
      {
        name: 'Allow-HTTPS'
        properties: {
          priority: 110
          direction: 'Inbound'
          access: 'Allow'
          protocol: 'Tcp'
          sourceAddressPrefix: '*'
          sourcePortRange: '*'
          destinationAddressPrefix: '*'
          destinationPortRange: '443'
        }
      }
      {
        // HTTP/3: Caddy also listens on 443/udp.
        name: 'Allow-HTTPS-QUIC'
        properties: {
          priority: 120
          direction: 'Inbound'
          access: 'Allow'
          protocol: 'Udp'
          sourceAddressPrefix: '*'
          sourcePortRange: '*'
          destinationAddressPrefix: '*'
          destinationPortRange: '443'
        }
      }
      {
        name: 'Allow-SSH-from-admin'
        properties: {
          priority: 130
          direction: 'Inbound'
          access: 'Allow'
          protocol: 'Tcp'
          sourceAddressPrefix: sshSourceAddress
          sourcePortRange: '*'
          destinationAddressPrefix: '*'
          destinationPortRange: '22'
        }
      }
    ]
  }
}

resource vnet 'Microsoft.Network/virtualNetworks@2024-01-01' = {
  name: '${name}-vnet'
  location: location
  properties: {
    addressSpace: {
      addressPrefixes: [
        '10.42.0.0/16'
      ]
    }
    subnets: [
      {
        name: 'default'
        properties: {
          addressPrefix: '10.42.0.0/24'
          networkSecurityGroup: {
            id: nsg.id
          }
        }
      }
    ]
  }
}

resource publicIp 'Microsoft.Network/publicIPAddresses@2024-01-01' = {
  name: '${name}-ip'
  location: location
  sku: {
    name: 'Standard'
  }
  properties: {
    publicIPAllocationMethod: 'Static'
    publicIPAddressVersion: 'IPv4'
    dnsSettings: {
      domainNameLabel: dnsNameLabel
    }
  }
}

resource nic 'Microsoft.Network/networkInterfaces@2024-01-01' = {
  name: '${name}-nic'
  location: location
  properties: {
    ipConfigurations: [
      {
        name: 'ipconfig1'
        properties: {
          privateIPAllocationMethod: 'Dynamic'
          subnet: {
            id: vnet.properties.subnets[0].id
          }
          publicIPAddress: {
            id: publicIp.id
          }
        }
      }
    ]
  }
}

var fqdn = publicIp.properties.dnsSettings.fqdn
var publicUrl = 'https://${empty(domain) ? fqdn : domain}'

var userData = replace(
  replace(
    replace(
      userDataTemplate,
      '      AX_PUBLIC_URL=https://ax.example.com\n',
      '      AX_PUBLIC_URL=${publicUrl}\n'
    ),
    '      AX_REPO_URL=https://github.com/OWNER/REPO\n',
    '      AX_REPO_URL=${repoUrl}\n'
  ),
  '      AX_API_KEY=\n',
  '      AX_API_KEY=${apiKey}\n'
)

resource vm 'Microsoft.Compute/virtualMachines@2024-07-01' = {
  name: name
  location: location
  properties: {
    hardwareProfile: {
      vmSize: size
    }
    storageProfile: {
      imageReference: {
        publisher: 'Canonical'
        offer: 'ubuntu-24_04-lts'
        sku: imageSku
        version: 'latest'
      }
      osDisk: {
        name: '${name}-osdisk'
        createOption: 'FromImage'
        diskSizeGB: osDiskSizeGB
        deleteOption: 'Delete'
        managedDisk: {
          storageAccountType: 'StandardSSD_LRS'
        }
      }
    }
    osProfile: {
      computerName: name
      adminUsername: adminUsername
      customData: base64(userData)
      linuxConfiguration: {
        disablePasswordAuthentication: true
        ssh: {
          publicKeys: [
            {
              path: '/home/${adminUsername}/.ssh/authorized_keys'
              keyData: sshPublicKey
            }
          ]
        }
      }
    }
    networkProfile: {
      networkInterfaces: [
        {
          id: nic.id
        }
      ]
    }
  }
}

@description('MCP endpoint; send Authorization: Bearer <apiKey>. Ready once cloud-init has pulled the image and indexed the repository.')
output mcpUrl string = '${publicUrl}/projects/project/mcp'

@description('SSH into the VM (only from sshSourceAddress).')
output sshCommand string = 'ssh ${adminUsername}@${fqdn}'

@description('Public IP; point the A record of domain here when you use your own domain.')
output publicIpAddress string = publicIp.properties.ipAddress

@description('VM resource ID.')
output vmId string = vm.id
