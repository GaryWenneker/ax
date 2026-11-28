# ax remote MCP server on a Google Compute Engine VM (Terraform or OpenTofu), via cloud-init.
#   gcloud auth application-default login
#   tofu init && tofu apply -var project_id=my-project -var public_url=https://ax.example.com -var repo_url=https://github.com/OWNER/REPO
# Point the domain at the ip output. The VM has no service account (it needs no Google APIs).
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
variable "zone" {
  type    = string
  default = "europe-west4-a"
}
variable "machine_type" {
  type        = string
  default     = "e2-medium"
  description = "e2-medium (x86) or t2a-standard-1 (arm64; then use an arm64 image)."
}
variable "public_url" { type = string }
variable "repo_url" {
  type      = string
  sensitive = true
}
variable "repo_ref" {
  type    = string
  default = ""
}

provider "google" {
  project = var.project_id
  region  = var.region
}

module "cloud_init" {
  source     = "../../terraform/modules/ax-cloud-init"
  public_url = var.public_url
  repo_url   = var.repo_url
  repo_ref   = var.repo_ref
}

resource "google_compute_address" "ax" {
  name = "ax-mcp"
}

resource "google_compute_firewall" "https" {
  name          = "ax-mcp-https"
  network       = "default"
  direction     = "INGRESS"
  source_ranges = ["0.0.0.0/0"]
  target_tags   = ["ax-mcp"]
  allow {
    protocol = "tcp"
    ports    = ["80", "443"]
  }
  allow {
    protocol = "udp"
    ports    = ["443"]
  }
}

resource "google_compute_instance" "ax" {
  name         = "ax-mcp"
  machine_type = var.machine_type
  zone         = var.zone
  tags         = ["ax-mcp"]

  boot_disk {
    initialize_params {
      image = "ubuntu-os-cloud/ubuntu-2404-lts-amd64"
      size  = 30
      type  = "pd-balanced"
    }
  }

  network_interface {
    network = "default"
    access_config {
      nat_ip = google_compute_address.ax.address
    }
  }

  metadata = {
    user-data              = module.cloud_init.user_data
    block-project-ssh-keys = "true"
  }

  shielded_instance_config {
    enable_secure_boot          = true
    enable_vtpm                 = true
    enable_integrity_monitoring = true
  }
}

output "ip" { value = google_compute_address.ax.address }
output "mcp_url" { value = "${var.public_url}/projects/project/mcp" }
