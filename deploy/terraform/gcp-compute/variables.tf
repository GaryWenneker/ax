# Inputs of the Google Compute Engine module for the ax remote MCP server.
# Deployment centre: https://getax.wenneker.io/deploy/

variable "project" {
  description = "Google Cloud project ID."
  type        = string
}

variable "region" {
  description = "Region of the static IP, for example europe-west4."
  type        = string
  default     = "europe-west4"
}

variable "zone" {
  description = "Zone of the VM, inside region, for example europe-west4-a."
  type        = string
  default     = "europe-west4-a"
}

variable "name" {
  description = "Name of the server and prefix of the other resources."
  type        = string
  default     = "ax-mcp"

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{1,25}[a-z0-9]$", var.name))
    error_message = "name: lower-case letters, digits and -, 3 to 27 characters, starting with a letter."
  }
}

variable "domain" {
  description = "DNS name that will point at the server, for example ax.example.com. Caddy gets a certificate for it; AX_PUBLIC_URL becomes https://<domain>."
  type        = string

  validation {
    condition     = can(regex("^([a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?\\.)+[a-z][a-z0-9-]{0,61}[a-z0-9]$", var.domain))
    error_message = "domain: a lower-case DNS name such as ax.example.com, without scheme, port or path."
  }
}

variable "repo_url" {
  description = "Git URL of the repository to serve (AX_REPO_URL). A private repository needs a token in the URL; it then ends up in the user data and the state."
  type        = string
  sensitive   = true

  validation {
    condition     = can(regex("^(https://|ssh://|git@)[^\\s]+$", var.repo_url))
    error_message = "repo_url: an https://, ssh:// or git@ URL without spaces or line breaks."
  }
}

variable "api_key" {
  description = "Bearer key clients send (AX_API_KEY), at least 32 characters, for example from: openssl rand -hex 32."
  type        = string
  sensitive   = true

  validation {
    condition     = can(regex("^[A-Za-z0-9._~+/=-]{32,}$", var.api_key))
    error_message = "api_key: at least 32 characters, only letters, digits and ._~+/=-."
  }
}

variable "api_key_write" {
  description = "Let the key write memories and policy (AX_API_KEY_WRITE=1). Default: read-only context."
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

variable "machine_type" {
  description = "Machine type. e2-small (x86, 2 GB) is the smallest that fits; t2a-standard-1 runs the Arm image (t2a is only in some zones)."
  type        = string
  default     = "e2-small"
}

variable "boot_disk_size_gb" {
  description = "Boot disk size in GB. It holds the OS, the image and the volume with the checkout and the index."
  type        = number
  default     = 20

  validation {
    condition     = var.boot_disk_size_gb >= 10
    error_message = "boot_disk_size_gb: at least 10."
  }
}

variable "network" {
  description = "VPC network. The auto-mode default network has a default-allow-ssh rule open to 0.0.0.0/0; use a custom network or delete that rule."
  type        = string
  default     = "default"
}

variable "subnetwork" {
  description = "Subnetwork (needed for custom-mode networks). Null uses the network's subnet in the region."
  type        = string
  default     = null
}

variable "ssh_source_cidrs" {
  description = "CIDRs allowed to reach SSH (port 22) through a firewall rule for this VM. Empty (default) adds no rule. Log in with OS Login (gcloud compute ssh); Google's IAP range is 35.235.240.0/20."
  type        = list(string)
  default     = []

  validation {
    condition     = alltrue([for c in var.ssh_source_cidrs : can(cidrhost(c, 0))])
    error_message = "ssh_source_cidrs: every entry must be a CIDR such as 203.0.113.4/32 or 2001:db8::/48."
  }
}

variable "labels" {
  description = "Extra labels on every resource."
  type        = map(string)
  default     = {}
}
