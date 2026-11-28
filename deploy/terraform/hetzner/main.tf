# ax remote MCP server on a Hetzner Cloud server (Ubuntu 24.04, Podman Quadlet, Caddy for
# HTTPS), installed by the shared cloud-init user data. Works with Terraform and OpenTofu.
# Deployment centre: https://getax.wenneker.io/deploy/

locals {
  public_url = "https://${var.domain}"
  labels     = merge({ "app" = "ax-mcp", "part-of" = "ax" }, var.labels)
}

module "user_data" {
  source = "../modules/user-data"

  public_url    = local.public_url
  repo_url      = var.repo_url
  api_key       = var.api_key
  project_id    = var.project_id
  api_key_write = var.api_key_write
}

resource "hcloud_ssh_key" "this" {
  name       = var.name
  public_key = var.ssh_public_key
  labels     = local.labels
}

resource "hcloud_firewall" "this" {
  name   = var.name
  labels = local.labels

  # HTTP for the ACME challenge and the redirect, HTTPS (TCP and QUIC) for the MCP endpoint.
  rule {
    description = "HTTP"
    direction   = "in"
    protocol    = "tcp"
    port        = "80"
    source_ips  = ["0.0.0.0/0", "::/0"]
  }

  rule {
    description = "HTTPS"
    direction   = "in"
    protocol    = "tcp"
    port        = "443"
    source_ips  = ["0.0.0.0/0", "::/0"]
  }

  rule {
    description = "HTTP/3"
    direction   = "in"
    protocol    = "udp"
    port        = "443"
    source_ips  = ["0.0.0.0/0", "::/0"]
  }

  # SSH only from the listed networks; no rule at all by default.
  dynamic "rule" {
    for_each = length(var.ssh_source_cidrs) > 0 ? [1] : []
    content {
      description = "SSH"
      direction   = "in"
      protocol    = "tcp"
      port        = "22"
      source_ips  = var.ssh_source_cidrs
    }
  }
}

resource "hcloud_server" "this" {
  name         = var.name
  image        = "ubuntu-24.04"
  server_type  = var.server_type
  location     = var.location
  ssh_keys     = [hcloud_ssh_key.this.id]
  firewall_ids = [hcloud_firewall.this.id]
  user_data    = module.user_data.user_data
  labels       = local.labels

  public_net {
    ipv4_enabled = true
    ipv6_enabled = true
  }

  lifecycle {
    # User data only runs on the first boot. Changing a setting later would replace the
    # server and its disk (the index and the memories), so later changes are ignored:
    # edit /etc/ax-mcp/ax.env on the server and restart ax-mcp instead.
    ignore_changes = [user_data, image, ssh_keys]
  }
}
