# Inputs of the Cloud Run module for the ax remote MCP server.
# Deployment centre: https://getax.wenneker.io/deploy/

variable "project" {
  description = "Google Cloud project ID."
  type        = string
}

variable "region" {
  description = "Region of the service, the Artifact Registry repository and the secrets, for example europe-west4."
  type        = string
  default     = "europe-west4"
}

variable "name" {
  description = "Name of the Cloud Run service and prefix of the other resources. Part of the run.app URL."
  type        = string
  default     = "ax-mcp"

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{0,24}[a-z0-9]$", var.name))
    error_message = "name: lower-case letters, digits and -, 2 to 26 characters, starting with a letter."
  }
}

variable "public_url" {
  description = "AX_PUBLIC_URL: the https:// origin clients use. Null (default) uses the service's run.app URL, https://<name>-<project number>.<region>.run.app. Set it to a mapped domain or a load balancer's domain if you use one."
  type        = string
  default     = null

  validation {
    condition     = var.public_url == null || can(regex("^https://[A-Za-z0-9.-]+(:[0-9]+)?$", var.public_url))
    error_message = "public_url: an https:// origin without path, for example https://ax.example.com."
  }
}

variable "repo_url" {
  description = "Git URL of the repository to serve (AX_REPO_URL). Stored in Secret Manager because it may hold a token."
  type        = string
  sensitive   = true

  validation {
    condition     = can(regex("^(https://|ssh://|git@)[^\\s]+$", var.repo_url))
    error_message = "repo_url: an https://, ssh:// or git@ URL without spaces or line breaks."
  }
}

variable "api_key" {
  description = "Bearer key clients send (AX_API_KEY), at least 32 characters, for example from: openssl rand -hex 32. Stored in Secret Manager."
  type        = string
  sensitive   = true

  validation {
    condition     = can(regex("^[A-Za-z0-9._~+/=-]{32,}$", var.api_key))
    error_message = "api_key: at least 32 characters, only letters, digits and ._~+/=-."
  }
}

variable "api_key_write" {
  description = "Let the key write memories and policy (AX_API_KEY_WRITE=1). Default: read-only context. Without a volume, written memories are lost when the instance restarts."
  type        = bool
  default     = false
}

variable "project_id" {
  description = "Project ID in the MCP URL (AX_PROJECT_ID)."
  type        = string
  default     = "project"

  validation {
    condition     = can(regex("^[A-Za-z0-9_-]+$", var.project_id))
    error_message = "project_id: letters, digits, - and _ only."
  }
}

variable "ingress" {
  description = "all: reachable from the internet. internal: only from VPC networks of the project (and Shared VPC), through Serverless VPC Access, Direct VPC egress or an internal load balancer."
  type        = string
  default     = "all"

  validation {
    condition     = contains(["all", "internal"], var.ingress)
    error_message = "ingress: all or internal."
  }
}

variable "allow_unauthenticated" {
  description = "Grant roles/run.invoker to allUsers. ax checks the bearer key itself, and MCP clients send that key in the Authorization header, where Cloud Run IAM would expect a Google ID token. Set false only if every client sends an ID token in X-Serverless-Authorization."
  type        = bool
  default     = true
}

variable "cpu" {
  description = "vCPUs of the instance."
  type        = string
  default     = "1"
}

variable "memory" {
  description = "Memory of the instance. The checkout and the index live in the in-memory file system and count against it."
  type        = string
  default     = "2Gi"
}

variable "enable_apis" {
  description = "Enable the Cloud Run, Artifact Registry and Secret Manager APIs (never disabled on destroy)."
  type        = bool
  default     = true
}

variable "deletion_protection" {
  description = "Refuse to delete the Cloud Run service. Set false before terraform destroy."
  type        = bool
  default     = true
}

variable "labels" {
  description = "Extra labels on every resource."
  type        = map(string)
  default     = {}
}
