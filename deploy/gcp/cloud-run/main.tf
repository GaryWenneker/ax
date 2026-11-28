# ax remote MCP server on Google Cloud Run (Terraform or OpenTofu).
# Cloud Run pulls from Artifact Registry, so a remote repository proxies ghcr.io. One instance,
# always allocated CPU (no scale to zero: a cold start would clone and index again).
# Access control is the ax bearer key; Cloud Run IAM is opened to allUsers because MCP clients
# cannot send Google identity tokens. Set public = false for an internal-only service.
#   tofu init && tofu apply -var project_id=my-project -var repo_url=https://github.com/OWNER/REPO -var api_key="$(openssl rand -hex 32)"
terraform {
  required_version = ">= 1.5.0"
  required_providers {
    google = {
      source  = "hashicorp/google"
      version = ">= 5.30"
    }
  }
}

variable "project_id" { type = string }
variable "region" {
  type    = string
  default = "europe-west4"
}
variable "service_name" {
  type    = string
  default = "ax-mcp"
}
variable "ax_version" {
  type    = string
  default = "10.1.2"
}
variable "repo_url" {
  type      = string
  sensitive = true
}
variable "api_key" {
  type      = string
  sensitive = true
  validation {
    condition     = length(var.api_key) >= 32
    error_message = "api_key must be at least 32 characters (openssl rand -hex 32)."
  }
}
variable "repo_ref" {
  type    = string
  default = ""
}
variable "allow_writes" {
  type    = bool
  default = false
}
variable "public" {
  type    = bool
  default = true
}

provider "google" {
  project = var.project_id
  region  = var.region
}

data "google_project" "this" {
  project_id = var.project_id
}

resource "google_project_service" "apis" {
  for_each           = toset(["run.googleapis.com", "artifactregistry.googleapis.com", "secretmanager.googleapis.com"])
  service            = each.value
  disable_on_destroy = false
}

resource "google_artifact_registry_repository" "ghcr" {
  location      = var.region
  repository_id = "ghcr"
  format        = "DOCKER"
  mode          = "REMOTE_REPOSITORY"
  description   = "Proxy for ghcr.io (ax images)"
  remote_repository_config {
    description = "ghcr.io"
    docker_repository {
      custom_repository {
        uri = "https://ghcr.io"
      }
    }
  }
  depends_on = [google_project_service.apis]
}

resource "google_service_account" "ax" {
  account_id   = "${var.service_name}-run"
  display_name = "ax remote MCP server"
}

resource "google_secret_manager_secret" "secret" {
  for_each  = toset(["repo-url", "api-key"])
  secret_id = "${var.service_name}-${each.value}"
  replication {
    auto {}
  }
  depends_on = [google_project_service.apis]
}

resource "google_secret_manager_secret_version" "repo_url" {
  secret      = google_secret_manager_secret.secret["repo-url"].id
  secret_data = var.repo_url
}

resource "google_secret_manager_secret_version" "api_key" {
  secret      = google_secret_manager_secret.secret["api-key"].id
  secret_data = var.api_key
}

resource "google_secret_manager_secret_iam_member" "read" {
  for_each  = google_secret_manager_secret.secret
  secret_id = each.value.id
  role      = "roles/secretmanager.secretAccessor"
  member    = "serviceAccount:${google_service_account.ax.email}"
}

locals {
  # Cloud Run's deterministic URL, known before the service exists.
  public_url = "https://${var.service_name}-${data.google_project.this.number}.${var.region}.run.app"
  image      = "${var.region}-docker.pkg.dev/${var.project_id}/${google_artifact_registry_repository.ghcr.repository_id}/garywenneker/ax-slim:${var.ax_version}-server"
}

resource "google_cloud_run_v2_service" "ax" {
  name                = var.service_name
  location            = var.region
  ingress             = var.public ? "INGRESS_TRAFFIC_ALL" : "INGRESS_TRAFFIC_INTERNAL_ONLY"
  deletion_protection = false

  template {
    service_account                  = google_service_account.ax.email
    execution_environment            = "EXECUTION_ENVIRONMENT_GEN2"
    timeout                          = "3600s"
    max_instance_request_concurrency = 80

    scaling {
      min_instance_count = 1
      max_instance_count = 1
    }

    containers {
      image = local.image
      ports {
        container_port = 8080
      }
      resources {
        limits = {
          cpu    = "1"
          memory = "2Gi"
        }
        cpu_idle          = false
        startup_cpu_boost = true
      }
      env {
        name  = "AX_PUBLIC_URL"
        value = local.public_url
      }
      env {
        name  = "AX_REPO_REF"
        value = var.repo_ref
      }
      env {
        name  = "AX_API_KEY_WRITE"
        value = var.allow_writes ? "1" : "0"
      }
      env {
        name = "AX_REPO_URL"
        value_source {
          secret_key_ref {
            secret  = google_secret_manager_secret.secret["repo-url"].secret_id
            version = "latest"
          }
        }
      }
      env {
        name = "AX_API_KEY"
        value_source {
          secret_key_ref {
            secret  = google_secret_manager_secret.secret["api-key"].secret_id
            version = "latest"
          }
        }
      }
      startup_probe {
        http_get {
          path = "/health"
        }
        period_seconds    = 10
        timeout_seconds   = 5
        failure_threshold = 90
      }
      liveness_probe {
        http_get {
          path = "/health"
        }
        period_seconds = 30
      }
    }
  }

  depends_on = [
    google_secret_manager_secret_iam_member.read,
    google_secret_manager_secret_version.repo_url,
    google_secret_manager_secret_version.api_key,
  ]
}

resource "google_cloud_run_v2_service_iam_member" "invoker" {
  count    = var.public ? 1 : 0
  name     = google_cloud_run_v2_service.ax.name
  location = var.region
  role     = "roles/run.invoker"
  member   = "allUsers"
}

output "public_url" { value = local.public_url }
output "mcp_url" { value = "${local.public_url}/projects/project/mcp" }
