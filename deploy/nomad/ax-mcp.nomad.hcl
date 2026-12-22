# Nomad job for the ax headless remote MCP server (ax-mcp): one Docker task with the pinned
# -server image, state on the host volume "ax-data" at /home/ax, the repository URL and API
# key from Nomad Variables, and a Nomad service with an HTTP check on /health.
# Deployment Center: https://getax.wenneker.io/deploy/
#
# 1. On the client that runs ax, declare the host volume in the client configuration and
#    give the directory to uid/gid 10001 (the image's ax user):
#
#      client {
#        host_volume "ax-data" {
#          path      = "/opt/ax-data"
#          read_only = false
#        }
#      }
#
#      sudo install -d -o 10001 -g 10001 -m 0750 /opt/ax-data
#
#    Use a local disk or a block volume; never NFS/SMB (SQLite WAL is not safe there).
#
# 2. Store the secrets as Nomad Variables readable by this job (never in this file):
#
#      nomad var put nomad/jobs/ax-mcp AX_REPO_URL=<git url> AX_API_KEY=<key of 32+ characters>
#
# 3. Run, with the public HTTPS origin of your proxy or load balancer (TLS ends there):
#
#      nomad job run -var public_url=https://ax.example.com deploy/nomad/ax-mcp.nomad.hcl

variable "public_url" {
  type        = string
  description = "Public HTTPS origin agents use, without path, for example https://ax.example.com."

  validation {
    # The Nomad CLI has no regex function here: check the scheme and that there is no path.
    condition     = substr(var.public_url, 0, 8) == "https://" && var.public_url != "https://" && length(split("/", var.public_url)) == 3
    error_message = "The public_url must be an https:// origin without path."
  }
}

variable "project_id" {
  type        = string
  default     = "project"
  description = "Project ID in the MCP URL <public_url>/projects/<project_id>/mcp."
}

variable "api_key_write" {
  type        = string
  default     = "0"
  description = "1 lets the key write memories and policy; 0 keeps it read-only."
}

variable "repo_ref" {
  type        = string
  default     = ""
  description = "Branch or tag to check out; empty means the default branch."
}

job "ax-mcp" {
  type = "service"

  group "ax" {
    # One writer per index: never more than one.
    count = 1

    # Deregister the service before the task gets SIGTERM.
    shutdown_delay = "5s"

    network {
      port "http" {
        to = 8080
      }
    }

    volume "ax-data" {
      type      = "host"
      source    = "ax-data"
      read_only = false
    }

    update {
      max_parallel     = 1
      canary           = 0
      auto_revert      = true
      health_check     = "checks"
      min_healthy_time = "10s"
      # The first start clones and indexes the repository.
      healthy_deadline  = "20m"
      progress_deadline = "30m"
    }

    restart {
      attempts = 3
      interval = "30m"
      delay    = "30s"
      mode     = "delay"
    }

    service {
      name     = "ax-mcp"
      port     = "http"
      provider = "nomad"

      check {
        name     = "health"
        type     = "http"
        path     = "/health"
        interval = "30s"
        timeout  = "5s"

        check_restart {
          limit = 3
          # Allow 15 minutes for the first clone and index.
          grace = "15m"
        }
      }
    }

    task "ax" {
      driver       = "docker"
      kill_signal  = "SIGTERM"
      kill_timeout = "30s"

      config {
        # The ax release this file was published with (deploy/scripts/set-version.mjs).
        image        = "ghcr.io/garywenneker/ax-slim:2026.13.14-server"
        ports        = ["http"]
        cap_drop     = ["ALL"]
        security_opt = ["no-new-privileges"]
      }

      volume_mount {
        volume      = "ax-data"
        destination = "/home/ax"
        read_only   = false
      }

      env {
        PORT             = "8080"
        HOME             = "/home/ax"
        AX_WORKDIR       = "/home/ax/project"
        AX_PUBLIC_URL    = var.public_url
        AX_PROJECT_ID    = var.project_id
        AX_API_KEY_WRITE = var.api_key_write
        AX_REPO_REF      = var.repo_ref
      }

      # AX_REPO_URL and AX_API_KEY from the Nomad Variable nomad/jobs/ax-mcp.
      template {
        destination = "secrets/ax.env"
        env         = true
        change_mode = "restart"
        data        = <<-EOT
          {{ with nomadVar "nomad/jobs/ax-mcp" }}
          AX_REPO_URL={{ .AX_REPO_URL }}
          AX_API_KEY={{ .AX_API_KEY }}
          {{ end }}
        EOT
      }

      resources {
        cpu    = 500
        memory = 1024
        # Hard limit of 2 GiB; used only when memory oversubscription is enabled.
        memory_max = 2048
      }
    }
  }
}
