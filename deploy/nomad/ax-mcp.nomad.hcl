# ax remote MCP server as a Nomad service job (Docker driver).
# Store the secrets as a Nomad Variable first:
#   nomad var put nomad/jobs/ax-mcp AX_REPO_URL=https://github.com/OWNER/REPO AX_API_KEY="$(openssl rand -hex 32)"
# then: nomad job run ax-mcp.nomad.hcl
# TLS is terminated by your ingress (Traefik, Fabio, Consul API Gateway); set public_url to it.
variable "public_url" {
  type        = string
  description = "Public HTTPS origin clients use, without a path."
}

variable "ax_version" {
  type    = string
  default = "10.1.2"
}

job "ax-mcp" {
  type = "service"

  group "ax" {
    # One instance per repository: the index lives on the allocation's local disk.
    count = 1

    network {
      port "http" {
        to = 8080
      }
    }

    ephemeral_disk {
      size = 10240
    }

    service {
      name     = "ax-mcp"
      port     = "http"
      provider = "nomad"

      check {
        type     = "http"
        path     = "/health"
        interval = "30s"
        timeout  = "5s"
        check_restart {
          limit = 3
          grace = "15m"
        }
      }
    }

    restart {
      attempts = 3
      interval = "30m"
      delay    = "30s"
      mode     = "delay"
    }

    task "ax" {
      driver = "docker"

      config {
        image = "ghcr.io/garywenneker/ax-slim:${var.ax_version}-server"
        ports = ["http"]
      }

      env {
        PORT          = "8080"
        AX_PUBLIC_URL = var.public_url
        AX_WORKDIR    = "/alloc/data/project"
      }

      template {
        destination = "secrets/ax.env"
        env         = true
        data        = <<-EOT
        {{- with nomadVar "nomad/jobs/ax-mcp" }}
        AX_REPO_URL={{ .AX_REPO_URL }}
        AX_API_KEY={{ .AX_API_KEY }}
        {{- end }}
        EOT
      }

      resources {
        cpu    = 1000
        memory = 2048
      }

      kill_timeout = "30s"
    }
  }
}
