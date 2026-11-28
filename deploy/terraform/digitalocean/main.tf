# ax remote MCP server on a DigitalOcean Droplet (Ubuntu 24.04, Podman Quadlet, Caddy for
# HTTPS), installed by the shared cloud-init user data. Works with Terraform and OpenTofu.
# Deployment Center: https://getax.wenneker.io/deploy/

locals {
  public_url = "https://${var.domain}"
  tags       = distinct(concat([digitalocean_tag.this.id], var.tags))
}

module "user_data" {
  source = "../modules/user-data"

  public_url    = local.public_url
  repo_url      = var.repo_url
  api_key       = var.api_key
  project_id    = var.project_id
  api_key_write = var.api_key_write
}

# The firewall is attached through this tag, so it covers the Droplet from its creation.
resource "digitalocean_tag" "this" {
  name = var.name
}

resource "digitalocean_ssh_key" "this" {
  name       = var.name
  public_key = var.ssh_public_key
}

resource "digitalocean_droplet" "this" {
  name       = var.name
  image      = "ubuntu-24-04-x64"
  size       = var.size
  region     = var.region
  ipv6       = true
  monitoring = true
  ssh_keys   = [digitalocean_ssh_key.this.fingerprint]
  user_data  = module.user_data.user_data
  tags       = local.tags

  lifecycle {
    # User data only runs on the first boot. Changing a setting later would replace the
    # Droplet and its disk (the index and the memories), so later changes are ignored:
    # edit /etc/ax-mcp/ax.env on the Droplet and restart ax-mcp instead.
    ignore_changes = [user_data, image, ssh_keys]
  }
}

resource "digitalocean_firewall" "this" {
  name = var.name
  tags = [digitalocean_tag.this.id]

  # HTTP for the ACME challenge and the redirect, HTTPS (TCP and QUIC) for the MCP endpoint.
  inbound_rule {
    protocol         = "tcp"
    port_range       = "80"
    source_addresses = ["0.0.0.0/0", "::/0"]
  }

  inbound_rule {
    protocol         = "tcp"
    port_range       = "443"
    source_addresses = ["0.0.0.0/0", "::/0"]
  }

  inbound_rule {
    protocol         = "udp"
    port_range       = "443"
    source_addresses = ["0.0.0.0/0", "::/0"]
  }

  # SSH only from the listed networks; no rule at all by default.
  dynamic "inbound_rule" {
    for_each = length(var.ssh_source_cidrs) > 0 ? [1] : []
    content {
      protocol         = "tcp"
      port_range       = "22"
      source_addresses = var.ssh_source_cidrs
    }
  }

  # A DigitalOcean firewall drops all outbound traffic that no rule allows. The server needs
  # DNS, package mirrors, the image registry, the git host and Let's Encrypt.
  outbound_rule {
    protocol              = "tcp"
    port_range            = "1-65535"
    destination_addresses = ["0.0.0.0/0", "::/0"]
  }

  outbound_rule {
    protocol              = "udp"
    port_range            = "1-65535"
    destination_addresses = ["0.0.0.0/0", "::/0"]
  }

  outbound_rule {
    protocol              = "icmp"
    destination_addresses = ["0.0.0.0/0", "::/0"]
  }
}
