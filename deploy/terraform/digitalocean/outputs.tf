# Outputs of the DigitalOcean Droplet module for the ax remote MCP server.
# Deployment Center: https://getax.wenneker.io/deploy/

output "mcp_url" {
  description = "MCP endpoint for agents; send Authorization: Bearer <api_key>."
  value       = "${local.public_url}/projects/${var.project_id}/mcp"
}

output "ipv4_address" {
  description = "Point an A record for the domain here."
  value       = digitalocean_droplet.this.ipv4_address
}

output "ipv6_address" {
  description = "Point an AAAA record for the domain here."
  value       = digitalocean_droplet.this.ipv6_address
}

output "dns_records" {
  description = "DNS records to create before Caddy can get a certificate."
  value       = "${var.domain}. A ${digitalocean_droplet.this.ipv4_address} / ${var.domain}. AAAA ${digitalocean_droplet.this.ipv6_address}"
}
