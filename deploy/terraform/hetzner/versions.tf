# Provider pins of the Hetzner Cloud module for the ax remote MCP server (Terraform and OpenTofu).
# Deployment centre: https://getax.wenneker.io/deploy/

terraform {
  required_version = ">= 1.6.0"

  required_providers {
    hcloud = {
      source  = "hetznercloud/hcloud"
      version = "~> 1.70"
    }
  }
}

provider "hcloud" {
  token = var.hcloud_token
}
