# Provider pins of the Google Compute Engine module for the ax remote MCP server (Terraform and
# OpenTofu). Deployment centre: https://getax.wenneker.io/deploy/

terraform {
  required_version = ">= 1.6.0"

  required_providers {
    google = {
      source  = "hashicorp/google"
      version = "~> 8.12"
    }
  }
}

# Credentials come from Application Default Credentials (gcloud auth application-default login)
# or GOOGLE_APPLICATION_CREDENTIALS; none are stored here.
provider "google" {
  project = var.project
  region  = var.region
  zone    = var.zone
}
