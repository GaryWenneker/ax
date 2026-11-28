# Provider pins of the DigitalOcean Droplet module for the ax remote MCP server (Terraform and
# OpenTofu). Deployment centre: https://getax.wenneker.io/deploy/

terraform {
  required_version = ">= 1.6.0"

  required_providers {
    digitalocean = {
      source  = "digitalocean/digitalocean"
      version = "~> 2.109"
    }
  }
}

provider "digitalocean" {
  token = var.do_token
}
