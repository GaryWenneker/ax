# Reusable: renders deploy/cloud-init/ax-mcp.yaml (Docker + Compose bundle + Caddy) with the
# server's settings, for any provider that accepts cloud-init user data. Works with Terraform and
# OpenTofu. The API key is generated on the machine at first boot and is not part of the output.
terraform {
  required_version = ">= 1.5.0"
}

variable "public_url" {
  type        = string
  description = "Public HTTPS origin, e.g. https://ax.example.com. Its DNS must point at the machine."
  validation {
    condition     = can(regex("^https://[A-Za-z0-9.:-]+$", var.public_url))
    error_message = "public_url must be an https:// origin without a path."
  }
}

variable "repo_url" {
  type        = string
  sensitive   = true
  description = "Git URL of the repository to serve."
}

variable "repo_ref" {
  type        = string
  default     = ""
  description = "Branch or tag; empty = default branch."
}

locals {
  template = file("${path.module}/../../../cloud-init/ax-mcp.yaml")
  rendered = replace(replace(replace(local.template,
    "__AX_PUBLIC_URL__", var.public_url),
    "__AX_REPO_URL__", var.repo_url),
  "__AX_REPO_REF__", var.repo_ref)
}

output "user_data" {
  value       = local.rendered
  sensitive   = true
  description = "cloud-init user data (#cloud-config)."
}
