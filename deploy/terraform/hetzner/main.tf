# ax remote MCP server on a Hetzner Cloud server (Terraform or OpenTofu).
#   export HCLOUD_TOKEN=...      # read by the provider; never stored here
#   tofu init && tofu apply -var public_url=https://ax.example.com -var repo_url=https://github.com/OWNER/REPO
# Then point the domain's A/AAAA records at the outputs. Key: ssh root@<ip> sudo cat /opt/ax-mcp/api-key
terraform {
  required_version = ">= 1.5.0"
  required_providers {
    hcloud = {
      source  = "hetznercloud/hcloud"
      version = "~> 1.49"
    }
  }
}

variable "public_url" { type = string }
variable "repo_url" {
  type      = string
  sensitive = true
}
variable "repo_ref" {
  type    = string
  default = ""
}
variable "server_type" {
  type        = string
  default     = "cx22"
  description = "cx22 (x86, 2 vCPU/4 GB) or cax11 (arm64, 2 vCPU/4 GB)."
}
variable "location" {
  type    = string
  default = "nbg1"
}
variable "ssh_key_names" {
  type        = list(string)
  default     = []
  description = "Names of SSH keys already in the Hetzner project."
}
variable "ssh_source_ips" {
  type        = list(string)
  default     = []
  description = "CIDRs allowed to SSH. Empty = no SSH rule."
}

module "cloud_init" {
  source     = "../modules/ax-cloud-init"
  public_url = var.public_url
  repo_url   = var.repo_url
  repo_ref   = var.repo_ref
}

resource "hcloud_firewall" "ax" {
  name = "ax-mcp"
  rule {
    direction  = "in"
    protocol   = "tcp"
    port       = "80"
    source_ips = ["0.0.0.0/0", "::/0"]
  }
  rule {
    direction  = "in"
    protocol   = "tcp"
    port       = "443"
    source_ips = ["0.0.0.0/0", "::/0"]
  }
  rule {
    direction  = "in"
    protocol   = "udp"
    port       = "443"
    source_ips = ["0.0.0.0/0", "::/0"]
  }
  dynamic "rule" {
    for_each = length(var.ssh_source_ips) > 0 ? [1] : []
    content {
      direction  = "in"
      protocol   = "tcp"
      port       = "22"
      source_ips = var.ssh_source_ips
    }
  }
}

resource "hcloud_server" "ax" {
  name         = "ax-mcp"
  server_type  = var.server_type
  image        = "ubuntu-24.04"
  location     = var.location
  ssh_keys     = var.ssh_key_names
  user_data    = module.cloud_init.user_data
  firewall_ids = [hcloud_firewall.ax.id]
  public_net {
    ipv4_enabled = true
    ipv6_enabled = true
  }
}

output "ipv4" { value = hcloud_server.ax.ipv4_address }
output "ipv6" { value = hcloud_server.ax.ipv6_address }
output "mcp_url" { value = "${var.public_url}/projects/project/mcp" }
