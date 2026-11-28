# Outputs of the Cloud Run module for the ax remote MCP server.
# Deployment centre: https://getax.wenneker.io/deploy/

output "mcp_url" {
  description = "MCP endpoint for agents; send Authorization: Bearer <api_key>."
  value       = "${local.public_url}/projects/${var.project_id}/mcp"
}

output "service_url" {
  description = "URL Cloud Run reports for the service (the run.app URL)."
  value       = google_cloud_run_v2_service.this.uri
}

output "image" {
  description = "Image reference Cloud Run pulls through the Artifact Registry remote repository."
  value       = local.image
}

output "service_account" {
  description = "Service account the container runs as."
  value       = google_service_account.run.email
}
