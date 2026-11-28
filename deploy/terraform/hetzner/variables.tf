# Inputs of the Hetzner Cloud module for the ax remote MCP server.
# Deployment centre: https://getax.wenneker.io/deploy/

variable "hcloud_token" {
  description = "Hetzner Cloud API token (read and write). Prefer the HCLOUD_TOKEN environment variable and leave this unset."
  type        = string
  sensitive   = true
  default     = null
}

variable "name" {
  description = "Name of the server and prefix of the other resources."
  type        = string
  default     = "ax-mcp"

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{0,40}[a-z0-9]$", var.name))
    error_message = "name: lower-case letters, digits and -, 2 to 42 characters, starting with a letter."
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

variable "server_type" {
  description = "Server type. cax11 (2 Arm vCPU, 4 GB) is the cheapest that fits; a cx or cpx type runs on x86. The image runs on both."
  type        = string
  default     = "cax11"
}

variable "location" {
  description = "Location, for example fsn1, nbg1, hel1 (Arm types), ash, hil or sin."
  type        = string
  default     = "fsn1"
}

variable "ssh_public_key" {
  description = "OpenSSH public key for root. Required so Hetzner does not e-mail a root password; SSH stays closed unless ssh_source_cidrs is set."
  type        = string

  validation {
    condition     = can(regex("^(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp(256|384|521)|sk-ssh-ed25519@openssh.com|sk-ecdsa-sha2-nistp256@openssh.com) ", var.ssh_public_key))
    error_message = "ssh_public_key: an OpenSSH public key line (ssh-ed25519 AAAA...)."
  }
}

variable "ssh_source_cidrs" {
  description = "CIDRs allowed to reach SSH (port 22). Empty (default) keeps SSH closed in the firewall."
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
