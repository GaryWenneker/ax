# Shared by the VM modules (hetzner, digitalocean, gcp-compute): turns the generic cloud-init
# user data of the ax remote MCP server (deploy/cloud-init/user-data.yaml) into the user data
# for one server by filling in /etc/ax-mcp/ax.env. Deployment centre:
# https://getax.wenneker.io/deploy/
#
# The placeholder lines below must match deploy/cloud-init/user-data.yaml exactly (six spaces,
# inside the ax.env block). The output precondition fails the plan if one of them was not found,
# so a change to the cloud-init file cannot silently produce a server without a key.

terraform {
  required_version = ">= 1.6.0"
}

variable "public_url" {
  description = "HTTPS origin of the server, for example https://ax.example.com."
  type        = string
}

variable "repo_url" {
  description = "Git URL of the repository to serve."
  type        = string
  sensitive   = true
}

variable "api_key" {
  description = "Bearer key that clients send."
  type        = string
  sensitive   = true
}

variable "project_id" {
  description = "Project ID in the MCP URL."
  type        = string
}

variable "api_key_write" {
  description = "Let the key write memories and policy."
  type        = bool
}

locals {
  template = file("${path.module}/../../../cloud-init/user-data.yaml")

  placeholder_public_url = "      AX_PUBLIC_URL=https://ax.example.com\n"
  placeholder_repo_url   = "      AX_REPO_URL=https://github.com/OWNER/REPO\n"
  placeholder_api_key    = "      AX_API_KEY=\n"

  extra_env = join("", [
    "      AX_PROJECT_ID=${var.project_id}\n",
    "      AX_API_KEY_WRITE=${var.api_key_write ? "1" : "0"}\n",
  ])

  rendered = replace(
    replace(
      replace(local.template, local.placeholder_public_url, "      AX_PUBLIC_URL=${var.public_url}\n"),
      local.placeholder_repo_url, "      AX_REPO_URL=${var.repo_url}\n"
    ),
    local.placeholder_api_key, "      AX_API_KEY=${var.api_key}\n${local.extra_env}"
  )
}

output "user_data" {
  description = "cloud-init user data with ax.env filled in. Contains the API key."
  value       = local.rendered
  sensitive   = true

  precondition {
    condition = alltrue([
      strcontains(local.template, local.placeholder_public_url),
      strcontains(local.template, local.placeholder_repo_url),
      strcontains(local.template, local.placeholder_api_key),
    ])
    error_message = "deploy/cloud-init/user-data.yaml no longer contains the three ax.env placeholder lines this module replaces; update modules/user-data/main.tf."
  }
}
