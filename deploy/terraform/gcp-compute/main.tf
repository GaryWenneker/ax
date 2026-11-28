# ax remote MCP server on a Google Compute Engine VM (Ubuntu 24.04 LTS, Podman Quadlet, Caddy
# for HTTPS), installed by the shared cloud-init user data. Shielded VM, static IP, a service
# account that may only write logs and metrics. Works with Terraform and OpenTofu.
# Deployment centre: https://getax.wenneker.io/deploy/

locals {
  public_url = "https://${var.domain}"
  labels     = merge({ "app" = "ax-mcp", "part-of" = "ax" }, var.labels)
  # Arm machine series (Tau T2A, Axion C4A) need the arm64 image.
  arm64        = can(regex("^(t2a|c4a)-", var.machine_type))
  image_family = local.arm64 ? "ubuntu-2404-lts-arm64" : "ubuntu-2404-lts-amd64"
  web_tag      = "${var.name}-web"
  ssh_tag      = "${var.name}-ssh"
}

module "user_data" {
  source = "../modules/user-data"

  public_url    = local.public_url
  repo_url      = var.repo_url
  api_key       = var.api_key
  project_id    = var.project_id
  api_key_write = var.api_key_write
}

data "google_compute_image" "ubuntu" {
  project = "ubuntu-os-cloud"
  family  = local.image_family
}

resource "google_compute_address" "this" {
  name   = var.name
  region = var.region
}

# The VM's identity: it may write logs and metrics and nothing else.
resource "google_service_account" "this" {
  account_id   = "${substr(var.name, 0, 27)}-vm"
  display_name = "ax remote MCP server VM"
}

resource "google_project_iam_member" "log_writer" {
  project = var.project
  role    = "roles/logging.logWriter"
  member  = "serviceAccount:${google_service_account.this.email}"
}

resource "google_project_iam_member" "metric_writer" {
  project = var.project
  role    = "roles/monitoring.metricWriter"
  member  = "serviceAccount:${google_service_account.this.email}"
}

# HTTP for the ACME challenge and the redirect, HTTPS (TCP and QUIC) for the MCP endpoint.
resource "google_compute_firewall" "web" {
  name          = local.web_tag
  network       = var.network
  direction     = "INGRESS"
  source_ranges = ["0.0.0.0/0"]
  target_tags   = [local.web_tag]

  allow {
    protocol = "tcp"
    ports    = ["80", "443"]
  }

  allow {
    protocol = "udp"
    ports    = ["443"]
  }
}

# SSH only from the listed networks; no rule at all by default.
resource "google_compute_firewall" "ssh" {
  count = length(var.ssh_source_cidrs) > 0 ? 1 : 0

  name          = local.ssh_tag
  network       = var.network
  direction     = "INGRESS"
  source_ranges = var.ssh_source_cidrs
  target_tags   = [local.ssh_tag]

  allow {
    protocol = "tcp"
    ports    = ["22"]
  }
}

resource "google_compute_instance" "this" {
  name         = var.name
  zone         = var.zone
  machine_type = var.machine_type
  tags         = concat([local.web_tag], length(var.ssh_source_cidrs) > 0 ? [local.ssh_tag] : [])
  labels       = local.labels

  boot_disk {
    auto_delete = true
    initialize_params {
      image = data.google_compute_image.ubuntu.self_link
      size  = var.boot_disk_size_gb
      type  = "pd-balanced"
    }
  }

  network_interface {
    network    = var.network
    subnetwork = var.subnetwork
    access_config {
      nat_ip = google_compute_address.this.address
    }
  }

  shielded_instance_config {
    enable_secure_boot          = true
    enable_vtpm                 = true
    enable_integrity_monitoring = true
  }

  service_account {
    email  = google_service_account.this.email
    scopes = ["logging-write", "monitoring-write"]
  }

  metadata = {
    user-data              = module.user_data.user_data
    enable-oslogin         = "TRUE"
    block-project-ssh-keys = "TRUE"
  }

  lifecycle {
    # User data only runs on the first boot. Changing a setting later would recreate the VM
    # and its disk (the index and the memories), so later changes are ignored: edit
    # /etc/ax-mcp/ax.env on the VM and restart ax-mcp instead.
    ignore_changes = [metadata["user-data"], boot_disk[0].initialize_params[0].image]
  }
}
