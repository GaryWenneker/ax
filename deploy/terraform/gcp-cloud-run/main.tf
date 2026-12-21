# ax remote MCP server on Google Cloud Run: one always-on instance (min = max = 1, CPU always
# allocated) of the published server image, pulled from GHCR through an Artifact Registry
# remote repository, with the repository URL and the API key in Secret Manager. Cloud Run has
# no safe block storage, so there is no volume: the checkout and the index are rebuilt at every
# start and memories written by clients are lost on restart. Works with Terraform and OpenTofu.
# Deployment Center: https://getax.wenneker.io/deploy/

locals {
  labels = merge({ "app" = "ax-mcp", "part-of" = "ax" }, var.labels)

  # Cloud Run cannot pull from ghcr.io; the remote repository "ghcr" proxies it.
  # The ax release this file was published with (deploy/scripts/set-version.mjs).
  image = "${var.region}-docker.pkg.dev/${var.project}/${google_artifact_registry_repository.ghcr.repository_id}/garywenneker/ax-slim:2026.13.12-server"

  # Deterministic run.app URL of the service.
  run_app_url = "https://${var.name}-${data.google_project.this.number}.${var.region}.run.app"
  public_url  = coalesce(var.public_url, local.run_app_url)

  apis = var.enable_apis ? toset([
    "run.googleapis.com",
    "artifactregistry.googleapis.com",
    "secretmanager.googleapis.com",
  ]) : toset([])
}

data "google_project" "this" {
  project_id = var.project
}

resource "google_project_service" "this" {
  for_each = local.apis

  project            = var.project
  service            = each.value
  disable_on_destroy = false
}

resource "google_artifact_registry_repository" "ghcr" {
  location      = var.region
  repository_id = "ghcr"
  description   = "Remote repository for ghcr.io (ax server image)"
  format        = "DOCKER"
  mode          = "REMOTE_REPOSITORY"
  labels        = local.labels

  remote_repository_config {
    description = "GitHub Container Registry"
    docker_repository {
      custom_repository {
        uri = "https://ghcr.io"
      }
    }
  }

  depends_on = [google_project_service.this]
}

# The identity the container runs as: it may read the two secrets and nothing else.
resource "google_service_account" "run" {
  account_id   = "${var.name}-run"
  display_name = "ax remote MCP server (Cloud Run)"
}

resource "google_secret_manager_secret" "api_key" {
  secret_id = "${var.name}-api-key"
  labels    = local.labels

  replication {
    auto {}
  }

  depends_on = [google_project_service.this]
}

resource "google_secret_manager_secret_version" "api_key" {
  secret      = google_secret_manager_secret.api_key.id
  secret_data = var.api_key
}

resource "google_secret_manager_secret" "repo_url" {
  secret_id = "${var.name}-repo-url"
  labels    = local.labels

  replication {
    auto {}
  }

  depends_on = [google_project_service.this]
}

resource "google_secret_manager_secret_version" "repo_url" {
  secret      = google_secret_manager_secret.repo_url.id
  secret_data = var.repo_url
}

resource "google_secret_manager_secret_iam_member" "api_key" {
  secret_id = google_secret_manager_secret.api_key.id
  role      = "roles/secretmanager.secretAccessor"
  member    = "serviceAccount:${google_service_account.run.email}"
}

resource "google_secret_manager_secret_iam_member" "repo_url" {
  secret_id = google_secret_manager_secret.repo_url.id
  role      = "roles/secretmanager.secretAccessor"
  member    = "serviceAccount:${google_service_account.run.email}"
}

resource "google_cloud_run_v2_service" "this" {
  name                = var.name
  location            = var.region
  ingress             = var.ingress == "all" ? "INGRESS_TRAFFIC_ALL" : "INGRESS_TRAFFIC_INTERNAL_ONLY"
  deletion_protection = var.deletion_protection
  labels              = local.labels

  template {
    service_account       = google_service_account.run.email
    execution_environment = "EXECUTION_ENVIRONMENT_GEN2"
    # MCP sessions stream over long-lived requests.
    timeout = "3600s"

    # One writer per project: exactly one instance, always running.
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
          cpu    = var.cpu
          memory = var.memory
        }
        # CPU stays allocated between requests (indexing, file watching).
        cpu_idle          = false
        startup_cpu_boost = true
      }

      env {
        name  = "AX_PUBLIC_URL"
        value = local.public_url
      }

      env {
        name  = "AX_PROJECT_ID"
        value = var.project_id
      }

      env {
        name  = "AX_API_KEY_WRITE"
        value = var.api_key_write ? "1" : "0"
      }

      env {
        name = "AX_REPO_URL"
        value_source {
          secret_key_ref {
            secret  = google_secret_manager_secret.repo_url.secret_id
            version = google_secret_manager_secret_version.repo_url.version
          }
        }
      }

      env {
        name = "AX_API_KEY"
        value_source {
          secret_key_ref {
            secret  = google_secret_manager_secret.api_key.secret_id
            version = google_secret_manager_secret_version.api_key.version
          }
        }
      }

      # The first start clones and indexes the repository before /health answers:
      # 90 x 10 s = 15 minutes.
      startup_probe {
        period_seconds    = 10
        timeout_seconds   = 5
        failure_threshold = 90
        http_get {
          path = "/health"
          port = 8080
        }
      }

      liveness_probe {
        period_seconds    = 30
        timeout_seconds   = 5
        failure_threshold = 3
        http_get {
          path = "/health"
          port = 8080
        }
      }
    }
  }

  depends_on = [
    google_project_service.this,
    google_secret_manager_secret_iam_member.api_key,
    google_secret_manager_secret_iam_member.repo_url,
  ]
}

# ax checks the bearer key itself; Cloud Run IAM would claim the same Authorization header.
resource "google_cloud_run_v2_service_iam_member" "public" {
  count = var.allow_unauthenticated ? 1 : 0

  project  = var.project
  location = google_cloud_run_v2_service.this.location
  name     = google_cloud_run_v2_service.this.name
  role     = "roles/run.invoker"
  member   = "allUsers"
}
