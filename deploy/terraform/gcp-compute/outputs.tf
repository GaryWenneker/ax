# Outputs of the Google Compute Engine module for the ax remote MCP server.
# Deployment centre: https://getax.wenneker.io/deploy/

output "mcp_url" {
  description = "MCP endpoint for agents; send Authorization: Bearer <api_key>."
  value       = "${local.public_url}/projects/${var.project_id}/mcp"
}

output "ipv4_address" {
  description = "Static IP of the VM; point an A record for the domain here."
  value       = google_compute_address.this.address
}

output "dns_records" {
  description = "DNS record to create before Caddy can get a certificate."
  value       = "${var.domain}. A ${google_compute_address.this.address}"
}

output "ssh_command" {
  description = "Log in with OS Login (needs a firewall rule for port 22, see ssh_source_cidrs)."
  value       = "gcloud compute ssh ${google_compute_instance.this.name} --zone ${var.zone} --project ${var.project}"
}
